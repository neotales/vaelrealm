# vrealm-state

Git-friendly state for Vaelrealm. Each `(project, stage)` has one random 32-byte
scope DEK and any number of wrapped copies in `scope.keys.json`
(`schema: "vaelrealm.keys.v1"`). Adding an envelope does not rotate that DEK
or rewrite resources. Secret fields are encrypted individually so a transplant
between fields or resources fails authentication, and unchanged secrets retain
their ciphertext.

## Layout

```text
<root>/state/<project>/<stage>/{scope.meta.json,scope.keys.json,scope.key.age,exports.json,resources/<scope_hash>__<fqn_hash>__<hint>.json}
<root>/.vrealm/locks/<project>__<stage>.lock
<root>/.vrealm/index.sqlite
```

Writes use exclusive, OS-random temporary names, `sync_all`, then rename. Unix
files are created with mode `0600`. The root and its parents must be caller-owned,
not attacker-writable; this is not a symlink-confinement boundary.
The SQLite index is derived and can be deleted; `ResourceIndex::rebuild_from_backend` restores it from `state/`.

`acquire_lock` returns an owned `StateLockGuard`; keep it alive for the entire
operation. Release/drop removes only lease diagnostics with the same random
acquisition token. The OS advisory lock, not diagnostic expiry, enforces exclusivity,
including between handles in one process. A persistent `.lock.guard` inode must
never be unlinked; `force_unlock` removes stale diagnostics only and refuses a live
OS lock. All writers must use this protocol; do not mix older binaries with it.

## DEK providers

`KeyProvider`, `ProviderEnvironment`, `ScopeKeyContext`, and `ScopeKeyring` are
the embedding API; `key_provider::resolve` accepts an explicit environment
snapshot and `resolve_from_env` captures one from the process. Credentials and
plaintext key buffers owned by this layer are zeroized, and Debug output redacts
credentials. Transport/crypto dependencies may make internal copies outside
this layer's zeroization control; this is not a locked-memory guarantee.

