import { invoke, isTauri } from '@tauri-apps/api/core';
import { getFakeMove } from './fixtures/move';
import { SetupCallError, asSetupError } from './setup';
import type { InstallSource, ToolchainId } from './toolchains';

// Types mirror docs/api/move.md exactly. Change the doc first.

export interface Tool {
  name: string;
  version: string | null;
}

export interface ManualStep {
  text: string;
  command: string | null;
  /** Show a button for `open_apps_settings`. */
  openApps: boolean;
}

export interface MoveGroup {
  id: string;
  toolchain: ToolchainId;
  source: InstallSource;
  name: string;
  root: string;
  versions: { version: string; dir: string; active: boolean }[];
  tools: Tool[];
  wholeManager: boolean;
  removal: 'auto' | 'manual';
  step: ManualStep;
}

export interface MoveScan {
  id: string;
  groups: MoveGroup[];
  sharedTools: Tool[];
  sharedDir: string | null;
  needsPath: boolean;
  asksPermission: boolean;
  rigg: { versions: string[]; tools: string[]; default: string | null };
}

export type MoveMode = 'everything' | 'fresh';

/** Read-only. Rejects with a `SetupCallError`. */
export async function getMoveScan(): Promise<MoveScan> {
  try {
    return await (isTauri() ? invoke<MoveScan>('move_scan') : getFakeMove().scan());
  } catch (e) {
    throw new SetupCallError(asSetupError(e));
  }
}
