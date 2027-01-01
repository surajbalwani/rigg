# Instructions for AI coding agents

This file is for AI coding agents working in this repository. People should read [CONTRIBUTING.md](CONTRIBUTING.md); everything here follows from it, and CONTRIBUTING.md wins if the two ever disagree. The person who runs the agent is responsible for the result, as described in [AI_POLICY.md](AI_POLICY.md).

## The project

rigg is a Windows-first developer toolchain manager: a Rust workspace (`crates/rigg-core` library, `crates/rigg-cli` for the `rigg` command, `crates/rigg-shim`, `crates/rigg-bench`) and a Tauri 2 desktop app in `app/` (React 19, TypeScript, Vite, Tailwind v4; Rust side in `app/src-tauri`). Read [docs/SPEC.md](docs/SPEC.md) before changing Rust code, and the contracts in `docs/api/` before changing anything that crosses the Rust and UI boundary.

## Commands

Run everything from the repository root, in PowerShell.

- `pwsh scripts/check.ps1`: every check CI runs. It must pass before you call work done. `-Quick` skips the slow steps; `-ListSteps` prints them as JSON.
- `cargo test --workspace --exclude rigg-app --locked`: Rust tests.
- `npm --prefix app test`: UI tests (Vitest).
- `npm --prefix app run dev`: the UI in a browser at http://localhost:1420, on fixture data.

## Test first, always

1. Write a test for the behavior and run it. It must fail, for the right reason. Keep that output: it is part of your report.
2. Write the least code that makes it pass.
3. Refactor with the tests green.

A bug fix starts with a test that reproduces the bug. Every error path gets a test. Anything that parses input gets `proptest` property tests. There is no "too small" exception. If a test ever fails and then passes, treat it as a bug, not as flakiness.

The repository's hooks (`scripts/tdd-guard.mjs`) refuse a source edit until a test file has changed. Claude Code's hook is the tested one; the hooks for Codex, GitHub Copilot and Gemini CLI are new, so follow the rule yourself whether or not one stops you.

## Never change the real machine

- Tests and manual runs use a temporary `RIGG_HOME`. Never use the real `%LOCALAPPDATA%\rigg`.
- Never run `rigg setup` or `rigg setup --undo` without `--dry-run`, and never run the built installer or click Add to PATH, Move, Start fresh, Repair or Undo in the app: they change the real user PATH or uninstall real programs.
- Never write the registry, never change global npm (`npm -g`, `%APPDATA%\npm`), and never modify installed toolchains such as `C:\Program Files\nodejs`.
- Delete junctions and symlinks themselves; never follow them into their target.
- Stop only the processes you started.

## Conventions

- OS-specific code lives behind `rigg-core::platform`.
- Child processes use `CREATE_NO_WINDOW` and a timeout. Never panic on a missing tool or bad output.
- rigg is toolchain-agnostic: Node.js is the first provider, not the product. UI copy says "toolchains", "runtimes" and "tools".
- UI copy never names an internal milestone, and every button either works or is not shown.
- The UI uses the design tokens in `app/src/index.css` and Simple Icons logos. No emoji, no monogram initials.
- Change the contract in `docs/api/` first when both the Rust and the UI side change.

## Commits

Commits need a DCO sign-off (`git commit -s`). The sign-off certifies that a person has the right to submit the change, so only the person running the agent can add it. Don't commit secrets or local configuration. Describe AI assistance in the pull request, as the template asks.
