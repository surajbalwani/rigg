# Security policy

rigg downloads and runs toolchains, installs executables onto your PATH, and edits user environment settings. We take security reports seriously.

## Supported versions

rigg is pre-alpha and nothing is released yet. Security fixes go to the `main` branch. Once releases exist, this section will list the supported versions.

## Reporting a vulnerability

**Please do not open a public issue for a security problem.**

Report it privately through GitHub Security Advisories: open the repository's **Security** tab and choose **Report a vulnerability**. Include:

- what you found and the impact you expect,
- steps or a proof of concept to reproduce it,
- your Windows build, `rigg --version`, and `rigg doctor --json` output where relevant.

## What to expect

- We aim to acknowledge a report within **3 business days**.
- We aim to give an assessment and a plan within **10 business days**.
- We aim to ship a fix for confirmed high-severity issues within **90 days**, sooner where we can, and we will coordinate disclosure and credit with you. Tell us if you do not want to be credited.

These are goals for a small project, not guarantees.

## How rigg protects you

This is what the code does today. If you find a case where it does not, that is a report we want.

- **Node.js downloads.** The default source is `https://nodejs.org/dist`. rigg fetches `SHASUMS256.txt` and its signature, and checks the signature against the Node.js release keys bundled in the binary before it trusts any checksum in the file. Then it checks the SHA-256 of the archive. If the signature, the checksum entry or the archive hash does not match, the install stops with an error. A bad archive is deleted, and a cached archive with the wrong hash is replaced. rigg does not check key expiry or revocation yet (see `crates/rigg-core/keys/nodejs/README.md`).
- **Archive extraction.** Every zip entry path is checked before anything is written. Absolute paths, drive letters, `..` and Windows reserved device names are refused, and so is anything outside the expected top folder. The archive is extracted to a temporary folder and moved into place only when it is complete. On any error the temporary folder is removed.
- **Deleting.** When rigg removes a version folder, a junction or symlink is removed as a link and never followed into its target. Adopt does not copy links it finds inside a folder; it skips them and warns.
- **PATH changes.** rigg only writes the user PATH (`HKCU\Environment`). It reads the machine PATH, to find programs that would shadow rigg's, but never writes it. `rigg setup --dry-run` previews the change, and `rigg setup --undo` removes rigg's folder from the user PATH again. The write is refused if the PATH changed after you saw the preview.
- **Adopt.** `rigg adopt` copies an existing install into rigg's folder. It never edits, moves or deletes the original, and it never touches PATH.
- **The shim.** `rigg-shim` picks a version in this order: the `RIGG_<TOOL>_VERSION` environment variable, the nearest project file, then the global default. It starts the program by its full path inside rigg's `versions` folder, and does not search PATH for it. For globally installed commands, the target recorded for each command must be a plain relative path with no `..`.
- **The desktop app.** The UI reaches the system only through Tauri commands. A strict content security policy (set in `app/src-tauri/tauri.conf.json`) limits it to its own bundled scripts, styles, fonts and images, with no remote content and no `eval`; the only network-like channel it may use is Tauri's IPC.
- **Dependencies.** CI runs `cargo-deny` for known advisories and for licenses. Three advisories in the `pgp` crate (RUSTSEC-2023-0071, RUSTSEC-2026-0387, RUSTSEC-2026-0620) are ignored, with the reasons in `deny.toml`. rigg only verifies signatures with public keys, and it builds on stable Rust.

## Scope

In scope, because they are where rigg can hurt you:

- **Download verification:** checksum (SHASUMS256) or signature checks that can be bypassed, downgraded, or skipped; unsafe archive extraction (path traversal, zip-slip); mirror handling.
- **The shim** (`rigg-shim`): version resolution that can be steered to run an unintended binary, argument or environment mishandling, binary planting through search paths.
- **PATH and registry edits:** changes to the user PATH or other registry values that are wrong, not reversible, or that can be abused to run attacker-controlled code.
- **Deletes and junctions:** removal that follows junctions or symlinks outside rigg's own directories.
- The desktop app's Tauri commands (anything the UI can ask the Rust side to do).

Out of scope: vulnerabilities in the toolchains rigg installs (Node.js, .NET, and so on; report those upstream), issues that need an attacker who already has administrator rights or write access to your user profile, and social engineering.
