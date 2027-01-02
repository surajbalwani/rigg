import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import { fixtureToolchains } from './api/fixtures/toolchains';
import { FakeJobRunner, resetFakeRunner } from './api/fakeJobs';
import { FakeMove, resetFakeMove } from './api/fixtures/move';
import { FakeSandbox, resetFakeSandbox } from './api/fixtures/sandbox';
import { FakeSetup, resetFakeSetup } from './api/fixtures/setup';
import { resetFakeUpdates } from './api/fixtures/updates';
import { MOVE_SKIPPED_KEY } from './state/move';
import { JOB_EVENT } from './api/jobs';
import { makeReport, makeTool } from './test/builders';
import { makeScan } from './test/move';
import { makeReport as makeToolchainsReport } from './test/toolchains';
import { emitTauriEvent, invokeMock, listenerCount, resetTauriMocks, setTauri } from './test/tauri';

vi.mock('@tauri-apps/api/core', async () => (await import('./test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('./test/tauri')).eventMock);
vi.mock('@tauri-apps/api/window', async () => (await import('./test/tauri')).windowMock);

beforeEach(() => {
  resetTauriMocks();
  localStorage.clear();
  localStorage.setItem(MOVE_SKIPPED_KEY, '1'); // most tests are not about the window on start
  resetFakeMove(new FakeMove('nvm', 0));
  resetFakeRunner(new FakeJobRunner({ scale: 0 }));
  resetFakeSetup(new FakeSetup({ scale: 0 }));
});

const nav = (name: string) => within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name });
const toolchainCards = async () =>
  within(await screen.findByRole('list', { name: 'Toolchains' })).getAllByRole('listitem');

/** Renders the app and waits until the scan for installs is over. */
const open = async () => {
  const view = render(<App />);
  await screen.findByRole('navigation', { name: 'Primary' });
  return view;
};

describe('App', () => {
  it('starts on Home and shows the toolchain cards from the browser fixture', async () => {
    await open();
    expect(nav('Home')).toHaveAttribute('aria-current', 'page');
    expect(await screen.findByRole('heading', { level: 1, name: 'Your tools' })).toBeInTheDocument();
    expect(await toolchainCards()).toHaveLength(4);
  });

  it('shows loading skeletons first', async () => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'scan_toolchains' ? new Promise(() => {}) : Promise.resolve(cmd === 'move_scan' ? { groups: [] } : []),
    );
    await open();
    expect(screen.getByRole('status', { name: 'Scanning your toolchains' })).toBeInTheDocument();
  });

  it('navigating to Projects shows the real page (browser fixtures)', async () => {
    const user = userEvent.setup();
    await open();
    await user.click(nav('Projects'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Projects' })).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Install both' })).toBeInTheDocument();
    expect(nav('Projects')).toHaveAttribute('aria-current', 'page');
    expect(nav('Home')).not.toHaveAttribute('aria-current');
  });

  it('a downloaded update shows in the sidebar, and Settings has an Updates section', async () => {
    window.history.replaceState(null, '', '/?update=ready');
    resetFakeUpdates();
    const user = userEvent.setup();
    await open();
    expect(await screen.findByText(/is ready/)).toBeInTheDocument();
    await user.click(nav('Settings'));
    expect(await screen.findByRole('region', { name: 'Updates' })).toBeInTheDocument();
    window.history.replaceState(null, '', '/');
    resetFakeUpdates();
  });

  it('Doctor and Settings are real pages', async () => {
    const user = userEvent.setup();
    await open();
    await user.click(nav('Doctor'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Doctor' })).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: 'rigg' })).toBeInTheDocument();
    await user.click(nav('Settings'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: 'Setup' })).toBeInTheDocument();
  });

  it('navigating to Toolchains shows the real page with the rail and the first toolchain', async () => {
    const user = userEvent.setup();
    await open();
    await user.click(nav('Toolchains'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Node.js' }, { timeout: 3000 })).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Your toolchains' })).toBeInTheDocument();
    expect(nav('Toolchains')).toHaveAttribute('aria-current', 'page');
  });

  it('clicking a Home card opens that toolchain on the Toolchains page', async () => {
    const user = userEvent.setup();
    await open();
    const cards = await toolchainCards();
    await user.click(within(cards[2]).getByRole('button'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Python' })).toBeInTheDocument();
    expect(nav('Toolchains')).toHaveAttribute('aria-current', 'page');
  });

  it('the scan is shared: going Home -> Toolchains -> Home does not rescan', async () => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'scan_toolchains' ? Promise.resolve(fixtureToolchains) : Promise.resolve(null),
    );
    const user = userEvent.setup();
    await open();
    await toolchainCards();
    await user.click(nav('Toolchains'));
    await screen.findByRole('navigation', { name: 'Your toolchains' });
    await user.click(nav('Home'));
    await toolchainCards();
    expect(invokeMock.mock.calls.filter(([c]) => c === 'scan_toolchains')).toHaveLength(1);
  });

  it('Rescan on Home scans again', async () => {
    setTauri(true);
    invokeMock.mockImplementation(() => Promise.resolve(fixtureToolchains));
    const user = userEvent.setup();
    await open();
    await toolchainCards();
    await user.click(screen.getByRole('button', { name: 'Rescan' }));
    expect(invokeMock.mock.calls.filter(([c]) => c === 'scan_toolchains')).toHaveLength(2);
  });

  it('navigating to Global tools shows the real page (browser fixtures)', async () => {
    const user = userEvent.setup();
    await open();
    await user.click(nav('Global tools'));
    expect(await screen.findByRole('heading', { level: 1, name: /What.s on your PATH/ })).toBeInTheDocument();
    expect(await screen.findByText('Angular CLI', {}, { timeout: 3000 })).toBeInTheDocument();
  });

  it('switching away from Global tools and back works', async () => {
    const user = userEvent.setup();
    await open();
    await user.click(nav('Global tools'));
    await screen.findByRole('heading', { level: 1, name: /What.s on your PATH/ });
    await user.click(nav('Settings'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 1, name: /What.s on your PATH/ })).not.toBeInTheDocument();
  });

  it('the sidebar Active here card lists the active version of each present toolchain', async () => {
    await open();
    const card = await screen.findByRole('region', { name: 'Active here' });
    await within(card).findByText('24.22.3');
    expect(
      within(card)
        .getAllByRole('listitem')
        .map((li) => li.textContent),
    ).toEqual(['Node.js24.22.3', '.NET SDK10.0.401', 'Python3.12.10', 'Rust1.100.0']);
    expect(screen.queryByText('Active runtime')).not.toBeInTheDocument();
  });

  it('inside Tauri it scans through scan_toolchains and shows an empty PC as the empty state', async () => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'scan_toolchains' ? Promise.resolve(makeToolchainsReport()) : Promise.resolve(null),
    );
    await open();
    expect(await screen.findByRole('heading', { name: "It's quiet in here" })).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('scan_toolchains');
  });

  it('a failed scan shows the error and Retry recovers', async () => {
    setTauri(true);
    let scans = 0;
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'scan_toolchains' && scans++ === 0
        ? Promise.reject('detector crashed')
        : Promise.resolve(cmd === 'list_jobs' ? [] : fixtureToolchains),
    );
    const user = userEvent.setup();
    await open();
    expect(await screen.findByRole('alert')).toHaveTextContent('detector crashed');
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await toolchainCards()).toHaveLength(4);
  });

  it('Open Doctor on Home navigates to the Doctor page', async () => {
    const user = userEvent.setup();
    await open();
    await toolchainCards();
    await user.click(screen.getByRole('button', { name: 'Open Doctor' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Doctor' })).toBeInTheDocument();
    expect(nav('Doctor')).toHaveAttribute('aria-current', 'page');
  });

  it('the Doctor banner on Global tools navigates to the Doctor page', async () => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'scan_toolchains') return Promise.resolve(fixtureToolchains);
      if (cmd === 'scan_global_tools')
        return Promise.resolve(makeReport([makeTool({ shadowed: ['C:\\other\\tsc.exe'] })]));
      return Promise.resolve({ updates: [], checkedMs: 1 });
    });
    const user = userEvent.setup();
    await open();
    await user.click(nav('Global tools'));
    await user.click(await screen.findByRole('button', { name: 'Open Doctor' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Doctor' })).toBeInTheDocument();
    expect(nav('Doctor')).toHaveAttribute('aria-current', 'page');
  });

  it('does not set state after unmount when the scan resolves late', async () => {
    setTauri(true);
    let resolve!: (v: unknown) => void;
    invokeMock.mockReturnValue(new Promise((r) => (resolve = r)));
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const { unmount } = render(<App />);
    unmount();
    resolve(fixtureToolchains);
    await Promise.resolve();
    expect(spy).not.toHaveBeenCalled();
  });
});

