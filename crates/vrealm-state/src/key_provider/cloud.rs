//! Small, bounded REST clients. No credential-chain probing, redirects, retries,
//! or authentication fallback. Only an explicitly configured loopback AWS
//! endpoint permits unsigned emulator requests.

use std::{collections::BTreeMap, net::IpAddr, time::Duration};

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use hmac::{Hmac, Mac};
use reqwest::{
    Client, RequestBuilder, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use super::{
    KeyProvider, KeyProviderKind, ProviderEnvironment, ScopeKeyContext, WrappedDekEntry,
    auth_error, dek_from_plain,
};
use crate::{ScopeDek, StateError};

const MAX_RESPONSE: usize = 65536;

// JSON values temporarily contain base64 plaintext. Wipe on every exit path,
// including transport/serialization errors.
struct SecretJson(Value);
impl Drop for SecretJson {
    fn drop(&mut self) {
        wipe_json(&mut self.0);
    }
}
fn wipe_json(value: &mut Value) {
    match value {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => a.iter_mut().for_each(wipe_json),
        Value::Object(m) => m.values_mut().for_each(wipe_json),
        _ => {}
    }
}

struct SecretBody(Zeroizing<Vec<u8>>);
impl AsRef<[u8]> for SecretBody {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

fn endpoint(text: &str) -> Result<Url, StateError> {
    let url = Url::parse(text).map_err(|_| StateError::KeyProvider("invalid KMS endpoint"))?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.scheme() != "https" && !(url.scheme() == "http" && loopback(&url)))
    {
        return Err(StateError::KeyProvider(
            "KMS endpoint requires HTTPS (HTTP allowed only on loopback), without userinfo, query, or fragment",
        ));
    }
    Ok(url)
}

fn loopback(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

fn client(url: &Url) -> Result<Client, StateError> {
    client_builder(url)
        .build()
        .map_err(|_| StateError::KeyProvider("could not build KMS transport"))
}

fn client_builder(url: &Url) -> reqwest::ClientBuilder {
    let mut builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30));
    if loopback(url) {
        builder = builder.no_proxy();
    }
    builder
}

pub(super) fn aws_creation_complete(env: &ProviderEnvironment) -> Result<bool, StateError> {
    if env.optional("VREALM_AWS_KMS_KEY_ID").is_none() {
        return Ok(false);
    }
    Ok(
        match (
            env.optional("AWS_ACCESS_KEY_ID"),
            env.optional("AWS_SECRET_ACCESS_KEY"),
        ) {
            (Some(_), Some(_)) => true,
            (None, None) if env.optional("AWS_SESSION_TOKEN").is_none() => env
                .optional("AWS_ENDPOINT_URL")
                .map(endpoint)
                .transpose()?
                .is_some_and(|url| loopback(&url)),
            _ => false,
        },
    )
}

fn concrete_aws_key_arn(key: &str) -> bool {
    let parts: Vec<_> = key.splitn(6, ':').collect();
    parts.len() == 6
        && parts[0] == "arn"
        && !parts[1].is_empty()
        && parts[2] == "kms"
        && !parts[3].is_empty()
        && !parts[4].is_empty()
        && parts[5]
            .strip_prefix("key/")
            .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

async fn send(builder: RequestBuilder, body: &SecretJson) -> Result<SecretJson, StateError> {
    let bytes = Zeroizing::new(serde_json::to_vec(&body.0).map_err(|_| auth_error())?);
    send_bytes(builder, bytes).await
}

async fn send_bytes(
    builder: RequestBuilder,
    bytes: Zeroizing<Vec<u8>>,
) -> Result<SecretJson, StateError> {
    let mut response = builder
        .body(bytes::Bytes::from_owner(SecretBody(bytes)))
        .send()
        .await
        .map_err(|_| StateError::KeyProvider("KMS request failed (transport or deadline)"))?;
    if !response.status().is_success() {
        return Err(StateError::KeyProvider(
            "KMS rejected the request; check credentials, key permissions, and scope context",
        ));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_RESPONSE as u64)
    {
        return Err(auth_error());
    }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| auth_error())? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(auth_error());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(SecretJson(
        serde_json::from_slice(&bytes).map_err(|_| auth_error())?,
    ))
}

fn field<'a>(value: &'a SecretJson, name: &str) -> Result<&'a str, StateError> {
    value
        .0
        .get(name)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(auth_error())
}