| Provider   | Configuration                                                                                                                                                 |
|------------|---------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `age`      | `VREALM_AGE_IDENTITY` (private-key text or a file), `VREALM_AGE_RECIPIENTS` (comma-separated public keys); identity fallback `.vrealm/identity.age`           |
| `password` | `VREALM_KEY_PASSWORD` or `VREALM_KEY_PASSWORD_FILE`                                                                                                           |
| `gcm`      | `VREALM_KEY_GCM` or `VREALM_KEY_GCM_FILE`: 32 bytes encoded as standard base64 or 64 hex characters                                                           |
| `aws-kms`  | `VREALM_AWS_KMS_KEY_ID`, `AWS_REGION` (default `us-east-1`), `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, optional `AWS_SESSION_TOKEN` / `AWS_ENDPOINT_URL`  |
| `azure-kv` | `VREALM_AZURE_KV_KEY_URL` (versioned `/keys/name/version` URL), `VREALM_AZURE_KV_TOKEN`, optional `VREALM_AZURE_KV_ALG` (`RSA-OAEP-256` default, or `A256KW`) |
| `gcp-kms`  | `VREALM_GCP_KMS_KEY_NAME`, `VREALM_GCP_KMS_TOKEN`, optional `VREALM_GCP_KMS_ENDPOINT` (default Google Cloud KMS endpoint)                                     |

`VREALM_KEY_PROVIDER` explicitly selects one of these six names and disables
fallback to another provider. Otherwise discovery tries matching entries in
order: password, gcm, aws-kms, azure-kv, gcp-kms, age. Failures list the configured
entry kinds and unlocking variable names, never credential values or server
error bodies. A direct secret takes precedence over its `_FILE` alternative;
file values have trailing CR/LF removed. Relative provider files are resolved
against the state root.
For creation, explicit selection validates only the chosen provider. During
discovery, any partially supplied Vaelrealm-specific provider configuration is
an error, not permission to fall back to age (including empty values or an
incomplete cloud key/token/credential pair). Only `VREALM_AWS_KMS_KEY_ID` signals
AWS KMS creation intent; ambient `AWS_REGION`, credentials, or endpoint settings
alone do not select or veto a provider. Re-init resolves the existing keyring
directly and does not bootstrap or require an unrelated age identity.

Password envelopes use Argon2id v19 (19,456 KiB, 2 passes, parallelism 1, random
16-byte salt), then XChaCha20-Poly1305 with a fresh 24-byte nonce. Parameters are
stored and bounded on read. GCM uses AES-256-GCM and a fresh 12-byte nonce.
Length-framed AAD binds project, stage, and stateId when present. AWS symmetric
KMS uses the same named components as its encryption context; GCP uses
`additionalAuthenticatedData`. Azure's selected wrapping algorithms do not
support AAD: their protected payload is DEK + SHA-256(scope AAD), and the digest
is checked before returning a key. Age encrypts the raw 32-byte key and has no
external scope AAD.

Cloud REST calls use a 10-second connect timeout, a 30-second total timeout, a
64-KiB response limit, and **no redirects or automatic retries**. HTTPS is
required except for explicit loopback HTTP endpoints. AWS requests use SigV4
when both access and secret keys are supplied. Only explicit loopback
`AWS_ENDPOINT_URL` without credentials permits unsigned emulator requests;
metadata records `authentication: "unsigned-loopback-emulator"` rather than
`"sigv4"`. Partial credentials fail closed. There is no SDK credential-chain,
managed-identity, or automatic token refresh: supply current credentials/tokens.
AWS encryption context is public and can appear in CloudTrail.
AWS envelopes persist the concrete key ARN returned by Encrypt. Decrypt uses
that persisted ARN, not the currently configured alias, so alias reassignment
does not strand the original DEK while the original key remains accessible.
Legacy v1 entries may instead store `alias/...` or an alias ARN in `key_id`.
For those entries only, set `VREALM_AWS_KMS_KEY_ID` to the original concrete key
ARN to recover after an alias move (with the original region and permissions).
Successful decrypt does not edit the keyring. To persist a pin, keep that
configuration and run `vrealm key add aws-kms`; it adds an envelope for the same
DEK using Encrypt's concrete ARN without rewriting resource files. Verify with
`vrealm key list` and a fresh unlock before retiring any recovery configuration.
Stored concrete ARNs remain authoritative even if a different ARN is configured.

An absent JSON keyring falls back to `scope.key.age`, with the original raw
32-byte age payload fully supported. An invalid JSON keyring never downgrades
to that legacy file. Writes mirror the first age entry to `scope.key.age` for
old readers; JSON remains authoritative. Keep both tracked together. Callers
must hold the scope lock for keyring read/modify/write operations.
Replacing a keyring cannot remove its last age entry while the legacy mirror
exists; explicit mirror retirement is required rather than silently retaining
an obsolete credential for old readers.

## Immutable scope identity

CLI init creates `stateId` once in `scope.meta.json` using UUIDv7. Backend writes
refuse to replace or remove it. `exports.json` mirrors it as reserved `$stateId`;
`read_exports` removes that metadata so user exports remain unchanged.
`find_scope_by_id` scans scope metadata, ignores symlink directories, and
rejects duplicate IDs instead of choosing an arbitrary match.
IDs must use both UUID version 7 and the RFC 4122 variant. Legacy exports using
the reserved `$stateId` name must be renamed before migration; init and key-add
validate this before any metadata/keyring write. Module registration also
rejects that name before plan/apply can run resource hooks.
Exports must be a named object, not a root reference: use
`realm.export({ thing: realm.ref("thing") })`, not
`realm.export(realm.ref("thing"))`. Registration rejects invalid roots before
hooks or resource writes; nested output objects may contain their own `$stateId`.
`realm.fromState("id:<stateId>")` resolves those clean exports just as
`realm.fromState("project@stage")` does.

ID lookup follows moved exports; it is not an encrypted-scope rename/migration
command. Project/stage remain cryptographic contexts for wrapping and resource
fields, so moving resource state to another scope requires explicit rewrapping
and field resealing. Back up keyrings and metadata together with resource files.

## Markers

- `{"$seal":"<plaintext>"}` becomes a `vael:enc:v2` envelope.
- `{"$ephemeral":"<plaintext>"}` becomes `{"$ephemeralHash":"hmac-blake3:…","kid":"…"}`. The plaintext is not stored.

Field identities use RFC 6901 JSON Pointers and length-framed cryptographic contexts.
`FieldCipher::new` selects `inputs`; `for_outputs()` selects `outputs`. The section
is a separate framed KDF, AAD, and comparison-MAC component, never a pointer prefix.
This alpha correction changes v2 authentication: pre-section v2 ciphertext fails
closed too. Recover it with the matching old binary and explicitly reseal offline;
there is no insecure legacy-context fallback.
Secret comparison uses field-bound, scope-keyed BLAKE3 tokens, not display redaction.
Resource filenames include the full BLAKE3 FQN digest; reads and deletes verify the embedded FQN.

> **WARNING:** This alpha changes the state format. Old lossy filenames and v1
> secret envelopes fail closed; they are not silently treated as absent resources.
> Back up old state and retain the old binary and identity. Migration requires
> an explicit trusted offline conversion: validate every embedded FQN, recover
> v1 fields with the old cipher, then reseal with v2 and write using the new
> backend. No automatic converter is shipped. Do not delete old state and apply
> against existing infrastructure; that would recreate resources.

## Test

```bash
cargo test -p vrealm-state
```
