# rigg

One app for every dev toolchain on Windows.

rigg manages the language runtimes, package managers, and global CLIs on your machine from a single desktop app and a single command line tool. Pick a Node.js version per project without admin rights, keep your global CLIs from vanishing when you switch versions, clean up old .NET SDKs, and find out why `node` on your PATH is not the one you think it is.

## Status

rigg is **pre-alpha**. Nothing is released yet, and the APIs and on-disk formats will change. Node.js is the first toolchain rigg fully manages; the others are detected and shown read-only for now. See [docs/SPEC.md](docs/SPEC.md) for the design and [docs/plans/roadmap-next.md](docs/plans/roadmap-next.md) for what comes next.

## What works today

- **Node.js per project, no admin rights.** Install, uninstall, pin per project and set a global default. Versions live under `%LOCALAPPDATA%\rigg\` and are selected through shims on the user PATH, so apps and IDEs that weren't started from a hooked shell get the right version too.
- **Reads the files other tools use.** `.nvmrc`, `.node-version`, `.tool-versions` and `package.json` (`engines`, `devEngines`, `volta`), so teams mixing nvm, fnm, Volta and mise stay in sync. Resolution order: the `RIGG_<TOOL>_VERSION` environment variable, then the nearest project file walking up from the current folder, then the global default.
- **Safe installs.** Parallel, resumable downloads, SHASUMS256 and GPG signature checks, mirror support and native win-arm64.
- **First-run setup.** Shows the exact PATH change before making it, and can undo it.
- **Doctor.** Finds PATH conflicts, such as an installer Node in `C:\Program Files\nodejs` that runs before rigg, and says how to fix each one.
- **Adopt.** Copies a Node.js that rigg didn't install into rigg. The original is never changed.
- **Global CLIs per Node version.** Each rigg Node version keeps its own `npm -g` packages, and commands like `ng` follow the project's Node version. Install, update and remove them per version, and copy tools from another version or from npm's shared folder.
- **Everything detected.** Node, .NET, Python, Java, Go, Rust, Bun and Deno, plus global tools by ecosystem (npm, dotnet tools, pipx, uv, cargo). The non-Node toolchains are read-only for now.
- **Desktop app and CLI** sharing one core library: a Tauri 2 app (Home, Toolchains with a release timeline, Global tools, Doctor, Settings) and the `rigg` command.

## Planned

- **Tray icon** with the active versions and a quick switch of the global default.
- **Project scan** that finds pin files for every toolchain and suggests what your projects need.
- **.NET SDKs.** Install and remove SDKs side by side, clean up old SDKs and runtimes, and edit `global.json`. dotnet already selects the SDK from `global.json`, so rigg won't shim it.
- **Python, then Java and Go.** Rust stays with rustup; rigg shows it but doesn't replace it.
- **Package managers** (pnpm, yarn, bun) pinned per project.
- **Import from other managers** (nvm-windows, fnm, Volta, Chocolatey, Scoop) with their PATH entries cleaned up after a preview.
- **Code-signed releases** with auto-update.

## How it compares

| | rigg | nvm-windows | fnm | Volta | mise |
|---|---|---|---|---|---|
| Needs admin rights | No | Yes | No | No | No |
| Per-project versions | Yes | No (one global version) | Yes | Yes | Yes |
| Works outside a hooked shell | Yes (shims) | Yes | No (shell hook) | Yes (shims) | Optional (shims) |
| Desktop GUI | Yes | No | No | No | No |
| Global CLIs tracked per Node version | Yes | No | No | Partly (own install model) | No |
| Beyond Node (.NET, Python, ...) | Detected now, managed later | No | No | No | Yes |
| Windows first | Yes | Yes | Cross-platform | Windows supported | CLI-oriented, Windows support is secondary |
| Maintained | In development | Yes | Yes | Unmaintained | Yes |

This table reflects the goals of rigg, several of which are not built yet.

## Running from source

Prerequisites:

- Rust stable, installed through [rustup](https://rustup.rs). If a shell can't find `cargo`, add `%USERPROFILE%\.cargo\bin` to PATH.
- Visual Studio Build Tools with the "Desktop development with C++" workload
- Node.js 22 or newer
- WebView2 runtime (included with Windows 11; installable separately on Windows 10)
- For the coverage and dependency steps of the full check only: `rustup component add llvm-tools-preview`, `cargo install cargo-llvm-cov` and `cargo install cargo-deny --locked` (`-Quick` skips both)
- For the spell check of the full check: `cargo install typos-cli --locked`

All commands below run from the repository root.

> **Try it with a scratch home first.** rigg keeps its versions, shims and settings in `%LOCALAPPDATA%\rigg`, or in the folder named by `RIGG_HOME`. Clicking **Set up** in the app, or running `rigg setup` without `--dry-run`, really changes your user PATH (it can be undone). To look around without touching anything, point `RIGG_HOME` at a scratch folder in that PowerShell session, as in the examples.

### The desktop app

```powershell
npm --prefix app install                  # first time only
$env:RIGG_HOME = "$env:TEMP\rigg-try"     # optional: a scratch home
npm --prefix app run tauri dev            # first launch compiles Rust and takes a few minutes
```

`tauri dev` starts the UI dev server on port 1420; it fails with "Port 1420 is already in use" if another one is still running.

### Only the UI, in a browser

```powershell
npm --prefix app run dev
```

Then open http://localhost:1420. The UI runs on fake data from `app/src/api/fixtures/` and changes nothing on your machine.

### The `rigg` command line

```powershell
$env:RIGG_HOME = "$env:TEMP\rigg-try"                          # optional: a scratch home
cargo build -p rigg-cli -p rigg-shim                              # first time: rigg needs rigg-shim.exe next to it
cargo run -p rigg-cli -- --help
cargo run -p rigg-cli -- toolchains                               # every toolchain on this PC
cargo run -p rigg-cli -- doctor                                   # PATH conflicts and fixes; exits 1 until rigg is set up
cargo run -p rigg-cli -- setup --dry-run                          # show the PATH change, change nothing
cargo run -p rigg-cli -- adopt "C:\Program Files\nodejs" --dry-run
cargo run -p rigg-cli -- install 24                               # Node 24 into the rigg home
cargo run -p rigg-cli -- list                                     # the Node versions in the rigg home
```

### Tests and checks

```powershell
pwsh scripts/check.ps1              # everything CI runs on Windows: UI lint, format, build and tests, fmt, clippy, docs, Rust tests, coverage, cargo-deny, spelling
pwsh scripts/check.ps1 -Quick       # skip coverage, cargo-deny and the desktop app build
pwsh scripts/check.ps1 -ListSteps   # print the steps as JSON, without running them
```

Logs and a summary go to `target\check-logs\`. Single suites: `npm --prefix app test` and `cargo test --workspace --exclude rigg-app`. [CONTRIBUTING.md](CONTRIBUTING.md) explains the test-first rules.

## Repository layout

```
crates/rigg-core/   Core library: detection, resolution, installs, jobs, setup, platform layer
crates/rigg-cli/    The `rigg` command line tool
crates/rigg-shim/   The `rigg-shim` binary that shims are copies of
crates/rigg-bench/  Shim startup and Ctrl+C benchmarks
app/                Tauri 2 desktop app (React, TypeScript, Vite, Tailwind v4, Motion)
app/src-tauri/      Rust side of the desktop app; calls rigg-core directly
docs/               Specification, Rust/UI contracts (docs/api), plans and benchmarks
scripts/            check.ps1 (all checks) and the TDD guard
```

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for the setup, the test-first rules, and the checks to run. There is no agreement to sign: commits are signed off under the [Developer Certificate of Origin](https://developercertificate.org/) with `git commit -s`, as in the Linux kernel.

AI-assisted contributions are welcome under the rules in [AI_POLICY.md](AI_POLICY.md).

## License

rigg is licensed under the [GNU General Public License v3.0](LICENSE) (SPDX: `GPL-3.0-only`).

### License FAQ

**Does using rigg to manage my tools put my own projects under the GPL?**
No. rigg only installs and selects tools such as Node.js and the .NET SDK. Your projects, your code, and the tools rigg installs are not derived from rigg and are not affected by its license. Those tools keep their own licenses.

**Can I use rigg at work or in a company?**
Yes. Using, running, and installing rigg is unrestricted, including commercially.

**When does the GPL apply to me?**
If you modify rigg and distribute your modified version, you must release it under the GPL-3.0 with its source code. Running a modified copy privately does not trigger this.

**Can I use the rigg name for my fork?**
No. The code is GPL, but the name and logo are not covered by that license. See [TRADEMARKS.md](TRADEMARKS.md).
