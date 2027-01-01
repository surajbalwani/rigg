# Toolchains: Rust ↔ UI contract (milestone G2)

Status: draft v1, 2026-11-21. It generalizes `global-tools.md` so every screen can show **all** toolchains on the PC, whether or not rigg manages them yet. Implement test-first (see `CONTRIBUTING.md`). Change this file before changing either side.

## Commands

| Command | Returns | Notes |
|---|---|---|
| `scan_toolchains` | `ToolchainsReport` | Local only, target < 3 s. Runs detectors in parallel. |
| `scan_global_tools` | `GlobalToolsReport` (v2, below) | Every ecosystem, not just npm. |
| `check_global_updates` | `UpdatesReport` (v2) | Per ecosystem where a cheap check exists (npm today). |

The CLI exposes the same data: `rigg toolchains --json`, `rigg tools --json`.

## Types

```ts
type ToolchainId = 'node' | 'dotnet' | 'python' | 'java' | 'go' | 'rust' | 'bun' | 'deno';

type Management =
  | 'managed'      // rigg installs and switches it (node from M1)
  | 'detected'     // found on the PC, rigg can't manage it yet (read-only)
  | 'delegated'    // another official manager owns it (rustup); rigg shows it and links out
  | 'absent';      // not found; UI offers "Add"

type InstallSource =
  | 'rigg' | 'node-installer' | 'nvm-windows' | 'fnm' | 'volta'
  | 'dotnet-installer' | 'visual-studio' | 'python-org' | 'py-launcher' | 'uv' | 'pyenv-win' | 'conda'
  | 'microsoft-store' | 'rustup' | 'chocolatey' | 'scoop' | 'winget' | 'other';

type Phase = 'preview' | 'current' | 'active' | 'maintenance' | 'eol' | 'unknown';
// Per-toolchain display labels: node active = "Active LTS", python maintenance = "Security fixes only",
// dotnet maintenance = "Maintenance". The UI maps labels; Rust sends the generic phase.

interface InstalledVersion {
  version: string;          // "10.0.401", "3.12.10", "24.22.3"
  kind: 'sdk' | 'runtime' | 'interpreter' | 'toolchain';  // dotnet: sdk/runtime; rust: toolchain
  path: string;
  source: InstallSource;
  isDefault: boolean;       // what runs with no project pin
  phase: Phase;             // from lifecycle data; 'unknown' if none
  eolDate: string | null;   // ISO date, null if unknown
  sizeBytes: number | null; // null if not measured yet (measure lazily)
}

interface ReleaseLine {            // for the timeline
  id: string;                      // "24", "10.0", "3.12", "stable"
  label: string;                   // "Node 24", ".NET 10", "Python 3.12"
  codename: string | null;         // "Krypton", "LTS", "STS"
  phases: { phase: Phase; from: string; to: string | null }[];
  latest: string | null;
}

interface ProjectPin {
  projectPath: string;
  file: string;              // ".nvmrc", "global.json", ".python-version", "rust-toolchain.toml"
  spec: string;
  resolved: string | null;   // installed version that satisfies it, null = not installed
}

interface Toolchain {
  id: ToolchainId;
  name: string;              // ".NET SDK"
  management: Management;
  manager: string | null;    // "rustup" when delegated
  active: InstalledVersion | null;   // what runs in the scan directory
  configuredDefault: string | null;  // rigg's config.toml default (managed toolchains only), else null. Added in setup.md (M2.4)
  installed: InstalledVersion[];
  lines: ReleaseLine[];      // may be empty (no lifecycle source yet)
  pins: ProjectPin[];        // from the Projects scan; empty until M3
  issues: Issue[];
}

interface Issue {
  id: string;                // stable id, e.g. "python.multiple-sources"
  severity: 'info' | 'warn' | 'error';
  toolchain: ToolchainId;
  title: string;
  detail: string;
  fix: string | null;        // CLI command or a short instruction
}

interface ToolchainsReport {
  scanDir: string;
  toolchains: Toolchain[];   // always all 8 ids, in a fixed order; 'absent' ones included
  scannedMs: number;
}
```

### Global tools v2

`ToolReport` from `global-tools.md` gains `ecosystem` and `toolchain`:

