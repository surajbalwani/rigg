# Contributing to rigg

Thanks for helping. rigg is pre-alpha, so the best time to shape it is now. By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems privately, as described in [SECURITY.md](SECURITY.md). If you use AI tools, read the [AI policy](AI_POLICY.md) first.

## What rigg stands for

- **Toolchain-agnostic.** Node.js comes first, but the design (see the provider model in [docs/SPEC.md](docs/SPEC.md)) is meant for .NET, Python, Java, Go and more. Avoid baking Node assumptions into shared code.
- **The user's home, not the machine's.** Everything installs under the user profile, with no admin rights, and changes to PATH or the registry are minimal and reversible.
- **Windows first.** Windows behavior is the reference. OS-specific code lives behind `rigg-core::platform` so macOS and Linux can follow later.
- **Beautiful and accessible.** The UI follows the design tokens in `app/src/index.css` and the mockups in `design/mockups/`. Real buttons and labels, `:focus-visible` rings, real tool logos from Simple Icons, no emoji. Screens and drawings follow [DESIGN.md](DESIGN.md).
- **Safe by default.** Never panic on a missing tool or bad output. Verify what you download.

## Development setup (Windows)

1. **Rust** stable via [rustup](https://rustup.rs); the minimum supported version (MSRV) is Rust 1.90, set as `rust-version` in `Cargo.toml`. Add `%USERPROFILE%\.cargo\bin` to PATH if your shell cannot find `cargo`.
2. **Visual Studio Build Tools** with the "Desktop development with C++" workload.
3. **Node.js 22 or newer.**
4. **WebView2 runtime** (included with Windows 11; install it separately on Windows 10).
5. **Smart App Control must be off.** It blocks locally built, unsigned Rust binaries (build scripts, test executables), so builds fail in confusing ways. Turn it off in Windows Security under App & browser control. Note that it cannot be turned back on without resetting Windows.

## Running rigg from source

Run these from the repository root.

> **Use a scratch home.** rigg keeps its versions, files and settings in `%LOCALAPPDATA%\rigg`, or in the folder named by `RIGG_HOME`. Setting rigg up in the app, or running `rigg setup` without `--dry-run`, changes your real PATH, even with a scratch home (it can be undone). To try those too, turn on [developer mode](docs/api/sandbox.md): the app then works in a pretend PC.

The desktop app:

```powershell
npm --prefix app install                  # first time only
$env:RIGG_HOME = "$env:TEMP\rigg-try"     # a scratch home
cargo build -p rigg-shim                  # first time: rigg copies this program into its bin folder
cd app; npm run tauri dev                  # first launch compiles Rust and takes a few minutes
```

`tauri dev` starts the UI dev server on port 1420; it fails with "Port 1420 is already in use" if another one is still running.

Only the UI, in a browser at http://localhost:1420. It runs on fake data from `app/src/api/fixtures/` and changes nothing on your machine:

```powershell
npm --prefix app run dev
```

The `rigg` command:

```powershell
$env:RIGG_HOME = "$env:TEMP\rigg-try"     # a scratch home
cargo build -p rigg-cli -p rigg-shim      # rigg needs rigg-shim.exe next to it
cargo run -p rigg-cli -- --help
cargo run -p rigg-cli -- toolchains       # every toolchain on this PC
cargo run -p rigg-cli -- doctor           # exits 1 until rigg is set up
cargo run -p rigg-cli -- setup --dry-run  # show the PATH change, change nothing
cargo run -p rigg-cli -- install 24       # Node.js 24 into the scratch home
cargo run -p rigg-cli -- list
```

## Repository layout

```
crates/rigg-core/   Core library: detection, resolution, installs, jobs, setup, platform layer
crates/rigg-cli/    The `rigg` command line tool
crates/rigg-shim/   The `rigg-shim` binary that shims are copies of
crates/rigg-bench/  Startup and Ctrl+C benchmarks
app/                Tauri 2 desktop app (React 19, TypeScript, Vite, Tailwind v4)
app/src-tauri/      Rust side of the desktop app; calls rigg-core directly
docs/SPEC.md       Architecture and design
docs/api/          Rust <-> UI and CLI contracts
design/mockups/    UI mockups
DESIGN.md          Style of the screens and drawings
scripts/           check.ps1 (all checks) and the TDD guard
```

## Test-driven development is mandatory

Every change that alters behavior starts with a failing test.

1. **Red:** write a test that describes the behavior and watch it fail for the right reason.
2. **Green:** write the least code that makes it pass.
3. **Refactor:** clean up with the tests green.

Rules:

- **Parsers get property tests** (`proptest`): version strings, `.nvmrc`, `.tool-versions`, `package.json`, `global.json`, and the like must never panic on arbitrary input.
- **Every error path is tested.** If code can return an error, a test makes it do so.
- Bug fixes start with a test that reproduces the bug.
- The UI uses Vitest with Testing Library.
- Coverage floors: **rigg-core at least 90%, CLI and shim at least 80%, UI at least 80%.** CI enforces **90% line coverage on the Rust workspace** (excluding the desktop app crate and the bench crate) and the UI threshold.
- Rust coverage locally: `cargo llvm-cov --workspace --exclude rigg-app --exclude rigg-bench --summary-only`.

### Safety rules for tests

Tests must never change the machine they run on.

- Use a **temp `RIGG_HOME`** (for example a `tempfile::TempDir`) and root everything in it.
- **Never write the real PATH** or the real registry. Go through the platform layer with injectable fakes or temp locations.
- **Deletes must be junction-safe:** remove a junction or symlink itself, never follow it into its target. Test this with a real junction in a temp directory.
- Never depend on the tools installed on the developer's machine. The only exception is the explicitly ignored real-machine scan: `cargo test -p rigg-core real_machine_scan -- --ignored --nocapture`.
- Child processes use `CREATE_NO_WINDOW` and a timeout.

## Checks before opening a pull request

All of these must pass.

Rust:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
$env:RUSTDOCFLAGS = "-D warnings"; cargo doc -p rigg-core --no-deps --locked; Remove-Item Env:RUSTDOCFLAGS
cargo test --workspace --exclude rigg-app --locked
cargo build -p rigg-app --locked
cargo deny check       # advisories, licenses, bans, sources; needs: cargo install cargo-deny --locked
```

Frontend, from `app/`:

```powershell
npm run lint           # ESLint (TypeScript, React hooks, accessibility); no warnings allowed
npm run format:check   # Prettier; `npm run format` fixes the files
npm run build          # type-check + bundle
npm run test:coverage  # Vitest with the coverage threshold
```

Spelling, from the repository root (`cargo install typos-cli --locked`; add real words to `_typos.toml`):

```powershell
typos
```

`pwsh scripts/check.ps1` runs all of the above (and the coverage floor) in one go, with logs in `target\check-logs\`. `-Quick` skips coverage, `cargo deny` and the desktop app build; `-ListSteps` prints the steps as JSON. The coverage step needs `rustup component add llvm-tools-preview` and `cargo install cargo-llvm-cov`. CI runs the same checks, plus a check that the code compiles on Linux and macOS (`cargo check` and clippy, without the desktop app; the tests are not run there yet) and a lint of the workflow files with zizmor. Dependencies are limited to licenses compatible with GPL-3.0 (see `deny.toml`).

## Optional git hook

A pre-commit hook can run the fast checks on the files you stage (Prettier and ESLint for `app/`, `cargo fmt` when you stage Rust, and typos). It is off by default: `npm install` does not install it. CI is the real gate, so skipping the hook is fine.

Install it once, from the repository root (it downloads [lefthook](https://lefthook.dev) on first use), and remove it the same way:

```sh
npx lefthook install
npx lefthook uninstall
```

The hook needs `npm install` to have run in `app/`, and `cargo` and `typos` on PATH. The checks are listed in `lefthook.yml`.

## Contracts in `docs/api/`

The Rust side and the UI talk through the contracts in `docs/api/` (`cli.md`, `global-tools.md`, `toolchains.md`). They are the source of truth for command names, types, and JSON shapes.

- **Change the contract first**, in the same pull request, before changing either side.
- Both sides follow the contract, and tests pin it (the CLI has one contract test per contract line, and the UI fixtures in `app/src/api/fixtures/` mirror the types).
- A change that breaks a contract needs a note in the pull request on why.

## Adding a toolchain provider

1. Read the provider model in [docs/SPEC.md](docs/SPEC.md) (section 3) and the version resolution and data layout sections, and the types in [docs/api/toolchains.md](docs/api/toolchains.md) (`ToolchainId`, `Management`, `InstallSource`, `Phase`).
2. Open an issue using the feature request form, naming the toolchain, so the approach can be agreed before you build it.
3. Update `docs/api/toolchains.md` first if the contract needs a new id, source, or field.
4. Write tests first: detection (against fixture directory layouts in a temp dir), project-file parsing (with `proptest`), version resolution, and every error path.
5. Implement it in `crates/rigg-core` (see `provider.rs` and `detect/`), starting with read-only detection. Managing installs (`Management: managed`) comes after detection works. Where another official manager owns the toolchain, as rustup does for Rust, mark it `delegated`.
6. Download and verify installs with the same checksum and signature checks as Node.js. Never skip verification.
7. Expose it in the CLI and the UI per the contract, with the UI following the design tokens and a Simple Icons logo.

## Commit style

- A short imperative subject, 72 characters or fewer: "Fix shim exit code on missing target", not "fixed stuff".
- A body that says why, when it is not obvious.
- One logical change per commit. Reference an issue with `Fixes #123` when there is one.

## Sign off your commits (DCO)

rigg uses the [Developer Certificate of Origin](https://developercertificate.org/) (DCO), the same process as the Linux kernel and Git. There is no agreement to sign. Instead, every commit carries a `Signed-off-by` line, and by adding it you certify that you wrote the change, or otherwise have the right to submit it, under the project's license (GPL-3.0). You keep the copyright in your work.

Add the line with `-s`:

```sh
git commit -s -m "Fix shim exit code on missing target"
```

which appends `Signed-off-by: Your Name <you@example.com>`, using your git `user.name` and `user.email`. Use a name you are known by; anonymous sign-offs are not accepted. A check on every pull request makes sure each commit is signed off.

Forgot? Sign off the last commit with `git commit --amend -s --no-edit`, or every commit on your branch with `git rebase --signoff main`, then force-push your branch.

If your employer owns what you write, make sure you are allowed to contribute it before you sign off.

## Pull requests

Keep them focused, fill in the template, and include screenshots for UI changes. Small pull requests get reviewed faster. If you are unsure whether a change fits, open an issue first.
