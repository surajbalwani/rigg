import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { CHANGED_EVENT, JOB_EVENT, type JobEvent, type JobResult, type Left } from '../../api/jobs';
import type { MoveScan } from '../../api/move';
import { JobsProvider } from '../../state/jobs';
import { MoveProvider, MOVE_SKIPPED_KEY } from '../../state/move';
import { SetupProvider } from '../../state/setup';
import { makeSetup } from '../../test/setupBuilders';
import { installerGroup, makeGroup, makeScan } from '../../test/move';
import { emitTauriEvent, invokeMock, listenerCount, resetTauriMocks, setTauri } from '../../test/tauri';
import MoveWindow from './MoveWindow';

vi.mock('@tauri-apps/api/core', async () => (await import('../../test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('../../test/tauri')).eventMock);

let scan: MoveScan;
let jobs = 0;
const onClose = vi.fn();
const onDone = vi.fn();
const NEEDS = makeScan({ needsPath: true, asksPermission: true });

beforeEach(() => {
  resetTauriMocks();
  setTauri(true);
  localStorage.clear();
  onClose.mockReset();
  onDone.mockReset();
  jobs = 0;
  scan = NEEDS;
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === 'move_scan') return scan;
    if (cmd === 'start_job') return { jobId: `job-${++jobs}` };
    if (cmd === 'setup_status') return makeSetup();
    if (cmd === 'apply_setup') return { status: makeSetup({ state: 'ready' }) };
    if (cmd === 'cancel_job') return { cancelled: true };
    return [];
  });
});

const mount = () =>
  render(
    <SetupProvider>
      <JobsProvider>
        <MoveProvider>
          <MoveWindow onClose={onClose} onDone={onDone} />
        </MoveProvider>
      </JobsProvider>
    </SetupProvider>,
  );

const title = (name: string) => screen.findByRole('heading', { level: 1, name });
const choice = () => title('You already have Node on this PC');
const button = (name: string) => screen.getByRole('button', { name });
const radio = (name: RegExp) => screen.getByRole('radio', { name });
const sent = (cmd: string) => invokeMock.mock.calls.filter(([c]) => c === cmd).map(([, a]) => a);

const emit = async (event: JobEvent) => {
  await waitFor(() => expect(listenerCount(JOB_EVENT)).toBeGreaterThan(0));
  act(() => emitTauriEvent(JOB_EVENT, event));
};
const succeed = (left: Left[] = [], mode: 'everything' | 'fresh' = 'everything') => {
  const result: JobResult = { kind: 'move', mode, versions: ['22.24.0'], tools: [], left };
  return emit({ jobId: `job-${jobs}`, type: 'state', state: 'succeeded', result });
};
const declined: Left = {
  group: 'node-installer|c:\\program files\\nodejs',
  name: 'Node.js',
  reason: 'declined',
  message: 'You said no to Windows.',
  step: { text: 'Uninstall Node.js in Windows Settings > Apps.', command: null, openApps: true },
  retry: true,
};

const move = async (user: ReturnType<typeof userEvent.setup>) => {
  await choice();
  await user.click(button('Move everything'));
  await waitFor(() => expect(jobs).toBe(1));
};

describe('the choice', () => {
  it('says what was found and offers three ways, the first chosen', async () => {
    mount();
    await choice();
    expect(screen.getByText(/Node 20 and 22 from nvm, with 2 global tools\./)).toBeInTheDocument();
    expect(screen.getByRole('group')).toContainElement(radio(/^Move everything/));
    expect(screen.getAllByRole('radio')).toHaveLength(3);
    expect(radio(/^Move everything/)).toBeChecked();
    expect(button('Move everything')).toBeInTheDocument();
    expect(button('Skip for now')).toBeInTheDocument();
  });

  it('the main button follows the choice', async () => {
    const user = userEvent.setup();
    mount();
    await choice();
    await user.click(radio(/^Start fresh/));
    expect(button('Start fresh')).toBeInTheDocument();
    await user.click(radio(/^Do it myself/));
    expect(button('Show the steps')).toBeInTheDocument();
  });

  it('warns about Windows and PATH only when true, and only when rigg would do it', async () => {
    const user = userEvent.setup();
    mount();
    await choice();
    expect(screen.getByText(/Windows will ask for your permission\./)).toBeInTheDocument();
    expect(screen.getByText(/rigg is also added to your PATH\./)).toBeInTheDocument();
    await user.click(radio(/^Do it myself/));
    expect(screen.queryByText(/added to your PATH/)).not.toBeInTheDocument();
    expect(screen.queryByText(/ask for your permission/)).not.toBeInTheDocument();
  });

  it('says neither when not true', async () => {
    scan = makeScan();
    mount();
    await choice();
    expect(screen.queryByText(/added to your PATH/)).not.toBeInTheDocument();
    expect(screen.queryByText(/ask for your permission/)).not.toBeInTheDocument();
  });

  it('Skip for now is remembered and closes', async () => {
    const user = userEvent.setup();
    mount();
    await choice();
    await user.click(button('Skip for now'));
    expect(localStorage.getItem(MOVE_SKIPPED_KEY)).toBe('1');
    expect(MOVE_SKIPPED_KEY).toBe('rigg.move.skipped');
    expect(onClose).toHaveBeenCalled();
    expect(sent('start_job')).toEqual([]);
  });

  it('moves with the id of the scan shown, even before rigg is on PATH', async () => {
    const user = userEvent.setup();
    mount();
    await move(user);
    expect(sent('start_job')).toEqual([
      { request: { kind: 'move', toolchain: 'node', mode: 'everything', scan: 'scan-1' } },
    ]);
  });

  it('Enter presses the main button, from the title or a radio', async () => {
    const user = userEvent.setup();
    mount();
    const h = await choice();
    await waitFor(() => expect(h).toHaveFocus());
    await user.click(radio(/^Start fresh/));
    await user.keyboard('{Enter}');
    expect(await title('This will be removed')).toHaveFocus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(sent('start_job')).toHaveLength(1));
  });
});

