import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getFakeRunner } from './fakeJobs';
import type { ManualStep, MoveMode } from './move';
import type { ToolchainId } from './toolchains';

// Types mirror docs/api/actions.md exactly. Change the doc first.

/** The toolchains jobs can change so far. */
export type ActionToolchainId = Extract<ToolchainId, 'node'>;

export type JobRequest =
  | { kind: 'install'; toolchain: 'node'; spec: string }
  | { kind: 'uninstall'; toolchain: 'node'; version: string; force?: boolean }
  | { kind: 'set-default'; toolchain: 'node'; version: string }
  | { kind: 'pin-project'; toolchain: 'node'; dir: string; spec: string }
  | { kind: 'adopt'; toolchain: ActionToolchainId; path: string }
  // M2.6, docs/api/global-tools.md v3. `spec` null = latest; a copy passes the source's exact version.
  | { kind: 'global-install'; toolchain: 'node'; nodeVersion: string; package: string; spec: string | null }
  | { kind: 'global-update'; toolchain: 'node'; nodeVersion: string; package: string }
  | { kind: 'global-uninstall'; toolchain: 'node'; nodeVersion: string; package: string }
  // docs/api/move.md; `scan` is the id of the scan the user saw.
  | { kind: 'move'; toolchain: 'node'; mode: MoveMode; scan: string };

export type JobState = 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled';
export const isTerminal = (s: JobState): boolean => s === 'succeeded' || s === 'failed' || s === 'cancelled';

export type JobResult =
  | { kind: 'install'; version: string; path: string; alreadyInstalled: boolean; setAsDefault: boolean }
  | { kind: 'uninstall'; version: string; clearedDefault: boolean }
  | { kind: 'set-default'; version: string }
  | { kind: 'pin-project'; file: string; spec: string; installed: boolean }
  | { kind: 'adopt'; version: string; from: string; to: string; alreadyInstalled: boolean; setAsDefault: boolean } // see adopt.md
  | { kind: 'global-install' | 'global-update'; nodeVersion: string; package: string; version: string; bins: string[] }
  | { kind: 'global-uninstall'; nodeVersion: string; package: string; removedBins: string[] }
  | { kind: 'move'; mode: MoveMode; versions: string[]; tools: string[]; left: Left[] };

/** Something a move could not finish, and what to do about it. */
export interface Left {
  group: string | null;
  name: string;
  reason: 'declined' | 'in-use' | 'failed' | 'manual' | 'restart' | 'profile' | 'tool';
  message: string;
  step: ManualStep | null;
  retry: boolean;
}

export type MoveStep = 'install' | 'copy' | 'tools' | 'path' | 'remove';

export type JobErrorCode =
  | 'not-installed'
  | 'is-default'
  | 'no-match'
  | 'network'
  | 'signature'
  | 'checksum'
  | 'extract'
  | 'io'
  | 'cancelled'
  | 'unsupported'
  | 'busy'
  | 'invalid-spec'
  | 'invalid-path' // adopt.md
  | 'stale-preview'; // move.md

export interface JobError {
  code: JobErrorCode;
  message: string;
  hint: string | null;
}

export interface JobSummary {
  jobId: string;
  request: JobRequest;
  state: JobState;
  startedAt: string | null;
  finishedAt: string | null;
  result: JobResult | null;
  error: JobError | null;
}

export type Stage = 'index' | 'signature' | 'download' | 'verify' | 'extract' | 'copy' | 'npm' | 'finalize';

export type JobEvent =
  | { jobId: string; type: 'state'; state: JobState; result?: JobResult; error?: JobError } // result/error only on finished states
  | { jobId: string; type: 'stage'; stage: Stage }
  | { jobId: string; type: 'progress'; stage: 'download' | 'extract' | 'copy'; done: number; total: number | null }
  | { jobId: string; type: 'log'; level: 'info' | 'warn'; message: string }
  | {
      jobId: string;
      type: 'step';
      step: MoveStep;
      name: string;
      /** From 1. */
      index: number;
      total: number;
      canStop: boolean;
    };

export interface ChangedEvent {
  toolchains: ToolchainId[];
}

export interface ResolveResult {
  version: string | null;
  reason?: string;
}

export const JOB_EVENT = 'rigg://job';
export const CHANGED_EVENT = 'rigg://changed';

/** Rust rejects with a plain string, or with a JobError-shaped object; normalise either to a JobError. */
export function asJobError(e: unknown): JobError {
  if (typeof e === 'object' && e !== null && 'code' in e && 'message' in e) {
    const o = e as { code: unknown; message: unknown; hint?: unknown };
    if (typeof o.code === 'string' && typeof o.message === 'string') {
      return { code: o.code as JobErrorCode, message: o.message, hint: typeof o.hint === 'string' ? o.hint : null };
    }
  }
  if (e instanceof Error) return { code: 'io', message: e.message, hint: null };
  return { code: 'io', message: typeof e === 'string' ? e : 'Unknown error', hint: null };
}

/** A command failure that carries the structured error (e.g. `busy`) for the UI. */
export class JobStartError extends Error {
  readonly error: JobError;
  constructor(error: JobError) {
    super(error.message);
    this.error = error;
  }
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (e) {
    throw new JobStartError(asJobError(e));
  }
}

/** Rejects with a `JobStartError` (`busy`) when an identical request is already queued or running. */
export async function startJob(request: JobRequest): Promise<{ jobId: string }> {
  if (isTauri()) return call('start_job', { request });
  try {
    return getFakeRunner().start(request);
  } catch (e) {
    throw new JobStartError(asJobError(e));
  }
}

export async function cancelJob(jobId: string): Promise<{ cancelled: boolean }> {
  if (isTauri()) return call('cancel_job', { jobId });
  return getFakeRunner().cancel(jobId);
}

export async function listJobs(): Promise<JobSummary[]> {
  if (isTauri()) return call('list_jobs');
  return getFakeRunner().list();
}

export async function resolveSpec(toolchain: ToolchainId, spec: string): Promise<ResolveResult> {
  if (isTauri()) return call('resolve_spec', { toolchain, spec });
  return getFakeRunner().resolve(toolchain, spec);
}

export interface JobSubscriber {
  onJob: (e: JobEvent) => void;
  onChanged: (e: ChangedEvent) => void;
}

/** Subscribes to `rigg://job` and `rigg://changed`. Resolves to an unsubscribe function. */
export async function subscribeJobs(h: JobSubscriber): Promise<() => void> {
  if (isTauri()) {
    const offs = await Promise.all([
      listen<JobEvent>(JOB_EVENT, (e) => h.onJob(e.payload)),
      listen<ChangedEvent>(CHANGED_EVENT, (e) => h.onChanged(e.payload)),
    ]);
    return () => offs.forEach((off) => off());
  }
  return getFakeRunner().subscribe(h);
}
