# Setup and Doctor: Rust ↔ UI contract (M2.4)

Status: v1, 2026-12-11. Implement test-first (CONTRIBUTING.md). Change this file before changing either side.

Goal: the app can set rigg up (shims + user PATH) with an explicit, previewed confirmation, undo it, and show Doctor. Today this logic lives only in the CLI (`crates/rigg-cli/src/cmd_setup.rs`); it moves into `rigg-core::setup` and `rigg-core::doctor` so the CLI and the app share one code path (same rule as `actions.md`).

## Principles
- **Nothing touches the registry without a confirmed preview.** The UI shows the exact old and new user PATH; `apply_setup` and `undo_setup` take the PATH string the user saw and refuse with `stale-preview` if the registry changed since.
- **Honest about what will win.** Windows builds a new terminal's PATH as *machine PATH + user PATH*. A `node.exe` on the machine PATH (e.g. `C:\Program Files\nodejs` from the Node installer) beats rigg's shims on the user PATH, even after setup. Setup reports that as `shadowedBy`, and the UI says so instead of claiming success.
- **Testable without touching the real machine.** Registry access goes through a `PathStore` trait (`read_user`, `write_user`, `read_machine`, `broadcast`). The real one wraps `platform::*`; tests use an in-memory fake. File checks (`node.exe` exists in a dir) go through an injected `exists` function. No test writes `HKCU\Environment`.
- `toolchain` ids on every check so other providers can add checks without changing the shape.

## Commands

| Command | Args | Returns |
|---|---|---|
| `setup_status` | none | `SetupStatus`. Read-only, fast (< 200 ms). Includes the preview of what `apply_setup` would change. |
| `apply_setup` | `{ expectedUserPath: string }` | `SetupResult`, or `SetupError` |
| `undo_setup` | `{ expectedUserPath: string }` | `SetupResult`, or `SetupError`. Removes the shims dir from the user PATH (every equal entry). Leaves the shim files and installed versions alone. |
| `run_doctor` | none | `DoctorReport` |

