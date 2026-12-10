//! In-memory secret handles. Plaintext does not cross the host boundary as a string.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::CoreError;

/// Opaque handle for a secret stored in a [`SecretVaultArena`].
///
/// Serialized form is `{"$vaelSecret":"<id>"}`. The id is not the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretRef {
    /// Arena key. Not meaningful outside the process that minted it.
    #[serde(rename = "$vaelSecret")]
    pub id: String,
}

impl SecretRef {
    /// True when `value` is an object carrying a string `$vaelSecret` field.
    #[must_use]
    pub fn is_secret_ref(value: &Value) -> bool {
        value.get("$vaelSecret").and_then(Value::as_str).is_some()
    }
}

/// Process-local map from opaque ids to zeroizing plaintext.
///
/// Debug output shows the entry count, never the values.
pub struct SecretVaultArena {
    generation: String,
    entries: HashMap<String, SecretEntry>,
}

struct SecretEntry {
    plaintext: Zeroizing<String>,
    is_ephemeral: bool,
}

fn capability_nonce() -> String {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).expect("secret capability entropy unavailable");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl fmt::Debug for SecretVaultArena {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SecretVaultArena")
            .field("entries", &self.entries.len())
            .finish()
    }
}

impl Default for SecretVaultArena {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretVaultArena {
    /// An empty arena.
    ///
    /// # Panics
    ///
    /// Fails closed if OS entropy is unavailable for the arena generation nonce.
    #[must_use]
    pub fn new() -> Self {
        Self {
            generation: capability_nonce(),
            entries: HashMap::new(),
        }
    }

    /// Stores `plaintext` and returns a fresh handle.
    ///
    /// The handle is an unpredictable, arena-scoped capability, not a secret digest.
    ///
    /// # Panics
    ///
    /// Fails closed if OS entropy is unavailable.
    pub fn insert(&mut self, plaintext: impl Into<String>) -> SecretRef {
        self.insert_classified(plaintext, false)
    }

    /// Stores a secret with an authoritative persistence class.
    ///
    /// # Panics
    ///
    /// Fails closed if OS entropy is unavailable.
    pub fn insert_classified(
        &mut self,
        plaintext: impl Into<String>,
        is_ephemeral: bool,
    ) -> SecretRef {
        let id = loop {
            let id = format!("sec-{}-{}", self.generation, capability_nonce());
            if !self.entries.contains_key(&id) {
                break id;
            }
        };
        self.entries.insert(
            id.clone(),
            SecretEntry {
                plaintext: Zeroizing::new(plaintext.into()),
                is_ephemeral,
            },
        );
        SecretRef { id }
    }

    /// Borrows the plaintext for `secret`, if this arena minted it.
    #[must_use]
    pub fn resolve<'a>(&'a self, secret: &SecretRef) -> Option<&'a str> {
        self.entries
            .get(&secret.id)
            .map(|value| value.plaintext.as_str())
    }

    /// Returns the arena-owned persistence class, or `None` for a foreign handle.
    #[must_use]
    pub fn is_ephemeral(&self, secret: &SecretRef) -> Option<bool> {
        self.entries.get(&secret.id).map(|entry| entry.is_ephemeral)
    }

    /// Replaces every secret-ref object with its plaintext JSON string.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::UnknownSecret`] when a handle is not in this arena.
    pub fn materialize_json(&self, value: &Value) -> Result<Value, CoreError> {
        if SecretRef::is_secret_ref(value) {
            let id = value
                .get("$vaelSecret")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let plaintext = self
                .entries
                .get(&id)
                .ok_or(CoreError::UnknownSecret { id })?;
            return Ok(Value::String(plaintext.plaintext.to_string()));
        }
        match value {
            Value::Object(map) => {
                let mut out = serde_json::Map::new();
                for (key, child) in map {
                    out.insert(key.clone(), self.materialize_json(child)?);
                }
                Ok(Value::Object(out))
            }
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.materialize_json(item)?);
                }
                Ok(Value::Array(out))
            }
            other => Ok(other.clone()),
        }
    }

    /// Removes secret material from a JSON value.
    ///
    /// Secret-ref objects become `{"$vaelSecret":"[REDACTED]"}`. String values
    /// that contain a stored plaintext have that substring replaced with
    /// `[REDACTED]`.
    #[must_use]
    pub fn scrub_json(&self, value: &Value) -> Value {
        let redactor = SecretRedactor::new();
        for plaintext in self.entries.values() {
            redactor.register(plaintext.plaintext.as_str());
        }
        scrub_value(value, &redactor)
    }
}

