import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { CHANGED_EVENT, JOB_EVENT, type JobRequest } from '../api/jobs';
import type { NeededInstall, Project, ProjectsReport } from '../api/projects';
import { renderWithJobs } from '../test/jobs';
import { makeSetup } from '../test/setupBuilders';
import { emitTauriEvent, invokeMock, listenerCount, resetTauriMocks, setTauri } from '../test/tauri';
import Projects from './Projects';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('../test/tauri')).eventMock);

const project = (name: string, over: Partial<Project> = {}): Project => ({
  toolchain: 'node',
  name,
  path: `C:\\code\\${name}`,
  status: 'ready',
  spec: '22',
  file: `C:\\code\\${name}\\.nvmrc`,
  version: '22.23.5',
  ...over,
});
const missing = (name: string, spec = '20') => project(name, { status: 'missing', spec, version: null });
const unset = (name: string) => project(name, { status: 'unset', spec: null, file: null, version: null });
const need = (spec: string, ...names: string[]): NeededInstall => ({
  spec,
  version: spec,
  projects: names.map((n) => `C:\\code\\${n}`),
});
const report = (over: Partial<ProjectsReport> = {}): ProjectsReport => ({
  folders: [{ path: 'C:\\code', found: true }],
  projects: [],
  installs: [],
  truncated: false,
  ...over,
});
const range = (n: number) => Array.from({ length: n }, (_, i) => i + 1);

let current: ProjectsReport;
let picked: string | null;
let jobs: number;

const calls = (cmd: string) => invokeMock.mock.calls.filter(([c]) => c === cmd);
const requests = () => calls('start_job').map(([, args]) => (args as { request: JobRequest }).request);
const emit = (e: object) => act(() => emitTauriEvent(JOB_EVENT, e));

beforeEach(() => {
  resetTauriMocks();
  setTauri(true);
  current = report();
  picked = 'C:\\work';
  jobs = 0;
  invokeMock.mockImplementation(async (cmd: string, args?: { path?: string }) => {
    if (cmd === 'projects_scan') return current;
    if (cmd === 'projects_add_folder') {
      if (picked === null) return null;
      current = { ...current, folders: [...current.folders, { path: picked, found: true }] };
      return { folders: current.folders.map((f) => f.path) };
    }
    if (cmd === 'projects_remove_folder') {
      current = { ...current, folders: current.folders.filter((f) => f.path !== args!.path) };
      return { folders: current.folders.map((f) => f.path) };
    }
    if (cmd === 'start_job') return { jobId: `job-${++jobs}` };
    return [];
  });
});

const open = async (setup = makeSetup({ state: 'ready' })) => {
  const view = renderWithJobs(<Projects />, setup);
  await waitFor(() => expect(screen.queryByRole('status', { name: /Looking/ })).not.toBeInTheDocument());
  await waitFor(() => expect(listenerCount(JOB_EVENT)).toBeGreaterThan(0));
  return view;
};
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const noButton = (name: string | RegExp) => expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
const region = (name: string | RegExp) => screen.getByRole('region', { name });
const rows = (within_: HTMLElement) => within(within_).queryAllByRole('listitem');
const threeMissing = () =>
  report({
    projects: [missing('alpha'), missing('beta', '18'), missing('gamma'), project('delta')],
    installs: [need('20.19.5', 'alpha', 'gamma'), need('18.20.8', 'beta')],
  });

