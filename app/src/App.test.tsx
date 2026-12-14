import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import { fixtureToolchains } from './api/fixtures/toolchains';
import { FakeSetup, OLD_USER_PATH, resetFakeSetup } from './api/fixtures/setup';
import { SETUP_DISMISSED_KEY } from './state/setup';
import { makeReport, makeTool } from './test/builders';
import { makeReport as makeToolchainsReport } from './test/toolchains';
import { invokeMock, resetTauriMocks, setTauri } from './test/tauri';

vi.mock('@tauri-apps/api/core', async () => (await import('./test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('./test/tauri')).eventMock);
vi.mock('@tauri-apps/api/window', async () => (await import('./test/tauri')).windowMock);

beforeEach(() => {
  resetTauriMocks();
  localStorage.clear();
  localStorage.setItem(SETUP_DISMISSED_KEY, '1'); // most tests are not about first run
  resetFakeSetup(new FakeSetup({ scale: 0 }));
});

const nav = (name: string) => within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name });
const toolchainCards = async () =>
  within(await screen.findByRole('list', { name: 'Toolchains' })).getAllByRole('listitem');

describe('App', () => {
  it('starts on Home and shows the toolchain cards from the browser fixture', async () => {
    render(<App />);
    expect(nav('Home')).toHaveAttribute('aria-current', 'page');
    expect(await screen.findByRole('heading', { level: 1, name: 'Your toolchains' })).toBeInTheDocument();
    expect(await toolchainCards()).toHaveLength(4);
  });

  it('shows loading skeletons first', () => {
    render(<App />);
    expect(screen.getByRole('status', { name: 'Scanning your toolchains' })).toBeInTheDocument();
  });

  it.each([['Projects', 'Projects', 'No projects yet']])(
    'navigating to %s shows its placeholder page',
    async (label, heading, empty) => {
      const user = userEvent.setup();
      render(<App />);
      await user.click(nav(label));
      expect(await screen.findByRole('heading', { level: 1, name: heading })).toBeInTheDocument();
      expect(screen.getByText(empty)).toBeInTheDocument();
      expect(nav(label)).toHaveAttribute('aria-current', 'page');
      expect(nav('Home')).not.toHaveAttribute('aria-current');
    },
  );

  it('Doctor and Settings are real pages', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(nav('Doctor'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Doctor' })).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: 'rigg' })).toBeInTheDocument();
    await user.click(nav('Settings'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: 'Setup' })).toBeInTheDocument();
  });

  it('Doctor and Settings are real pages', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(nav('Doctor'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Doctor' })).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: 'rigg' })).toBeInTheDocument();
    await user.click(nav('Settings'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: 'Setup' })).toBeInTheDocument();
  });

  it('navigating to Toolchains shows the real page with the rail and the first toolchain', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(nav('Toolchains'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Node.js' }, { timeout: 3000 })).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Your toolchains' })).toBeInTheDocument();
    expect(nav('Toolchains')).toHaveAttribute('aria-current', 'page');
  });

  it('clicking a Home card opens that toolchain on the Toolchains page', async () => {
    const user = userEvent.setup();
    render(<App />);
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
    render(<App />);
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
    render(<App />);
    await toolchainCards();
    await user.click(screen.getByRole('button', { name: 'Rescan' }));
    expect(invokeMock.mock.calls.filter(([c]) => c === 'scan_toolchains')).toHaveLength(2);
  });

  it('navigating to Global tools shows the real page (browser fixtures)', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(nav('Global tools'));
    expect(await screen.findByRole('heading', { level: 1, name: /What.s on your PATH/ })).toBeInTheDocument();
    expect(await screen.findByText('Angular CLI', {}, { timeout: 3000 })).toBeInTheDocument();
  });

  it('switching away from Global tools and back works', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(nav('Global tools'));
    await screen.findByRole('heading', { level: 1, name: /What.s on your PATH/ });
    await user.click(nav('Settings'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 1, name: /What.s on your PATH/ })).not.toBeInTheDocument();
  });

  it('the sidebar Active here card lists the active version of each present toolchain', async () => {
    render(<App />);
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
    render(<App />);
    expect(await screen.findByRole('heading', { name: 'No toolchains found yet' })).toBeInTheDocument();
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
    render(<App />);
    expect(await screen.findByRole('alert')).toHaveTextContent('detector crashed');
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await toolchainCards()).toHaveLength(4);
  });

  it('Open Doctor on Home navigates to the Doctor page', async () => {
    const user = userEvent.setup();
    render(<App />);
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
    render(<App />);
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

describe('first run', () => {
  const setupHeading = () => screen.findByRole('heading', { level: 1, name: 'Set up rigg' });

  beforeEach(() => localStorage.removeItem(SETUP_DISMISSED_KEY));

  it('shows the Set up rigg screen in the main area (not a modal), with the sidebar still there', async () => {
    render(<App />);
    expect(await setupHeading()).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Primary' })).toBeInTheDocument();
  });

  it('"Not now" shows Home, remembers the choice, and a restart does not ask again', async () => {
    const user = userEvent.setup();
    const { unmount } = render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Not now' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Your toolchains' })).toBeInTheDocument();
    expect(localStorage.getItem(SETUP_DISMISSED_KEY)).toBe('1');
    unmount();
    render(<App />);
    expect(await screen.findByRole('heading', { level: 1, name: 'Your toolchains' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 1, name: 'Set up rigg' })).not.toBeInTheDocument();
  });

  it('Set up runs through to the success screen and Doctor, and Done goes Home', async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Set up' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'rigg is set up' })).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: 'Doctor results' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Your toolchains' })).toBeInTheDocument();
  });

  it('choosing a page in the sidebar leaves the screen for this session without remembering', async () => {
    const user = userEvent.setup();
    render(<App />);
    await setupHeading();
    await user.click(nav('Projects'));
    expect(await screen.findByRole('heading', { level: 1, name: 'Projects' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 1, name: 'Set up rigg' })).not.toBeInTheDocument();
    expect(localStorage.getItem(SETUP_DISMISSED_KEY)).toBeNull();
  });

  it('is not shown when rigg is already set up', async () => {
    const f = new FakeSetup({ scale: 0 });
    await f.apply(OLD_USER_PATH);
    resetFakeSetup(f);
    render(<App />);
    expect(await screen.findByRole('heading', { level: 1, name: 'Your toolchains' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 1, name: 'Set up rigg' })).not.toBeInTheDocument();
  });

  it('Settings and the Doctor card can open it again after "Not now"', async () => {
    const user = userEvent.setup();
    localStorage.setItem(SETUP_DISMISSED_KEY, '1');
    render(<App />);
    await user.click(nav('Settings'));
    await user.click(await screen.findByRole('button', { name: 'Set up rigg' }));
    expect(await setupHeading()).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Not now' }));
    await user.click(nav('Doctor'));
    await user.click(await screen.findByRole('button', { name: 'Set up rigg' }));
    expect(await setupHeading()).toBeInTheDocument();
  });

  it('refreshes the status when rigg://changed fires (inside Tauri)', async () => {
    setTauri(true);
    const { setup } = await import('./test/setupBuilders').then((m) => ({ setup: m.makeSetup() }));
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'setup_status'
        ? Promise.resolve(setup)
        : cmd === 'scan_toolchains'
          ? Promise.resolve(fixtureToolchains)
          : Promise.resolve([]),
    );
    render(<App />);
    expect(await setupHeading()).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('setup_status', undefined);
  });
});
