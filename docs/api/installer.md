# Installer and uninstaller

Status: v1, 2027-01-01. Implement test-first. Change this file before changing either side.

One `.exe` installer (NSIS, per user, no administrator) puts in the app and the `rigg` command, always the same version. The version lives only in the root `Cargo.toml` (`scripts/version.test.mjs`).

The installer script (`app/src-tauri/windows/installer.nsi`) only shows pages and copies files. Everything that touches PATH or rigg's data is done by `rigg installer ...`, which lives in `rigg-core::installer` and is tested like the rest. These commands are hidden from `rigg --help`.

## Where things go

| What | Where |
|---|---|
| The app, `rigg.exe`, `rigg-shim.exe`, `uninstall.exe` | the chosen folder, by default `%LOCALAPPDATA%\Programs\rigg` |
| rigg's data: `bin`, `versions`, `cache`, `dev`, `config.toml` | `%LOCALAPPDATA%\rigg`, or `RIGG_HOME` |

The two are never the same folder: the installer refuses the data folder and anything in it. `<data>\bin` is the one folder on PATH, so `rigg.exe` and `rigg-shim.exe` are copied there as well.

## Pages

**Install** (one page): "Add rigg to PATH" (ticked), the folder with Browse, **Install**. Then the progress page, which moves on by itself, and a last page with "Open rigg now" (ticked) and **Finish**.

Installing over an older or equal version uses the same page. The PATH box then shows how things are now, the earlier folder is filled in, and nothing is uninstalled first. A newer installed version is not replaced: the installer says so and stops.

**Uninstall** (one page): what goes, and **Uninstall**. Then the progress page.

## Without a window

- `/S` (silent) and `/P` (progress only) show no questions. A first install adds rigg to PATH unless `/NOPATH` is given; over an existing install PATH stays as it is.
- `/UPDATE` is for updates: PATH, data and shortcuts stay as they are, on install and on uninstall.
- `/D=<folder>` sets the folder and must come last.

## Commands

Plain ASCII output, so the installer can show it as is.

### `rigg installer prepare --path <add|remove|keep>`
Run from the install folder after the files are copied.
1. Copies `rigg.exe` and `rigg-shim.exe` from the folder it runs from into `<data>\bin`. One that is running is renamed aside.
2. While rigg has a Node.js version: brings `node`, `npm`, `npx` and the commands of global tools up to date.
3. `add` puts `<data>\bin` first on the user PATH, `remove` takes it off, `keep` does not touch PATH.

Exit 0, or 1 with the reason on stderr. Warnings go to stderr and do not fail it.

### `rigg installer status`
Exit 0 when `<data>\bin` is on the user PATH, 3 when it is not, 1 on an error.

### `rigg installer preview`
What uninstalling takes away, one item per line; nothing when there is nothing to warn about:

```
Node 24.22.3 and 22.24.0
Their global tools
rigg's entry in your PATH

You won't have Node.js until you install it again.
```

The last sentence only when no other `node.exe` is on PATH. More than four versions: "Node 24.22.3, 22.24.0, 20.19.5, 18.20.8 and 3 more".

### `rigg installer remove`
1. Takes rigg off the user PATH. If that fails it stops with exit 1 and nothing is deleted, so uninstalling can be tried again.
2. Deletes `bin`, `versions`, `cache`, `dev` and `config.toml` in the data folder, and the data folder itself when it is then empty. Anything else in it stays. A junction is removed, never followed.

Exit 0, or 3 when some files were in use: each item left behind is on stderr, the rest is gone.
