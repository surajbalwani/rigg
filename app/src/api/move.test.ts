import { beforeEach, describe, expect, it, vi } from 'vitest';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';
import { FakeJobRunner } from './fakeJobs';
import { isTerminal, type JobEvent } from './jobs';
import { FakeMove, resetFakeMove, type MoveCase } from './fixtures/move';
import { savePc } from './fixtures/sandbox';
import { FakeSetup, resetFakeSetup } from './fixtures/setup';
import { getMoveScan } from './move';
import { SetupCallError } from './setup';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

beforeEach(() => {
  resetTauriMocks();
  sessionStorage.clear();
  window.history.replaceState(null, '', '/');
  resetFakeSetup(new FakeSetup({ scale: 0 }));
  resetFakeMove(null);
});

describe('getMoveScan', () => {
  it('asks move_scan inside Tauri, with no arguments', async () => {
    setTauri(true);
    invokeMock.mockResolvedValue({ id: 'x', groups: [] });
    await expect(getMoveScan()).resolves.toMatchObject({ id: 'x' });
    expect(invokeMock).toHaveBeenCalledWith('move_scan');
  });

  it('carries a structured error', async () => {
    setTauri(true);
    invokeMock.mockRejectedValue({ code: 'io', message: 'nope', hint: null });
    await expect(getMoveScan()).rejects.toBeInstanceOf(SetupCallError);
  });
});

describe('browser fixtures', () => {
  it.each<[MoveCase, string[]]>([
    ['nvm', ['nvm']],
    ['installer', ['the Node.js installer']],
    ['both', ['nvm', 'the Node.js installer']],
    ['declined', ['the Node.js installer']],
    ['copy-failed', ['nvm']],
    ['none', []],
  ])('%s', async (name, groups) => {
    resetFakeMove(new FakeMove(name, 0));
    const scan = await getMoveScan();
    expect(scan.groups.map((g) => g.name)).toEqual(groups);
  });

  it('nvm has two versions and needs PATH', async () => {
    resetFakeMove(new FakeMove('nvm', 0));
    const scan = await getMoveScan();
    expect(scan.groups[0].versions).toHaveLength(2);
    expect(scan.needsPath).toBe(true);
  });

  it('?move= picks the case', async () => {
    window.history.replaceState(null, '', '/?move=none');
    expect((await getMoveScan()).groups).toEqual([]);
  });

  it('in developer mode it is the situation that was started', async () => {
    window.history.replaceState(null, '', '/?dev=1');
    savePc({
      installs: [{ kind: 'node-installer', version: '24', dir: 'C:\\dev\\nodejs', globals: ['cowsay'] }],
      onPath: true,
    });
    resetFakeSetup(null); // built from the pretend PC, as in the browser
    const scan = await getMoveScan();
    expect(scan.groups.map((g) => g.source)).toEqual(['node-installer']);
    expect(scan.needsPath).toBe(false);
    expect(scan.sharedTools.map((t) => t.name)).toEqual(['cowsay']);
  });

  it('and a brand new PC has nothing', async () => {
    window.history.replaceState(null, '', '/?dev=1');
    savePc({ installs: [], onPath: true });
    expect((await getMoveScan()).groups).toEqual([]);
  });
});

describe('the fake move job', () => {
  const run = async (name: MoveCase, mode: 'everything' | 'fresh', stale = false) => {
    resetFakeMove(new FakeMove(name, 0));
    const runner = new FakeJobRunner({ scale: 0 });
    const scan = await getMoveScan();
    const events: JobEvent[] = [];
    await new Promise<void>((done) => {
      runner.subscribe({
        onJob: (e) => {
          events.push(e);
          if (e.type === 'state' && isTerminal(e.state)) done();
        },
        onChanged: () => {},
      });
      runner.start({ kind: 'move', toolchain: 'node', mode, scan: stale ? 'old' : scan.id });
    });
    return { job: runner.list()[0], events, after: await getMoveScan() };
  };

  it('moves everything, step by step, and leaves nothing to move', async () => {
    const { job, events, after } = await run('nvm', 'everything');
    expect(job.result).toMatchObject({ kind: 'move', versions: ['22.24.0', '20.19.5'], left: [] });
    const steps = events.flatMap((e) => (e.type === 'step' ? [[e.step, e.canStop]] : []));
    expect(steps).toEqual([
      ['copy', true],
      ['copy', true],
      ['tools', true],
      ['path', true],
      ['remove', false],
    ]);
    expect(after.groups).toEqual([]);
    expect(after.needsPath).toBe(false);
  });

  it('starting fresh brings nothing along', async () => {
    const { job, after } = await run('both', 'fresh');
    expect(job.result).toMatchObject({ mode: 'fresh', versions: ['26.13.1'], tools: [], left: [] });
    expect(after.groups).toEqual([]);
  });

  it('a declined permission leaves Node.js, to be tried again', async () => {
    const { job, after } = await run('declined', 'everything');
    expect(job.result).toMatchObject({ left: [{ reason: 'declined', retry: true }] });
    expect(after.groups).toHaveLength(1);
  });

  it('a failed copy fails the job and removes nothing', async () => {
    const { job, after } = await run('copy-failed', 'everything');
    expect(job.state).toBe('failed');
    expect(after.groups).toHaveLength(1);
  });

  it('refuses a scan that is no longer true', async () => {
    const { job, after } = await run('nvm', 'everything', true);
    expect(job.error?.code).toBe('stale-preview');
    expect(after.groups).toHaveLength(1);
  });
});
