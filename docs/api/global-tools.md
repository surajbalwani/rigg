# Global tools: Rust ↔ UI contract

Status: v1, 2026-11-20; v2 in `toolchains.md`; **v3 (per-Node-version npm globals, M2.6) at the end of this file, 2026-12-11.** Both sides must match this file exactly. Change it here first.

Two Tauri commands, both `async` on the Rust side (they spawn processes, so they must not block the UI thread):

| Command | Returns | Speed |
|---|---|---|
| `scan_global_tools` | `GlobalToolsReport` | Local only, target < 2 s |
| `check_global_updates` | `UpdatesReport` | Hits the npm registry through `npm outdated -g --json`, can take 5–20 s |

Errors come back as a rejected promise with a plain string message.

## Types (TypeScript view; Rust uses `#[serde(rename_all = "camelCase")]`)

```ts
type ToolGroup = 'runtime' | 'framework' | 'utility';

type ToolKind =
  | 'runtime'      // node, deno, bun: version tied to its own install
  | 'bundled'      // npm, npx, corepack: ship inside a Node install
  | 'npm-global'   // installed with `npm i -g`, lives in the npm global prefix
  | 'standalone';  // own installer: pnpm standalone, yarn via Chocolatey, etc.

type ToolSource =
  | 'rigg' | 'node-installer' | 'npm-global' | 'nvm-windows' | 'fnm' | 'volta'
  | 'chocolatey' | 'scoop' | 'winget' | 'bun-installer' | 'pnpm-standalone'
  | 'other';

interface ToolReport {
  id: string;              // catalog id ("node", "angular-cli", ...) or the npm package name for globals not in the catalog
  name: string;            // display name ("Angular CLI")
  package: string | null;  // npm package name ("@angular/cli"), null for non-npm tools
  bin: string;             // command name on PATH ("ng")
  group: ToolGroup;
  kind: ToolKind;
  inCatalog: boolean;      // false = a global we found that the catalog doesn't know
  installed: boolean;
  version: string | null;  // "22.2.1", no leading "v"
  path: string | null;     // full path of the first match on PATH
  source: ToolSource | null;
  managed: boolean;        // true only when source == 'rigg'
  shadowed: string[];      // other full paths on PATH for the same command, after the first one (conflicts)
}

interface NodeSummary {
  version: string;         // "26.13.1"
  path: string;            // "C:\\Program Files\\nodejs\\node.exe"
  source: ToolSource;
}

interface GlobalToolsReport {
  node: NodeSummary | null;    // the node that wins on PATH right now
  npmPrefix: string | null;    // output of `npm prefix -g`
  tools: ToolReport[];         // catalog entries (installed or not) + extra npm globals, catalog order first
  scannedMs: number;
}

interface PackageUpdate {
  package: string;   // "@angular/cli"
  current: string;
  latest: string;
}

interface UpdatesReport {
  updates: PackageUpdate[];    // only packages where latest != current
  checkedMs: number;
}
```

## Catalog (lives in `rigg-core`, order matters for display)

| id | name | package | bin | group | kind |
|---|---|---|---|---|---|
| node | Node.js | null | node | runtime | runtime |
| npm | npm | npm | npm | runtime | bundled |
| npx | npx | npm | npx | runtime | bundled |
| corepack | Corepack | corepack | corepack | runtime | bundled |
| pnpm | pnpm | pnpm | pnpm | runtime | standalone |
| yarn | Yarn | yarn | yarn | runtime | standalone |
| bun | Bun | null | bun | runtime | runtime |
| deno | Deno | null | deno | runtime | runtime |
| angular-cli | Angular CLI | @angular/cli | ng | framework | npm-global |
| nest-cli | Nest CLI | @nestjs/cli | nest | framework | npm-global |
| vercel | Vercel CLI | vercel | vercel | framework | npm-global |
| netlify | Netlify CLI | netlify-cli | netlify | framework | npm-global |
| firebase | Firebase CLI | firebase-tools | firebase | framework | npm-global |
| nx | Nx | nx | nx | framework | npm-global |
| typescript | TypeScript | typescript | tsc | utility | npm-global |
| tsx | tsx | tsx | tsx | utility | npm-global |
| nodemon | nodemon | nodemon | nodemon | utility | npm-global |
| pm2 | PM2 | pm2 | pm2 | utility | npm-global |
| ncu | npm-check-updates | npm-check-updates | ncu | utility | npm-global |
| serve | serve | serve | serve | utility | npm-global |
| http-server | http-server | http-server | http-server | utility | npm-global |

pnpm and yarn are `standalone` by default. If the scan finds them inside the npm global prefix, report `kind: 'npm-global'` instead.

## Detection rules

