import { beforeEach, describe, expect, it, vi } from 'vitest';
import { emitTauriEvent, invokeMock, listenerCount, resetTauriMocks, setTauri } from '../test/tauri';
import { FakeJobRunner, resetFakeRunner } from './fakeJobs';
import { FakeUpdates, resetFakeUpdates } from './fixtures/updates';
import {
  checkForUpdates,
  downloadUpdate,
  getUpdateStatus,
  openReleaseNotes,
  restartToUpdate,
  setAutoUpdate,
  subscribeUpdates,
  type UpdateStatus,
} from './updates';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('../test/tauri')).eventMock);

beforeEach(() => {
  resetTauriMocks();
  resetFakeRunner(new FakeJobRunner({ scale: 0 }));
  resetFakeUpdates();
});

describe('in the app', () => {
  it('calls the commands and listens for rigg://update', async () => {
    setTauri(true);
    invokeMock.mockResolvedValue(null);
    await getUpdateStatus();
    await checkForUpdates();
    await downloadUpdate();
    await restartToUpdate();
    await setAutoUpdate(false);
    await openReleaseNotes();
    expect(invokeMock.mock.calls).toEqual([
      ['update_status'],
      ['update_check'],
      ['update_download'],
      ['update_restart'],
      ['update_set_auto', { auto: false }],
      ['open_release_notes'],
    ]);
    const seen = vi.fn();
    const off = await subscribeUpdates(seen);
    emitTauriEvent('rigg://update', { current: '0.1.0' });
    expect(seen).toHaveBeenCalledWith({ current: '0.1.0' });
    off();
    expect(listenerCount('rigg://update')).toBe(0);
  });
});

describe('the browser stand-in', () => {
  it.each(['off', 'idle', 'available', 'downloading', 'ready', 'failed'] as const)('?update=%s', async (kind) => {
    window.history.replaceState(null, '', `/?update=${kind}`);
    resetFakeUpdates();
    const s = await getUpdateStatus();
    window.history.replaceState(null, '', '/');
    expect(s.state.kind).toBe(kind);
  });

  it('checking then downloading reports every step', async () => {
    resetFakeUpdates(new FakeUpdates('available', 0));
    const seen: UpdateStatus['state']['kind'][] = [];
    await subscribeUpdates((s) => seen.push(s.state.kind));
    await downloadUpdate();
    await vi.waitFor(() => expect(seen.at(-1)).toBe('ready'));
    expect(seen).toContain('downloading');
  });

  it('a check ends up to date', async () => {
    resetFakeUpdates(new FakeUpdates('failed', 0));
    await checkForUpdates();
    await vi.waitFor(async () => expect((await getUpdateStatus()).state).toEqual({ kind: 'idle', checked: true }));
  });

  it('refuses to restart while a job runs, and restarts into the new version otherwise', async () => {
    resetFakeUpdates(new FakeUpdates('ready', 0));
    const runner = new FakeJobRunner({ scale: 1 });
    resetFakeRunner(runner);
    const { jobId } = runner.start({ kind: 'install', toolchain: 'node', spec: '22' });
    await expect(restartToUpdate()).rejects.toMatch(/job/);
    runner.cancel(jobId);
    await vi.waitFor(() => expect(runner.list()[0].state).toBe('cancelled'));
    await restartToUpdate();
    expect((await getUpdateStatus()).state.kind).toBe('idle');
  });

  it('remembers the switch', async () => {
    await setAutoUpdate(false);
    expect((await getUpdateStatus()).auto).toBe(false);
  });
});
