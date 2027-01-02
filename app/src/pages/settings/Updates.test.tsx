import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { UpdateStatus } from '../../api/updates';
import UpdateLine from '../../components/UpdateLine';
import { SetupContext } from '../../state/setup';
import { UpdatesProvider } from '../../state/updates';
import { makeSetup, setupValue } from '../../test/setupBuilders';
import { emitTauriEvent, invokeMock, listenerCount, resetTauriMocks, setTauri } from '../../test/tauri';
import Updates from './Updates';

vi.mock('@tauri-apps/api/core', async () => (await import('../../test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('../../test/tauri')).eventMock);

const status = (state: UpdateStatus['state'], over: Partial<UpdateStatus> = {}): UpdateStatus => ({
  current: '0.1.0',
  auto: true,
  state,
  ...over,
});
const READY = status({ kind: 'ready', version: '0.2.0' });

let now: UpdateStatus;
let fails: Record<string, string>;

beforeEach(() => {
  resetTauriMocks();
  setTauri(true);
  now = status({ kind: 'idle', checked: false });
  fails = {};
  invokeMock.mockImplementation(async (cmd: string, args?: { auto: boolean }) => {
    if (fails[cmd]) throw fails[cmd];
    if (cmd === 'update_set_auto') now = { ...now, auto: args!.auto };
    return now;
  });
});

const section = () => screen.getByRole('region', { name: 'Updates' });
const button = (name: string) => within(section()).getByRole('button', { name });
const names = () =>
  within(section())
    .queryAllByRole('button')
    .map((b) => b.textContent);
const mount = async (ui = <Updates />) => {
  const view = render(<UpdatesProvider>{ui}</UpdatesProvider>);
  await act(async () => {});
  return view;
};
const push = (s: UpdateStatus) => act(() => emitTauriEvent('rigg://update', s));

describe('Settings: Updates', () => {
  it.each([
    [{ kind: 'idle', checked: false }, 'Not checked yet', ['Check for updates']],
    [{ kind: 'idle', checked: true }, 'up to date', ['Check for updates']],
    [{ kind: 'checking' }, 'Checking', []],
    [{ kind: 'available', version: '0.2.0' }, '0.2.0 is available', ['Download', "What's new"]],
    [{ kind: 'downloading', version: '0.2.0', percent: 40 }, '40%', ["What's new"]],
    [{ kind: 'downloading', version: '0.2.0', percent: null }, 'Downloading 0.2.0', ["What's new"]],
    [{ kind: 'ready', version: '0.2.0' }, '0.2.0 is ready', ['Restart', "What's new"]],
    [{ kind: 'failed', message: 'No internet.' }, 'No internet.', ['Try again']],
  ] as [UpdateStatus['state'], string, string[]][])('%o', async (state, line, buttons) => {
    now = status(state);
    await mount();
    expect(section()).toHaveTextContent('0.1.0');
    expect(section()).toHaveTextContent(line);
    expect(names()).toEqual(buttons);
    expect(within(section()).getByRole('switch', { name: 'Download updates by itself' })).toBeChecked();
  });

  it('off: the version, that it does not update itself, and nothing to press', async () => {
    now = status({ kind: 'off' });
    await mount();
    expect(section()).toHaveTextContent('0.1.0');
    expect(section()).toHaveTextContent("doesn't update itself");
    expect(names()).toEqual([]);
    expect(within(section()).queryByRole('switch')).not.toBeInTheDocument();
  });

  it.each([
    [{ kind: 'idle', checked: false }, 'Check for updates', 'update_check'],
    [{ kind: 'available', version: '0.2.0' }, 'Download', 'update_download'],
    [{ kind: 'available', version: '0.2.0' }, "What's new", 'open_release_notes'],
    [{ kind: 'ready', version: '0.2.0' }, 'Restart', 'update_restart'],
    [{ kind: 'failed', message: 'x' }, 'Try again', 'update_check'],
  ] as [UpdateStatus['state'], string, string][])('%o: %s calls %s', async (state, name, cmd) => {
    now = status(state);
    const user = userEvent.setup();
    await mount();
    await user.click(button(name));
    expect(invokeMock.mock.calls.map(([c]) => c)).toContain(cmd);
  });

  it('follows the events', async () => {
    await mount();
    expect(listenerCount('rigg://update')).toBe(1);
    push(READY);
    expect(button('Restart')).toBeInTheDocument();
  });

  it('shows why a restart was refused', async () => {
    now = READY;
    fails.update_restart = 'Wait for the running job to finish.';
    const user = userEvent.setup();
    await mount();
    await user.click(button('Restart'));
    expect(within(section()).getByRole('alert')).toHaveTextContent('Wait for the running job');
  });

  it('shows why a check could not start', async () => {
    fails.update_check = 'Already checking.';
    const user = userEvent.setup();
    await mount();
    await user.click(button('Check for updates'));
    expect(within(section()).getByRole('alert')).toHaveTextContent('Already checking.');
  });

  it('the switch turns downloading by itself off and on', async () => {
    const user = userEvent.setup();
    await mount();
    const toggle = within(section()).getByRole('switch');
    await user.click(toggle);
    expect(invokeMock).toHaveBeenCalledWith('update_set_auto', { auto: false });
    expect(toggle).not.toBeChecked();
  });

  it('says why the switch could not change, and leaves it as it was', async () => {
    fails.update_set_auto = 'Could not save the settings.';
    const user = userEvent.setup();
    await mount();
    await user.click(within(section()).getByRole('switch'));
    expect(within(section()).getByRole('alert')).toHaveTextContent('Could not save');
    expect(within(section()).getByRole('switch')).toBeChecked();
  });

  it('says why the status cannot be read, and Try again reads it', async () => {
    fails.update_status = 'Broken settings.';
    const user = userEvent.setup();
    await mount();
    expect(within(section()).getByRole('alert')).toHaveTextContent('Broken settings.');
    fails = {};
    await user.click(button('Try again'));
    expect(button('Check for updates')).toBeInTheDocument();
  });
});

describe('the sidebar line', () => {
  it.each([
    [{ kind: 'off' }],
    [{ kind: 'idle', checked: true }],
    [{ kind: 'checking' }],
    [{ kind: 'available', version: '0.2.0' }],
    [{ kind: 'downloading', version: '0.2.0', percent: 1 }],
    [{ kind: 'failed', message: 'x' }],
  ] as [UpdateStatus['state']][])('shows nothing when %o', async (state) => {
    now = status(state);
    const { container } = await mount(<UpdateLine />);
    expect(container).toBeEmptyDOMElement();
  });

  it('says the new version is ready and restarts', async () => {
    const user = userEvent.setup();
    const { container } = await mount(<UpdateLine />);
    push(READY);
    expect(container).toHaveTextContent('0.2.0 is ready');
    await user.click(screen.getByRole('button', { name: 'Restart' }));
    expect(invokeMock).toHaveBeenCalledWith('update_restart');
  });

  it('shows why a restart was refused', async () => {
    now = READY;
    fails.update_restart = 'A job is running.';
    const user = userEvent.setup();
    await mount(<UpdateLine />);
    await user.click(screen.getByRole('button', { name: 'Restart' }));
    expect(screen.getByRole('alert')).toHaveTextContent('A job is running.');
  });

  it.each([
    ['the sidebar', <UpdateLine key="line" />],
    ['Settings', <Updates key="settings" />],
  ])('restarts from %s before the app is on PATH: updating it does not need PATH', async (_, ui) => {
    now = READY;
    const user = userEvent.setup();
    await mount(
      <SetupContext.Provider value={setupValue(makeSetup({ state: 'not-set-up' }))}>{ui}</SetupContext.Provider>,
    );
    await user.click(screen.getByRole('button', { name: 'Restart' }));
    expect(invokeMock).toHaveBeenCalledWith('update_restart');
  });
});
