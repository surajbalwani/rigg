import { invoke, isTauri } from '@tauri-apps/api/core';
import { getFakeRunner } from './fakeJobs';
import { JobStartError, asJobError } from './jobs';

// Types mirror docs/api/adopt.md exactly. Change the doc first.

export interface AdoptPlan {
  version: string; // "26.13.1", from running the source node.exe --version
  from: string; // the canonical source dir
  to: string; // <home>\versions\node\<version>
  bytes: number; // total size of the files to copy
  files: number;
  alreadyInstalled: boolean; // rigg already has that version: adopting is a no-op
  willSetDefault: boolean; // no global default yet: the adopted version becomes it
  warnings: string[];
}

/**
 * Read-only preview of adopting the Node.js in `path` (its folder or its node.exe). Rejects with a
 * `JobStartError` carrying `{ code, message, hint }` on a refusal (`invalid-path`, `io`).
 */
export async function adoptPreview(toolchain: 'node', path: string): Promise<AdoptPlan> {
  try {
    if (isTauri()) return await invoke<AdoptPlan>('adopt_preview', { toolchain, path });
    return getFakeRunner().adoptPlan(toolchain, path);
  } catch (e) {
    throw e instanceof JobStartError ? e : new JobStartError(asJobError(e));
  }
}
