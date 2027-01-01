import { beforeEach, describe, expect, it, vi } from 'vitest';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';
import { resetFakeSandbox } from './fixtures/sandbox';
import { resetFakeSetup } from './fixtures/setup';
import { SandboxCallError, getSandboxStatus, sandboxAdd, sandboxFail, sandboxReset } from './sandbox';
import { applySetup, getSetupStatus } from './setup';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

const NONE = { copy: false, permission: false, offline: false };

/** What a reload does to the page: module state is gone, sessionStorage stays. */
const reload = () => {
  resetFakeSandbox();
  resetFakeSetup();
};

beforeEach(() => {
  resetTauriMocks();
  sessionStorage.clear();
  window.history.replaceState(null, '', '/');
  reload();
});

describe('inside the app', () => {
  beforeEach(() => setTauri(true));

  it('calls the contract commands with their arguments', async () => {
    invokeMock.mockResolvedValue({ active: true });
    await getSandboxStatus();
    await sandboxReset();
    await sandboxAdd('nvm-windows', '20', true);
    await sandboxFail({ ...NONE, offline: true });
    expect(invokeMock.mock.calls).toEqual([
      ['sandbox_status', undefined],
      ['sandbox_reset', undefined],
      ['sandbox_add', { kind: 'nvm-windows', version: '20', globals: true }],
      ['sandbox_fail', { failures: { copy: false, permission: false, offline: true } }],
    ]);
  });

  it('keeps the code, message and hint of a failed command', async () => {
    invokeMock.mockRejectedValue({ code: 'busy', message: 'A job is running.', hint: 'Wait for it.' });
    const e = await sandboxReset().catch((x: unknown) => x);
    expect(e).toBeInstanceOf(SandboxCallError);
    expect((e as SandboxCallError).error).toEqual({ code: 'busy', message: 'A job is running.', hint: 'Wait for it.' });
  });

  it('turns a plain string rejection into an io error', async () => {
    invokeMock.mockRejectedValue('boom');
    const e = await sandboxReset().catch((x: unknown) => x);
    expect((e as SandboxCallError).error).toEqual({ code: 'io', message: 'boom', hint: null });
  });
});

describe('in the browser', () => {
  const dev = () => window.history.replaceState(null, '', '/?dev=1');

  it('is not active without ?dev=1, and refuses to change anything', async () => {
    expect((await getSandboxStatus()).active).toBe(false);
    const e = await sandboxReset().catch((x: unknown) => x);
    expect((e as SandboxCallError).error.code).toBe('not-active');
  });

  it('is active with ?dev=1', async () => {
    dev();
    expect((await getSandboxStatus()).active).toBe(true);
  });

  it('keeps installs and failures across a reload, and a second Node installer replaces the first', async () => {
    dev();
    await sandboxReset();
    await sandboxAdd('node-installer', '20', false);
    await sandboxAdd('node-installer', '22', true);
    await sandboxAdd('nvm-windows', '20', false);
    await sandboxFail({ ...NONE, copy: true });
    reload();
    const s = await getSandboxStatus();
    expect(s.installs.map((i) => [i.kind, i.version, i.globals])).toEqual([
      ['node-installer', '22', ['cowsay', 'semver']],
      ['nvm-windows', '20', []],
    ]);
    expect(s.failures).toEqual({ ...NONE, copy: true });
  });

  it('a Reset empties it again', async () => {
    dev();
    await sandboxReset();
    await sandboxAdd('nvm-windows', '20', false);
    await sandboxFail({ ...NONE, copy: true });
    const s = await sandboxReset();
    expect(s.installs).toEqual([]);
    expect(s.failures).toEqual(NONE);
  });

  it.each([
    ['a brand new PC with rigg on the PATH', [], true, 'ready', 0],
    ['the Node installer with rigg on the PATH', ['node-installer'], true, 'ready', 1],
    ['nvm only with rigg on the PATH', ['nvm-windows'], true, 'ready', 0],
    ['the Node installer without rigg on the PATH', ['node-installer'], false, 'not-set-up', 1],
    ['nothing at all', [], false, 'not-set-up', 0],
  ] as const)('the fake setup reports %s after a reload', async (_name, kinds, onPath, state, shadows) => {
    dev();
    await sandboxReset();
    for (const kind of kinds) await sandboxAdd(kind, '22', false);
    if (onPath) await applySetup((await getSetupStatus()).userPath.current);
    reload();
    const setup = await getSetupStatus();
    expect(setup.state).toBe(state);
    expect(setup.shadowedBy).toHaveLength(shadows);
  });

  it('without ?dev=1 the fake setup ignores a stored situation', async () => {
    dev();
    await sandboxReset();
    window.history.replaceState(null, '', '/');
    reload();
    expect((await getSetupStatus()).shadowedBy).toHaveLength(1);
  });
});
