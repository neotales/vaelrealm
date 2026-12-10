//! Scope-key wrapping and per-field authenticated encryption.
//!
//! `scope.key.age` is an age file whose payload is the 32-byte scope DEK.
//! Each secret field derives its own subkey and binds
//! `project|stage|fqn|field_path|kid` as associated data, so a ciphertext
//! moved to another field or resource fails Poly1305 authentication.

use std::fmt;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use blake3::keyed_hash;
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use hkdf::Hkdf;
use neotales_age::{AgeFile, AgeIdentity, AgeKey, AgeRecipient};
use serde_json::{Map, Value};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use crate::StateError;

/// Envelope version stored in `$secret`.
pub const SECRET_VERSION: &str = "vael:enc:v1";

/// Algorithm name stored in `$secret` envelopes.
pub const SECRET_ALG: &str = "xchacha20poly1305";

const SUBKEY_INFO_PREFIX: &str = "vaelrealm:v1:";
const MAC_INFO: &[u8] = b"vaelrealm:v1:ephemeral-mac";

/// A 32-byte scope data-encryption key.
///
/// Debug output is redacted. The key is zeroized on drop.
pub struct ScopeDek(Zeroizing<[u8; 32]>);

impl fmt::Debug for ScopeDek {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ScopeDek([REDACTED])")
    }
}

impl ScopeDek {
    /// Draws a fresh scope key from the operating system.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Entropy`] when the system RNG fails.
    pub fn generate() -> Result<Self, StateError> {
        Ok(Self(Zeroizing::new(random_array()?)))
    }

    /// Wraps an existing 32-byte key.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// Borrows the raw key. Callers must not log it.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Encrypts this key to `parties` with [`AgeFile::encrypt`].
    ///
    /// Any one of the parties can unwrap the result. Adding a party rewraps
    /// only this key; resource files are not rewritten.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::AgeRejected`] when age refuses the recipient set.
    pub fn wrap_for(&self, parties: &[&AgeParty]) -> Result<Vec<u8>, StateError> {
        let recipients: Vec<AgeRecipient> = parties
            .iter()
            .map(|party| party.recipient.clone())
            .collect();
        AgeFile::encrypt(self.as_bytes(), &recipients).map_err(|_| StateError::AgeRejected)
    }

    /// Decrypts a `scope.key.age` payload with [`AgeFile::decrypt`].
    ///
    /// A wrong identity, a truncated payload, or any age error fails closed:
    /// no partial key is returned.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::AgeRejected`] or [`StateError::InvalidDek`].
    pub fn open_for(wrapped: &[u8], party: &AgeParty) -> Result<Self, StateError> {
        Self::unwrap(wrapped, std::slice::from_ref(&party.identity))
    }

    fn unwrap(wrapped: &[u8], identities: &[AgeIdentity]) -> Result<Self, StateError> {
        let mut plain =
            AgeFile::decrypt(wrapped, identities).map_err(|_| StateError::AgeRejected)?;
        if plain.len() != 32 {
            plain.zeroize();
            return Err(StateError::InvalidDek);
        }
        let mut dek = [0u8; 32];
        dek.copy_from_slice(&plain);
        plain.zeroize();
        Ok(Self(Zeroizing::new(dek)))
    }
}

/// An age recipient and the identity that can unwrap files encrypted to it.
///
/// Debug output does not include the private key.
pub struct AgeParty {
    recipient: AgeRecipient,
    identity: AgeIdentity,
}

impl fmt::Debug for AgeParty {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AgeParty")
    }
}

impl AgeParty {
    /// Generates a post-quantum age identity and its recipient.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::AgeRejected`] when key generation or parsing fails.
    pub fn generate() -> Result<Self, StateError> {
        let key = AgeKey::generate().map_err(|_| StateError::AgeRejected)?;
        let recipient =
            AgeRecipient::from_public_key(key.public_key()).map_err(|_| StateError::AgeRejected)?;
        let identity = AgeIdentity::from_private_key(key.private_key())
            .map_err(|_| StateError::AgeRejected)?;
        Ok(Self {
            recipient,
            identity,
        })
    }

    /// Generates a party and returns the encoded private key for persistence.
    ///
    /// The caller is responsible for writing the key with restrictive
    /// permissions and must never log it.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::AgeRejected`] when key generation or encoding
    /// fails.
    pub fn generate_with_private_key() -> Result<(Self, String), StateError> {
        let party = Self::generate()?;
        let private = party
            .identity
            .to_private_key()
            .map_err(|_| StateError::AgeRejected)?;
        Ok((party, private))
    }

