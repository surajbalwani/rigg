import { beforeEach, describe, expect, it, vi } from 'vitest';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';
import { FakeJobRunner, resetFakeRunner } from './fakeJobs';
import { FakeProjects, resetFakeProjects } from './fixtures/projects';
import { addProjectFolder, removeProjectFolder, scanProjects } from './projects';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

let runner: FakeJobRunner;
beforeEach(() => {
  resetTauriMocks();
  runner = new FakeJobRunner({ scale: 0 });
  resetFakeRunner(runner);
  resetFakeProjects();
});

const count = async (status: string) => (await scanProjects()).projects.filter((p) => p.status === status).length;
const finished = () => vi.waitFor(() => expect(runner.list().every((j) => j.state === 'succeeded')).toBe(true));

describe('in the app', () => {
  it('calls the three commands', async () => {
    setTauri(true);
    invokeMock.mockResolvedValue(null);
    await scanProjects();
    await addProjectFolder();
    await removeProjectFolder('C:\\code');
    expect(invokeMock.mock.calls).toEqual([
      ['projects_scan'],
      ['projects_add_folder'],
      ['projects_remove_folder', { path: 'C:\\code' }],
    ]);
  });
});

describe('the browser stand-in', () => {
  it('has 3 missing, 9 ready and 4 unset projects by default, sorted by name', async () => {
    expect([await count('missing'), await count('ready'), await count('unset')]).toEqual([3, 9, 4]);
    const names = (await scanProjects()).projects.map((p) => p.name);
    expect(names).toEqual([...names].sort((a, b) => a.localeCompare(b)));
  });

  it.each([
    ['none', 0, 0],
    ['empty', 1, 0],
    ['ready', 1, 16],
    ['many', 1, 100],
  ] as const)('?projects=%s', async (mode, folders, projects) => {
    window.history.replaceState(null, '', `/?projects=${mode}`);
    resetFakeProjects();
    const r = await scanProjects();
    window.history.replaceState(null, '', '/');
    expect([r.folders.length, r.projects.length]).toEqual([folders, projects]);
    if (mode === 'ready') expect(r.installs).toEqual([]);
  });

  it('adds and removes a folder; with none there are no projects', async () => {
    resetFakeProjects(new FakeProjects('none'));
    const added = await addProjectFolder();
    expect(added!.folders).toHaveLength(1);
    expect((await scanProjects()).projects.length).toBeGreaterThan(0);
    await removeProjectFolder(added!.folders[0]);
    expect((await scanProjects()).projects).toEqual([]);
  });

  it('installing what is needed makes those projects ready', async () => {
    const { installs } = await scanProjects();
    expect(installs).toHaveLength(2);
    for (const i of installs) runner.start({ kind: 'install', toolchain: 'node', spec: i.spec });
    await finished();
    expect(await count('missing')).toBe(0);
    expect((await scanProjects()).installs).toEqual([]);
  });

  it('pinning a project changes what it needs', async () => {
    const p = (await scanProjects()).projects.find((x) => x.status === 'missing')!;
    runner.start({ kind: 'pin-project', toolchain: 'node', dir: p.path, spec: '24' });
    await finished();
    const after = (await scanProjects()).projects.find((x) => x.path === p.path)!;
    expect(after).toMatchObject({ status: 'ready', spec: '24', version: '24.22.3' });
  });

  it('pinning something that is not a version fails', async () => {
    runner.start({ kind: 'pin-project', toolchain: 'node', dir: 'C:\\code\\x', spec: 'nope' });
    await vi.waitFor(() => expect(runner.list()[0].state).toBe('failed'));
    expect(runner.list()[0].error?.code).toBe('invalid-spec');
  });
});