```ts
type Ecosystem = 'npm' | 'dotnet-tool' | 'pipx' | 'uv-tool' | 'cargo' | 'go-install' | 'bun-global';
interface ToolReport { /* all v1 fields */ ecosystem: Ecosystem; toolchain: ToolchainId; }
interface GlobalToolsReport { /* v1 fields */ ecosystems: { id: Ecosystem; available: boolean; count: number }[]; }
```

## Detection rules per toolchain (Windows)

| Toolchain | How to detect | Version / installs | Source rules |
|---|---|---|---|
| node | existing `detect` (PATH) + rigg `versions\node\*` | `node -v` | existing rules |
| dotnet | `dotnet --list-sdks` and `--list-runtimes` (each line: `<ver> [<dir>]`) | parse lines | `C:\Program Files\dotnet` → `dotnet-installer` (or `visual-studio` if a VS install lists it via `vswhere`); `%USERPROFILE%\.dotnet` → `other` (dotnet-install script) |
| python | `py -0p` (launcher list: `-V:<tag> [*] <path>`), plus PATH `python.exe` that isn't the Store alias (`WindowsApps\python.exe` with size 0 = alias, ignore) | `<exe> --version` | path contains `\Programs\Python\` → `python-org`; `\uv\python\` → `uv`; `\.pyenv\` → `pyenv-win`; `\anaconda3\`/`\miniconda3\` → `conda`; `WindowsApps\PythonSoftwareFoundation` → `microsoft-store` |
| rust | `rustup toolchain list -v` (`<name> (default) <path>`) | `rustc --version` per toolchain | always `rustup`, management `delegated` |
| java | PATH `java.exe`, `JAVA_HOME`, common dirs (`C:\Program Files\Eclipse Adoptium\*`, `Microsoft\jdk-*`, `Java\*`) | `java -version` (prints to **stderr**) | dir vendor name |
| go | PATH `go.exe`, `GOROOT` | `go version` | `C:\Program Files\Go` → `other` (MSI); `\scoop\` etc. |
| bun | PATH `bun.exe` | `bun --version` | `\.bun\` → `other` |
| deno | PATH `deno.exe` | `deno --version` first line | `\.deno\` → `other` |

Global tools per ecosystem: `npm ls -g --depth=0 --json` (existing), `dotnet tool list -g` (table output: skip the 2 header lines), `pipx list --json` (if `pipx` is on PATH), `uv tool list` (if `uv` is on PATH), `cargo install --list` (`<name> v<ver>:` lines).

Lifecycle sources (cached for 24 h in `cache\lifecycle\`, offline → cached → embedded snapshot):
- Node: `https://raw.githubusercontent.com/nodejs/Release/main/schedule.json`
- .NET: `https://dotnetcli.blob.core.windows.net/dotnet/release-metadata/releases-index.json` (`support-phase`, `eol-date`)
- Python: python.org version status, shipped as an embedded table updated each release (no stable JSON API)
- Rust: no lifecycle (6-week cadence); lines = installed channels.

Issues to raise (each needs a test):
- An EOL version is the default or pinned by a project.
- The same toolchain is installed from more than one source (e.g. python-org + uv).
- A tool installed outside rigg shadows a rigg-managed one on PATH.
- A project pin resolves to nothing installed.
- The Microsoft Store Python alias is on PATH while no real Python is installed.

## Implementation notes (G2, 2026-11-21)

Gaps found while implementing; the Rust side behaves like this and the UI can rely on it.