fn saved<'a>(entry: &'a WrappedDekEntry, name: &str) -> Result<&'a str, StateError> {
    entry
        .metadata
        .get(name)
        .map(String::as_str)
        .ok_or(auth_error())
}

pub(super) async fn wrap(
    provider: &KeyProvider,
    scope: &ScopeKeyContext<'_>,
    dek: &ScopeDek,
) -> Result<WrappedDekEntry, StateError> {
    let mut metadata = BTreeMap::new();
    let ciphertext = match provider.kind {
        KeyProviderKind::AwsKms => {
            let key_id = provider.get("VREALM_AWS_KMS_KEY_ID")?;
            let plaintext = Zeroizing::new(STANDARD.encode(dek.as_bytes()));
            let body = SecretJson(json!({
                "KeyId": key_id, "Plaintext": plaintext.as_str(),
                "EncryptionAlgorithm": "SYMMETRIC_DEFAULT", "EncryptionContext": scope.encryption_context(),
            }));
            let (reply, mode) = aws_request(provider, "Encrypt", &body).await?;
            let concrete = field(&reply, "KeyId")?;
            if !concrete_aws_key_arn(concrete) {
                return Err(StateError::KeyProvider(
                    "AWS Encrypt must return a concrete key ARN, not a mutable alias",
                ));
            }
            metadata.insert("key_id".into(), concrete.into());
            metadata.insert(
                "region".into(),
                provider
                    .optional("AWS_REGION")
                    .unwrap_or("us-east-1")
                    .into(),
            );
            metadata.insert("authentication".into(), mode.into());
            STANDARD
                .decode(field(&reply, "CiphertextBlob")?)
                .map_err(|_| auth_error())?
        }
        KeyProviderKind::AzureKv => {
            let key_url = provider.get("VREALM_AZURE_KV_KEY_URL")?;
            let alg = azure_alg(
                provider
                    .optional("VREALM_AZURE_KV_ALG")
                    .unwrap_or("RSA-OAEP-256"),
            )?;
            // These two Azure algorithms have no AAD parameter. Wrap a scope
            // digest alongside the DEK, then verify it before releasing the DEK.
            // 64 bytes fits RSA-2048 OAEP-SHA256 and RFC3394's 8-byte blocks.
            let mut payload = Zeroizing::new(Vec::with_capacity(64));
            payload.extend_from_slice(dek.as_bytes());
            payload.extend_from_slice(&Sha256::digest(scope.aad()));
            let plaintext = Zeroizing::new(URL_SAFE_NO_PAD.encode(&payload));
            let body = SecretJson(json!({"alg": alg, "value": plaintext.as_str()}));
            let reply = azure_request(provider, key_url, "wrapkey", &body).await?;
            metadata.insert("key_id".into(), key_url.into());
            metadata.insert("alg".into(), alg.into());
            metadata.insert("binding".into(), "scope-sha256-v1".into());
            URL_SAFE_NO_PAD
                .decode(field(&reply, "value")?)
                .map_err(|_| auth_error())?
        }
        KeyProviderKind::GcpKms => {
            let key = provider.get("VREALM_GCP_KMS_KEY_NAME")?;
            let plaintext = Zeroizing::new(STANDARD.encode(dek.as_bytes()));
            let body = SecretJson(json!({
                "plaintext": plaintext.as_str(),
                "additionalAuthenticatedData": STANDARD.encode(scope.aad()),
            }));
            let reply = gcp_request(provider, key, "encrypt", &body).await?;
            metadata.insert("key_id".into(), key.into());
            STANDARD
                .decode(field(&reply, "ciphertext")?)
                .map_err(|_| auth_error())?
        }
        _ => return Err(auth_error()),
    };
    if ciphertext.is_empty() {
        return Err(auth_error());
    }
    Ok(WrappedDekEntry {
        provider: provider.kind,
        id: uuid::Uuid::now_v7().to_string(),
        metadata,
        wrapped: STANDARD.encode(ciphertext),
    })
}

