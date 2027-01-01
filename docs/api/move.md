# Moving existing installs into rigg: contract

Status: v1, 2027-01-01. Implement test-first (CONTRIBUTING.md). Change this file before changing either side.

Goal: someone who already has Node.js opens rigg, answers one question, and ends with one clean setup. It replaces the question after setup, `removal_plan` and `remove_outside` in `setup.md`.

## Decisions

- **Four ways.** *Move everything* (versions and global tools come along, then the old ones are removed), *Start fresh* (nothing comes along, the latest Node.js is installed), *Do it myself* (rigg shows steps and ticks them off), *Skip for now* (rigg changes nothing and doesn't touch `node`).
- **Get first, then remove.** Nothing is removed until everything that comes along is in rigg and was checked. If getting fails, nothing was removed.
- **A manager that only handles Node.js goes completely** (nvm-windows, fnm, Volta). Scoop and Chocolatey stay; only their Node.js goes.
- **Only what was shown.** The job carries the id of the scan the user saw. If a new scan gives another id, it refuses with `stale-preview` and changes nothing.
- **rigg never guesses.** An install without a route in "Removing" is copied, left where it is, and listed with what to do.
- **Folders go to the Recycle Bin.** Uninstallers do what they do. rigg never runs as administrator; Windows asks.
- Everything carries a `toolchain` id. Node.js is the first one.

## Finding installs

`move_scan` (no arguments, read-only, off the UI thread) returns `MoveScan` or a `SetupError`.

```ts
interface MoveScan {
  id: string;                 // changes when anything below changes, except `rigg`
  groups: MoveGroup[];        // empty: nothing to move, the window never opens
  sharedTools: Tool[];        // npm's shared folder (below), each name once
  sharedDir: string | null;
  needsPath: boolean;         // rigg isn't on the user PATH: Move and Start fresh add it
  asksPermission: boolean;    // some route needs Windows' permission
  rigg: { versions: string[]; tools: string[]; default: string | null };  // for ticking steps off
}

interface MoveGroup {
  id: string;                 // "<source>|<root, lower case>"
  toolchain: ToolchainId;     // 'node'
  source: InstallSource;
  name: string;               // "nvm", "fnm", "Volta", "Scoop", "Chocolatey", "the Node.js installer", else the folder
  root: string;               // the manager's folder, or the install folder
  versions: { version: string; dir: string; active: boolean }[];  // newest first; active = what `node` runs in a new terminal
  tools: Tool[];              // global tools inside this group, each name once; npm and corepack left out
  wholeManager: boolean;      // true: "nvm is removed"; false: only its Node.js
  removal: 'auto' | 'manual'; // whether rigg has a route for it
  step: ManualStep;           // how the user removes it themselves
}

interface Tool { name: string; version: string | null }

interface ManualStep {
  text: string;               // "Uninstall NVM for Windows in Windows Settings > Apps."
  command: string | null;     // "scoop uninstall nodejs"
  openApps: boolean;          // show a button for open_apps_settings
}
```

Where each source is looked for (environment first, then the default place; entries of both PATHs are expanded, so `%NVM_SYMLINK%` works):

| Source | Versions | Tools |
|---|---|---|
| nvm-windows 1 | `v*\node.exe` in `NVM_HOME`, else `%APPDATA%\nvm`, `%LOCALAPPDATA%\nvm` | each version's own `node_modules` |
| nvm-windows 2 | `v*\node.exe` in `NVM_HOME\installs`, else `%LOCALAPPDATA%\Author Software\nvm\installs`, and in `InstallRoot` when that is another folder | the same |
| fnm | `node-versions\v*\installation\node.exe` in `FNM_DIR`, else `%APPDATA%\fnm`, `%LOCALAPPDATA%\fnm`, `%USERPROFILE%\.fnm` | each version's own `node_modules` |
| Volta | `tools\image\node\*\node.exe` in `VOLTA_HOME`, else `%LOCALAPPDATA%\Volta` | `tools\image\packages` |
| Scoop | `apps\nodejs*\current\node.exe` in `SCOOP`, else `%USERPROFILE%\scoop` | `persist\<app>\bin\node_modules` |
| Node.js installer | the folder in its installer record, and `%ProgramFiles%\nodejs` | the shared folder |
| others | any other `node.exe` on the machine or user PATH that isn't rigg's or a launcher of the above | none |

- The version comes from the folder name where the manager names it that way, else from the installer record, else from `node.exe --version`.
- nvm-windows 2 keeps `InstallRoot` and `ActiveVersion` in `HKCU\Software\Author Software\Preferences\nvm`. Its `node` on PATH is a stand-in that starts the active version, so `active` comes from there. Its uninstaller deletes every version, so versions in another `InstallRoot` have to be found too.
- The **shared folder** is `prefix` in `%USERPROFILE%\.npmrc`, else `%APPDATA%\npm`.
- A manager with no Node.js version in it is not a group. A folder is never in two groups. Links are resolved before comparing.
- rigg's own home, and anything inside it, never counts.

`scan_toolchains` lists the same versions, so the Toolchains page shows every nvm version and not only the active one. `find_shadows` expands variables too.

## The job

```ts
// JobRequest
{ kind: 'move'; toolchain: 'node'; mode: 'everything' | 'fresh'; scan: string }

// JobResult
{ kind: 'move'; mode: 'everything' | 'fresh';
  versions: string[];   // now in rigg because of this job (also those that were there already)
  tools: string[];      // brought along
  left: Left[] }        // empty: done

interface Left {
  group: string | null;      // MoveGroup.id; null for something that isn't a group
  name: string;              // what stayed: "nvm", "Node.js" for the installer, a tool, "npm's shared folder"
  reason: 'declined' | 'in-use' | 'failed' | 'manual' | 'restart' | 'profile' | 'tool';
  message: string;           // one sentence, root cause first
  step: ManualStep | null;
  retry: boolean;            // running the same mode again can fix it
}
```

New `ErrorCode`: `stale-preview`. New event on `rigg://job`, sent before each step:

```ts
{ type: 'step'; jobId; step: 'install' | 'copy' | 'tools' | 'path' | 'remove'; name: string; index: number; total: number; canStop: boolean }
```

`name` is what the step works on ("Node 22.24.0", "nvm"). `index` counts from 1. Existing `progress` events fill the current step. Cancelling works while `canStop`; after the first removal started it is ignored.

**Everything**

1. `copy`: each version that rigg doesn't have, with the same copy and check as `adopt`. The active one goes first, so it becomes rigg's default when there is none.
2. `tools`: shared tools and Scoop's go into the rigg version made from the install that used them (the installer's or Scoop's version, else rigg's default). Packages and npm's small launcher files are copied, what rigg's version already had before the job is kept (a shared copy does replace the one that came with a Node.js this job copied: it is the one that ran), then the bin index is refreshed. Volta's tools are installed again with npm at the same version, because their files depend on how Volta runs them.
   A tool that can't be brought along is `left` (`tool`), and the folder it lives in is then not removed.
