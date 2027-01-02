# rigg technical specification

> Living document. Status: pre-alpha, nothing released. Update this file whenever a decision changes.

## 1. Goals and non-goals

### Goals

- One tool, GUI and CLI, to install, select, and clean up developer toolchains on Windows.
- No administrator rights for any normal operation. Everything lives in the user profile and in HKCU.
- Per-project version selection that works for any process, including IDEs and services not launched from a configured shell.
- Interoperate with the files other tools already read, so mixed-OS teams do not need to adopt rigg.
- Track global CLIs per Node version so switching versions does not lose tools.
- Find and safely resolve conflicts with tools installed by other means (Chocolatey, Scoop, nvm-windows, MSI installers).
- Windows first, with a platform layer that lets macOS and then Linux be added without rewriting the core.

### Non-goals

- Replacing rustup. rigg detects Rust, shows it, and can invoke rustup, but does not install toolchains itself.
- Shimming `dotnet`. dotnet already selects the SDK through `global.json`; a shim would add risk and no benefit.
- Being a general package manager or a replacement for winget. winget is used for IDEs and extensions.
- Container or VM management.
- Supporting Windows versions without a supported WebView2 runtime for the GUI (the CLI has no such requirement).

## 2. Architecture

Rust workspace plus a Tauri 2 desktop app.

| Component | Path | Owns |
|---|---|---|
| `rigg-core` | `crates/rigg-core` | All logic: providers, version resolution, download and verification, install store, doctor, project scan, config, platform layer. No UI. |
| `rigg-cli` | `crates/rigg-cli` (bin `rigg`) | Argument parsing, output formatting, exit codes. Thin wrapper over `rigg-core`. |
| `rigg-shim` | `crates/rigg-shim` (bin `rigg-shim`) | Minimal launcher. Resolves the tool version and spawns the real executable. Kept small and dependency-light for startup speed. |
| Desktop app | `app/` | React, TypeScript, Vite, Tailwind v4, Motion UI. |
| Tauri backend | `app/src-tauri` | Tauri commands and events. Calls `rigg-core` directly as a Rust dependency; it does not shell out to the CLI. |

Rules:

- The CLI and the desktop app are peers. Neither depends on the other; both depend on `rigg-core`.
- `rigg-shim` depends only on the small part of `rigg-core` needed for resolution, or on a separate minimal module, so it does not pull in HTTP, TLS, or async runtimes.
- Long-running operations in core (installs, scans) report progress through a callback or channel that the CLI renders as progress bars and the app forwards as Tauri events.
- Core is synchronous at its public boundary where practical, with async used internally for downloads.

## 3. Provider model

Each toolchain is a provider: a Rust trait implemented once per toolchain. Approximate shape (names will change):

```rust
trait Provider {
    fn id(&self) -> ToolId;                                   // "node", "dotnet", ...
    fn list_remote(&self, ctx: &Ctx) -> Result<Vec<Release>>; // versions available to install
    fn install(&self, ctx: &Ctx, v: &Version, progress: &dyn Progress) -> Result<InstalledVersion>;
    fn uninstall(&self, ctx: &Ctx, v: &Version) -> Result<()>;
    fn list_installed(&self, ctx: &Ctx) -> Result<Vec<InstalledVersion>>;
    fn detect_project_version(&self, dir: &Path) -> Result<Option<ProjectPin>>; // reads version files
    fn activation(&self) -> Activation;                       // Shim | NativeSelector
}
```

`Activation` describes how a version becomes the active one:

- `Shim`: rigg puts shims for the tool's executables on the user PATH. The shim resolves the version at launch time. Used for Node.js and its package managers.
- `NativeSelector`: the tool already has its own selection mechanism, and rigg only manages what is installed and edits the selector file. Used for .NET (`global.json`). Rust (rustup toolchain files) is read-only from rigg's side.

Planned providers, in order: Node.js (with npm, pnpm, yarn, bun), .NET SDK and runtimes, then Python, Java, Go. Rust is an observer provider that wraps rustup.

### Project version files read

| File | Used for |
|---|---|
| `.nvmrc`, `.node-version` | Node |
| `.tool-versions` | Node and others (mise/asdf format) |
| `package.json` `engines`, `devEngines`, `volta` | Node and package managers |
| `global.json` | .NET SDK (version and `rollForward`) |

When a file holds a range (for example `engines.node: ">=20"`), the resolver picks the newest installed version that satisfies it, or offers to install one.