describe('on start', () => {
  beforeEach(() => localStorage.clear());
  const question = () => screen.findByRole('heading', { level: 1, name: 'You already have Node on this PC' });
  const home = () => screen.findByRole('heading', { level: 1, name: 'Your tools' });
  const primary = () => screen.queryByRole('navigation', { name: 'Primary' });

  it('shows only the title bar while it looks, never Home first', async () => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'move_scan' ? new Promise(() => {}) : Promise.resolve(cmd === 'scan_toolchains' ? fixtureToolchains : []),
    );
    render(<App />);
    expect(screen.getByRole('button', { name: 'Close' })).toBeInTheDocument();
    await act(async () => {});
    expect(primary()).not.toBeInTheDocument();
    expect(screen.queryByRole('heading')).not.toBeInTheDocument();
  });

  it('with installs the window covers everything, without a sidebar', async () => {
    render(<App />);
    expect(await question()).toBeInTheDocument();
    expect(primary()).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Close' })).toBeInTheDocument();
  });

  it('without installs it opens Home', async () => {
    resetFakeMove(new FakeMove('none', 0));
    render(<App />);
    expect(await home()).toBeInTheDocument();
    expect(primary()).toBeInTheDocument();
  });

  it('a failed scan opens Home', async () => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'move_scan'
        ? Promise.reject({ code: 'io', message: 'x', hint: null })
        : Promise.resolve(cmd === 'scan_toolchains' ? fixtureToolchains : []),
    );
    render(<App />);
    expect(await home()).toBeInTheDocument();
  });

  it('Skip for now opens Home, and a restart does not ask again', async () => {
    const user = userEvent.setup();
    const { unmount } = render(<App />);
    await question();
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    expect(await home()).toBeInTheDocument();
    expect(localStorage.getItem(MOVE_SKIPPED_KEY)).toBe('1');
    unmount();
    await open();
    expect(await home()).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'You already have Node on this PC' })).not.toBeInTheDocument();
  });

  it('Settings opens it again, and Skip goes back to Settings', async () => {
    localStorage.setItem(MOVE_SKIPPED_KEY, '1');
    const user = userEvent.setup();
    await open();
    await user.click(nav('Settings'));
    await user.click(await screen.findByRole('button', { name: 'Move into rigg' }));
    expect(await question()).toBeInTheDocument();
    expect(primary()).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
  });

  it('Browse tools on Toolchains opens Browse on Home', async () => {
    localStorage.setItem(MOVE_SKIPPED_KEY, '1');
    const user = userEvent.setup();
    await open();
    await user.click(nav('Toolchains'));
    await user.click(await screen.findByRole('button', { name: 'Browse tools' }));
    expect(await screen.findByRole('tab', { name: 'Browse' })).toHaveAttribute('aria-selected', 'true');
    await user.click(nav('Settings'));
    await screen.findByRole('heading', { level: 1, name: 'Settings' });
    await user.click(nav('Home'));
    expect(await screen.findByRole('tab', { name: 'Installed' })).toHaveAttribute('aria-selected', 'true');
  });

  it('Fix it on Home opens the window again', async () => {
    localStorage.setItem(MOVE_SKIPPED_KEY, '1');
    const move = new FakeMove('installer', 0);
    move.riggHas('24.22.3');
    resetFakeMove(move);
    resetFakeSetup(new FakeSetup({ scale: 0, ready: true }));
    const user = userEvent.setup();
    await open();
    await user.click(await screen.findByRole('button', { name: 'Fix it' }));
    expect(await question()).toBeInTheDocument();
  });

  it('a finished move opens Home only once the new scan is in, never with what was just removed', async () => {
    setTauri(true);
    let answer: (report: unknown) => void = () => {};
    let scans = 0;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'move_scan') return Promise.resolve(makeScan());
      if (cmd === 'start_job') return Promise.resolve({ jobId: 'job-1' });
      if (cmd === 'scan_toolchains' && ++scans > 1) return new Promise((resolve) => (answer = resolve));
      return Promise.resolve(cmd === 'scan_toolchains' ? fixtureToolchains : []);
    });
    const user = userEvent.setup();
    render(<App />);
    await question();
    await user.click(screen.getByRole('button', { name: 'Move everything' }));
    await waitFor(() => expect(listenerCount(JOB_EVENT)).toBeGreaterThan(0));
    const result = { kind: 'move', mode: 'everything', versions: ['22.24.0'], tools: [], left: [] };
    act(() => emitTauriEvent(JOB_EVENT, { jobId: 'job-1', type: 'state', state: 'succeeded', result }));
    await waitFor(() => expect(scans).toBeGreaterThan(1));
    expect(primary()).not.toBeInTheDocument();
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '100');
    await act(async () => answer(fixtureToolchains));
    expect(await home()).toBeInTheDocument();
  });

  it('a finished move opens Home with one notice', async () => {
    const user = userEvent.setup();
    render(<App />);
    await question();
    await user.click(screen.getByRole('button', { name: 'Move everything' }));
    expect(await home()).toBeInTheDocument();
    const tray = screen.getByRole('status', { name: 'Notifications' });
    await waitFor(() =>
      expect(tray).toHaveTextContent('Node 20 and 22 and 12 tools are in rigg now.Open a new terminal to use them.'),
    );
    expect(within(tray).getAllByRole('button', { name: /^Dismiss/ })).toHaveLength(1);
  });
});

