import { invoke, isTauri } from '@tauri-apps/api/core';
import { applyFakeChanges } from './fakeJobs';
import { fixtureToolchains } from './fixtures/toolchains';

// Types mirror docs/api/toolchains.md exactly. Change the doc first.

export type ToolchainId = 'node' | 'dotnet' | 'python' | 'java' | 'go' | 'rust' | 'bun' | 'deno';

export type Management =
  | 'managed' // rigg installs and switches it (node from M1)
  | 'detected' // found on the PC, rigg can't manage it yet (read-only)
  | 'delegated' // another official manager owns it (rustup); rigg shows it and links out
  | 'absent'; // not found; UI offers "Add"

export type InstallSource =
  | 'rigg'
  | 'node-installer'
  | 'nvm-windows'
  | 'fnm'
  | 'volta'
  | 'dotnet-installer'
  | 'visual-studio'
  | 'python-org'
  | 'py-launcher'
  | 'uv'
  | 'pyenv-win'
  | 'conda'
  | 'microsoft-store'
  | 'rustup'
  | 'chocolatey'
  | 'scoop'
  | 'winget'
  | 'other';

export type Phase = 'preview' | 'current' | 'active' | 'maintenance' | 'eol' | 'unknown';
// Per-toolchain display labels: node active = "Active LTS", python maintenance = "Security fixes only",
// dotnet maintenance = "Maintenance". The UI maps labels; Rust sends the generic phase.

export interface InstalledVersion {
  version: string; // "10.0.401", "3.12.10", "24.22.3"
  kind: 'sdk' | 'runtime' | 'interpreter' | 'toolchain'; // dotnet: sdk/runtime; rust: toolchain
  path: string;
  source: InstallSource;
  isDefault: boolean; // what runs with no project pin
  phase: Phase; // from lifecycle data; 'unknown' if none
  eolDate: string | null; // ISO date, null if unknown
  sizeBytes: number | null; // null if not measured yet (measure lazily)
}

export interface ReleaseLine {
  // for the timeline
  id: string; // "24", "10.0", "3.12", "stable"
  label: string; // "Node 24", ".NET 10", "Python 3.12"
  codename: string | null; // "Krypton", "LTS", "STS"
  phases: { phase: Phase; from: string; to: string | null }[];
  latest: string | null;
}

export interface ProjectPin {
  projectPath: string;
  file: string; // ".nvmrc", "global.json", ".python-version", "rust-toolchain.toml"
  spec: string;
  resolved: string | null; // installed version that satisfies it, null = not installed
}

export interface Issue {
  id: string; // stable id, e.g. "python.multiple-sources"
  severity: 'info' | 'warn' | 'error';
  toolchain: ToolchainId;
  title: string;
  detail: string;
  fix: string | null; // CLI command or a short instruction
}

export interface Toolchain {
  id: ToolchainId;
  name: string; // ".NET SDK"
  management: Management;
  manager: string | null; // "rustup" when delegated
  active: InstalledVersion | null; // what runs in the scan directory
  configuredDefault: string | null; // rigg's config.toml default (managed toolchains only), else null; differs from the isDefault entry until setup is done and nothing shadows it
  installed: InstalledVersion[];
  lines: ReleaseLine[]; // may be empty (no lifecycle source yet)
  pins: ProjectPin[]; // from the Projects scan; empty until M3
  issues: Issue[];
}

export interface ToolchainsReport {
  scanDir: string;
  toolchains: Toolchain[]; // always all 8 ids, in a fixed order; 'absent' ones included
  scannedMs: number;
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** Errors arrive as plain strings from Rust; normalise to an Error for callers. */
function toError(e: unknown): Error {
  if (e instanceof Error) return e;
  return new Error(typeof e === 'string' ? e : 'Unknown error');
}

export async function scanToolchains(): Promise<ToolchainsReport> {
  if (isTauri()) {
    try {
      return await invoke<ToolchainsReport>('scan_toolchains');
    } catch (e) {
      throw toError(e);
    }
  }
  await sleep(350);
  return applyFakeChanges(fixtureToolchains);
}