- **PATH lookup:** split `PATH`, and for each dir try the bin with each extension in `PATHEXT` (default `.COM;.EXE;.BAT;.CMD`). The first hit is `path`; later hits go to `shadowed`. Dedupe case-insensitively.
- **Versions:**
  - npm globals: from `npm ls -g --depth=0 --json` (`dependencies.<pkg>.version`). Don't run each tool.
  - node / npm / npx / corepack / pnpm / yarn / bun / deno: run `<path> --version` (for `.cmd`/`.bat`, run through `cmd /C`) with a 5 s timeout, in parallel. Strip a leading `v`.
  - For deno, take the first line and the second word ("deno 2.5.1 (...)" → "2.5.1").
- **Extra globals:** every package in `npm ls -g` that isn't in the catalog becomes an entry with `inCatalog: false`, `group: 'utility'`, `kind: 'npm-global'`, `name` = package name, `bin` = package name.
- **Source**, from the path, case-insensitive:
  - `\rigg\` → rigg
  - `\Program Files\nodejs\` → node-installer
  - the npm global prefix → npm-global
  - `NVM_HOME` / `NVM_SYMLINK` dirs or `\nvm\` → nvm-windows
  - `\fnm` → fnm
  - `\Volta\` → volta
  - `\chocolatey\` → chocolatey
  - `\scoop\` → scoop
  - `\WinGet\` → winget
  - `\.bun\` → bun-installer
  - `PNPM_HOME` or `\pnpm\` → pnpm-standalone
  - anything else → other
- Never panic on a missing tool, timeouts or bad JSON: report `installed: false` or `version: null` and move on.
- No window must flash: spawn every child with `CREATE_NO_WINDOW` (`0x08000000`) via `std::os::windows::process::CommandExt::creation_flags`.


## v3 (M2.6): npm globals per Node version

**Decided 2026-12-11 by the user: npm globals live per rigg Node version** (as SPEC §5 says). Each rigg-managed Node version is its own npm global prefix. Globals outside rigg (npm's shared `%APPDATA%\npm`, the installer Node's) are never modified, except by the move window after the tools came along ([move.md](move.md)); they can be installed into a rigg version ("copy").

### Layout
- npm global prefix of rigg Node `<v>` = `<home>\versions\node\<v>` (the folder that already holds `node.exe` and `node_modules\npm`). Packages: `<v>\node_modules\<pkg>` (scoped: `node_modules\@scope\<pkg>`); npm's own wrappers `<v>\<bin>.cmd` stay as npm writes them.
- Bin index: `<v>\rigg-bins.json`, written by rigg:
  ```json
  { "bins": { "ng": { "package": "@angular/cli", "target": "node_modules\\@angular\\cli\\bin\\ng.js", "kind": "node" } } }
  ```
  `kind` is `"exe"` when `target` ends in `.exe` (case-insensitive), else `"node"` (run with that version's `node.exe`).
- Bin shims (`<shims>` is `<home>\bin`): `<shims>\<bin>.exe`, a copy of `rigg-shim.exe` (same mechanism as node/npm/npx), for the union of bins of all installed rigg Node versions. `<shims>\rigg-bins.json` lists the bin shims rigg created (`{ "bins": ["ng", "tsc"] }`); only names in that list are ever removed.

### Building the bin index (`rigg_core::globals`, pure + filesystem, no process)
- Read every top-level package in `<v>\node_modules` (and one level under each `@scope`): its `package.json` `name`, `version`, `bin`. `bin` as a string means one bin named after the package (scope removed); as an object, one bin per key.
- Skip the packages `npm` and `corepack` (Node ships them; `node`/`npm`/`npx` have their own shims).
- Reject (skip with a warning, never fail the whole index): a bin name that isn't `[A-Za-z0-9._-]+` or is one of `node npm npx corepack rigg rigg-shim`; a target that is absolute or whose normalized path leaves the package folder (`..`); a `package.json` that is missing or isn't valid JSON.
- Two packages claiming the same bin: the one whose package name sorts first wins; warn.
- `refresh_bins(home, version, shim_source)`: rewrite `<v>\rigg-bins.json`, then make `<shims>` match the union over all versions (create missing bin shims, update stale ones as `shims::install` does, remove listed names no version provides). Also called after: install, uninstall and adopt of a Node version, and every global action.

### Shim
- For every rigg Node version it launches (`node`, `npm`, `npx`, bin shims) the shim sets `NPM_CONFIG_PREFIX=<v>` in the child's environment (it already puts `<v>` first on PATH). So `npm i -g` through rigg always installs into the active version, whatever the user's `.npmrc` says.
- A shim whose name isn't `node`/`npm`/`npx` is a **bin shim**: resolve the Node version exactly as for `node` (project files, then default), read `<v>\rigg-bins.json`, then spawn `<v>\node.exe <v>\<target> <args>` (`kind: node`) or `<v>\<target> <args>` (`kind: exe`), with the same job object, Ctrl+C and exit-code handling as today.
  - Bin missing for that version: exit 1 with `rigg: <bin> is not installed for Node <v> (<origin>).` plus, when another installed version has it, ` It is installed for Node <list>. Run: npm i -g <package>` (package from that version's index); otherwise ` Run: npm i -g <bin>` is NOT guessed: just the first sentence.
  - Missing or unreadable `rigg-bins.json`: treated as "no bins".
- **After a global npm change through the npm shim:** when `npm` exits 0 and its args contain a global flag (`-g`, `--global`, `--location=global`, `--location global`) and a command that changes globals (`install i in ins inst insta instal isnt isnta isntal add`, `uninstall un unlink remove rm r`, `update up upgrade udpate`, `link ln`), the shim calls `globals::refresh_bins` for that version with itself as the shim source. A refresh failure is a one-line warning on stderr; the exit code stays npm's.

### Actions (jobs; `actions.md` request/result kinds)
```ts
type JobRequest = /* existing */
  | { kind: 'global-install';   toolchain: 'node'; nodeVersion: string; package: string; spec: string | null }  // spec null = latest; "copy" = the source's exact version
  | { kind: 'global-update';    toolchain: 'node'; nodeVersion: string; package: string }                      // install <package>@latest
  | { kind: 'global-uninstall'; toolchain: 'node'; nodeVersion: string; package: string };