fn scrub_value(value: &Value, redactor: &SecretRedactor) -> Value {
    if SecretRef::is_secret_ref(value) || value.get("$vaelEphemeralSecret").is_some() {
        return serde_json::json!({"$vaelSecret": "[REDACTED]"});
    }
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, child) in map {
                out.insert(redactor.scrub(key), scrub_value(child, redactor));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| scrub_value(item, redactor))
                .collect(),
        ),
        Value::String(text) => Value::String(redactor.scrub(text)),
        other => other.clone(),
    }
}

/// Scrubs registered secret substrings out of log and error text.
///
/// Registration of an empty string is ignored, so a blank secret cannot redact
/// the entire message. Longer secrets are replaced first.
pub struct SecretRedactor {
    secrets: Mutex<Vec<Zeroizing<String>>>,
}

impl fmt::Debug for SecretRedactor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.secrets.lock().map(|guard| guard.len()).unwrap_or(0);
        formatter
            .debug_struct("SecretRedactor")
            .field("secrets", &count)
            .finish()
    }
}

impl Default for SecretRedactor {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretRedactor {
    /// A redactor with no registered secrets.
    #[must_use]
    pub fn new() -> Self {
        Self {
            secrets: Mutex::new(Vec::new()),
        }
    }

    /// Remembers `secret` so later [`Self::scrub`] calls replace it.
    ///
    /// Empty secrets are ignored.
    pub fn register(&self, secret: &str) {
        if secret.is_empty() {
            return;
        }
        if let Ok(mut secrets) = self.secrets.lock()
            && !secrets.iter().any(|existing| existing.as_str() == secret)
        {
            secrets.push(Zeroizing::new(secret.to_owned()));
            secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        }
    }

    /// Returns `text` with every registered secret replaced by `[REDACTED]`.
    #[must_use]
    pub fn scrub(&self, text: &str) -> String {
        let Ok(secrets) = self.secrets.lock() else {
            return text.to_owned();
        };
        let mut output = text.to_owned();
        for secret in secrets.iter() {
            if output.contains(secret.as_str()) {
                output = output.replace(secret.as_str(), "[REDACTED]");
            }
        }
        output
    }

    /// Scrubs keys and values before serialization, including JSON-escaped secrets.
    #[must_use]
    pub fn scrub_json(&self, value: &Value) -> Value {
        scrub_value(value, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_arena_scoped_capabilities() {
        let mut first = SecretVaultArena::new();
        let mut second = SecretVaultArena::new();
        let handle = first.insert("first");
        let other = second.insert("second");
        assert_ne!(handle.id, other.id);
        assert!(second.resolve(&handle).is_none());
        assert!(
            first
                .resolve(&SecretRef {
                    id: "sec-0000000000000001".into()
                })
                .is_none()
        );
    }

    #[test]
    fn arena_round_trips_and_scrubs() {
        let mut arena = SecretVaultArena::new();
        let handle = arena.insert("hunter2");
        let encoded = serde_json::to_value(&handle).expect("encode");
        assert_eq!(encoded, serde_json::json!({"$vaelSecret": handle.id}));
        assert!(SecretRef::is_secret_ref(&encoded));
        assert_eq!(arena.resolve(&handle), Some("hunter2"));

        let document = serde_json::json!({
            "name": "api",
            "password": encoded,
            "note": "password is hunter2"
        });
        let materialized = arena.materialize_json(&document).expect("materialize");
        assert_eq!(materialized["password"], "hunter2");

        let scrubbed = arena.scrub_json(&materialized);
        assert_eq!(scrubbed["password"], "[REDACTED]");
        assert!(!scrubbed.to_string().contains("hunter2"));

        let missing = SecretRef {
            id: "sec-missing".to_owned(),
        };
        assert!(arena.resolve(&missing).is_none());
        assert!(matches!(
            arena.materialize_json(&serde_json::json!({"$vaelSecret": "missing"})),
            Err(CoreError::UnknownSecret { .. })
        ));
    }

    #[test]
    fn redactor_replaces_overlapping_secrets_and_ignores_empty() {
        let redactor = SecretRedactor::new();
        redactor.register("");
        redactor.register("secret");
        redactor.register("secret-value");
        let scrubbed = redactor.scrub("saw secret-value and secret");
        assert_eq!(scrubbed, "saw [REDACTED] and [REDACTED]");
        assert!(!scrubbed.contains("secret"));
        let rendered = format!("{redactor:?}");
        assert!(!rendered.contains("secret-value"));
    }
}