    /// Parses an encoded age private key and derives its recipient.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::AgeRejected`] when the key is malformed or has no
    /// corresponding recipient.
    pub fn from_private_key(private_key: &str) -> Result<Self, StateError> {
        let identity =
            AgeIdentity::from_private_key(private_key).map_err(|_| StateError::AgeRejected)?;
        let recipient = identity.recipient().map_err(|_| StateError::AgeRejected)?;
        Ok(Self {
            recipient,
            identity,
        })
    }

    /// Returns the encoded public key (recipient) for this party.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::AgeRejected`] when the recipient cannot be
    /// encoded.
    pub fn public_key(&self) -> Result<String, StateError> {
        self.identity
            .recipient()
            .and_then(|recipient| recipient.to_public_key())
            .map_err(|_| StateError::AgeRejected)
    }
}

/// Per-field cipher bound to one resource inside one scope.
#[derive(Clone, Copy)]
pub struct FieldCipher<'a> {
    project: &'a str,
    stage: &'a str,
    fqn: &'a str,
    kid: &'a str,
    dek: &'a ScopeDek,
}

impl fmt::Debug for FieldCipher<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FieldCipher")
            .field("project", &self.project)
            .field("stage", &self.stage)
            .field("fqn", &self.fqn)
            .field("kid", &self.kid)
            .finish()
    }
}

impl<'a> FieldCipher<'a> {
    /// Binds `dek` to one resource. The key is borrowed, not copied into logs.
    #[must_use]
    pub fn new(
        project: &'a str,
        stage: &'a str,
        fqn: &'a str,
        kid: &'a str,
        dek: &'a ScopeDek,
    ) -> Self {
        Self {
            project,
            stage,
            fqn,
            kid,
            dek,
        }
    }

    /// Replaces `$seal` and `$ephemeral` markers, preserving unchanged ciphertext.
    ///
    /// When `prior` contains a `$secret` envelope at the same path, that
    /// envelope is decrypted and compared to the new plaintext in constant
    /// time. An equal value keeps the previous `nonce` and `ct` bytes so a
    /// git diff of an unrelated edit stays empty.
    ///
    /// # Errors
    ///
    /// Returns [`StateError`] when a marker is malformed or key derivation fails.
    pub fn seal_json(&self, value: &Value, prior: Option<&Value>) -> Result<Value, StateError> {
        self.seal_at(value, "", prior)
    }

    /// Restores `$seal` markers from `$secret` envelopes.
    ///
    /// `$ephemeralHash` objects are left as-is. They do not contain plaintext.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::FieldAuth`] when associated data does not match,
    /// including a ciphertext transplanted from another field or resource.
    pub fn open_json(&self, value: &Value) -> Result<Value, StateError> {
        self.open_at(value, "")
    }

    /// Encrypts one plaintext field, optionally preserving `prior` ciphertext.
    ///
    /// # Errors
    ///
    /// Returns [`StateError`] on entropy or key-derivation failure.
    pub fn seal_field(
        &self,
        field_path: &str,
        plaintext: &str,
        prior: Option<&Value>,
    ) -> Result<Value, StateError> {
        if let Some(envelope) = prior.filter(|value| is_secret(value))
            && let Ok(existing) = self.open_field(field_path, envelope)
            && ct_eq(existing.as_bytes(), plaintext.as_bytes())
        {
            return Ok(envelope.clone());
        }
        self.encrypt_field(field_path, plaintext)
    }