type JobResult = /* existing */
  | { kind: 'global-install' | 'global-update'; nodeVersion: string; package: string; version: string; bins: string[] }  // version actually installed (from its package.json)
  | { kind: 'global-uninstall'; nodeVersion: string; package: string; removedBins: string[] };
```
- `nodeVersion` must be an exact rigg-installed version, else `not-installed` ("Node <v> is not installed by rigg"). Uninstall/update of a package that isn't installed for that version: `not-installed`.
- Validation before anything runs (`invalid-spec`): `package` matches npm's name rules (`^(@[a-z0-9][a-z0-9._~-]*/)?[a-z0-9][a-z0-9._~-]*$`, length ≤ 214); `spec`, when given, has no whitespace and none of `& " % ;` or backtick, length ≤ 100. Semver range characters (`^ ~ < > = | *`) are allowed: npm never runs through a shell (fixed 2026-12-11; the first draft also banned `^ < > |`, which refused ordinary ranges like `^5`).
- Runs `<v>\node.exe <v>\node_modules\npm\bin\npm-cli.js <install|uninstall> -g <package>[@<spec>] --no-fund --no-audit --no-update-notifier` with `NPM_CONFIG_PREFIX=<v>`, `<v>` first on PATH, `CREATE_NO_WINDOW`, arguments passed separately (never through a shell), in a kill-on-close job object, timeout 10 min. Behind a trait (`NpmRunner`) so tests never run npm or touch the network.
- Stages: `npm` (running npm) → `finalize` (bin index + shims). New stage name `'npm'`. npm's stderr lines become `log` `info` events (same 10/s throttle). No `progress` events.
- Errors from a non-zero npm exit: `no-match` when its output has `E404` or `ETARGET`; `network` for `ENOTFOUND`, `ECONNREFUSED`, `ETIMEDOUT`, `EAI_AGAIN`; else `io`. `message` = the last `npm error` line (or the last stderr line), `hint` null. Cancel kills npm's process tree → `cancelled`.
- `busy`: an identical request while one is queued or running. Global jobs use the `node` lane.

### Scan (`scan_global_tools` additions; existing fields unchanged)
```ts
interface GlobalPackage { name: string; version: string | null; bins: string[] }
interface GlobalToolsReport {
  /* v1 + v2 fields */
  nodeGlobals: { nodeVersion: string; packages: GlobalPackage[] }[];  // one per rigg Node version (newest first), from package.json files (no process), npm/corepack excluded
  sharedGlobals: { prefix: string; packages: GlobalPackage[] } | null; // %APPDATA%\npm\node_modules if it exists (read-only, outside rigg)
}
```

### CLI (`cli.md`)
`rigg global list [--node <v>] [--json]`, `rigg global install <package>[@<spec>] [--node <v>]`, `rigg global update <package> [--node <v>]`, `rigg global uninstall <package> [--node <v>]`. `--node` defaults to the version `node` resolves to in the current directory. Same validation and error wording as the jobs; output like `rigg install`'s stages.

### UI (Global tools page, npm section)
- A **Node version picker** (rigg Node versions; default: the one that's active, else rigg's default). Rows: the packages installed for that version (name, version, bins). Per row: **Update** (global-update) and **Remove** (confirm dialog naming the package and the Node version; global-uninstall).
- **Install a tool** (in the npm section header): package name + optional version → global-install into the picked version, with a live `JobProgress` (stages npm → finalize, npm log lines) and Cancel.
- **Copy to this version:** packages installed for another rigg Node version, or in the shared npm folder, but not for the picked one, are listed under "In other Node versions" / "Shared npm folder (outside rigg)" with **Install into Node vX** (global-install with that package's exact version).
- Toasts: "Installed <package> <version> for Node vX", "Removed <package> from Node vX". Errors show `message`.
- Other ecosystems stay read-only. Node-specific wording stays inside the npm section (product identity).
- Browser dev mode: fixtures for `nodeGlobals`/`sharedGlobals`; the fake job runner replays npm → finalize with a few log lines.