describe('start fresh', () => {
  const list = async (user: ReturnType<typeof userEvent.setup>) => {
    await choice();
    await user.click(radio(/^Start fresh/));
    await user.click(button('Start fresh'));
    await title('This will be removed');
  };

  it('lists everything by name first, and starts nothing yet', async () => {
    scan = makeScan({
      groups: [
        makeGroup(),
        installerGroup({ source: 'chocolatey', removal: 'manual', name: 'Chocolatey', wholeManager: false }),
      ],
      sharedTools: [{ name: 'serve', version: null }],
    });
    const user = userEvent.setup();
    mount();
    await list(user);
    const names = (label: string) =>
      within(screen.getByRole('list', { name: label }))
        .getAllByRole('listitem')
        .map((li) => li.textContent);
    expect(names('Versions')).toEqual(['Node 22.24.0', 'Node 20.19.5']);
    expect(names('Global tools')).toEqual(['cowsay', 'semver', 'serve']);
    expect(names('Programs')).toEqual(['nvm']);
    expect(names('You remove these yourself')).toEqual(["Chocolatey's Node"]);
    expect(sent('start_job')).toEqual([]);
  });

  it('Back returns to the choice', async () => {
    const user = userEvent.setup();
    mount();
    await list(user);
    await user.click(button('Back'));
    expect(await choice()).toHaveFocus();
  });

  it('Remove and start fresh starts the job', async () => {
    const user = userEvent.setup();
    mount();
    await list(user);
    await user.click(button('Remove and start fresh'));
    await waitFor(() =>
      expect(sent('start_job')).toEqual([
        { request: { kind: 'move', toolchain: 'node', mode: 'fresh', scan: 'scan-1' } },
      ]),
    );
    expect(await title('Starting fresh')).toBeInTheDocument();
  });
});

describe('progress', () => {
  const step = (over: Partial<Extract<JobEvent, { type: 'step' }>> = {}): JobEvent => ({
    jobId: 'job-1',
    type: 'step',
    step: 'copy',
    name: 'Node 22.24.0',
    index: 2,
    total: 4,
    canStop: true,
    ...over,
  });

  it('says what it is doing, fills a bar, and can be stopped', async () => {
    const user = userEvent.setup();
    mount();
    await move(user);
    expect(await title('Moving into rigg')).toHaveFocus();
    await emit(step());
    await emit({ jobId: 'job-1', type: 'progress', stage: 'copy', done: 50, total: 100 });
    expect(screen.getByRole('status')).toHaveTextContent('Copying Node 22.24.0');
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '38');
    await user.click(button('Stop'));
    expect(sent('cancel_job')).toEqual([{ jobId: 'job-1' }]);
    await emit({ jobId: 'job-1', type: 'state', state: 'cancelled' });
    await choice();
    expect(screen.getByRole('status')).toHaveTextContent('Stopped. Nothing was removed.');
  });

  it('has no Stop once removing started', async () => {
    const user = userEvent.setup();
    mount();
    await move(user);
    await emit(step({ step: 'remove', name: 'nvm', canStop: false }));
    expect(screen.getByRole('status')).toHaveTextContent('Removing nvm');
    expect(screen.queryByRole('button', { name: 'Stop' })).not.toBeInTheDocument();
  });
});

