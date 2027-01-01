import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SandboxProvider } from '../state/sandbox';
import { makeSetup } from '../test/setupBuilders';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';
import DevOptions from './DevOptions';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

const ACTIVE = { active: true, root: 'C:\\dev', installs: [], failures: {} };
const reload = vi.fn();

const backend = (over: Record<string, () => unknown> = {}) =>
  invokeMock.mockImplementation(async (cmd: string) => {
    if (over[cmd]) return over[cmd]();
    return cmd === 'setup_status' ? makeSetup() : ACTIVE;
  });

const mount = () =>
  render(
    <SandboxProvider reload={reload}>
      <DevOptions />
    </SandboxProvider>,
  );

const button = (name: string) => screen.getByRole('button', { name });
const box = (name: string) => screen.getByRole('checkbox', { name });
const pressed = () =>
  within(screen.getByRole('group', { name: 'Situations' }))
    .getAllByRole('button')
    .filter((b) => b.getAttribute('aria-pressed') === 'true')
    .map((b) => b.textContent);

beforeEach(() => {
  resetTauriMocks();
  setTauri(true);
  reload.mockReset();
  localStorage.clear();
  sessionStorage.clear();
  backend();
});

describe('Dev options page', () => {
  it('asks to try a situation and starts on Brand new PC', () => {
    mount();
    expect(screen.getByRole('heading', { level: 1, name: 'Try a situation' })).toBeInTheDocument();
    expect(
      screen.getByText('Pick one, or build your own. You can change anything before you start.'),
    ).toBeInTheDocument();
    expect(pressed()).toEqual(['Brand new PC']);
    expect(box('Add rigg to PATH')).toBeChecked();
    expect(box('Official Node.js')).not.toBeChecked();
    expect(box('nvm with Node')).not.toBeChecked();
    expect(screen.getByText('Opens Home.')).toBeInTheDocument();
  });

  it('has three labelled rows', () => {
    mount();
    for (const name of ['Already on the PC', 'Installer box', 'Goes wrong'])
      expect(screen.getByRole('group', { name })).toBeInTheDocument();
  });

  it('fills in the form from a picked situation', async () => {
    const user = userEvent.setup();
    mount();
    await user.click(button('Official Node.js'));
    expect(pressed()).toEqual(['Official Node.js']);
    expect(box('Official Node.js')).toBeChecked();
    expect(screen.getByRole('combobox', { name: 'Official Node.js version' })).toHaveValue('22');
    expect(box('Global tools too')).toBeChecked();
    expect(screen.getByText('Opens the question about the Node on this PC.')).toBeInTheDocument();
    await user.click(button('nvm, two versions'));
    expect(box('Official Node.js')).not.toBeChecked();
    expect(box('nvm with Node')).toBeChecked();
    expect(screen.getByRole('combobox', { name: 'nvm versions' })).toHaveValue('20 and 22');
    await user.click(button('Not on PATH'));
    expect(box('Add rigg to PATH')).not.toBeChecked();
    expect(box('nvm with Node')).not.toBeChecked();
    expect(screen.getByText('Opens Home, with the Add to PATH alert.')).toBeInTheDocument();
  });

  it('offers the versions', () => {
    mount();
    const options = (name: string) =>
      within(screen.getByRole('combobox', { name }))
        .getAllByRole('option')
        .map((o) => o.textContent);
    expect(options('Official Node.js version')).toEqual(['22', '24', '20']);
    expect(options('nvm versions')).toEqual(['20 and 22', '20', '22']);
  });

  it.each([
    'Official Node.js',
    'nvm with Node',
    'Global tools too',
    'Add rigg to PATH',
    'Copying fails halfway',
    'Windows permission is declined',
    'No internet',
  ])('ticking "%s" selects Build your own', async (name) => {
    const user = userEvent.setup();
    mount();
    await user.click(box(name));
    expect(pressed()).toEqual(['+ Build your own']);
  });

  it.each(['Official Node.js version', 'nvm versions'])('changing "%s" selects Build your own', async (name) => {
    const user = userEvent.setup();
    mount();
    await user.selectOptions(screen.getByRole('combobox', { name }), '20');
    expect(pressed()).toEqual(['+ Build your own']);
  });

  it('a picked situation turns the failures off again', async () => {
    const user = userEvent.setup();
    mount();
    await user.click(box('No internet'));
    await user.click(button('Brand new PC'));
    expect(box('No internet')).not.toBeChecked();
  });

  it('can be worked with the keyboard', async () => {
    const user = userEvent.setup();
    mount();
    await user.tab();
    await user.tab();
    await user.keyboard('{Enter}');
    expect(pressed()).toEqual(['Official Node.js']);
  });

  it('disables everything while starting and shows the step', async () => {
    backend({ sandbox_reset: () => new Promise(() => {}) });
    const user = userEvent.setup();
    mount();
    await user.click(button('Start'));
    expect(await screen.findByText('Clearing the test folder')).toBeInTheDocument();
    expect(screen.queryByText('Opens Home.')).not.toBeInTheDocument();
    const controls = [
      ...screen.getAllByRole('button'),
      ...screen.getAllByRole('checkbox'),
      ...screen.getAllByRole('combobox'),
    ];
    for (const c of controls) expect(c).toBeDisabled();
  });

  it('shows why a start failed, and lets you try again without reloading', async () => {
    backend({
      sandbox_reset: () => Promise.reject({ code: 'busy', message: 'A job is running.', hint: 'Wait for it.' }),
    });
    const user = userEvent.setup();
    mount();
    await user.click(button('Start'));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('A job is running.');
    expect(alert).toHaveTextContent('Wait for it.');
    expect(button('Start')).toBeEnabled();
    expect(box('No internet')).toBeEnabled();
    expect(reload).not.toHaveBeenCalled();
  });

  it('reloads once the situation is ready', async () => {
    const user = userEvent.setup();
    mount();
    await user.click(button('Start'));
    await waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
  });
});
