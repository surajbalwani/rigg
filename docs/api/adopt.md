# Adopt (M2.3)

Bring a Node.js that rigg didn't install (the Node installer in `C:\Program Files\nodejs`, an nvm-windows version, a zip unpacked somewhere) under rigg's management.

**Decided 2026-12-11 by the user: adopt copies.** rigg copies the install folder into `<home>\versions\node\<version>`. It never links (no junction) and never deletes, moves or edits the original. Reason: the fix for a shadowing Node is "adopt it, then uninstall the original"; a link would break when the original is removed. The roadmap's "junction for the installer copy" is superseded.

Adopt never touches PATH. Removing the original is a separate step the user confirms ([move.md](move.md)), or does themselves; the UI shows setup's `Shadow.fix` for it.

## Core (`rigg_core::adopt`)

```rust
pub struct AdoptPlan {
    pub version: String,        // "26.13.1", from running the source node.exe --version
    pub from: PathBuf,          // the canonical source dir (links resolved)
    pub to: PathBuf,            // <home>\versions\node\<version>
    pub bytes: u64,             // total size of the files to copy
    pub files: u64,
    pub already_installed: bool,// <home>\versions\node\<version> already exists: adopting is a no-op
    pub will_set_default: bool, // no global default yet: the adopted version becomes it (same rule as install)
    pub warnings: Vec<String>,  // e.g. "skipped 1 link inside the folder: <path>"
}
pub fn plan(home: &Path, path: &Path, deps: &AdoptDeps) -> Result<AdoptPlan, AdoptError>;
pub fn adopt(home: &Path, path: &Path, deps: &AdoptDeps, progress: &dyn Fn(AdoptProgress), cancel: &CancelToken) -> Result<Adopted, AdoptError>;
```

`AdoptDeps` injects everything that touches the machine, so tests never run a real `node.exe` or need real disk-space numbers: `node_version(exe) -> Result<String>` (real: run `node.exe --version` with `CREATE_NO_WINDOW` and a 10 s timeout, parse `vX.Y.Z`), `free_space(dir) -> Option<u64>`.

**`path` may be** the install dir or the `node.exe` inside it. Resolve links (nvm-windows' `NVM_SYMLINK`) to the real dir first.

**Refusals (`AdoptError`, no files written):**
| case | code | message (root cause first) |
|---|---|---|
| path doesn't exist, or has no `node.exe` | `invalid-path` | `no node.exe in <dir>` |
| path is inside the rigg home | `invalid-path` | `<dir> is already managed by rigg` |
| `node.exe --version` fails, times out or prints no `vX.Y.Z` | `invalid-path` | `could not read the version of <exe>: <cause>` |
| not enough free space (`bytes` + 10% > free) | `io` | `not enough disk space: needs <n> MB, <m> MB free on <drive>` |

**Copy (`adopt`):**
1. stage `verify`: build the plan (as above). `already_installed` → succeed at once with `alreadyInstalled: true`, copying nothing.
2. stage `copy`: copy every file into `<home>\versions\node\.adopt-<version>.tmp`, keeping the folder layout. `progress` events: stage `copy`, `done`/`total` in bytes. Check `cancel` between files. Links (reparse points) inside the source are skipped, each one a `warn` log. Never follow a link out of the source.
3. stage `finalize`: run the *copied* `node.exe --version`; it must equal `version` (else `io`: `the copied node.exe reports <x>, expected <version>`). Rename the temp dir to `<version>`. If there was no global default, set it to `version`. Refresh the shims (a shim problem is a `warn` log, not a failure, as with install).
- On any failure or cancel after step 2 started: remove the temp dir (never anything else). The source is never modified in any path; a test asserts its files and timestamps are unchanged.

## Jobs (changes to `actions.md`)

- Request (already in the contract): `{ kind: 'adopt'; toolchain: 'node'; path: string }`. Non-node toolchains stay `unsupported`.
- Result becomes: `{ kind: 'adopt'; version: string; from: string; to: string; alreadyInstalled: boolean; setAsDefault: boolean }`.
- New error code `'invalid-path'`.
- New stage name `'copy'` in `stage` events and in `progress` events (`done`/`total` bytes). Adopt's stage order: `verify` → `copy` → `finalize`.
- `busy`: a second adopt of the same canonical source dir while one is queued or running.

## Tauri

- `adopt_preview { toolchain: 'node', path: string }` → `AdoptPlan` as JSON (camelCase: `version, from, to, bytes, files, alreadyInstalled, willSetDefault, warnings`) or `{ code, message, hint }` on a refusal. Read-only.
- The adopt itself goes through `start_job` like every other action.

## CLI

`rigg adopt <path> [--dry-run] [--json]`
- `--dry-run` prints the plan ("Would copy Node.js 26.13.1 (1,234 files, 98 MB) from C:\Program Files\nodejs to …. The original stays where it is.") and changes nothing.
- Without it: does the copy with the same stage output as `rigg install`, then prints what to do about the original when it is still on PATH (setup's `Shadow.fixAdopted` when it shadows rigg; otherwise "You can uninstall the original when you're ready.").
- `--json` prints the plan (dry run) or the result.
- Exit 1 on a refusal.

## UI

- **Toolchains › Node › Installed:** the **Adopt** button on an outside row (`source !== 'rigg'`) is enabled. It opens an **Adopt dialog** that calls `adopt_preview` and shows: version, from → to, size, "The original stays where it is; nothing is deleted.", any `warnings`, and "It becomes rigg's default" when `willSetDefault`. Confirm starts the job; the dialog shows `JobProgress` (stages verify / copy / finalize, bytes for copy) and can cancel. A refusal shows its message and hint.
- **After success:** toast "Adopted Node.js vX into rigg". When `setup_status.shadowedBy` still lists the original's dir, the toast and the original's row add that Shadow's `fixAdopted` sentence as the next step (A2).
- **A1 (2026-12-11): the advice appears once.** When the toast already shows the "Not active: …" reason (the adopted version became rigg's default and is shadowed), that reason carries the fix, so there is no separate "Next:" line. "Next: <fixAdopted>" is shown only when there is no such reason. Everywhere the UI shows a Shadow's fix for an install that is copied into rigg (the toast, the "Not active" reason on the Installed rows, the original's row, the install dialog), it uses `fixAdopted`.
- **Adopted originals:** an outside row whose version is also installed by rigg shows "copied into rigg" instead of the Adopt button, plus the `Shadow.fix` when it still shadows rigg. It has no Uninstall button here; moving and removing originals happens in the window in [move.md](move.md).
- **Browser dev mode:** fixtures for `adopt_preview` (a normal plan and one refusal) and the fake job runner replays verify → copy (progress) → finalize.