## 4. Version resolution

For a given tool, the first match wins:

1. Environment override: `RIGG_<TOOL>_VERSION` (for example `RIGG_NODE_VERSION=22.11.0`).
2. Nearest project file, searching from the current directory upward to the filesystem root. Within one directory, rigg-native config takes precedence over foreign files, then foreign files in a fixed documented order.
3. Global default from `config.toml`.

If the resolved version is not installed, the CLI and shim report it clearly and exit non-zero. The shim never installs anything implicitly. The GUI and `rigg install` offer the install.

## 5. Shim design

### How it works

`%LOCALAPPDATA%\rigg\bin\` is on the user PATH. It contains one small executable per shimmed command (`node.exe`, `npm.exe`, `npx.exe`, `pnpm.exe`, global CLIs, and so on). Each is a copy (or hard link) of `rigg-shim.exe`; the shim identifies which command it is from its own file name.

On launch the shim:

1. Determines its command name from its own path.
2. Resolves the tool version (section 4) using the current working directory.
3. Locates the real executable under `versions\<tool>\<version>\`.
4. Spawns it with the original arguments, inheriting stdin, stdout, stderr, and environment.
5. Waits and exits with the child's exit code.

Shims for global CLIs are created per Node version and resolve through the active Node version, so `ng` only works under the Node versions where it is installed (or rigg offers to install it).

### Known risks and mitigations

| Risk | Detail | Mitigation |
|---|---|---|
| No `exec()` on Windows | Windows cannot replace a process image. The shim must spawn a child and stay alive until it exits. | Spawn and wait. Forward the exit code exactly. Keep shim memory use small. |
| Ctrl+C and console signals | If both shim and child receive Ctrl+C, or only one does, behavior diverges from running the tool directly. | Put the child in a job object with kill-on-close so it cannot outlive the shim. Install `SetConsoleCtrlHandler` in the shim to ignore Ctrl+C itself and let the child (sharing the console) handle it. Verify exit codes such as `STATUS_CONTROL_C_EXIT` pass through. |
| `process.execPath` | Node reports its real path, not the shim path. Tools that spawn `process.execPath` bypass the shim, which is correct, but tools that assume a fixed install layout (npm, node-gyp) must still work. | Test npm, npx, corepack, node-gyp, and native module builds against rigg-installed Node. |
| Startup overhead | Every `node`, `npm`, and `npx` call pays the shim cost. Build tools invoke these thousands of times. | Measure (see below). Keep the shim dependency-free, avoid reading large files, cache resolution results where safe. |
| Stdio and TTY behavior | The child must see the same console handles, so colors, prompts, and raw mode work. | Inherit handles directly, never pipe. Test with interactive CLIs. |
| Antivirus and SmartScreen | Many small unsigned executables in a user directory can trigger heuristics. | Sign release binaries. Document exclusions only as a last resort. |
| Shell-specific resolution | `.cmd` and `.ps1` wrappers (npm, pnpm) have their own lookup rules. | Provide `.exe` shims for each command; do not rely on `.cmd` resolution. |

### Junction mode (fallback)

Instead of shims, a junction `%LOCALAPPDATA%\rigg\current\node` points at the active version directory, and its path is on the user PATH. Junctions need no admin rights, unlike symlinks. The tradeoff is that there is one active version per user, not per project, so per-project selection needs a shell or editor integration. Junction mode exists for environments where shims are blocked or too slow.

### M0 benchmark plan

M0 decides shims versus junction mode using measured numbers, not preference.

| Check | Pass criterion |
|---|---|
| Shim startup | Median added latency under 5 ms over running the real `node.exe` directly, measured with a warm cache over at least 1,000 runs. Report p50, p95, p99. Also measure cold (first run after reboot or cache flush). |
| Ctrl+C forwarding | Interrupting `node` running a long loop, a dev server, and an interactive prompt exits with the same code and output as without the shim. No orphaned processes after the shim is killed. |
| `process.execPath` and node-gyp | `process.execPath` resolves to the real install. `npm install` of a package with a native addon (node-gyp) succeeds. `npm`, `npx`, and corepack run correctly. |
| No-admin junctions | Create and switch junctions as a standard user, with no elevation, on a fresh Windows 11 profile. |
| Download and verify | Download a Node release in parallel with resume, verify SHASUMS256 and its GPG signature, extract, run `node -v`. |
| Decision | If shim startup misses the 5 ms target or Ctrl+C handling has unfixable gaps, default to junction mode and keep shims optional. Record the numbers in this file. |

### M0 outcome (2026-11-21)

Full evidence: `docs/bench/m0-results.md`, raw numbers in `docs/bench/m0-startup*.json`.

| Check | Result |
|---|---|
| Shim startup | **Missed the 5 ms target.** Added latency to `node -e 0`: +10.4 to +11.4 ms p50, +11.2 to +13.5 ms p95, +12.9 to +13.5 ms p99 (1,000 runs, two independent runs). A bare process spawn on the test PC costs ~8 ms, which is the floor for any spawn-and-wait shim; the shim's own logic is ~2 ms. |
| Nested calls | **Shim cost is paid once per top-level command.** The shim prepends the real version directory to the child's PATH, so `node` calls made by npm scripts and build tools resolve directly to the real binary (200 nested calls: no shim overhead measured). |
| Ctrl+C / process lifetime | PASS for everything automatable: the child dies 3 ms after the shim is killed (kill-on-close job object), exit codes pass through exactly (42, 1, 0xC000013A, 0xDEADBEEF), Ctrl+Break behaves identically with and without the shim. True Ctrl+C in an interactive terminal still needs a manual test. |
| execPath / npm / node-gyp | PASS: `process.execPath` is the real install, npm/npx run via `node npm-cli.js`, npm scripts see the same node, a native addon (`bufferutil`) builds from source. corepack not tested (Node 26 doesn't bundle it). |
| No-admin junctions | PASS: create 0.2 ms, switch 0.5 ms p50, no elevation. |
| Download and verify | PASS: Node 24.22.3, 36 MB in ~5.5 s over 4 parallel ranges, GPG-verified SHASUMS256 then SHA-256, zip-slip-safe atomic extract, `node -v` OK. |

**Decision: shims stay the default; junction mode ships as an opt-in "fast mode".** This deliberately departs from the pre-written rule above, for these reasons:

1. The 5 ms target existed to protect build tools that launch node thousands of times. The nested-call measurement shows those launches bypass the shim entirely, so that risk did not materialize.
2. The remaining cost (~11 ms, once per command a person types) is below human perception and small next to node's own ~31 ms startup.
3. Per-project versions that work everywhere, including IDEs and apps launched from the Start menu, are rigg's main advantage over nvm-windows and fnm. Junction mode can't offer that.

Known cost and mitigations:
- A process whose PATH holds only the shims directory (an IDE task runner, CI) pays ~11 ms on every `node` call it makes itself. Mitigations: a `rigg env` command (M1) that prints the resolved version dir for CI, junction mode as a per-user setting, and continued work to cut the shim's own ~2 ms.
- Still to do by hand: true Ctrl+C with a dev server and an interactive prompt, and a cold-start run after reboot.

## 6. .NET approach

- dotnet resolves the SDK from `global.json` (walking up from the current directory) and falls back to the newest installed SDK. rigg relies on that and installs no shim for `dotnet`.
- rigg installs SDKs and runtimes side by side under its own directory and registers the location through `DOTNET_ROOT` for the user, or installs to the standard location when the user prefers. The exact strategy is decided in M3 after testing how Visual Studio, Rider, and `dotnet` discover SDKs.
- Clean-up: list SDKs and runtimes, mark ones not referenced by any scanned project's `global.json` and not the newest in their band, and offer removal.
- Workloads: list, install, and remove through `dotnet workload`.
- `global.json`: create and edit `sdk.version`, `rollForward`, and `allowPrerelease` from the GUI and CLI, preserving unrelated content and formatting where possible.
- Detection of SDKs installed by MSI (under `C:\Program Files\dotnet`) is read-only. Removing machine-wide installs needs admin and is left to the user, with instructions.

## 7. Platform layer

All OS-specific code sits behind a `platform` module in `rigg-core` exposing traits with a Windows implementation first. Nothing outside this module uses `windows-sys` or Win32 types.

| Capability | Windows implementation |
|---|---|
| User PATH editing | Read and write `HKCU\Environment\Path` (preserving `REG_EXPAND_SZ`), then broadcast `WM_SETTINGCHANGE` with `"Environment"` so new processes pick it up. |
| Directory links | Junctions (no admin). Symlinks are not used. |
| Shims | Copy or hard link of `rigg-shim.exe` per command. |
| Process spawn and signals | `CreateProcess`, job objects, `SetConsoleCtrlHandler`. |
| Tray and autostart | Tauri tray plugin; autostart through `HKCU\...\Run`. |
| Installers and app installs | winget invocation for IDEs and extensions. Tool installs are plain archive extraction. |
| Known folders | `%LOCALAPPDATA%` through the Known Folder API. |

macOS and Linux will add implementations using shell profile edits and symlinks. They are out of scope until the Windows milestones ship.

## 8. Data directory layout

Base: `%LOCALAPPDATA%\rigg\`

```
rigg\
  versions\
    node\<version>\        extracted Node.js, including its global node_modules
    dotnet\<version>\
  bin\                     the shims; on the user PATH
  cache\                   downloads, release indexes (safe to delete)
  config.toml              global defaults, mirrors, settings
