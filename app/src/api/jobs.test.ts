import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  JobStartError,
  asJobError,
  cancelJob,
  isTerminal,
  listJobs,
  resolveSpec,
  startJob,
  subscribeJobs,
  type JobEvent,
} from './jobs';
import { FakeJobRunner, resetFakeRunner } from './fakeJobs';
import { emitTauriEvent, invokeMock, listenerCount, resetTauriMocks, setTauri } from '../test/tauri';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('../test/tauri')).eventMock);

beforeEach(() => {
  resetTauriMocks();
  resetFakeRunner(new FakeJobRunner({ scale: 0 }));
});

describe('asJobError', () => {
  it('keeps a JobError-shaped object', () => {
    expect(asJobError({ code: 'busy', message: 'm', hint: 'h' })).toEqual({ code: 'busy', message: 'm', hint: 'h' });
    expect(asJobError({ code: 'busy', message: 'm' })).toEqual({ code: 'busy', message: 'm', hint: null });
  });
  it('wraps strings, Errors and anything else as io', () => {
    expect(asJobError('boom')).toEqual({ code: 'io', message: 'boom', hint: null });
    expect(asJobError(new Error('bad'))).toEqual({ code: 'io', message: 'bad', hint: null });
    expect(asJobError(42)).toEqual({ code: 'io', message: 'Unknown error', hint: null });
    expect(asJobError({ code: 1, message: 'x' })).toEqual({ code: 'io', message: 'Unknown error', hint: null });
    expect(asJobError(null)).toMatchObject({ code: 'io' });
  });
});

describe('isTerminal', () => {
  it.each([
    ['queued', false],
    ['running', false],
    ['succeeded', true],
    ['failed', true],
    ['cancelled', true],
  ] as const)('%s -> %s', (state, expected) => expect(isTerminal(state)).toBe(expected));
});

describe('inside Tauri', () => {
  beforeEach(() => setTauri(true));

  it('start_job passes the request', async () => {
    invokeMock.mockResolvedValue({ jobId: 'j1' });
    const req = { kind: 'install', toolchain: 'node', spec: 'lts/*' } as const;
    await expect(startJob(req)).resolves.toEqual({ jobId: 'j1' });
    expect(invokeMock).toHaveBeenCalledWith('start_job', { request: req });
  });

  it('cancel_job, list_jobs and resolve_spec use their commands', async () => {
    invokeMock
      .mockResolvedValueOnce({ cancelled: true })
      .mockResolvedValueOnce([])
      .mockResolvedValueOnce({ version: '24.22.3' });
    await expect(cancelJob('j1')).resolves.toEqual({ cancelled: true });
    await expect(listJobs()).resolves.toEqual([]);
    await expect(resolveSpec('node', '24')).resolves.toEqual({ version: '24.22.3' });
    expect(invokeMock.mock.calls).toEqual([
      ['cancel_job', { jobId: 'j1' }],
      ['list_jobs', undefined],
      ['resolve_spec', { toolchain: 'node', spec: '24' }],
    ]);
  });

  it('a rejected command becomes a JobStartError carrying the structured error', async () => {
    invokeMock.mockRejectedValue({ code: 'busy', message: 'already installing', hint: null });
    const err = await startJob({ kind: 'install', toolchain: 'node', spec: '22' }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(JobStartError);
    expect((err as JobStartError).error.code).toBe('busy');
    expect((err as JobStartError).message).toBe('already installing');
    invokeMock.mockRejectedValue('plain string');
    await expect(listJobs()).rejects.toMatchObject({ error: { code: 'io', message: 'plain string' } });
  });

  it('subscribes to both events, delivers payloads and unsubscribes both', async () => {
    const jobs: JobEvent[] = [];
    const changed: unknown[] = [];
    const off = await subscribeJobs({ onJob: (e) => jobs.push(e), onChanged: (e) => changed.push(e) });
    expect(listenerCount('rigg://job')).toBe(1);
    expect(listenerCount('rigg://changed')).toBe(1);
    emitTauriEvent('rigg://job', { jobId: 'j', type: 'state', state: 'running' });
    emitTauriEvent('rigg://changed', { toolchains: ['node'] });
    expect(jobs).toEqual([{ jobId: 'j', type: 'state', state: 'running' }]);
    expect(changed).toEqual([{ toolchains: ['node'] }]);
    off();
    expect(listenerCount('rigg://job')).toBe(0);
    expect(listenerCount('rigg://changed')).toBe(0);
  });
});

describe('in a browser', () => {
  it('runs against the fake runner', async () => {
    const { jobId } = await startJob({ kind: 'install', toolchain: 'node', spec: '22' });
    expect(jobId).toMatch(/^job-\d+$/);
    expect((await listJobs()).map((j) => j.jobId)).toEqual([jobId]);
    expect(await resolveSpec('node', 'lts/*')).toEqual({ version: '24.22.3' });
    const seen: string[] = [];
    const off = await subscribeJobs({ onJob: (e) => seen.push(e.type), onChanged: () => {} });
    off();
    expect(await cancelJob(jobId)).toEqual({ cancelled: true });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});