    /// Decrypts one envelope and returns zeroizing plaintext.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::FieldAuth`] when the tag does not match this
    /// field's associated data, and [`StateError::InvalidEnvelope`] when the
    /// object is not a v1 secret.
    pub fn open_field(
        &self,
        field_path: &str,
        envelope: &Value,
    ) -> Result<Zeroizing<String>, StateError> {
        let parsed = parse_envelope(envelope)?;
        if parsed.kid != self.kid {
            return Err(StateError::FieldAuth {
                field_path: field_path.to_owned(),
            });
        }
        let mut subkey = derive_subkey(self.dek.as_bytes(), self.fqn, field_path)?;
        let aad = associated_data(self.project, self.stage, self.fqn, field_path, self.kid);
        let cipher =
            XChaCha20Poly1305::new_from_slice(subkey.as_ref()).map_err(|_| StateError::Kdf)?;
        let nonce = XNonce::from(parsed.nonce);
        let plain = cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &parsed.ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| StateError::FieldAuth {
                field_path: field_path.to_owned(),
            })?;
        subkey.zeroize();
        let text = String::from_utf8(plain).map_err(|_| StateError::FieldAuth {
            field_path: field_path.to_owned(),
        })?;
        Ok(Zeroizing::new(text))
    }

    /// Keyed BLAKE3 over a length-prefixed `fqn || field_path || plaintext`.
    ///
    /// The mac key is HKDF-SHA256 of the scope DEK with info
    /// `vaelrealm:v1:ephemeral-mac`. The stored object never contains the
    /// plaintext or a decryptable ciphertext.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Kdf`] when HKDF fails.
    pub fn ephemeral_hash(&self, field_path: &str, plaintext: &str) -> Result<Value, StateError> {
        let digest = self.mac_hex(field_path, plaintext)?;
        Ok(serde_json::json!({
            "$ephemeralHash": format!("hmac-blake3:{digest}"),
            "kid": self.kid,
        }))
    }

    /// Constant-time check that `plaintext` still matches a stored ephemeral hash.
    ///
    /// A missing or malformed object returns false. It does not decrypt anything.
    #[must_use]
    pub fn ephemeral_matches(&self, field_path: &str, plaintext: &str, stored: &Value) -> bool {
        let Some(existing) = stored.get("$ephemeralHash").and_then(Value::as_str) else {
            return false;
        };
        let Ok(digest) = self.mac_hex(field_path, plaintext) else {
            return false;
        };
        let computed = format!("hmac-blake3:{digest}");
        ct_eq(existing.as_bytes(), computed.as_bytes())
    }

    /// Rotates `kid` and the scope key, re-encrypting every `$secret` field.
    ///
    /// Ephemeral hashes are not reversible, so they are left in place until the
    /// next plan supplies plaintext again.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::open_json`] and [`Self::seal_json`].
    pub fn rekey(&self, kid: &str, dek: &ScopeDek, sealed: &Value) -> Result<Value, StateError> {
        let opened = self.open_json(sealed)?;
        FieldCipher {
            project: self.project,
            stage: self.stage,
            fqn: self.fqn,
            kid,
            dek,
        }
        .seal_json(&opened, None)
    }

    fn seal_at(
        &self,
        value: &Value,
        path: &str,
        prior: Option<&Value>,
    ) -> Result<Value, StateError> {
        if let Some(plaintext) = seal_plaintext(value)? {
            return self.seal_field(path, &plaintext, prior);
        }
        if let Some(plaintext) = ephemeral_plaintext(value)? {
            return self.ephemeral_hash(path, &plaintext);
        }
        if is_secret(value) || is_ephemeral_hash(value) {
            return Ok(value.clone());
        }
        match value {
            Value::Object(map) => {
                let mut out = Map::new();
                for (key, child) in map {
                    let next = join_path(path, key);
                    let prior_child = prior.and_then(|item| item.get(key));
                    out.insert(key.clone(), self.seal_at(child, &next, prior_child)?);
                }
                Ok(Value::Object(out))
            }
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (index, child) in items.iter().enumerate() {
                    let next = join_path(path, &index.to_string());
                    let prior_child = prior.and_then(|item| item.get(index));
                    out.push(self.seal_at(child, &next, prior_child)?);
                }
                Ok(Value::Array(out))
            }
            other => Ok(other.clone()),
        }
    }

    fn open_at(&self, value: &Value, path: &str) -> Result<Value, StateError> {
        if is_secret(value) {
            let plaintext = self.open_field(path, value)?;
            return Ok(serde_json::json!({"$seal": plaintext.as_str()}));
        }
        match value {
            Value::Object(map) => {
                let mut out = Map::new();
                for (key, child) in map {
                    let next = join_path(path, key);
                    out.insert(key.clone(), self.open_at(child, &next)?);
                }
                Ok(Value::Object(out))
            }
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (index, child) in items.iter().enumerate() {
                    let next = join_path(path, &index.to_string());
                    out.push(self.open_at(child, &next)?);
                }
                Ok(Value::Array(out))
            }
            other => Ok(other.clone()),
        }
    }

    fn encrypt_field(&self, field_path: &str, plaintext: &str) -> Result<Value, StateError> {
        let mut subkey = derive_subkey(self.dek.as_bytes(), self.fqn, field_path)?;
        let aad = associated_data(self.project, self.stage, self.fqn, field_path, self.kid);
        let cipher =
            XChaCha20Poly1305::new_from_slice(subkey.as_ref()).map_err(|_| StateError::Kdf)?;
        let nonce_bytes = random_array::<24>()?;
        let nonce = XNonce::from(nonce_bytes);
        let ciphertext = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext.as_bytes(),
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| StateError::FieldAuth {
                field_path: field_path.to_owned(),
            })?;
        subkey.zeroize();
        Ok(serde_json::json!({
            "$secret": SECRET_VERSION,
            "alg": SECRET_ALG,
            "kid": self.kid,
            "nonce": format!("b64:{}", STANDARD.encode(nonce_bytes)),
            "ct": format!("b64:{}", STANDARD.encode(ciphertext)),
        }))
    }

    fn mac_hex(&self, field_path: &str, plaintext: &str) -> Result<String, StateError> {
        let mut mac_key = derive_mac_key(self.dek.as_bytes())?;
        let framed = length_prefixed(&[
            self.fqn.as_bytes(),
            field_path.as_bytes(),
            plaintext.as_bytes(),
        ]);
        let digest = keyed_hash(&mac_key, &framed);
        mac_key.zeroize();
        Ok(digest.to_hex().to_string())
    }
}

