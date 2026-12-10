# vrealm-state

Git-friendly state for Vaelrealm. Each `(project, stage)` has a 32-byte scope key wrapped to one or more age recipients in `scope.key.age`. Secret fields are encrypted individually so a transplant between fields or resources fails authentication, and an unchanged secret keeps its previous ciphertext.

## Layout

```text
<root>/state/<project>/<stage>/{scope.meta.json,scope.key.age,exports.json,resources/<scope_hash>__<logical_id>.json}
<root>/.vrealm/locks/<project>__<stage>.lock
<root>/.vrealm/index.sqlite
```

Writes are temp file, `sync_all`, then rename. The SQLite index is derived and can be deleted; `ResourceIndex::rebuild_from_backend` restores it from `state/`.

## Markers

- `{"$seal":"<plaintext>"}` becomes a `vael:enc:v1` envelope.
- `{"$ephemeral":"<plaintext>"}` becomes `{"$ephemeralHash":"hmac-blake3:…","kid":"…"}`. The plaintext is not stored.

## Test

```bash
cargo test -p vrealm-state
```
