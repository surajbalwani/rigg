# Developer mode and its sandbox: contract

Status: v1, 2027-01-01. Implement test-first (CONTRIBUTING.md). Change this file before changing either side.

Goal: try setup, moving an install into rigg, removing it, and every first-run state, without changing the PC. In developer mode the desktop app works in a throwaway folder with a pretend PATH and a pretend list of installed programs.

The sandbox is a folder, not a virtual machine. Programs started from it run as the signed-in user. What keeps the PC safe is that rigg itself reads and changes only the sandbox while it is active.

## Turning it on

In the real `config.toml`:

```toml
[developer]
enabled = true
```

- Read once, when the desktop app starts, before any other thread exists. Changing it needs a restart of the app.
- Missing, or `false`: nothing in this file applies, and behavior is exactly as before.
- Present but not a boolean, or a `config.toml` that cannot be read: the app does not start in normal mode by accident. It stops with the reason.
- If the sandbox cannot be created or opened, the app stops with the reason. It never falls back to the real PC.
- The CLI and the shims ignore this setting.

## Layout

Everything is under `<real rigg home>\dev`:

```text
dev\cache\                       kept by Reset: Node.js archives and npm's download cache
dev\temp\                        kept by Reset: TEMP and TMP (the running window holds files open there)
dev\sandbox\.rigg-sandbox        marker file: without it, nothing here is ever deleted
dev\sandbox\machine.json         the pretend registry
dev\sandbox\home\                RIGG_HOME
dev\sandbox\user\                USERPROFILE, with AppData\Roaming and AppData\Local
dev\sandbox\Program Files\       ProgramFiles
dev\sandbox\nvm4w\nodejs         nvm-windows' link to its active version (a junction)
dev\sandbox\tmp\                 half-made installs, emptied by every add
```

`machine.json` holds the user PATH and the machine PATH as stored (unexpanded), extra environment variables (`NVM_HOME`, `NVM_SYMLINK`), the installed products and installer records (`outside.rs`), and the failure switches. It is written atomically. An unreadable file is an error, not an empty machine.

## Isolation

Activating the sandbox:

1. Clears the process environment except for an allowlist: `SystemRoot`, `windir`, `SystemDrive`, `ComSpec`, `PATHEXT`, `OS`, `NUMBER_OF_PROCESSORS`, `PROCESSOR_*`, `COMPUTERNAME`, `USERNAME`, and names starting with `WEBVIEW2_`, `TAURI_` or `RUST_`. Names compare case-insensitively.
2. Sets `RIGG_HOME`, `USERPROFILE`, `HOME`, `APPDATA`, `LOCALAPPDATA`, `ProgramFiles`, `ProgramFiles(x86)`, `TEMP`, `TMP`, `NPM_CONFIG_CACHE`, and the extra variables to sandbox folders.
3. Sets `PATH` to the pretend machine PATH, then the pretend user PATH (both expanded), then `%SystemRoot%\System32` and `%SystemRoot%`. It is rebuilt after every change to either.

While the sandbox is active:

- `setup` and `doctor` use a `PathStore` backed by `machine.json`. Broadcasting does nothing.
- `movein` uses a `Machine` backed by `machine.json` ([move.md](move.md)). Removing the pretend Node.js installer deletes its folder, its product and its record, and takes its folder off the pretend machine PATH. Removing nvm-windows deletes its folder, its link, its variables and its user PATH entries. Both use the guarded delete; nothing goes to the real Recycle Bin.
- As a second line of defence, `platform::write_user_path`, `add_dir_to_user_path`, `broadcast_env_change`, `uninstall_msi`, `run_uninstaller`, `recycle`, `remove_user_variable` and `open_apps_settings` refuse with an error.

The window keeps its own browser storage (dismissed alerts and similar choices) in `dev\webview`, apart from the real app's. Reset does not delete that folder, because the running window holds it open; the UI clears the storage itself.

## Starting a situation