pub(super) async fn unwrap(
    provider: &KeyProvider,
    scope: &ScopeKeyContext<'_>,
    entry: &WrappedDekEntry,
) -> Result<ScopeDek, StateError> {
    let plain = match provider.kind {
        KeyProviderKind::AwsKms => {
            // Pinned ARNs stay authoritative. The previous v1 writer stored
            // mutable aliases: allow an explicit concrete ARN to recover those
            // entries after reassignment, without overriding a pinned entry.
            let stored = saved(entry, "key_id")?;
            let key = if stored.starts_with("alias/") || stored.contains(":alias/") {
                provider
                    .optional("VREALM_AWS_KMS_KEY_ID")
                    .filter(|key| concrete_aws_key_arn(key))
                    .unwrap_or(stored)
            } else {
                stored
            };
            if saved(entry, "region")? != provider.optional("AWS_REGION").unwrap_or("us-east-1") {
                return Err(StateError::KeyProvider(
                    "AWS region differs from the wrapped entry",
                ));
            }
            let body = SecretJson(json!({
                "KeyId": key, "CiphertextBlob": entry.wrapped,
                "EncryptionAlgorithm": "SYMMETRIC_DEFAULT", "EncryptionContext": scope.encryption_context(),
            }));
            let (reply, _) = aws_request(provider, "Decrypt", &body).await?;
            Zeroizing::new(
                STANDARD
                    .decode(field(&reply, "Plaintext")?)
                    .map_err(|_| auth_error())?,
            )
        }
        KeyProviderKind::AzureKv => {
            let key_url = provider.get("VREALM_AZURE_KV_KEY_URL")?;
            if saved(entry, "key_id")? != key_url || saved(entry, "binding")? != "scope-sha256-v1" {
                return Err(auth_error());
            }
            let alg = azure_alg(saved(entry, "alg")?)?;
            let ciphertext = STANDARD.decode(&entry.wrapped).map_err(|_| auth_error())?;
            let body = SecretJson(json!({"alg": alg, "value": URL_SAFE_NO_PAD.encode(ciphertext)}));
            let reply = azure_request(provider, key_url, "unwrapkey", &body).await?;
            let mut plain = Zeroizing::new(
                URL_SAFE_NO_PAD
                    .decode(field(&reply, "value")?)
                    .map_err(|_| auth_error())?,
            );
            if plain.len() != 64 || !bool::from(plain[32..].ct_eq(&Sha256::digest(scope.aad()))) {
                return Err(auth_error());
            }
            plain.truncate(32);
            plain
        }
        KeyProviderKind::GcpKms => {
            let key = provider.get("VREALM_GCP_KMS_KEY_NAME")?;
            if saved(entry, "key_id")? != key {
                return Err(auth_error());
            }
            let body = SecretJson(json!({
                "ciphertext": entry.wrapped, "additionalAuthenticatedData": STANDARD.encode(scope.aad()),
            }));
            let reply = gcp_request(provider, key, "decrypt", &body).await?;
            Zeroizing::new(
                STANDARD
                    .decode(field(&reply, "plaintext")?)
                    .map_err(|_| auth_error())?,
            )
        }
        _ => return Err(auth_error()),
    };
    dek_from_plain(plain)
}

fn azure_alg(value: &str) -> Result<&str, StateError> {
    match value {
        "RSA-OAEP-256" | "A256KW" => Ok(value),
        _ => Err(StateError::KeyProvider("unsupported Azure wrap algorithm")),
    }
}

async fn azure_request(
    provider: &KeyProvider,
    key_url: &str,
    action: &str,
    body: &SecretJson,
) -> Result<SecretJson, StateError> {
    let mut url = endpoint(key_url)?;
    // Pin a key version: an unversioned key URL could silently follow rotation.
    let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
    if parts.len() != 3 || parts[0] != "keys" || parts[1..].iter().any(|s| s.is_empty()) {
        return Err(StateError::KeyProvider(
            "Azure key URL must include /keys/name/version",
        ));
    }
    url.set_path(&format!("{}/{action}", url.path().trim_end_matches('/')));
    url.set_query(Some("api-version=7.4"));
    let builder = client(&url)?
        .post(url)
        .header("content-type", "application/json")
        .header(
            "authorization",
            bearer(provider.get("VREALM_AZURE_KV_TOKEN")?)?,
        );
    send(builder, body).await
}