describe('states', () => {
  it('shows it is looking while the scan runs', () => {
    invokeMock.mockImplementation(() => new Promise(() => {}));
    renderWithJobs(<Projects />);
    expect(screen.getByRole('status', { name: /Looking/ })).toBeInTheDocument();
  });

  it('a failed scan shows why, and Retry scans again', async () => {
    let n = 0;
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd !== 'projects_scan') return [];
      if (n++ === 0) throw 'The settings file is broken.';
      return current;
    });
    const user = userEvent.setup();
    await open();
    expect(screen.getByRole('alert')).toHaveTextContent('The settings file is broken.');
    await user.click(button('Retry'));
    expect(await screen.findByRole('button', { name: 'Folders' })).toBeInTheDocument();
  });

  it('with no folders offers Choose a folder, which opens the picker and scans', async () => {
    current = report({ folders: [] });
    const user = userEvent.setup();
    await open();
    noButton('Folders');
    await user.click(button('Choose a folder'));
    expect(calls('projects_add_folder')).toHaveLength(1);
    expect(await screen.findByRole('button', { name: 'Folders' })).toBeInTheDocument();
  });

  it('cancelling the picker changes nothing', async () => {
    current = report({ folders: [] });
    picked = null;
    const user = userEvent.setup();
    await open();
    await user.click(button('Choose a folder'));
    expect(calls('projects_scan')).toHaveLength(1);
    expect(button('Choose a folder')).toBeInTheDocument();
  });

  it('says why when a folder cannot be added', async () => {
    current = report({ folders: [] });
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'projects_add_folder') throw 'The settings file is read-only.';
      return cmd === 'projects_scan' ? current : [];
    });
    const user = userEvent.setup();
    await open();
    await user.click(button('Choose a folder'));
    expect(await screen.findByRole('alert')).toHaveTextContent('read-only');
  });

  it('folders without projects says so', async () => {
    await open();
    expect(screen.getByText(/No projects/)).toBeInTheDocument();
    expect(button('Folders')).toBeInTheDocument();
    noButton(/^Install/);
  });

  it('says when the scan stopped early', async () => {
    current = report({ truncated: true, projects: [project('a')] });
    await open();
    expect(screen.getByText(/stopped early/i)).toBeInTheDocument();
  });

  it('nothing missing means no install card', async () => {
    current = report({ projects: [project('a')] });
    await open();
    noButton(/^Install/);
    expect(region(/Ready 1/)).toBeInTheDocument();
  });
});

describe('the install card', () => {
  it.each([
    [1, 'Install', '1 project needs a Node.js'],
    [2, 'Install both', '2 projects need a Node.js'],
    [3, 'Install all', '3 projects need a Node.js'],
  ])('%s to install: the button says %s', async (n, label, heading) => {
    const names = range(n).map((i) => `p${i}`);
    current = report({
      projects: names.map((name, i) => missing(name, String(16 + i * 2))),
      installs: names.map((name, i) => need(`${16 + i * 2}.0.0`, name)),
    });
    await open();
    expect(button(label)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: new RegExp(heading) })).toBeInTheDocument();
  });

  it('names the versions it installs and lists the projects that need them', async () => {
    current = threeMissing();
    await open();
    const card = region(/3 projects need/);
    expect(card).toHaveTextContent('Installs Node.js 20 and 18.');
    expect(rows(card)).toHaveLength(3);
    expect(rows(card)[1]).toHaveTextContent('Needs 18');
    expect(rows(card)[1]).toHaveTextContent('C:\\code\\beta');
  });

  it('shows five and then the rest', async () => {
    const names = range(8).map((i) => `p${i}`);
    current = report({ projects: names.map((n) => missing(n)), installs: [need('20.19.5', ...names)] });
    const user = userEvent.setup();
    await open();
    const card = region(/8 projects need/);
    expect(rows(card)).toHaveLength(5);
    await user.click(button('Show 3 more'));
    expect(rows(card)).toHaveLength(8);
  });

  it('starts one install job for each needed install, and shows progress instead of the button', async () => {
    current = threeMissing();
    const user = userEvent.setup();
    await open();
    await user.click(button('Install both'));
    expect(requests()).toEqual([
      { kind: 'install', toolchain: 'node', spec: '20.19.5' },
      { kind: 'install', toolchain: 'node', spec: '18.20.8' },
    ]);
    emit({ jobId: 'job-1', type: 'state', state: 'running' });
    emit({ jobId: 'job-1', type: 'progress', stage: 'download', done: 5, total: 10 });
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '5');
    noButton(/^Install/);
  });

  it('an install already running is not an error', async () => {
    current = threeMissing();
    const impl = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (cmd: string, args?: { request?: { spec: string } }) => {
      if (cmd === 'start_job' && args?.request?.spec === '20.19.5')
        throw { code: 'busy', message: 'Already queued.', hint: null };
      return impl(cmd, args);
    });
    const user = userEvent.setup();
    await open();
    await user.click(button('Install both'));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.queryByText(/Already/)).not.toBeInTheDocument();
    expect(requests()).toHaveLength(2);
  });

  it('a failure shows its reason, and Try again starts the installs again', async () => {
    current = report({ projects: [missing('alpha')], installs: [need('20.19.5', 'alpha')] });
    const user = userEvent.setup();
    await open();
    await user.click(button('Install'));
    emit({
      jobId: 'job-1',
      type: 'state',
      state: 'failed',
      error: { code: 'network', message: 'The download stopped.', hint: null },
    });
    expect(screen.getByRole('alert')).toHaveTextContent('The download stopped.');
    noButton('Install');
    await user.click(button('Try again'));
    expect(requests()).toHaveLength(2);
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('before the app is on PATH the button starts nothing', async () => {
    current = threeMissing();
    const user = userEvent.setup();
    await open(makeSetup({ state: 'not-set-up' }));
    expect(button('Install both')).toHaveAttribute('aria-disabled', 'true');
    await user.click(button('Install both'));
    expect(requests()).toEqual([]);
  });

  it('scans again when something changed', async () => {
    current = threeMissing();
    await open();
    current = report({ projects: [project('alpha')] });
    act(() => emitTauriEvent(CHANGED_EVENT, { toolchains: ['node'] }));
    await waitFor(() => expect(screen.queryByRole('button', { name: /^Install/ })).not.toBeInTheDocument());
    expect(calls('projects_scan')).toHaveLength(2);
  });

  it('Rescan scans again', async () => {
    const user = userEvent.setup();
    await open();
    await user.click(button('Rescan'));
    expect(calls('projects_scan')).toHaveLength(2);
  });
});