The Dev options page runs these in order, and stops at the first error: `sandbox_reset`, `sandbox_add` for each chosen install, `apply_setup` when "Add rigg to PATH" is ticked, `sandbox_fail`. Then it clears the window's storage and reloads the window, so the app opens exactly as it would for that person. The page never decides which screen opens. While the move window covers the app, the developer mode bar has a **Dev options** button, so there is always a way back to this page.

## Deleting

One function deletes sandbox files. It refuses, and deletes nothing, unless:

- the sandbox root is absolute and holds the marker file,
- the target, after resolving `.` and `..`, is the root or inside it,
- the real location of the target's parent is inside the real location of the root (a link cannot lead out).

Junctions and symlinks are removed themselves and never followed.

## Commands

All of them except `sandbox_status` return an error with code `not-active` when developer mode is off. Errors are `{ code: 'not-active' | 'busy' | 'offline' | 'io', message, hint }`.

| Command | Args | Returns |
|---|---|---|
| `sandbox_status` | none | `SandboxStatus` |
| `sandbox_add` | `{ kind: SandboxKind, version: string, globals: boolean }` | `SandboxStatus` |
| `sandbox_fail` | `{ failures: Failures }` | `SandboxStatus` |
| `sandbox_reset` | none | `SandboxStatus` |

```ts
type SandboxKind = 'node-installer' | 'nvm-windows';

interface Failures {
  copy: boolean;         // copying an install into rigg fails halfway
  permission: boolean;   // the uninstaller reports that the user said no to Windows (1602)
  offline: boolean;      // every download fails as if there were no internet
}

interface SandboxStatus {
  active: boolean;
  root: string | null;   // null when not active
  installs: { kind: SandboxKind; version: string; dir: string; globals: string[] }[];
  failures: Failures;    // all false when not active
}
```

After `sandbox_add`, `sandbox_fail` and `sandbox_reset`, emit `rigg://changed` with `{ toolchains: ['node'] }`. They are refused with `busy` while a job is queued or running.

### `sandbox_add`

Puts a real Node.js, from the official zip with the usual signature and hash checks, where the chosen installer would have put it. `version` takes what `rigg install` takes.

- The archive is kept in `dev\cache`, so the next add of the same version needs no download and no internet.
- `node-installer`: files in `Program Files\nodejs`, `node_modules\npm\npmrc` with `prefix=${APPDATA}\npm`, a product and an installer record, its folder on the machine PATH and `%APPDATA%\npm` on the user PATH. Only one can exist; adding another replaces it.
- `nvm-windows`: files in `user\AppData\Local\nvm\v<version>`, `settings.txt`, `NVM_HOME` and `NVM_SYMLINK`, the literal entries `%NVM_HOME%` and `%NVM_SYMLINK%` on the user PATH, and the `nvm4w\nodejs` junction pointing at the version added last. Several versions can exist.
- `globals: true` installs two small packages (`cowsay`, `semver`) with that Node's own npm, into that installer's own global folder.
- If any step fails, the half-made install is removed and `machine.json` is unchanged.

### `sandbox_reset`

Deletes `dev\sandbox` through the guarded delete and creates it empty again. `dev\cache` stays. The failure switches go back to off.

## Required tests

- Every refusal in "Deleting", a junction that leads out of the sandbox (its target keeps its files), and a property test: no generated target outside the root is ever accepted.
- The allowlist, and that no variable of the parent environment holding a real user folder survives.
- Activation in its own process: `setup::real_apply`, a move, and every scan see only the sandbox, and the real user PATH is byte for byte the same before and after.
- Each `platform` function in the second line of defence refuses while active.
- `machine.json`: round trip, unreadable file, atomic write.
- Each kind of install is detected with the right source and version, using the fake Node from the tests. Nothing in the normal test run uses the network; one `#[ignore]` test adds a real Node.js.
- Config: missing, `false`, `true`, wrong type, unreadable.
- Each failure switch gives the error the real failure gives.
