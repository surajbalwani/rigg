import { act, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { OLD_USER_PATH } from '../api/fixtures/setup';
import { PRESETS } from '../pages/devOptions/model';
import { makeSetup } from '../test/setupBuilders';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';
import { useSandbox } from '../pages/devOptions/context';
import { SandboxProvider } from './sandbox';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

const ACTIVE = { active: true, root: 'C:\\dev', installs: [], failures: {} };
const reload = vi.fn();
const wrapper = ({ children }: { children: ReactNode }) => (
  <SandboxProvider reload={reload}>{children}</SandboxProvider>
);

/** Every command succeeds unless `over` says otherwise. */
const backend = (over: Record<string, () => unknown> = {}) =>
  invokeMock.mockImplementation(async (cmd: string) => {
    if (over[cmd]) return over[cmd]();
    return cmd === 'setup_status' ? makeSetup() : ACTIVE;
  });

const commands = () => invokeMock.mock.calls.map(([c]) => c).filter((c) => c !== 'sandbox_status');

const mount = async () => {
  const hook = renderHook(() => useSandbox(), { wrapper });
  await waitFor(() => expect(hook.result.current.active).toBe(true));
  return hook;
};
const choose = (hook: Awaited<ReturnType<typeof mount>>, label: string) =>
  act(() => hook.result.current.setChoices(PRESETS.find((p) => p.label === label)!.choices));

beforeEach(() => {
  resetTauriMocks();
  setTauri(true);
  reload.mockReset();
  localStorage.clear();
  sessionStorage.clear();
  backend();
});

describe('active', () => {
  it.each([
    ['developer mode is off', () => ({ ...ACTIVE, active: false })],
    ['the command fails', () => Promise.reject('no such command')],
    ['the answer makes no sense', () => null],
  ])('is false when %s', async (_name, answer) => {
    backend({ sandbox_status: answer });
    const hook = renderHook(() => useSandbox(), { wrapper });
    await waitFor(() => expect(invokeMock).toHaveBeenCalled());
    await act(async () => {});
    expect(hook.result.current.active).toBe(false);
  });
});

describe('starting a situation', () => {
  it('resets, installs, sets up with the current user PATH, sets the failures, then reloads', async () => {
    const hook = await mount();
    await choose(hook, 'nvm, two versions');
    act(() =>
      hook.result.current.setChoices({
        ...hook.result.current.choices,
        failures: { copy: false, permission: false, offline: true },
      }),
    );
    await act(() => hook.result.current.start());
    expect(commands()).toEqual([
      'sandbox_reset',
      'sandbox_add',
      'sandbox_add',
      'setup_status',
      'apply_setup',
      'sandbox_fail',
    ]);
    const args = invokeMock.mock.calls.filter(([c]) => c !== 'sandbox_status').map(([, a]) => a);
    expect(args[1]).toEqual({ kind: 'nvm-windows', version: '20', globals: true });
    expect(args[2]).toEqual({ kind: 'nvm-windows', version: '22', globals: true });
    expect(args[4]).toEqual({ expectedUserPath: OLD_USER_PATH });
    expect(args[5]).toEqual({ failures: { copy: false, permission: false, offline: true } });
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('leaves the PATH alone when "Add to PATH" is off', async () => {
    const hook = await mount();
    await choose(hook, 'Not on PATH');
    await act(() => hook.result.current.start());
    expect(commands()).toEqual(['sandbox_reset', 'sandbox_fail']);
  });

  it('names the step it is on', async () => {
    const release: (() => void)[] = [];
    const held = (value: unknown) => () => new Promise((r) => release.push(() => r(value)));
    backend({ sandbox_reset: held(ACTIVE), sandbox_add: held(ACTIVE), apply_setup: held({}) });
    const hook = await mount();
    await choose(hook, 'Official Node.js');
    let done!: Promise<void>;
    act(() => {
      done = hook.result.current.start();
    });
    const step = (text: string) => waitFor(() => expect(hook.result.current.step).toBe(text));
    await step('Clearing the test folder');
    await act(async () => release.shift()!());
    await step('Installing Node 22');
    await act(async () => release.shift()!());
    await step('Adding rigg to PATH');
    await act(async () => release.shift()!());
    await act(() => done);
  });

  it('runs once, however often it is asked while running', async () => {
    const hook = await mount();
    await act(async () => {
      void hook.result.current.start();
      await hook.result.current.start();
    });
    await waitFor(() => expect(reload).toHaveBeenCalled());
    expect(commands().filter((c) => c === 'sandbox_reset')).toHaveLength(1);
  });

  it.each([
    ['sandbox_reset', ['sandbox_reset']],
    ['sandbox_add', ['sandbox_reset', 'sandbox_add']],
    ['setup_status', ['sandbox_reset', 'sandbox_add', 'setup_status']],
    ['apply_setup', ['sandbox_reset', 'sandbox_add', 'setup_status', 'apply_setup']],
    ['sandbox_fail', ['sandbox_reset', 'sandbox_add', 'setup_status', 'apply_setup', 'sandbox_fail']],
  ])('stops at a failed %s, says why and does not reload', async (failing, ran) => {
    backend({ [failing]: () => Promise.reject({ code: 'io', message: 'Disk is full.', hint: 'Free some space.' }) });
    const hook = await mount();
    await choose(hook, 'Official Node.js');
    localStorage.setItem('rigg.move.skipped', '1');
    await act(() => hook.result.current.start());
    expect(commands()).toEqual(ran);
    expect(hook.result.current.error).toEqual({ message: 'Disk is full.', hint: 'Free some space.' });
    expect(hook.result.current.step).toBeNull();
    expect(reload).not.toHaveBeenCalled();
    expect(localStorage.getItem('rigg.move.skipped')).toBe('1');
  });

  it('forgets the error once the form is changed', async () => {
    backend({ sandbox_reset: () => Promise.reject('nope') });
    const hook = await mount();
    await act(() => hook.result.current.start());
    expect(hook.result.current.error).not.toBeNull();
    await choose(hook, 'Not on PATH');
    expect(hook.result.current.error).toBeNull();
  });

  it("clears rigg's keys in localStorage and nothing else, and comes back with the same choices", async () => {
    const hook = await mount();
    await choose(hook, 'nvm, two versions');
    localStorage.setItem('rigg.move.skipped', '1');
    localStorage.setItem('rigg.dismissedIssues', '[]');
    localStorage.setItem('other', 'kept');
    await act(() => hook.result.current.start());
    expect(Object.keys(localStorage)).toEqual(['other']);
    hook.unmount();
    const again = await mount();
    expect(again.result.current.choices).toEqual(PRESETS[2].choices);
  });

  it('starts on Brand new PC, also when the stored choices are unreadable', async () => {
    sessionStorage.setItem('rigg:sandbox.choices', '{nonsense');
    const hook = await mount();
    expect(hook.result.current.choices).toEqual(PRESETS[0].choices);
  });
});