3. `path`: when `needsPath`, the same change as `apply_setup`.
4. `remove`: every group whose versions all came along, and last the shared folder, when all its tools came along and every Node.js that uses it is gone.

**Fresh**

1. `install`: the latest Node.js, and make it rigg's default.
2. `path`, as above.
3. `remove`: every group, and last the shared folder, when every Node.js that uses it is gone.

Groups that need permission come after the other groups, so a "no" never leaves the rest half done. A Node.js that stays (any group that isn't a whole manager) keeps the shared folder with its tools. One failed removal doesn't stop the others. Afterwards `rigg://changed` is sent for `node`, also when the job failed.

## Removing

| Source | Route |
|---|---|
| Node.js installer | its MSI, as before (`msiexec /x {code} /passive /norestart`), only when Windows lists exactly one matching product |
| nvm-windows | its own uninstaller when Windows lists "NVM for Windows" with an `unins*.exe` inside the same folder (`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`), then what is left of the folder; without an uninstaller, the folder. It asks for permission only when it was installed for all users |
| Volta | its MSI ("Volta"), then its folder |
| fnm | its folder; the program itself through the package manager it came from (`winget`, `scoop`), else `left` as `manual` |
| Scoop | `scoop uninstall <app>` |
| Chocolatey, others | none: `manual` |

After a route: the `node.exe` files it was about must be gone, else `failed`. Then the user environment is tidied: PATH entries inside the removed folders, and `NVM_HOME`, `NVM_SYMLINK`, `VOLTA_HOME`, `FNM_DIR` when they point there. Other entries an uninstaller dropped are put back, as in `setup.md`.

rigg puts a folder in the Recycle Bin only when all of this holds, else it is `failed` and untouched:

- it is absolute, at least two levels below the drive, a real folder and not a link,
- it is not the user's folder, `AppData`, `Roaming`, `Local`, `Program Files`, rigg's home, or a parent of any of them,
- it looks like what it should be: nvm has `settings.txt` or `nvm.exe`, fnm has `node-versions`, Volta has `tools`, the shared folder has `node_modules` and nothing but npm's own files: launchers (`name` with `name.cmd`, and `name.ps1`) and `etc`. npm can be pointed at any folder, so anything else in it means it stays. The same goes for the managers, which a variable can point anywhere: only entries that belong to that manager may be in their folder.

`NVM_SYMLINK` is a link: the link itself is removed, never its target. When Windows can't keep the folder in the bin (too big, or no bin on that drive) it asks before deleting for good; that is the only window rigg allows here. A manager with a version folder whose version can't be read stays, in both modes: the window couldn't show it. A file in use is `in-use`: "Something is still using <name>. Close it, then try again."

A PowerShell profile that still starts fnm is not edited. It is `left` as `profile`, with the file and the line to delete.

All of it sits behind one trait (`Machine` in `rigg_core::movein`), so no test runs an uninstaller, a package manager or the Recycle Bin. In developer mode the sandbox's version is used: it deletes only through the guarded delete, and covers nvm-windows and the Node.js installer.

## rigg's `node` only when rigg has one

rigg's folder comes first on the user PATH, so a `node.exe` in it beats nvm even after Skip. Therefore:

- `node.exe`, `npm.exe` and `npx.exe` are in `<home>\bin` only while rigg has at least one Node.js version. Install, adopt and move create them; uninstalling the last version removes them. `apply_setup` creates the folder and the PATH entry in any case.
- `SetupStatus.shims` lists the files that should be there, and `{ action: 'remove' }` for one that shouldn't. `needs-repair` is: on the user PATH, and any action isn't `up-to-date`.
- Doctor's `shims` check says "rigg has no Node.js yet, so it leaves `node` alone" (ok) when there is no version and no such file.

## Window

On start, before any page is shown, the app asks `move_scan`. With groups, and unless the user skipped, the whole window is this one flow: title bar and one centred card, no sidebar. Without groups the app opens on Home. If the scan fails, the app opens on Home.

- **Choice.** Title "You already have Node on this PC". Under it, what was found: "Node 20 and 22 from nvm, with 12 global tools. What should rigg do with them?" Three radio cards, the first one selected:
  - **Move everything** (Recommended): "Both versions and all 12 tools come along. Then nvm is removed."
  - **Start fresh**: "Nothing comes along. nvm, its versions and tools are removed, and you get the latest Node."
  - **Do it myself**: "rigg shows the steps and checks each one off. You remove things yourself."

  Under the cards, only when true: "Windows will ask for your permission." and "rigg is also added to your PATH.", on one line; not shown for Do it myself. Bottom bar: **Skip for now** (quiet) and the main button, which reads **Move everything**, **Start fresh** or **Show the steps**.
- **Start fresh** first lists everything that goes, by name: versions, tools, managers. **Back** and **Remove and start fresh**.
- **Do it myself.** Numbered steps, in an order that works: rigg on PATH when needed (with a button, or `rigg` isn't a command yet), the versions (`rigg install <v>`), each group's `step`, then the tools (`npm install -g <names>`, last, or the old npm would get them). Each command has a copy button. Steps tick themselves off from a new scan, on **Check again** and whenever the window gets focus. All done: **Open rigg**. The steps are remembered, so closing halfway picks up here. **Back** returns to the choice.
- **Progress.** What it is doing now and a bar. **Stop** while `canStop`.
- **Something left.** One line each. For a declined Node.js: "Node.js is still installed, so Windows will keep using it." **Try again** when any `retry`, and a quiet **Finish later**. A failed job shows its message and says that nothing was removed.
- **Done.** rigg opens on Home with one notice: "Node 20 and 22 and 12 tools are in rigg now. Open a new terminal to use them."

Skip and Finish later are remembered (`localStorage`, `rigg.move.skipped`), and rigg doesn't ask again. Settings keeps a way back: a row "Node outside rigg" with **Move into rigg**, while there are groups.

Settings also has **Add to PATH** (`apply_setup`), **Repair** or **Undo**, by state. The welcome letter, the drawings, "Continue as" and the Welcome item in the sidebar are gone.

Copy rules: names are plain ("nvm", not "nvm-windows"). At most three names, then "and N more". Singular and plural are right, "both" for two. Major versions are enough unless two share one.

Browser dev mode has fixtures for: nvm with two versions, the installer, both, a declined permission, a failed copy, and no installs.

## Required tests

- Each source: found, missing, empty manager, odd folder names, link to the active version, environment variable against default place. Property tests for everything that reads a folder name, `.npmrc` or a PATH.
- Every refusal for folders above, and a property test that no generated path outside the known shapes is accepted.
- Order: nothing is removed when a copy, a tool or the install fails; the permission group is last; the active version becomes the default.
- Stale scan, cancel during copy, cancel after removal started.
- Every `reason`. Retry after a decline finishes without copying again.
- No `node.exe` in `<home>\bin` after setup without a version; created by the first, removed with the last.
- In the sandbox's own process: a full move and a full fresh start, for nvm and for the installer, with the real user PATH unchanged.
- Window: each state above, by behaviour and role. No tests for looks.
