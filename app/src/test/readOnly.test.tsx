/**
 * Read-only mode: until setup is done the app shows everything and changes nothing. A repair or an unknown
 * setup status is not read-only.
 */
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../App';
import { FakeMove, resetFakeMove } from '../api/fixtures/move';
import { FakeSetup, resetFakeSetup } from '../api/fixtures/setup';
import { fixtureToolchains } from '../api/fixtures/toolchains';
import type { NodeGlobals, SharedGlobals } from '../api/globalTools';
import InstallAction from '../pages/globalTools/InstallAction';
import NpmSection from '../pages/globalTools/NpmSection';
import Detail from '../pages/toolchains/Detail';
import { useJobs } from '../state/jobs';
import { MOVE_SKIPPED_KEY } from '../state/move';
import { OpenSettingsContext } from '../state/setup';
import { freshRunner, renderWithJobs } from './jobs';
import { makeSetup } from './setupBuilders';
import { TODAY } from './toolchains';

const NOT_SET_UP = makeSetup({ state: 'not-set-up' });
const CHANGES = /^(install|adopt|uninstall|set default|update|remove)/i;
const changeButtons = () => screen.getAllByRole('button', { name: CHANGES });
const WHY = 'Add rigg to PATH to use this.';

const GLOBALS: NodeGlobals[] = [
  { nodeVersion: '24.22.3', packages: [{ name: 'typescript', version: '5.9.3', bins: ['tsc'] }] },
  { nodeVersion: '22.23.5', packages: [{ name: 'nodemon', version: '3.1.10', bins: ['nodemon'] }] },
];
const SHARED: SharedGlobals = {
  prefix: 'C:\\Users\\dev\\AppData\\Roaming\\npm\\node_modules',
  packages: [{ name: 'serve', version: '14.2.4', bins: ['serve'] }],
};
const TS = { name: 'TypeScript', package: 'typescript', ecosystem: 'npm' as const };
const npm = <NpmSection nodeGlobals={GLOBALS} sharedGlobals={SHARED} activeVersion={null} riggDefault={null} />;

beforeEach(() => {
  freshRunner();
  resetFakeSetup(new FakeSetup({ scale: 0 }));
  localStorage.clear();
  resetFakeMove(new FakeMove('nvm', 0));
});

describe('before setup', () => {
  const node = fixtureToolchains.toolchains.find((t) => t.id === 'node')!;

  it.each([
    ['Node.js', <Detail key="d" toolchain={node} today={TODAY} />],
    ['npm packages', npm],
    ['a tool to install', <InstallAction key="i" tool={TS} nodeVersion="24.22.3" />],
  ])('%s: every button that changes something is shown, but disabled', (_name, ui) => {
    renderWithJobs(ui, NOT_SET_UP);
    for (const b of changeButtons()) expect(b).toHaveAttribute('aria-disabled', 'true');
  });

  it('clicking a disabled button opens Settings and starts nothing', async () => {
    const runner = freshRunner();
    const openSettings = vi.fn();
    renderWithJobs(
      <OpenSettingsContext.Provider value={openSettings}>
        <Detail toolchain={node} today={TODAY} />
      </OpenSettingsContext.Provider>,
      NOT_SET_UP,
    );
    await userEvent.click(screen.getByRole('button', { name: 'Install version' }));
    expect(openSettings).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(runner.list()).toEqual([]);
  });

  it('hovering explains why, and the way out is a button inside the tooltip that can be reached', async () => {
    const user = userEvent.setup();
    const openSettings = vi.fn();
    renderWithJobs(
      <OpenSettingsContext.Provider value={openSettings}>
        <InstallAction tool={TS} nodeVersion="24.22.3" />
      </OpenSettingsContext.Provider>,
      NOT_SET_UP,
    );
    expect(screen.queryByText(WHY)).not.toBeInTheDocument();
    await user.hover(changeButtons()[0]);
    const unlock = screen.getByRole('button', { name: 'Open Settings' });
    expect(changeButtons()[0]).toHaveAccessibleDescription(WHY);
    await user.hover(unlock); // moving onto the tooltip keeps it open
    expect(screen.getByText(WHY)).toBeInTheDocument();
    await user.click(unlock);
    expect(openSettings).toHaveBeenCalledTimes(1);
  });

  it('the tooltip also opens with the keyboard, and Escape or leaving closes it', async () => {
    const user = userEvent.setup();
    renderWithJobs(<InstallAction tool={TS} nodeVersion="24.22.3" />, NOT_SET_UP);
    await user.tab();
    expect(screen.getByText(WHY)).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(screen.queryByText(WHY)).not.toBeInTheDocument();
    await user.hover(changeButtons()[0]);
    expect(screen.getByText(WHY)).toBeInTheDocument();
    await user.unhover(changeButtons()[0]);
    await waitFor(() => expect(screen.queryByText(WHY)).not.toBeInTheDocument());
  });

  it('the install form cannot be filled in', () => {
    renderWithJobs(npm, NOT_SET_UP);
    expect(screen.getByRole('textbox', { name: 'Package' })).toBeDisabled();
  });

  it('moving into rigg is allowed, since it adds rigg to PATH itself', async () => {
    const runner = freshRunner();
    let start!: ReturnType<typeof useJobs>['start'];
    function Probe() {
      start = useJobs().start;
      return null;
    }
    renderWithJobs(<Probe />, NOT_SET_UP);
    await act(async () => void (await start({ kind: 'move', toolchain: 'node', mode: 'fresh', scan: 's' })));
    expect(runner.list()).toHaveLength(1);
  });

  it('starting a job anyway is refused before it reaches rigg', async () => {
    const runner = freshRunner();
    let start!: ReturnType<typeof useJobs>['start'];
    function Probe() {
      start = useJobs().start;
      return null;
    }
    renderWithJobs(<Probe />, NOT_SET_UP);
    await act(async () => void (await start({ kind: 'install', toolchain: 'node', spec: '22' })));
    expect(runner.list()).toEqual([]);
    expect(await screen.findByText(/isn't on your PATH yet/)).toBeInTheDocument();
  });
});

describe('when it is not read-only', () => {
  it.each([
    ['ready', makeSetup({ state: 'ready' })],
    ['needs repair', makeSetup({ state: 'needs-repair' })],
    ['status not known', null],
  ])('%s: everything can be changed', (_name, setup) => {
    renderWithJobs(npm, setup);
    expect(screen.getByRole('button', { name: 'Update typescript' })).not.toHaveAttribute('aria-disabled');
    expect(screen.getByRole('textbox', { name: 'Package' })).toBeEnabled();
  });
});

describe('in the app', () => {
  const nav = (name: string) =>
    within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name });

  it('a disabled button leads to Settings, and Add to PATH there unlocks everything', async () => {
    localStorage.setItem(MOVE_SKIPPED_KEY, '1');
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('navigation', { name: 'Primary' });
    await user.click(nav('Toolchains'));
    await user.click(await screen.findByRole('button', { name: 'Install version' }));
    const setup = await screen.findByRole('region', { name: 'Setup' });

    await user.click(await within(setup).findByRole('button', { name: 'Add to PATH' }));
    await within(setup).findByText('Ready');
    await user.click(nav('Toolchains'));
    expect(await screen.findByRole('button', { name: 'Install version' })).not.toHaveAttribute('aria-disabled');
  });
});