async fn gcp_request(
    provider: &KeyProvider,
    key: &str,
    action: &str,
    body: &SecretJson,
) -> Result<SecretJson, StateError> {
    let parts: Vec<_> = key.split('/').collect();
    if parts.len() != 8
        || parts[0] != "projects"
        || parts[2] != "locations"
        || parts[4] != "keyRings"
        || parts[6] != "cryptoKeys"
        || parts.iter().any(|part| {
            part.is_empty()
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                || *part == "."
                || *part == ".."
        })
    {
        return Err(StateError::KeyProvider(
            "GCP key name must identify a projects/locations/keyRings/cryptoKeys resource",
        ));
    }
    let mut url = endpoint(
        provider
            .optional("VREALM_GCP_KMS_ENDPOINT")
            .unwrap_or("https://cloudkms.googleapis.com"),
    )?;
    if url.path() != "/" {
        return Err(StateError::KeyProvider("GCP endpoint must be an origin"));
    }
    url.set_path(&format!("/v1/{key}:{action}"));
    let builder = client(&url)?
        .post(url)
        .header("content-type", "application/json")
        .header(
            "authorization",
            bearer(provider.get("VREALM_GCP_KMS_TOKEN")?)?,
        );
    send(builder, body).await
}

fn bearer(token: &str) -> Result<HeaderValue, StateError> {
    let text = Zeroizing::new(format!("Bearer {token}"));
    let mut header = HeaderValue::from_str(&text)
        .map_err(|_| StateError::KeyProvider("invalid token header"))?;
    header.set_sensitive(true);
    Ok(header)
}

async fn aws_request(
    provider: &KeyProvider,
    action: &str,
    body: &SecretJson,
) -> Result<(SecretJson, &'static str), StateError> {
    let region = provider.optional("AWS_REGION").unwrap_or("us-east-1");
    if !region
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(auth_error());
    }
    let default = format!("https://kms.{region}.amazonaws.com");
    let url = endpoint(provider.optional("AWS_ENDPOINT_URL").unwrap_or(&default))?;
    if url.path() != "/" {
        return Err(StateError::KeyProvider(
            "AWS KMS endpoint must be an origin",
        ));
    }
    let bytes = Zeroizing::new(serde_json::to_vec(&body.0).map_err(|_| auth_error())?);
    let mut headers = HeaderMap::new();
    headers.insert(
        "content-type",
        HeaderValue::from_static("application/x-amz-json-1.1"),
    );
    headers.insert(
        "x-amz-target",
        HeaderValue::from_str(&format!("TrentService.{action}")).map_err(|_| auth_error())?,
    );
    let mode = match (
        provider.optional("AWS_ACCESS_KEY_ID"),
        provider.optional("AWS_SECRET_ACCESS_KEY"),
    ) {
        (Some(access), Some(secret)) => {
            let now = time::OffsetDateTime::now_utc();
            let stamp = format!(
                "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
                now.year(),
                u8::from(now.month()),
                now.day(),
                now.hour(),
                now.minute(),
                now.second()
            );
            sign(
                &url,
                &mut headers,
                &bytes,
                region,
                access,
                secret,
                provider.optional("AWS_SESSION_TOKEN"),
                &stamp,
            )?;
            "sigv4"
        }
        (None, None)
            if provider.optional("AWS_ENDPOINT_URL").is_some()
                && loopback(&url)
                && provider.optional("AWS_SESSION_TOKEN").is_none() =>
        {
            "unsigned-loopback-emulator"
        }
        _ => {
            return Err(StateError::KeyProvider(
                "AWS SigV4 requires AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY; unsigned requests are restricted to explicit loopback emulators",
            ));
        }
    };
    let response = send_bytes(client(&url)?.post(url).headers(headers), bytes).await?;
    Ok((response, mode))
}

