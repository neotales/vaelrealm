# vrealm-state

Git-friendly state for Vaelrealm. Each `(project, stage)` has a 32-byte scope key wrapped to one or more age recipients in `scope.key.age`. Secret fields are encrypted individually so a transplant between fields or resources fails authentication, and an unchanged secret keeps its previous ciphertext.

## Layout

```text
<root>/state/<project>/<stage>/{scope.meta.json,scope.key.age,exports.json,resources/<scope_hash>__<fqn_hash>__<hint>.json}
<root>/.vrealm/locks/<project>__<stage>.lock
<root>/.vrealm/index.sqlite
```

Writes are temp file, `sync_all`, then rename. The SQLite index is derived and can be deleted; `ResourceIndex::rebuild_from_backend` restores it from `state/`.

## Markers

- `{"$seal":"<plaintext>"}` becomes a `vael:enc:v2` envelope.
- `{"$ephemeral":"<plaintext>"}` becomes `{"$ephemeralHash":"hmac-blake3:…","kid":"…"}`. The plaintext is not stored.

Field identities use RFC 6901 JSON Pointers and length-framed cryptographic contexts.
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