describe('the list', () => {
  const many = () =>
    report({
      projects: [
        missing('api-old'),
        ...range(17).map((i) => project(`web-${i}`)),
        unset('api-notes'),
        project('api-odd', { status: 'unclear', spec: 'file:../x', version: null }),
      ],
      installs: [need('20.19.5', 'api-old')],
    });

  it('shows ten ready projects and then the rest', async () => {
    current = many();
    const user = userEvent.setup();
    await open();
    const ready = region(/Ready 17/);
    expect(rows(ready)).toHaveLength(10);
    await user.click(button('Show 7 more'));
    expect(rows(ready)).toHaveLength(17);
  });

  it('search covers every group', async () => {
    current = many();
    const user = userEvent.setup();
    await open();
    const search = screen.getByRole('searchbox', { name: /Search/ });
    await user.type(search, 'API');
    const found = region(/3 found/);
    expect(rows(found)).toHaveLength(3);
    expect(found).toHaveTextContent('Needs 20');
    expect(found).toHaveTextContent('file:../x');
    await user.clear(search);
    await user.type(search, 'web-17');
    expect(rows(region(/1 found/))).toHaveLength(1);
    await user.type(search, 'zzz');
    expect(screen.getByText(/Nothing matches/)).toBeInTheDocument();
    await user.clear(search);
    expect(region(/Ready 17/)).toBeInTheDocument();
  });

  it('has no search box below eight projects', async () => {
    current = report({ projects: range(7).map((i) => project(`p${i}`)) });
    await open();
    expect(screen.queryByRole('searchbox')).not.toBeInTheDocument();
  });

  it('lists the projects without a clear version only when asked', async () => {
    current = report({
      projects: [unset('a'), unset('b'), project('c', { status: 'unclear', spec: 'file:../x', version: null })],
    });
    const user = userEvent.setup();
    await open();
    expect(screen.getByText(/3 projects don't say which version they need/)).toBeInTheDocument();
    expect(screen.queryByText('C:\\code\\a')).not.toBeInTheDocument();
    await user.click(button('Show them'));
    expect(screen.getByText('C:\\code\\a')).toBeInTheDocument();
    expect(screen.getByText(/file:\.\.\/x/)).toBeInTheDocument();
    await user.click(button('Hide them'));
    expect(screen.queryByText('C:\\code\\a')).not.toBeInTheDocument();
  });

  it('one project without a version is singular', async () => {
    current = report({ projects: [unset('a')] });
    await open();
    expect(screen.getByText(/1 project doesn't say which version it needs/)).toBeInTheDocument();
    expect(button('Show it')).toBeInTheDocument();
  });
});

describe('details', () => {
  const two = () => report({ projects: [project('alpha'), project('beta')] });

  it('opens under one row at a time, with what it needs and from which file', async () => {
    current = two();
    const user = userEvent.setup();
    await open();
    const alpha = button(/alpha/);
    expect(alpha).toHaveAttribute('aria-expanded', 'false');
    await user.click(alpha);
    expect(alpha).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('C:\\code\\alpha\\.nvmrc')).toBeInTheDocument();
    await user.click(button(/beta/));
    expect(alpha).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('C:\\code\\alpha\\.nvmrc')).not.toBeInTheDocument();
    await user.click(button(/beta/));
    noButton('Change version');
  });

  it('Change version pins the project folder', async () => {
    current = two();
    const user = userEvent.setup();
    await open();
    await user.click(button(/alpha/));
    await user.click(button('Change version'));
    const input = screen.getByRole('textbox', { name: /version/i });
    await user.clear(input);
    await user.type(input, ' 24 {Enter}');
    expect(requests()).toEqual([{ kind: 'pin-project', toolchain: 'node', dir: 'C:\\code\\alpha', spec: '24' }]);
    emit({
      jobId: 'job-1',
      type: 'state',
      state: 'succeeded',
      result: { kind: 'pin-project', file: 'C:\\code\\alpha\\.nvmrc', spec: '24', installed: false },
    });
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    expect(button('Change version')).toBeInTheDocument();
  });

  it('a version that cannot be set says why and keeps the form', async () => {
    current = two();
    const user = userEvent.setup();
    await open();
    await user.click(button(/alpha/));
    await user.click(button('Change version'));
    await user.clear(screen.getByRole('textbox'));
    noButtonEnabled('Save');
    await user.type(screen.getByRole('textbox'), 'nope');
    await user.click(button('Save'));
    emit({
      jobId: 'job-1',
      type: 'state',
      state: 'failed',
      error: { code: 'invalid-spec', message: 'That is not a version.', hint: null },
    });
    expect(screen.getByRole('alert')).toHaveTextContent('That is not a version.');
    expect(screen.getByRole('textbox')).toBeInTheDocument();
    await user.click(button('Cancel'));
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
  });
});

const noButtonEnabled = (name: string) => expect(button(name)).toBeDisabled();

describe('the folders dialog', () => {
  const dialog = () => screen.getByRole('dialog', { name: 'Folders' });

  it('lists folders, marks a missing one, adds and removes', async () => {
    current = report({
      folders: [
        { path: 'C:\\code', found: true },
        { path: 'D:\\gone', found: false },
      ],
    });
    const user = userEvent.setup();
    await open();
    await user.click(button('Folders'));
    expect(rows(dialog())).toHaveLength(2);
    expect(rows(dialog())[1]).toHaveTextContent('Not found');
    await user.click(within(dialog()).getByRole('button', { name: 'Add folder' }));
    await waitFor(() => expect(rows(dialog())).toHaveLength(3));
    await user.click(within(dialog()).getByRole('button', { name: 'Remove D:\\gone' }));
    await waitFor(() => expect(rows(dialog())).toHaveLength(2));
    expect(invokeMock).toHaveBeenCalledWith('projects_remove_folder', { path: 'D:\\gone' });
    await user.click(within(dialog()).getByRole('button', { name: 'Done' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('a cancelled picker adds nothing, and a failed remove says why', async () => {
    picked = null;
    const impl = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (cmd: string, args?: object) => {
      if (cmd === 'projects_remove_folder') throw 'Could not save the settings.';
      return impl(cmd, args);
    });
    const user = userEvent.setup();
    await open();
    await user.click(button('Folders'));
    await user.click(within(dialog()).getByRole('button', { name: 'Add folder' }));
    expect(rows(dialog())).toHaveLength(1);
    await user.click(within(dialog()).getByRole('button', { name: 'Remove C:\\code' }));
    expect(await within(dialog()).findByRole('alert')).toHaveTextContent('Could not save');
  });
});