describe('developer mode', () => {
  const bar = () => screen.queryByText('Developer mode: nothing here touches your PC');
  const devItem = () => screen.queryByRole('button', { name: 'Dev options' });
  const devHeading = () => screen.findByRole('heading', { level: 1, name: 'Try a situation' });

  beforeEach(() => {
    sessionStorage.clear();
    resetFakeSandbox(new FakeSandbox(0));
    window.history.replaceState(null, '', '/?dev=1');
  });
  afterEach(() => window.history.replaceState(null, '', '/'));

  it('shows nothing of it when not active', async () => {
    window.history.replaceState(null, '', '/');
    await open();
    await toolchainCards();
    expect(bar()).not.toBeInTheDocument();
    expect(devItem()).not.toBeInTheDocument();
  });

  it('shows the bar on every screen and opens Dev options from the sidebar', async () => {
    const user = userEvent.setup();
    await open();
    await toolchainCards();
    expect(await screen.findByText('Developer mode: nothing here touches your PC')).toBeInTheDocument();
    await user.click(devItem()!);
    expect(await devHeading()).toBeInTheDocument();
    expect(devItem()).toHaveAttribute('aria-current', 'page');
    expect(nav('Home')).not.toHaveAttribute('aria-current');
    expect(bar()).toBeInTheDocument();
    await user.click(nav('Settings'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    expect(bar()).toBeInTheDocument();
  });

  it('can be reached from the bar while the window is open, and closed again', async () => {
    localStorage.removeItem(MOVE_SKIPPED_KEY);
    window.history.replaceState(null, '', '/?dev=1&move=nvm');
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { level: 1, name: 'You already have Node on this PC' });
    const toggle = await screen.findByRole('button', { name: 'Dev options' });
    await user.click(toggle);
    expect(await devHeading()).toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: 'Primary' })).not.toBeInTheDocument();
    await user.click(toggle);
    expect(
      await screen.findByRole('heading', { level: 1, name: 'You already have Node on this PC' }),
    ).toBeInTheDocument();
  });
});
