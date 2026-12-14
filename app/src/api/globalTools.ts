import { invoke, isTauri } from '@tauri-apps/api/core';
import { applyFakeGlobals } from './fakeJobs';
import { fixtureReport, fixtureUpdates } from './fixtures/globalTools';
import type { ToolchainId } from './toolchains';

// Types mirror docs/api/global-tools.md and "Global tools v2" in docs/api/toolchains.md exactly. Change the docs first.

export type ToolGroup = 'runtime' | 'framework' | 'utility';

export type ToolKind =
  | 'runtime' // node, deno, bun: version tied to its own install
  | 'bundled' // npm, npx, corepack: ship inside a Node install
  | 'npm-global' // installed with `npm i -g`, lives in the npm global prefix
  | 'standalone'; // own installer: pnpm standalone, yarn via Chocolatey, etc.

export type ToolSource =
  | 'rigg'
  | 'node-installer'
  | 'npm-global'
  | 'nvm-windows'
  | 'fnm'
  | 'volta'
  | 'chocolatey'
  | 'scoop'
  | 'winget'
  | 'bun-installer'
  | 'pnpm-standalone'
  | 'other';

export type Ecosystem = 'npm' | 'dotnet-tool' | 'pipx' | 'uv-tool' | 'cargo' | 'go-install' | 'bun-global';

export interface ToolReport {
  id: string; // catalog id ("node", "angular-cli", ...) or the npm package name for globals not in the catalog
  name: string; // display name ("Angular CLI")
  package: string | null; // npm package name ("@angular/cli"), null for non-npm tools
  bin: string; // command name on PATH ("ng")
  group: ToolGroup;
  kind: ToolKind;
  inCatalog: boolean; // false = a global we found that the catalog doesn't know
  installed: boolean;
  version: string | null; // "22.2.1", no leading "v"
  path: string | null; // full path of the first match on PATH
  source: ToolSource | null;
  managed: boolean; // true only when source == 'rigg'
  shadowed: string[]; // other full paths on PATH for the same command, after the first one (conflicts)
  ecosystem: Ecosystem; // which package manager owns it; ids for non-npm tools are `<ecosystem>:<name>`
  toolchain: ToolchainId;
}

export interface NodeSummary {
  version: string; // "26.13.1"
  path: string; // "C:\Program Files\nodejs\node.exe"
  source: ToolSource;
}

/** An npm package in a global folder, read from its package.json (v3, M2.6). */
export interface GlobalPackage {
  name: string;
  version: string | null;
  bins: string[];
}

/** The npm globals of one rigg-managed Node version (its own prefix). */
export interface NodeGlobals {
  nodeVersion: string;
  packages: GlobalPackage[];
}

/** npm's shared global folder outside rigg: read-only, a source for "install into Node vX". */
export interface SharedGlobals {
  prefix: string;
  packages: GlobalPackage[];
}

export interface GlobalToolsReport {
  node: NodeSummary | null; // the node that wins on PATH right now
  npmPrefix: string | null; // output of `npm prefix -g`
  tools: ToolReport[]; // catalog entries (installed or not) + extra npm globals, catalog order first
  ecosystems: { id: Ecosystem; available: boolean; count: number }[]; // available = the manager is on PATH
  scannedMs: number;
  nodeGlobals: NodeGlobals[]; // one per rigg Node version, newest first (v3, M2.6)
  sharedGlobals: SharedGlobals | null;
}

export interface PackageUpdate {
  package: string; // "@angular/cli"
  current: string;
  latest: string;
}

export interface UpdatesReport {
  updates: PackageUpdate[]; // only packages where latest != current
  checkedMs: number;
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** Errors arrive as plain strings from Rust; normalise to an Error for callers. */
function toError(e: unknown): Error {
  if (e instanceof Error) return e;
  return new Error(typeof e === 'string' ? e : 'Unknown error');
}

export async function scanGlobalTools(): Promise<GlobalToolsReport> {
  if (isTauri()) {
    try {
      return await invoke<GlobalToolsReport>('scan_global_tools');
    } catch (e) {
      throw toError(e);
    }
  }
  await sleep(700);
  return applyFakeGlobals(fixtureReport);
}

export async function checkGlobalUpdates(): Promise<UpdatesReport> {
  if (isTauri()) {
    try {
      return await invoke<UpdatesReport>('check_global_updates');
    } catch (e) {
      throw toError(e);
    }
  }
  await sleep(2500);
  return fixtureUpdates;
}
