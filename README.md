# rigg

One app for every dev toolchain on Windows.

rigg manages the language runtimes, package managers, and global CLIs on your machine from a single desktop app and a single command line tool. Pick a Node.js version per project without admin rights, keep your global CLIs from vanishing when you switch versions, see every other toolchain you have, and find out why `node` on your PATH is not the one you think it is.

## Status

rigg is an early **preview**: commands, settings and on-disk formats can still change. Node.js is the first toolchain rigg fully manages; the others are detected and shown read-only for now. See [docs/SPEC.md](docs/SPEC.md) for the design and [docs/plans/roadmap-next.md](docs/plans/roadmap-next.md) for what comes next.

## Using rigg

Download the installer from [Releases](https://github.com/surajbalwani/rigg/releases). It puts in the app and the `rigg` command, and needs no admin rights. If there is no release yet, [run rigg from source](CONTRIBUTING.md#running-rigg-from-source).

The installer is not signed yet, so Windows may warn about an unknown publisher. Each release has a `SHA256SUMS.txt`; `Get-FileHash` shows whether your download matches it.

```powershell
rigg install 24          # install Node.js 24
rigg use 24              # this project uses it from now on
rigg default 24          # every other folder uses it
rigg list                # the versions you have
rigg toolchains          # every toolchain on this PC, also the ones rigg didn't install
rigg doctor              # what is wrong with your PATH, and how to fix it
```

The desktop app does the same with buttons. rigg keeps everything in `%LOCALAPPDATA%\rigg` and adds one folder to your PATH, `%LOCALAPPDATA%\rigg\bin`.

## What works today

- **Node.js per project, no admin rights.** Install, uninstall, pin per project and set a global default. Versions live under `%LOCALAPPDATA%\rigg\` and rigg picks the right one each time you run `node`, so apps and IDEs that weren't started from a hooked shell get the right version too.
- **Reads the files other tools use.** `.nvmrc`, `.node-version`, `.tool-versions` and `package.json` (`engines`, `devEngines`, `volta`), so teams mixing nvm, fnm, Volta and mise stay in sync. Resolution order: the `RIGG_<TOOL>_VERSION` environment variable, then the nearest project file walking up from the current folder, then the global default.
- **Safe installs.** Parallel, resumable downloads, SHASUMS256 and GPG signature checks, mirror support and native win-arm64.
- **Setup and undo.** Adds rigg's folder to your PATH from Settings or with `rigg setup` (`--dry-run` shows the change first), and can undo it.
- **Move into rigg.** If you already have Node.js (the Node installer, nvm-windows, fnm, Volta, Scoop, Chocolatey), the app can bring your versions and global tools into rigg and remove the old ones, or start fresh. Where it can't remove something, it says how.
- **Doctor.** Finds PATH conflicts, such as an installer Node in `C:\Program Files\nodejs` that runs before rigg, and says how to fix each one.
- **Adopt.** Copies a Node.js that rigg didn't install into rigg. The original is never changed.
- **Projects.** Pick the folders your code is in, and the app shows which Node.js each project needs, installs what is missing in one go, and changes a project's version.
- **Global CLIs per Node version.** Each rigg Node version keeps its own `npm -g` packages, and commands like `ng` follow the project's Node version. Install, update and remove them per version, and copy tools from another version or from npm's shared folder.
- **Everything detected.** Node, .NET, Python, Java, Go, Rust, Bun and Deno, plus global tools by ecosystem (npm, dotnet tools, pipx, uv, cargo). The non-Node toolchains are read-only for now.
- **Desktop app and CLI** sharing one core library: a Tauri 2 app (Home, Toolchains with a release timeline, Global tools, Projects, Doctor, Settings) and the `rigg` command.

## Planned

- **Tray icon** with the active versions and a quick switch of the global default.
- **Projects for the other toolchains**, not only Node.js.
- **.NET SDKs.** Install and remove SDKs side by side, clean up old SDKs and runtimes, and edit `global.json`. dotnet already selects the SDK from `global.json`, so rigg leaves that choice to dotnet.
- **Python, then Java and Go.** Rust stays with rustup; rigg shows it but doesn't replace it.
- **Package managers** (pnpm, yarn, bun) pinned per project.
- **Code-signed releases** with auto-update.

## How it compares

| | rigg | nvm-windows 2 | fnm | Volta | mise |
|---|---|---|---|---|---|
| Needs admin rights | No | No | No | No | No |
| Per-project versions | Yes | Yes | Yes | Yes | Yes |
| Works without a shell hook | Yes | Yes | No | Yes | Yes, with shims |
| Desktop app | Yes | No | No | No | No |
| Global tools per Node version | Install, update, remove and copy | A default set for new versions | No | Own install model | A default set, or its own npm tools |
| Beyond Node (.NET, Python, ...) | Detected now, managed later | No | No | No | Yes |
| Platforms | Windows | Windows | Cross-platform | Cross-platform | Cross-platform |
| Maintained | Yes | Yes | Yes | No | Yes |

Checked in January 2027. If something is out of date, please open an issue.

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for the setup, how to run rigg from source, the test-first rules and the checks to run. There is no agreement to sign: commits are signed off under the [Developer Certificate of Origin](https://developercertificate.org/) with `git commit -s`, as in the Linux kernel.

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
