# Projects: contract

Status: v1, 2027-01-02. Implement test-first. Change this file before changing either side.

The Projects page looks in folders the user picked, and shows which Node.js each project needs and whether it is installed. Scanning only reads. Node.js is the only toolchain for now; every item still carries `toolchain`.

## Folders

`config.toml` holds `[projects] folders = ['C:\code']`. None until the user picks one. Adding a folder that is already covered by another (same, or inside it) changes nothing; adding a parent replaces the folders inside it. Comparison ignores case and a trailing `\`. Removing a folder only edits this list. Other keys and tables are kept.

## What counts as a project

- A folder with `.nvmrc`, `.node-version`, `.tool-versions` (with a node line) or `package.json`.
- Inside a project, a deeper folder counts only when it names a version itself, so a monorepo is one line, not hundreds.
- The version comes from the same code as `rigg` itself (`resolve::find_project_version`), so the page and the `node` command never disagree.
- Never entered: links and junctions, folders starting with `.`, and `node_modules`, `bower_components`, `target`, `dist`, `build`, `out`, `vendor`, `venv`, `AppData`, `$RECYCLE.BIN`, `System Volume Information`.
- A folder that cannot be read is skipped. A scan stops after 8 levels or 50,000 folders and then sets `truncated`.

## Commands

| Command | Args | Returns |
|---|---|---|
| `projects_scan` | none | `ProjectsReport` |
| `projects_add_folder` | none | `ProjectFolders \| null`: opens the Windows folder picker; `null` when cancelled |
| `projects_remove_folder` | `{ path: string }` | `ProjectFolders` |

In developer mode `projects_add_folder` refuses a folder outside the sandbox, because "Change version" writes into projects.

Errors are a plain sentence (string).

```ts
interface ProjectFolders { folders: string[] }

interface ProjectsReport {
  folders: { path: string; found: boolean }[];  // found: false when it no longer exists
  projects: Project[];        // sorted by name, then path, ignoring case
  installs: NeededInstall[];  // the fewest installs that make every missing project ready
  truncated: boolean;
}

interface Project {
  toolchain: 'node';
  name: string;             // folder name
  path: string;
  status: 'ready' | 'missing' | 'unset' | 'unclear';
  spec: string | null;      // as written, normalized; null when unset
  file: string | null;      // full path of the file that says so; may be in a parent folder
  version: string | null;   // the installed version that runs, when ready
}

interface NeededInstall { spec: string; version: string | null; projects: string[] }  // projects: paths
```

- `ready`: an installed version matches. `missing`: none does, and the spec is a version, range or known alias. `unclear`: the spec cannot be understood (`file:../x`, garbage). `unset`: no file says a version.
- "Installed" means installed in rigg.
- `installs`: exact and partial versions are chosen first, then ranges; a project whose spec matches a version already chosen needs no install of its own. `version` comes from the cached release index and is `null` without one; then a project shares an install that is sure to match (`20.11.0` covers `20` and `>=18`; `20` covers `>=18`, not `>=20.3`). `spec` is what goes into the `install` job: the exact version when known, else the spec.

Installing and changing a version are the existing `install` and `pin-project` jobs (`actions.md`). The page scans when it opens, on `rigg://changed`, and on Rescan.

## Page (UI)

Top to bottom, one green button at most:

1. Title, with a quiet **Rescan** and **Folders** on the right once a folder is picked. It opens a dialog: the list, remove on each row, **Add folder**.
2. Only when something is missing, a card: "3 projects need a Node.js you don't have", "Installs Node.js 20 and 18.", the green button **Install both** (**Install** for one, **Install all** for more), then those projects, each with "Needs 20". More than five: five, then "Show N more".
3. **Ready** with its count and a search box (from 8 projects on), each with its version; the first ten, then "Show N more". Search covers every group.
4. "4 projects don't say which version they need. Show them." `unclear` ones are listed there too, with what their file says.

Clicking a project opens its details under the row: path, what it needs and from which file, and **Change version**. No green button there.

- No folders yet: one sentence on what the page does and the green button **Choose a folder**.
- Folders but no projects: say so, with **Folders**.
- Installing uses `ActionButton` and the jobs store; while it runs the card shows progress, and a failure shows its reason and **Try again**.
- Works the same with 1, 12 and 100 projects.