describe('how it ends', () => {
  it('nothing left: done', async () => {
    const user = userEvent.setup();
    mount();
    await move(user);
    await succeed();
    await waitFor(() => expect(onDone).toHaveBeenCalledTimes(1));
  });

  it('something left: one line each, the step, Try again and Finish later', async () => {
    scan = makeScan({ groups: [installerGroup()] });
    const user = userEvent.setup();
    mount();
    await move(user);
    await succeed([declined]);
    expect(await title('Almost done')).toHaveFocus();
    expect(screen.getByText('Node.js is still installed, so Windows will keep using it.')).toBeInTheDocument();
    await user.click(button('Open Windows Settings'));
    expect(sent('open_apps_settings')).toHaveLength(1);
    expect(onDone).not.toHaveBeenCalled();
    scan = makeScan({ id: 'scan-2', groups: [installerGroup()] });
    await user.click(button('Try again'));
    await waitFor(() => expect(sent('start_job')).toHaveLength(2));
    expect(sent('start_job')[1]).toEqual({
      request: { kind: 'move', toolchain: 'node', mode: 'everything', scan: 'scan-2' },
    });
  });

  it('Finish later is remembered; no Try again when it would not help', async () => {
    const user = userEvent.setup();
    mount();
    await move(user);
    await succeed([{ ...declined, reason: 'manual', message: 'Remove it yourself.', retry: false }]);
    await title('Almost done');
    expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument();
    await user.click(button('Finish later'));
    expect(localStorage.getItem(MOVE_SKIPPED_KEY)).toBe('1');
    expect(onClose).toHaveBeenCalled();
  });

  it('a failed job shows its message and that nothing was removed, and can be tried again', async () => {
    const user = userEvent.setup();
    mount();
    await move(user);
    await emit({
      jobId: 'job-1',
      type: 'state',
      state: 'failed',
      error: { code: 'io', message: 'The disk is full.', hint: 'Free some space.' },
    });
    await title("That didn't work");
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('The disk is full.');
    expect(alert).toHaveTextContent('Free some space.');
    expect(alert).toHaveTextContent('Nothing was removed.');
    await user.click(button('Try again'));
    await waitFor(() => expect(sent('start_job')).toHaveLength(2));
  });

  it('a stale scan goes back to the choice with the new list', async () => {
    const user = userEvent.setup();
    mount();
    await move(user);
    scan = makeScan({ id: 'scan-2', groups: [installerGroup()] });
    await emit({
      jobId: 'job-1',
      type: 'state',
      state: 'failed',
      error: { code: 'stale-preview', message: 'changed', hint: null },
    });
    await choice();
    expect(await screen.findByText(/Node 24 from the Node\.js installer\./)).toBeInTheDocument();
    expect(screen.getByRole('alert')).toHaveTextContent('What is on your PC changed. Have another look.');
  });

  it('closes when a change leaves nothing to move', async () => {
    mount();
    await choice();
    await waitFor(() => expect(listenerCount(CHANGED_EVENT)).toBeGreaterThan(1));
    scan = makeScan({ groups: [] });
    act(() => emitTauriEvent(CHANGED_EVENT, { toolchains: ['node'] }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });
});

describe('do it myself', () => {
  const steps = async (user: ReturnType<typeof userEvent.setup>) => {
    await choice();
    await user.click(radio(/^Do it myself/));
    await user.click(button('Show the steps'));
    await title('Do it yourself');
  };
  const items = () => within(screen.getByRole('list', { name: 'Steps' })).getAllByRole('listitem');

  it('shows numbered steps with copy buttons, starting no job', async () => {
    const user = userEvent.setup();
    mount();
    await steps(user);
    expect(items()).toHaveLength(5);
    await user.click(button('Copy: rigg install 22.24.0'));
    expect(await navigator.clipboard.readText()).toBe('rigg install 22.24.0');
    expect(sent('start_job')).toEqual([]);
  });

  it('adds rigg to PATH from its step', async () => {
    const user = userEvent.setup();
    mount();
    await steps(user);
    await user.click(await screen.findByRole('button', { name: 'Add to PATH' }));
    await waitFor(() => expect(sent('apply_setup')).toHaveLength(1));
  });

  it('ticks off on Check again and on focus, and ends with Open rigg', async () => {
    const user = userEvent.setup();
    mount();
    await steps(user);
    scan = makeScan({ rigg: { versions: ['22.24.0'], tools: [], default: null }, needsPath: true });
    await user.click(button('Check again'));
    await waitFor(() => expect(items()[1]).toHaveTextContent('Done'));
    expect(items()[2]).not.toHaveTextContent('Done');
    scan = makeScan({
      groups: [],
      rigg: { versions: ['22.24.0', '20.19.5'], tools: ['cowsay', 'semver'], default: null },
    });
    act(() => void window.dispatchEvent(new Event('focus')));
    await user.click(await screen.findByRole('button', { name: 'Open rigg' }));
    expect(onDone).toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('a check that fails says so, and a good one clears it', async () => {
    const user = userEvent.setup();
    mount();
    await steps(user);
    const answer = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'move_scan') throw { code: 'io', message: 'x', hint: null };
      return answer(cmd);
    });
    await user.click(button('Check again'));
    expect(await screen.findByRole('alert')).toHaveTextContent('That check did not work. Try again.');
    invokeMock.mockImplementation(answer);
    await user.click(button('Check again'));
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument());
  });

  it('is picked up after closing halfway, and Back returns to the choice', async () => {
    const user = userEvent.setup();
    const { unmount } = mount();
    await steps(user);
    unmount();
    mount();
    await title('Do it yourself');
    await user.click(button('Back'));
    await choice();
  });
});