```

A version only becomes a folder name when it is a plain name: ASCII letters, digits, `.`, `-` and `+`, starting and ending with a letter or digit, at most 64 characters, and not a Windows device name (`nul`, `con`, `com1`, ...). A version read from a project file, the environment, the command line or a release index that is anything else (`..\x`, `C:\x`, `a/b`) never reaches the file system: a range or alias is matched against the installed folder names instead, and an install, uninstall or refresh with such a value fails with the `invalidSpec` error code.

`RIGG_HOME` may override the base directory. `config.toml` holds the global default version per tool, mirror URLs, parallelism limits, and update channel. Only `config.toml` and `versions\` are user data; `cache\` and `bin\` can be regenerated.

## 9. Downloads and verification

- Parallel ranged downloads with resume. Partial files stay in `cache\` and are continued on the next attempt.
- Integrity: the artifact's SHA-256 is checked against the release's `SHASUMS256.txt`. Where the vendor publishes a GPG signature (Node.js does for `SHASUMS256.txt.sig` and `.asc`), that signature is verified against the pinned release signing keys shipped with rigg. A failed check deletes the file and aborts the install.
- Mirrors: configurable base URL per tool (for example the npmmirror or an internal proxy). Verification still applies; a mirror cannot weaken it.
- Architectures: x64 and native win-arm64 builds are selected from the host architecture, overridable by the user.
- Extraction happens into a temporary directory next to the target, then is moved into `versions\` atomically so an interrupted install never leaves a half-usable version.
- HTTP: system proxy settings are respected, with a clear error for TLS interception failures.

## 10. Doctor and project scan

### Doctor

Inspects PATH (user and machine) and known install locations and reports:

- Multiple Node installs reachable on PATH and which one wins.
- Tools from Chocolatey, Scoop, nvm-windows, fnm, Volta, and a stray `C:\Program Files\nodejs`.
- Shadowing of rigg shims by earlier PATH entries.

For each finding it offers: adopt (import the version into rigg and its global packages), clean up (uninstall or remove the PATH entry, with a preview), or ignore. rigg itself never runs as administrator: it can start an install's own uninstaller after the user confirms, and Windows asks for permission (see `docs/api/move.md`). Anything else needing admin is explained rather than attempted.

### Project scan

Walks user-selected roots, finds projects by marker files, and records which versions each pins. It shows mismatches (pinned version not installed) and suggests IDEs and extensions based on markers, for example a `.sln` leading to Visual Studio, Rider, or VS Code with C# Dev Kit. Installs go through winget. The scan is read-only and local. Built so far, for Node.js: `docs/api/projects.md`.

## 11. Milestones

| Milestone | Scope |
|---|---|
| M0 spike | Shim startup under 5 ms. Ctrl+C forwarding via job objects and `SetConsoleCtrlHandler`. `process.execPath` and node-gyp sanity. No-admin junctions. Download and verify. Decide shims versus junction mode from measured numbers. |
| M1 CLI core | `rigg` at fnm parity: install, uninstall, list, use, default, resolution from env, project files, and global default. |
| M2 GUI v1 | Home, Versions with a release timeline, Global tools, install flow, tray. |
| M3 | Import from other managers, Doctor, Projects scan, .NET provider, auto-update. |
| M4 | Package-manager management, IDE suggestions, winget package. |

Python, Java, and Go providers, plus macOS and Linux, follow M4.

## 12. Open questions

- Exact .NET install location strategy and `DOTNET_ROOT` handling (decide in M3).
- Code signing for shims and the installer.
- ~~Auto-update~~: decided, see `docs/api/updates.md`. The app and the CLI update together.