- **Node management:** `managed` whenever any node install is found (rigg `versions\node\*` or on PATH), `absent` otherwise. `manager` is `null` unless `delegated` (only Rust).
- **`active` / `isDefault`:** `active` is what runs in the scan directory (PATH winner; a rigg shim or Oracle `javapath` stub is resolved to the real install with the same version; dotnet: the SDK `dotnet --version` reports; python: PATH python, else the launcher `*` entry; rust: the `(active)` toolchain). Exactly one entry has `isDefault: true`, the one that runs with no project pin. It equals `active`, except for rust where a directory override can make them differ. If nothing is on PATH, node falls back to rigg's `config.toml` default.
- **.NET:** runtimes list only `Microsoft.NETCore.App` (ASP.NET and Desktop ride along with it, and would only repeat each version). `vswhere` is not used yet: a path under `\Microsoft Visual Studio\` gives `visual-studio`, everything under `Program Files\dotnet` gives `dotnet-installer`. Installs are sorted SDKs first, then runtimes, newest first.
- **Python:** a launcher entry whose path matches no source rule gets `py-launcher`; `py-launcher` entries are ignored by the "multiple sources" rule. `py -0p` entries and PATH entries for the same file are merged. The Store alias is never executed.
- **Java:** `kind` is `sdk` when a `javac.exe` sits next to `java.exe`, else `runtime`. Vendor is not in the types, so every non-package-manager JDK is `other`. Extra dirs scanned: `Program Files\{Eclipse Adoptium,Java,Zulu,Amazon Corretto,BellSoft}\*`, `Microsoft\jdk-*`, `%LOCALAPPDATA%\Programs\{Java,Eclipse Adoptium}\*`, `%USERPROFILE%\.jdks\*`.
- **Rust:** version comes from `<toolchain>\bin\rustc.exe --version`; when that file is missing it falls back to the channel name (`stable`, `1.75.0`). `rustc` on PATH without rustup is `detected` (no manager). `lines` has one entry per installed channel with no phases.
- **`lines`:** node, dotnet and python return every line of the embedded snapshot (`detect/lifecycle/*.json`, dated 2026-11-21; Node 26, .NET 11 and Python 3.15 dates are the planned schedule). Java, Go, Bun and Deno have no lifecycle (`phase: 'unknown'`, `eolDate: null`, `lines: []`). Absent toolchains have `lines: []`. A cache file `<RIGG_HOME>\cache\lifecycle\<toolchain>.json` (same schema as the snapshot) overrides the snapshot when valid. Network refresh is a follow-up.
- **`eolDate`** is the date the line's `eol` span starts, also for versions not yet past it.
- **Issue ids and severities:**
  - `<tc>.eol-default` (error): the default version is end of life.
  - `<tc>.eol-installed.<version>` (warn): another installed version is end of life, e.g. `dotnet.eol-installed.8.0.21`.
  - `<tc>.eol-pinned:<projectPath>` (warn) and `<tc>.pin-unresolved:<projectPath>` (warn): need `pins`, which stay empty until M3 (the rules are implemented and tested on synthetic pins).
  - `<tc>.multiple-sources` (warn; info when one of the sources is rigg).
  - `node.shadows-rigg` (warn): a non-rigg node is first on PATH while rigg has installs. `fix` is `rigg doctor`, which knows what helps in each case.
  - `python.store-alias` (warn): only the Store alias is on PATH.
  - `<tc>.detect-failed` (info): the tool exists but could not be queried (timeout, bad output). The toolchain is then `absent`.
  - Issues are sorted error, warn, info.
- **Global tools v2:**
  - Non-npm tools have `id: "<ecosystem>:<name>"` (`cargo:cargo-llvm-cov`, `pipx:black`), `package: null`, `kind: 'standalone'`, `group: 'utility'`, `inCatalog: false`. `bin` is the first command the tool installs.
  - npm catalog entries keep their ids and get `ecosystem: 'npm'`; `toolchain` is `node`, except `bun` and `deno`, which map to their own toolchains. Extra npm globals are `npm` / `node`.
  - `toolchain` for the others: dotnet-tool → `dotnet`, pipx and uv-tool → `python`, cargo → `rust`.
  - `ecosystems` has one entry for each of `npm`, `dotnet-tool`, `pipx`, `uv-tool` and `cargo` (`go-install` and `bun-global` are not implemented yet). `available` means the manager is on PATH; the manager lookup uses PATH only.
- **Rust API:** `detect::scan_toolchains()` (real machine), `detect::toolchains::scan_with(&dyn Host, today)` (injected machine and date, used by the tests). The Tauri command is `scan_toolchains`.

## Rules
- Every detector has a timeout (5 s), uses `CREATE_NO_WINDOW`, and never panics. A failed detector reports `management: 'absent'` plus an `info` issue explaining what failed.
- All parsing is pure functions with unit and proptest coverage. Process spawning is injected so tests run without the real tools.
- Fixture outputs for every command above go in `crates/rigg-core/src/detect/fixtures/` (captured from real machines, including this one: `.NET SDK 10.0.401`, `py -0p` with a uv-managed 3.14.7, rustup stable 1.100.0).