#[allow(clippy::too_many_arguments)] // One SigV4 operation, with explicit credentials and clock for vectors.
fn sign(
    url: &Url,
    headers: &mut HeaderMap,
    body: &[u8],
    region: &str,
    access: &str,
    secret: &str,
    token: Option<&str>,
    stamp: &str,
) -> Result<(), StateError> {
    let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
    headers.insert(
        "host",
        HeaderValue::from_str(host).map_err(|_| auth_error())?,
    );
    headers.insert(
        "x-amz-date",
        HeaderValue::from_str(stamp).map_err(|_| auth_error())?,
    );
    if let Some(token) = token {
        let mut header = HeaderValue::from_str(token).map_err(|_| auth_error())?;
        header.set_sensitive(true);
        headers.insert("x-amz-security-token", header);
    }
    let mut sorted: Vec<_> = headers.iter().collect();
    sorted.sort_by_key(|(name, _)| name.as_str());
    let mut canonical_headers = Zeroizing::new(String::new());
    let mut names = Vec::new();
    for (name, value) in sorted {
        let normalized = Zeroizing::new(
            value
                .to_str()
                .map_err(|_| auth_error())?
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        );
        canonical_headers.push_str(name.as_str());
        canonical_headers.push(':');
        canonical_headers.push_str(&normalized);
        canonical_headers.push('\n');
        names.push(name.as_str());
    }
    let names = names.join(";");
    let canonical = Zeroizing::new(format!(
        "POST\n/\n\n{}\n{names}\n{}",
        canonical_headers.as_str(),
        hex(&Sha256::digest(body))
    ));
    let date = stamp.get(..8).ok_or(auth_error())?;
    let scope = format!("{date}/{region}/kms/aws4_request");
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",
        hex(&Sha256::digest(canonical.as_bytes()))
    );
    let initial = Zeroizing::new(format!("AWS4{secret}"));
    let date_key = hmac(initial.as_bytes(), date.as_bytes())?;
    let region_key = hmac(date_key.as_ref(), region.as_bytes())?;
    let service_key = hmac(region_key.as_ref(), b"kms")?;
    let signing_key = hmac(service_key.as_ref(), b"aws4_request")?;
    let signature = hmac(signing_key.as_ref(), to_sign.as_bytes())?;
    let authorization = Zeroizing::new(format!(
        "AWS4-HMAC-SHA256 Credential={access}/{scope}, SignedHeaders={names}, Signature={}",
        hex(signature.as_ref())
    ));
    let mut value = HeaderValue::from_str(&authorization).map_err(|_| auth_error())?;
    value.set_sensitive(true);
    headers.insert(HeaderName::from_static("authorization"), value);
    Ok(())
}

fn hmac(key: &[u8], input: &[u8]) -> Result<Zeroizing<[u8; 32]>, StateError> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).map_err(|_| StateError::Kdf)?;
    mac.update(input);
    Ok(Zeroizing::new(mac.finalize().into_bytes().into()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Private transport configuration: reaching a protocol NACK via the public
    // API would require a TLS/ALPN fixture merely to select HTTP/2.
    #[tokio::test]
    async fn kms_transport_never_retries_protocol_nacks() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let server = tokio::spawn(async move {
            let mut connections = tokio::task::JoinSet::new();
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let seen = seen.clone();
                connections.spawn(async move {
                    let mut connection = h2::server::handshake(socket).await.unwrap();
                    while let Some(Ok((_request, mut response))) = connection.accept().await {
                        seen.fetch_add(1, Ordering::SeqCst);
                        response.send_reset(h2::Reason::REFUSED_STREAM);
                    }
                });
            }
        });
        let transport = client_builder(&url)
            .http2_prior_knowledge()
            .build()
            .unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            transport.post(url).body("synthetic payload").send(),
        )
        .await;
        server.abort();
        let _ = server.await;
        assert!(result.expect("protocol fixture deadline").is_err());
        assert_eq!(
            count.load(Ordering::SeqCst),
            1,
            "must not replay a KMS request after REFUSED_STREAM"
        );
    }

    #[test]
    fn sigv4_matches_independent_hmac_sha256_fixture() {
        // Expected signature computed independently using Python's stdlib
        // hashlib/hmac and the AWS canonical-request specification.
        let url = Url::parse("https://kms.us-east-1.amazonaws.com").unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            "content-type",
            HeaderValue::from_static("application/x-amz-json-1.1"),
        );
        headers.insert(
            "x-amz-target",
            HeaderValue::from_static("TrentService.Encrypt"),
        );
        sign(
            &url,
            &mut headers,
            b"{}",
            "us-east-1",
            "fixture-access",
            "fixture-secret",
            Some("fixture-session"),
            "20260102T030405Z",
        )
        .unwrap();
        assert_eq!(
            headers["authorization"].to_str().unwrap(),
            "AWS4-HMAC-SHA256 Credential=fixture-access/20260102/us-east-1/kms/aws4_request, SignedHeaders=content-type;host;x-amz-date;x-amz-security-token;x-amz-target, Signature=445ab3d22cfcdf9dd59653e88b0791e167fda57cc203e24c8ac8449ec73b5909"
        );
    }
}
