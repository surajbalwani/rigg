# rigg CLI: M1 contract

Status: v1, 2026-11-21. Implementation and tests follow this file. Change it here first.

M1 supports **Node** only (`npm`/`npx` come with it). Other tools parse but fail with `rigg: <tool> is not supported yet (planned: M3)` and exit 1.

## Global behavior

- Data dir: `%LOCALAPPDATA%\rigg`, overridden by `RIGG_HOME`. Everything (tests included) must honor `RIGG_HOME`.
- Exit codes: `0` success, `1` failure, `2` usage error (clap's default).
- Human output on stdout. Progress and warnings on stderr. Colors only when stdout is a terminal and `NO_COLOR` is unset (plain ANSI is fine, no extra crate needed).
- `--json` on `list`, `ls-remote`, `current`, `doctor` and `env` prints one JSON document on stdout instead (the GUI will use this later). Keys are camelCase.
- The tool argument is optional where noted and defaults to `node`.
- **Closed pipes are not errors.** When stdout's reader goes away (`rigg ls-remote | head -3`, `rigg list | Select-Object -First 1`) rigg stops quietly with exit code 0 and prints nothing on stderr. It never panics. All stdout output goes through one helper that handles `BrokenPipe`.
- **Install hints are valid commands.** Wherever rigg says `Run: rigg install ...` the text can be pasted into a shell as is. Plain versions and aliases (`22`, `24.11.0`, `lts/*`) are inserted as written: `rigg install node 22`. A range or anything a shell would mangle (`>=20`, `^22`, `20 || 22`, spaces, quotes, `|`, `<`, `>`) is never inserted raw:
  - when the spec came from the project (`.nvmrc`, `package.json`, `RIGG_NODE_VERSION`, the global default; `rigg which`/`env`, `rigg doctor`, the shim), the hint is plain `Run: rigg install`, which installs what the project asks for;
  - when the user typed the spec on the command line (`rigg default <spec>`), it is quoted for PowerShell: `Run: rigg install node '>=20'` (single quotes, a literal `'` is doubled).

## Commands

### `rigg install [tool] [spec]`
- `spec` forms: `24`, `24.11`, `24.11.0`, `v24.11.0`, `lts/*`, `lts/krypton` (any case), `latest`. Omitted → the spec resolved for the current directory (`rigg current`); if nothing resolves → `lts/*`.
- Downloads, verifies and extracts via `rigg_core::install`. Progress on stderr, in this order:
  1. `Fetching release index…` (the installer's own index step; may be quick or absent)
  2. `Checking release signature…` (fetches the signed `SHASUMS256.txt` and checks its OpenPGP signature; this happens before the archive is downloaded)
  3. `Downloading node v24.22.3  18.2/36.0 MB  51%` (updates in place)
  4. `Verifying…` (SHA-256 of the downloaded archive against the signed list; never printed before `Downloading`, except when a previously downloaded archive is re-checked instead of downloaded again)
  5. `Extracting…`
  6. `Installed node v24.22.3` (stdout)

  On a terminal every stage is one updating line (`\r` rewrite, throttled); when stderr is not a terminal each stage prints one plain line, once.
- Extraction refuses a bad archive with an install error and leaves no version directory behind: unsafe paths (`..`, absolute, drive letters), Windows reserved device names in any path component (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`, with or without an extension, any case), names ending in a dot or a space, and archives with no files (empty, or only the top folder).
- Cache (`<home>\cache`): the release index is a single file, `index.json` (an older `node-index.json` is read once as a fallback and deleted). The downloaded zip is deleted after a successful extract; a zip left behind by an interrupted install is reused only if its SHA-256 matches.
- Already installed → `node v24.22.3 is already installed`, exit 0.
- After the first successful install, if no global default exists, set it to that version and print `Set as default`.
- Ensures shims exist (see `rigg setup`, shim part only; never touches PATH from `install`).

### `rigg uninstall [tool] <spec>`
- `spec` matched against installed versions (`match_installed`). No match → error listing installed versions.
- Refuses to remove the global default unless `--force`; with `--force`, the default is cleared.
- **Junction-safe removal:** if the version dir is a junction, remove the junction only (`platform::remove_junction`). Never recurse through a junction. A real directory is removed recursively.

### `rigg list [tool]` (alias `ls`)
- Installed versions, newest first. Markers: `*` global default, `→` the version resolved for the current directory. Shows the LTS codename when the cached index knows it.
  ```
  → v24.22.3  (Krypton)  default
    v22.21.1  (Jod)
  ```
- Nothing installed → `No node versions installed. Try: rigg install lts/*` (exit 0).
- `--json`: `{ "tool": "node", "versions": [{ "version", "lts", "isDefault", "isCurrent", "path" }] }`

### `rigg ls-remote [tool]`
- From `index.json` (cached; refreshed when older than 1 hour; offline → cached copy with a stderr note). Newest first. Marks installed versions.
- Flags: `--lts` (LTS only), `--major <n>`, `--latest-per-major` (one line per major: the newest version, its LTS codename, and EOL state if derivable; no network calls beyond the index).
- Prereleases (`-alpha`, `-rc`, ...) hidden unless `--pre`.
- `--json`: `{ "tool": "node", "versions": [{ "version", "date", "lts", "security", "installed" }] }`

### `rigg default [tool] <spec>`
- Resolves `spec` against installed versions. Not installed → error `node 22 is not installed. Run: rigg install node 22` (or install first when `--install` is given).
- Writes `[defaults] node = "<exact version>"` to `config.toml`, keeping all other keys and tables.

### `rigg use [tool] <spec>`
- **Pins the current project:** writes the spec as given (`22`, `lts/*`, `24.11.0`) to `.node-version` in the current directory, one line, LF. If the directory already has `.nvmrc`, update `.nvmrc` instead (don't create a second pin file). Print `Pinned node 22 for <dir> (.node-version)`.
- Warns (doesn't fail) when the spec matches no installed version: `node 22 isn't installed yet. Run: rigg install`.
- `--global` is an alias for `rigg default`.

### `rigg current [tool]` (exists; extend)
- Prints `node 24.22.3 (from .nvmrc in C:\code\api)`. For the global default: `node 24.22.3 (global default, C:\...\config.toml)` (one pair of parentheses, no "from"). When the resolved spec isn't installed, add `, not installed` inside the parentheses. Exit 1 when nothing resolves. The JSON `sourceLabel` keeps the `from ...` wording (`from global default (C:\...\config.toml)`).
- **Precedence in one directory:** `.nvmrc` beats `.node-version` when both exist. The order is: `RIGG_NODE_VERSION`, then walking up from the current directory (nearest wins; in each directory `.nvmrc`, `.node-version`, `.tool-versions`, then `package.json` (`volta.node` / `devEngines` / `engines`)), then the global default.
- `--json`: `{ "tool", "spec", "version" (installed match or null), "source": {...}, "sourceLabel", "installed" }`

### `rigg which [tool]` (exists)
- Path of the real executable that would run. Exit 1 if not installed.

### `rigg env [tool] [--shell powershell|cmd|bash]`
- Prints shell commands that put the resolved version's directory first on PATH for the current shell, bypassing shims (for CI, scripts, and "fast mode" sessions). Default shell: `powershell`.
  - powershell: `$env:PATH = "C:\...\versions\node\24.22.3;" + $env:PATH`
  - cmd: `set "PATH=C:\...\versions\node\24.22.3;%PATH%"`
  - bash: `export PATH="/c/.../versions/node/24.22.3:$PATH"`
- `--json`: `{ "tool", "version", "binDir" }`

### `rigg setup [--dry-run] [--undo]`
- Implemented in `rigg_core::setup` (shared with the app's Settings page, `docs/api/setup.md`); the CLI only prints. The PATH edit is refused if the registry PATH changed between the preview and the write (`stale-preview`).
- Creates `<home>\bin\` (the shims dir) and writes `node.exe`, `npm.exe`, `npx.exe` there as copies of `rigg-shim.exe`, found next to the running `rigg.exe` (error with a clear message if it's missing). Re-running replaces outdated shims (compare size + mtime or a hash).
- Adds the shims dir to the **front** of the user PATH (`HKCU\Environment\Path`, keep `REG_EXPAND_SZ`, don't duplicate), then broadcasts `WM_SETTINGCHANGE("Environment")` via `platform::add_dir_to_user_path` + `platform::broadcast_env_change`.
- `--dry-run` prints exactly what would change (old and new PATH) and changes nothing.
- Prints a hint to open a new terminal.
- `--undo` removes the shims directory from the user PATH (every equal entry), broadcasts the change, and leaves the shim files and installed versions alone. With nothing to remove it prints `rigg isn't on your PATH. Nothing to undo.` and changes nothing. `--undo --dry-run` prints the old and new PATH (`Would remove rigg from your PATH ...`) and changes nothing.

### `rigg installer`
Hidden from `--help`: only the installer and the uninstaller run it. See [installer.md](installer.md).

### `rigg adopt <path> [--dry-run] [--json]`
M2.3. Copies a Node.js install that rigg didn't make into `versions\node\<version>`; never links, never deletes or edits the original, never touches PATH. `--dry-run` prints the plan and changes nothing. Full rules, refusals and output: `adopt.md`.

### `rigg global list|install|update|uninstall`
M2.6. npm globals per rigg Node version (`--node <v>`, default: the version `node` resolves to here). Rules, validation and errors: `global-tools.md` v3.

### `rigg doctor`
Each check prints `ok`, `warn` or `fail` with a one-line fix:
1. Shims dir exists and contains up-to-date `node.exe`, `npm.exe`, `npx.exe`. With no Node.js version in rigg, none of them should be there ([move.md](move.md)).
2. Shims dir is on the user PATH (registry) and in the current process PATH.
3. No other `node.exe` appears on PATH **before** the shims dir (e.g. `C:\Program Files\nodejs`, nvm-windows symlink, Volta, Chocolatey). Each one found is a `warn` naming its source (reuse `rigg_core::detect` source classification). This check always runs. When the shims dir is not on this terminal's PATH, every `node.exe` on PATH is listed: the first is a `warn` ("would run instead of rigg"), the others are `ok` lines saying they would not win; no `node.exe` at all is a single `ok`. (rigg-managed directories under the data dir are never counted as competitors.)
4. A global default is set and installed.
5. `config.toml` parses. An invalid config is reported **once**, by this check; the checks that depend on it (global default, project) only say "see the config check".
6. For the current directory: the resolved version is installed.

Messages and fixes are read by people who have never heard of a shim: they say "rigg", "rigg's files" or "your PATH", never "shim". The id `shims` stays.

Exit 1 if any check is `fail`. `--json`: `{ "checks": [{ "id", "toolchain", "status", "message", "fix" }] }`, where `toolchain` is `"node"` for the Node checks (shadowing, default, project) and `null` for rigg-wide ones (shims, path, config). The ids, in order: `shims`, `path`, `shadowing` (one entry per `node.exe` found), `default`, `config`, `project`. The checks live in `rigg_core::doctor`; the app's Doctor page runs the same code (`run_doctor`). A `shadowing` warning whose `node.exe` would still win after setup (machine PATH, or before the shims on the user PATH) gives setup's `Shadow.fix` sentence as its fix, never `Run: rigg setup`; see `setup.md` (S1).

## Core changes this needs (in `rigg-core`)
- `config` module: read/write `config.toml` (`[defaults]` per tool; unknown keys preserved).
- `platform::add_dir_to_user_path` and `platform::broadcast_env_change` implemented for real on Windows. The PATH-string edit (prepend, dedupe case-insensitively, trailing-slash-insensitive) is a pure function with unit tests. The registry write itself is not exercised by automated tests on the dev machine (it would change the developer's real PATH).
- `shims` module: install/update shim copies.