`apply_setup` and `undo_setup` run synchronously (they're fast; no job queue). After either succeeds, emit `rigg://changed` with `{ toolchains: ['node'] }` (the event from `actions.md`).

```ts
type SetupState =
  | 'not-set-up'   // shims dir not on the user PATH (shim files may or may not exist)
  | 'needs-repair' // on the user PATH, but a shim is missing or outdated
  | 'ready';       // on the user PATH and every shim up to date (may still be shadowed; see shadowedBy)

interface SetupStatus {
  state: SetupState;
  shimsDir: string;                       // "<home>\\shims"
  shimSource: string | null;              // rigg-shim.exe next to the running exe; null if missing
  shims: { name: string; action: 'create' | 'update' | 'up-to-date' }[];  // node.exe, npm.exe, npx.exe
  userPath: {
    current: string;                      // HKCU\Environment\Path as stored ("" if unset)
    proposed: string;                     // after apply_setup (== current if nothing to do)
    afterUndo: string;                    // after undo_setup (== current if not on it)
    onUserPath: boolean;
    first: boolean;                       // the shims dir is the first user PATH entry
  };
  inThisProcess: boolean;                 // shims dir is on the app's own PATH (false until rigg restarts after setup)
  shadowedBy: Shadow[];                   // node.exe found before the shims dir in a NEW terminal's PATH (machine + user, as after apply)
  configuredDefaults: Partial<Record<ToolchainId, string>>;  // config.toml [defaults], e.g. { node: "22.24.0" }
}

interface Shadow {
  toolchain: ToolchainId;   // 'node'
  dir: string;              // "C:\\Program Files\\nodejs"
  scope: 'machine' | 'user';
  source: InstallSource;    // from detect's source classification ('node-installer', 'nvm-windows', ...)
  fix: string;              // human sentence, e.g. "Uninstall Node.js from Windows Settings > Apps (after adopting it into rigg), or remove C:\\Program Files\\nodejs from the system PATH (needs admin)."
  fixAdopted: string;       // A2 (2026-12-11): the same advice once that install is already copied into rigg, without the "after adopting" clause:
                            // node-installer: "Uninstall Node.js from Windows Settings > Apps, or remove <dir> ...". nvm-windows and others: equal to `fix`
                            // (nvm may hold more versions than the one adopted).
}

**Which fix sentence (A2).** Core doesn't know whether a shadowing install was adopted (that would mean running its node.exe on every status call), so it sends both. The UI shows `fixAdopted` when an outside install under `shadow.dir` is "copied into rigg" (its version is also installed by rigg; see `adopt.md`), and `fix` otherwise. `rigg adopt` prints `fixAdopted` after a successful copy. Doctor keeps `fix`.

interface SetupResult {
  status: SetupStatus;      // fresh status after the change
  shimsWritten: string[];   // names created or updated
  pathChanged: boolean;
  broadcast: boolean;       // WM_SETTINGCHANGE sent (a failure here is not an error)
}

interface SetupError {
  code: 'stale-preview'     // registry PATH != expectedUserPath; UI reloads the status and asks again
      | 'no-shim-source'    // rigg-shim.exe not found next to the running exe
      | 'io';               // registry or file error
  message: string;          // root cause first
  hint: string | null;
}

type CheckStatus = 'ok' | 'warn' | 'fail';

interface DoctorCheck {
  id: string;               // stable, same as the CLI: "shims", "path", "shadowing" (one per node.exe found), "default", "config", "project"
  toolchain: ToolchainId | null;   // null for rigg-wide checks
  status: CheckStatus;
  message: string;
  fix: string | null;       // a pasteable command or a UI action sentence
}

interface DoctorReport { checks: DoctorCheck[] }   // same order and ids as `rigg doctor --json`
```

### `rigg doctor --json` change
Each check gains `toolchain` (string or null). Ids stay as they are today; add ids where they're missing so the CLI and app agree. Everything else in `cli.md` § doctor stays.

**Shadowing fix must match setup (S1, 2026-12-11).** For every `shadowing` warning, doctor checks whether that `node.exe`'s directory would *still* win after setup, i.e. it appears in `find_shadows(machine PATH, user PATH, …)` (same data as `SetupStatus.shadowedBy`). If it does:
- the message says so: `"<exe> runs instead of rigg, even after setup: <dir> is on the system PATH, which Windows searches before the user PATH (source: <source>)"` (for a user-scope shadow: `"… <dir> comes before the rigg shims on the user PATH …"`);
- the `fix` is that `Shadow.fix` sentence, never "Run: rigg setup".
Otherwise (it only wins because the shims aren't on PATH yet) the message and fix stay as today (`"Run: rigg setup, then open a new terminal"`).

**Fix text convention.** `fix` is either a command prefixed `"Run: "` (pasteable after the prefix) or a sentence. The UI shows a `Run:` fix as a "Run" label plus the command in monospace, and a sentence fix under a "Fix" label; it never shows "Fix: Run:".

## Toolchains report addition (fixes E2)

`Toolchain` (in `toolchains.md`) gains:

```ts
configuredDefault: string | null;   // rigg's config.toml default for this toolchain (managed toolchains only), else null
```

`isDefault` keeps its meaning (what actually runs with no project pin). When `configuredDefault` is set and differs from the `isDefault` entry's version, the UI marks that row "rigg default" and explains why it isn't active yet (S2):
- `shadowedBy` is non-empty (whatever the state) → name what runs first and give its `Shadow.fix`, e.g. "Not active: C:\\Program Files\\nodejs\\node.exe runs first (system PATH). <fix>"; when the state is also not `ready`, add "Then set up rigg." Never claim setup alone will make it active.
- no shadows and not `ready` → "Set up rigg to make it active."
- no shadows and `ready` → "Open a new terminal to use it."

The row that `isDefault` marks (what runs) is tagged **"active"**, not "default", so it can't be confused with "rigg default" (S5).

## UI

- **First run.** On start, if `setup_status.state !== 'ready'` and the user hasn't chosen "Not now" (remembered in `localStorage`, key `rigg.setup.dismissed`), show the **Set up rigg** screen in the main area (not a modal). It shows:
  1. what it writes: the shims dir and each shim with its action;
  2. the user PATH change as old → new with the added entry highlighted;
  3. any `shadowedBy` entries as a warning with their `fix`, *before* the confirm button;
  4. buttons **Set up** (calls `apply_setup` with `userPath.current`) and **Not now**.
  After success: "Open a new terminal for the change to take effect", then the Doctor results. On `stale-preview`: reload the status and say the PATH changed since it was shown.
- **Doctor page** (nav `doctor`, today a placeholder): runs `run_doctor`, lists checks grouped by toolchain (rigg-wide first), each with status, message and fix; a Re-run button. When setup isn't ready, a top card links to the Set up screen. Messages are shown with the first letter capitalized (the CLI keeps lowercase); fixes follow the fix text convention above (S5).
- **Path change layout (S3).** The "added"/"removed" badge never sits inside the wrapped path text: the path wraps in its own box and the badge sits beside it (or on its own line), so a long path can't push the badge into the middle of it.
- **Uninstall rigg's default (S4).** When the version being uninstalled is rigg's `configuredDefault`, the dialog says so before any click ("vX is rigg's default. After uninstalling, no default is set until you choose another.") and its confirm button uninstalls with `force` directly. If an `is-default` error still comes back (race), the UI shows its own sentence, not the core hint, and never says "force".
- **Settings page**: a "Setup" row with the state and an **Undo setup** button (preview old → new PATH, confirm, `undo_setup`).
- **Toolchains / install copy (E2):** with `configuredDefault` the install success line and the set-default toast say "rigg's default is now vX" and, when it isn't what runs, add the reason in one line. The Installed row shows a "rigg default" tag on the configured version when it isn't `isDefault`, and doesn't offer "Set default" on it.
- Browser dev mode (`npm run dev`) uses fixtures: a not-set-up status with one machine-PATH shadow, and a fake apply/undo that flips the state.
