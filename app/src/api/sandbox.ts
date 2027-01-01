import { invoke, isTauri } from '@tauri-apps/api/core';
import { getFakeSandbox } from './fixtures/sandbox';

// Types mirror docs/api/sandbox.md exactly. Change the doc first.

export type SandboxKind = 'node-installer' | 'nvm-windows';

export interface Failures {
  copy: boolean;
  permission: boolean;
  offline: boolean;
}

export interface SandboxStatus {
  active: boolean;
  root: string | null;
  installs: { kind: SandboxKind; version: string; dir: string; globals: string[] }[];
  failures: Failures;
}

export type SandboxErrorCode = 'not-active' | 'busy' | 'offline' | 'io';

export interface SandboxError {
  code: SandboxErrorCode;
  message: string;
  hint: string | null;
}

const CODES: SandboxErrorCode[] = ['not-active', 'busy', 'offline', 'io'];

export class SandboxCallError extends Error {
  readonly error: SandboxError;
  constructor(error: SandboxError) {
    super(error.message);
    this.error = error;
  }
}

function asSandboxError(e: unknown): SandboxError {
  if (typeof e === 'object' && e !== null && 'message' in e && typeof e.message === 'string') {
    const o = e as { code?: unknown; message: string; hint?: unknown };
    const code = CODES.includes(o.code as SandboxErrorCode) ? (o.code as SandboxErrorCode) : 'io';
    return { code, message: o.message, hint: typeof o.hint === 'string' ? o.hint : null };
  }
  return { code: 'io', message: typeof e === 'string' ? e : 'Unknown error', hint: null };
}

async function call(command: string, args?: Record<string, unknown>): Promise<SandboxStatus> {
  try {
    return await invoke<SandboxStatus>(command, args);
  } catch (e) {
    throw new SandboxCallError(asSandboxError(e));
  }
}

export async function getSandboxStatus(): Promise<SandboxStatus> {
  if (isTauri()) return call('sandbox_status');
  return getFakeSandbox().status();
}

export async function sandboxReset(): Promise<SandboxStatus> {
  if (isTauri()) return call('sandbox_reset');
  return getFakeSandbox().reset();
}

export async function sandboxAdd(kind: SandboxKind, version: string, globals: boolean): Promise<SandboxStatus> {
  if (isTauri()) return call('sandbox_add', { kind, version, globals });
  return getFakeSandbox().add(kind, version, globals);
}

export async function sandboxFail(failures: Failures): Promise<SandboxStatus> {
  if (isTauri()) return call('sandbox_fail', { failures });
  return getFakeSandbox().fail(failures);
}
