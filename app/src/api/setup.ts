import { invoke, isTauri } from '@tauri-apps/api/core';
import { getFakeSetup } from './fixtures/setup';
import type { InstallSource, ToolchainId } from './toolchains';

// Types mirror docs/api/setup.md exactly. Change the doc first.

export type SetupState =
  | 'not-set-up' // shims dir not on the user PATH
  | 'needs-repair' // on the user PATH, but a shim is missing or outdated
  | 'ready'; // on the user PATH and every shim up to date (may still be shadowed)

export type ShimAction = 'create' | 'update' | 'remove' | 'up-to-date';

export interface Shadow {
  toolchain: ToolchainId;
  dir: string;
  scope: 'machine' | 'user';
  source: InstallSource;
  fix: string;
  /** The same advice once the install is already copied into rigg (no "after adopting" clause). */
  fixAdopted: string;
}

export interface SetupStatus {
  state: SetupState;
  shimsDir: string;
  shimSource: string | null;
  shims: { name: string; action: ShimAction }[];
  userPath: {
    current: string;
    proposed: string;
    afterUndo: string;
    onUserPath: boolean;
    first: boolean;
  };
  inThisProcess: boolean;
  shadowedBy: Shadow[];
  configuredDefaults: Partial<Record<ToolchainId, string>>;
}

export interface SetupResult {
  status: SetupStatus;
  shimsWritten: string[];
  pathChanged: boolean;
  broadcast: boolean;
}

export type SetupErrorCode = 'stale-preview' | 'no-shim-source' | 'io';

export interface SetupError {
  code: SetupErrorCode;
  message: string;
  hint: string | null;
}

export type CheckStatus = 'ok' | 'warn' | 'fail';

export interface DoctorCheck {
  id: string;
  toolchain: ToolchainId | null;
  status: CheckStatus;
  message: string;
  fix: string | null;
}

export interface DoctorReport {
  checks: DoctorCheck[];
}

const CODES: SetupErrorCode[] = ['stale-preview', 'no-shim-source', 'io'];

/** Rust rejects with a SetupError-shaped object or a plain string; normalise either. */
export function asSetupError(e: unknown): SetupError {
  if (typeof e === 'object' && e !== null && 'message' in e) {
    const o = e as { code?: unknown; message: unknown; hint?: unknown };
    if (typeof o.message === 'string') {
      const code = CODES.includes(o.code as SetupErrorCode) ? (o.code as SetupErrorCode) : 'io';
      return { code, message: o.message, hint: typeof o.hint === 'string' ? o.hint : null };
    }
  }
  if (e instanceof Error) return { code: 'io', message: e.message, hint: null };
  return { code: 'io', message: typeof e === 'string' ? e : 'Unknown error', hint: null };
}

/** A failed setup command, carrying the structured error for the UI (`stale-preview` and friends). */
export class SetupCallError extends Error {
  readonly error: SetupError;
  constructor(error: SetupError) {
    super(error.message);
    this.error = error;
  }
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (e) {
    throw new SetupCallError(asSetupError(e));
  }
}

async function fake<T>(run: () => Promise<T>): Promise<T> {
  try {
    return await run();
  } catch (e) {
    throw e instanceof SetupCallError ? e : new SetupCallError(asSetupError(e));
  }
}

export async function getSetupStatus(): Promise<SetupStatus> {
  if (isTauri()) return call('setup_status');
  return fake(() => getFakeSetup().status());
}

/** Rejects with a `SetupCallError`; `stale-preview` means the registry PATH is not `expectedUserPath`. */
export async function applySetup(expectedUserPath: string): Promise<SetupResult> {
  if (isTauri()) return call('apply_setup', { expectedUserPath });
  return fake(() => getFakeSetup().apply(expectedUserPath));
}

export async function undoSetup(expectedUserPath: string): Promise<SetupResult> {
  if (isTauri()) return call('undo_setup', { expectedUserPath });
  return fake(() => getFakeSetup().undo(expectedUserPath));
}

/** Opens the Windows page where the user can uninstall a program. */
export async function openAppsSettings(): Promise<void> {
  if (isTauri()) return call('open_apps_settings');
  return fake(() => getFakeSetup().openAppsSettings());
}

/** Opens a toolchain's official download page in the browser. Rust knows the addresses. */
export async function openInstallPage(toolchain: ToolchainId): Promise<void> {
  if (isTauri()) return call('open_install_page', { toolchain });
  return fake(() => getFakeSetup().openInstallPage(toolchain));
}

export async function runDoctor(): Promise<DoctorReport> {
  if (isTauri()) return call('run_doctor');
  return fake(() => getFakeSetup().doctor());
}