struct ParsedEnvelope {
    kid: String,
    nonce: [u8; 24],
    ciphertext: Vec<u8>,
}

fn parse_envelope(value: &Value) -> Result<ParsedEnvelope, StateError> {
    if value.get("$secret").and_then(Value::as_str) != Some(SECRET_VERSION) {
        return Err(StateError::InvalidEnvelope);
    }
    if value.get("alg").and_then(Value::as_str) != Some(SECRET_ALG) {
        return Err(StateError::InvalidEnvelope);
    }
    let kid = value
        .get("kid")
        .and_then(Value::as_str)
        .ok_or(StateError::InvalidEnvelope)?
        .to_owned();
    let nonce = decode_b64_field(value, "nonce")?;
    let ciphertext = decode_b64_field(value, "ct")?;
    let nonce: [u8; 24] = nonce.try_into().map_err(|_| StateError::InvalidEnvelope)?;
    Ok(ParsedEnvelope {
        kid,
        nonce,
        ciphertext,
    })
}

fn decode_b64_field(value: &Value, name: &str) -> Result<Vec<u8>, StateError> {
    let text = value
        .get(name)
        .and_then(Value::as_str)
        .ok_or(StateError::InvalidEnvelope)?;
    let encoded = text
        .strip_prefix("b64:")
        .ok_or(StateError::InvalidEnvelope)?;
    STANDARD
        .decode(encoded)
        .map_err(|_| StateError::InvalidEnvelope)
}

fn seal_plaintext(value: &Value) -> Result<Option<Zeroizing<String>>, StateError> {
    let Some(map) = value.as_object() else {
        return Ok(None);
    };
    let Some(marker) = map.get("$seal") else {
        return Ok(None);
    };
    let Some(plaintext) = marker.as_str() else {
        return Err(StateError::InvalidEnvelope);
    };
    Ok(Some(Zeroizing::new(plaintext.to_owned())))
}

fn ephemeral_plaintext(value: &Value) -> Result<Option<Zeroizing<String>>, StateError> {
    let Some(map) = value.as_object() else {
        return Ok(None);
    };
    if map.contains_key("$ephemeralHash") {
        return Ok(None);
    }
    let Some(marker) = map.get("$ephemeral") else {
        return Ok(None);
    };
    let Some(plaintext) = marker.as_str() else {
        return Err(StateError::InvalidEnvelope);
    };
    Ok(Some(Zeroizing::new(plaintext.to_owned())))
}

fn is_secret(value: &Value) -> bool {
    value.get("$secret").and_then(Value::as_str) == Some(SECRET_VERSION)
}

fn is_ephemeral_hash(value: &Value) -> bool {
    value
        .get("$ephemeralHash")
        .and_then(Value::as_str)
        .is_some()
}

fn join_path(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}

fn associated_data(project: &str, stage: &str, fqn: &str, field_path: &str, kid: &str) -> String {
    format!("{project}|{stage}|{fqn}|{field_path}|{kid}")
}

fn derive_subkey(
    dek: &[u8; 32],
    fqn: &str,
    field_path: &str,
) -> Result<Zeroizing<[u8; 32]>, StateError> {
    let info = format!("{SUBKEY_INFO_PREFIX}{fqn}:{field_path}");
    hkdf_expand(dek, info.as_bytes())
}

fn derive_mac_key(dek: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, StateError> {
    hkdf_expand(dek, MAC_INFO)
}

fn hkdf_expand(dek: &[u8; 32], info: &[u8]) -> Result<Zeroizing<[u8; 32]>, StateError> {
    let hkdf = Hkdf::<Sha256>::new(None, dek);
    let mut okm = Zeroizing::new([0u8; 32]);
    hkdf.expand(info, okm.as_mut())
        .map_err(|_| StateError::Kdf)?;
    Ok(okm)
}

fn length_prefixed(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        let len = u32::try_from(part.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(part);
    }
    out
}

fn ct_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    bool::from(left.ct_eq(right))
}

