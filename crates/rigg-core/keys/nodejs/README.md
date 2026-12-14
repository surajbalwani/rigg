# Node.js release signing keys

Embedded into rigg-core (`src/install/keys.rs`) and used to verify the detached
signature `SHASUMS256.txt.sig` of every Node.js release before any hash in
`SHASUMS256.txt` is trusted.

- Source: https://github.com/nodejs/release-keys (`keys/<fingerprint>.asc`, one
  armored public key per releaser; active and retired keys, 29 files).
- Fetched: 2026-11-21 from `https://raw.githubusercontent.com/nodejs/release-keys/main/keys/`
  (the `main` branch; the list of files was taken from that repository's README).
- Commit id: not recorded. `github.com` and `api.github.com` were unreachable from the
  machine that fetched them (only `raw.githubusercontent.com` worked), so `git clone` and
  the commits API could not be used. Re-fetch with a clone and record the commit sha here
  when updating.
- Not checked by rigg: key expiry and revocation. A release is accepted if any key in this
  directory (or one of its signing subkeys) produced a valid signature.

To update: replace the files, update `src/install/keys.rs` (one `include_str!` per file)
and this note.
