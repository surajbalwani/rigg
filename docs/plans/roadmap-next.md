# Roadmap: what's next after G2/G3

Last updated: 2026-12-14.

Where we are: the engine (M0 shim, M1 CLI for Node), multi-toolchain detection (G2) and the app's read-only pages are done and tested. The app can now install and uninstall Node versions, switch the default, set itself up (with a PATH preview and undo), adopt an outside Node install by copying it, and manage npm global tools per Node version. Next is the tray (M2.5), then M3.

Rules for every package below: TDD (CONTRIBUTING.md), and the contract in `docs/api/` first when Rust and UI both change.

## M2 finish: the app can act (Node first)

| # | Package | Contract | Status | Notes |
|---|---|---|---|---|
| M2.1 | **Actions API** | `docs/api/actions.md` | Done | Tauri commands that wrap the M1 core: `install(toolchain, spec)`, `uninstall`, `set_default`, `pin_project(dir, spec)`, `adopt(path)`. Long-running ones emit progress **events** (`rigg://progress` with stage, bytes, total) and support cancel. One job queue in Rust so two installs never race. |
| M2.2 | **Install flow UI** | same | Done | Install dialog (spec picker with LTS/latest/ranges, live progress through stages: signature → download → verify → extract), toast on finish, the error state with the root cause. Enable the Install/Uninstall/Set default buttons on Toolchains and the Node rows. |
| M2.3 | **Adopt** | same | Done | "Adopt" for Node installed outside rigg: copies the install into `versions\node\<v>`. It never changes or deletes the original and never edits PATH; afterwards it explains how to remove the old install. |
| M2.4 | **First-run setup** | `docs/api/setup.md` | Done | A welcome screen that runs `rigg setup` with an explicit confirmation (shows the exact PATH change), then Doctor. |
| M2.5 | **Tray** | — | Next, not started | Tray icon with the active versions, quick switch of the global default, "open rigg". Windows only for now. |
| M2.6 | **Global tools actions** | `global-tools.md` v3 | Done | npm: install/update/remove per Node version, "copy to this Node version". Other ecosystems stay read-only until their providers land. |

## M3: providers, projects, freshness

Status: none of the M3 packages is started.

| # | Package | Notes |
|---|---|---|
| M3.1 | **Projects scan** | Pick folders to scan (default: none until folders are picked; suggest `~\code`, `~\source\repos`). Find pin files for every toolchain (`.nvmrc`, `.node-version`, `package.json` engines/packageManager, `global.json`, `.python-version`, `pyproject.toml` requires-python, `rust-toolchain.toml`, `.java-version`, `go.mod` toolchain). Fills `pins` and the "Needed by your projects" suggestions. Fast, incremental, cancellable; respects `.gitignore`-heavy dirs (`node_modules`, `target`, `.venv`). |
| M3.2 | **.NET provider** | Decide the install strategy by test: user-local `%LOCALAPPDATA%\rigg\versions\dotnet` + `DOTNET_ROOT`, versus the standard location. Verify how `dotnet`, Visual Studio and Rider discover SDKs with each option. Install SDKs via the official `dotnet-install` release metadata (verified hashes), edit `global.json`, remove EOL runtimes (user-owned installs only; MSI installs get instructions). |
| M3.3 | **Lifecycle fetch** | Fetch Node `schedule.json` and .NET `releases-index.json` with a 24 h cache (`cache\lifecycle\`), falling back to the embedded snapshot. Python stays an embedded table. |
| M3.4 | **Import from other managers** | nvm-windows, fnm, Volta, Chocolatey/Scoop Node: detect, offer to import versions and clean up their PATH entries (preview + confirm). |
| M3.5 | **Python provider (read + switch)** | Start with resolution and pinning (`.python-version`) plus uv-managed interpreters; install via python.org embeddable or uv later. |
| M3.6 | **Auto-update + signing** | Code-sign the app, CLI and shim (Smart App Control blocks unsigned builds). Tauri updater with signed manifests. A winget manifest. |

## Cross-cutting, any time

- **Shim speed:** keep chasing the ~2 ms of shim logic. The spawn floor is ~8 ms.
- **Manual checks:** real Ctrl+C through the shim with a dev server and an interactive prompt; cold start after a reboot.
- **Accessibility audit** of the app with a screen reader (Narrator).

## Suggested order

M2.1 → M2.2 → M2.4 (setup) → M2.3 (adopt) → M2.6 → M2.5 → M3.1 → M3.3 → M3.2 → M3.4 → M3.6 → M3.5.
Reason: the app must be able to install and switch Node end to end (and set itself up) before it widens to more providers. The Projects scan unlocks relevance features for every toolchain at once.