fn random_array<const N: usize>() -> Result<[u8; N], StateError> {
    let mut bytes = [0u8; N];
    getrandom::getrandom(&mut bytes).map_err(|_| StateError::Entropy)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cipher<'a>(dek: &'a ScopeDek, fqn: &'a str) -> FieldCipher<'a> {
        FieldCipher::new("proj", "prod", fqn, "dek-2026-12-01", dek)
    }

    fn sample() -> Value {
        serde_json::json!({
            "inputs": {
                "name": "api",
                "webhookAuth": { "$seal": "vaelrealm-secret-plaintext-hunter2" },
                "token": { "$seal": "second-secret-value" }
            }
        })
    }

    #[test]
    fn scope_key_round_trips_for_every_recipient_and_rejects_a_stranger() {
        let dek = ScopeDek::generate().expect("dek");
        let alice = AgeParty::generate().expect("alice");
        let bob = AgeParty::generate().expect("bob");
        let stranger = AgeParty::generate().expect("stranger");
        let wrapped = dek.wrap_for(&[&alice, &bob]).expect("wrap");
        let from_alice = ScopeDek::open_for(&wrapped, &alice).expect("alice");
        let from_bob = ScopeDek::open_for(&wrapped, &bob).expect("bob");
        assert_eq!(from_alice.as_bytes(), dek.as_bytes());
        assert_eq!(from_bob.as_bytes(), dek.as_bytes());
        assert!(ScopeDek::open_for(&wrapped, &stranger).is_err());
    }

    #[test]
    fn seal_round_trip_preserve_transplant_and_ephemeral_hash() {
        let dek = ScopeDek::generate().expect("dek");
        let cipher = cipher(&dek, "prod/edge/dns/api-record");
        let plain = sample();
        let sealed = cipher.seal_json(&plain, None).expect("seal");
        let opened = cipher.open_json(&sealed).expect("open");
        assert_eq!(opened, plain);
        let rendered = sealed.to_string();
        assert!(!rendered.contains("hunter2"));
        assert_eq!(sealed["inputs"]["webhookAuth"]["$secret"], SECRET_VERSION);

        let again = cipher.seal_json(&plain, Some(&sealed)).expect("preserve");
        assert_eq!(
            again["inputs"]["webhookAuth"]["nonce"],
            sealed["inputs"]["webhookAuth"]["nonce"]
        );
        assert_eq!(
            again["inputs"]["webhookAuth"]["ct"],
            sealed["inputs"]["webhookAuth"]["ct"]
        );
        let fresh = cipher.seal_json(&plain, None).expect("fresh");
        assert_ne!(
            fresh["inputs"]["webhookAuth"]["nonce"],
            sealed["inputs"]["webhookAuth"]["nonce"]
        );

        let mut transplanted = sealed.clone();
        transplanted["inputs"]["token"] = transplanted["inputs"]["webhookAuth"].clone();
        assert!(cipher.open_json(&transplanted).is_err());

        let other = FieldCipher::new(
            "proj",
            "prod",
            "prod/edge/dns/other",
            "dek-2026-12-01",
            &dek,
        );
        assert!(other.open_json(&sealed).is_err());

        let hash = cipher
            .ephemeral_hash("inputs.dbBootstrapPassword", "hunter2")
            .expect("hash");
        assert!(cipher.ephemeral_matches("inputs.dbBootstrapPassword", "hunter2", &hash));
        assert!(!cipher.ephemeral_matches("inputs.dbBootstrapPassword", "rotated", &hash));
        assert!(!hash.to_string().contains("hunter2"));
        let rotated = cipher
            .ephemeral_hash("inputs.dbBootstrapPassword", "rotated")
            .expect("rotated");
        assert_ne!(hash["$ephemeralHash"], rotated["$ephemeralHash"]);
    }

    #[test]
    fn rekey_invalidates_the_previous_scope_key() {
        let dek = ScopeDek::generate().expect("dek");
        let cipher = cipher(&dek, "dns");
        let sealed = cipher.seal_json(&sample(), None).expect("seal");
        let next = ScopeDek::generate().expect("next");
        let rekeyed = cipher
            .rekey("dek-2026-12-09", &next, &sealed)
            .expect("rekey");
        assert!(cipher.open_json(&rekeyed).is_err());
        let opened = FieldCipher::new("proj", "prod", "dns", "dek-2026-12-09", &next)
            .open_json(&rekeyed)
            .expect("new key");
        assert_eq!(
            opened["inputs"]["webhookAuth"]["$seal"],
            "vaelrealm-secret-plaintext-hunter2"
        );
    }
}
