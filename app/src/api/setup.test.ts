import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSetup, FIXTURE_SHADOW, OLD_USER_PATH, SHIMS_DIR, resetFakeSetup } from './fixtures/setup';
import {
  SetupCallError,
  applySetup,
  asSetupError,
  getSetupStatus,
  openAppsSettings,
  openInstallPage,
  runDoctor,
  undoSetup,
} from './setup';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

beforeEach(() => {
  resetTauriMocks();
  resetFakeSetup(new FakeSetup({ scale: 0 }));
});

describe('asSetupError', () => {
  it('keeps a structured error', () => {
    expect(asSetupError({ code: 'stale-preview', message: 'm', hint: 'h' })).toEqual({
      code: 'stale-preview',
      message: 'm',
      hint: 'h',
    });
  });
  it('defaults an unknown code to io and a missing hint to null', () => {
    expect(asSetupError({ code: 'weird', message: 'm' })).toEqual({ code: 'io', message: 'm', hint: null });
  });
  it('wraps strings, Errors and junk', () => {
    expect(asSetupError('boom')).toEqual({ code: 'io', message: 'boom', hint: null });
    expect(asSetupError(new Error('bad'))).toEqual({ code: 'io', message: 'bad', hint: null });
    expect(asSetupError(42).message).toBe('Unknown error');
    expect(asSetupError({ code: 'io', message: 3 }).message).toBe('Unknown error');
  });
});

describe('Tauri path', () => {
  beforeEach(() => setTauri(true));

  it('setup_status takes no args', async () => {
    invokeMock.mockResolvedValue({ state: 'ready' });
    await expect(getSetupStatus()).resolves.toEqual({ state: 'ready' });
    expect(invokeMock).toHaveBeenCalledWith('setup_status', undefined);
  });

  it('apply_setup and undo_setup pass expectedUserPath', async () => {
    invokeMock.mockResolvedValue({ pathChanged: true });
    await applySetup('C:\\a');
    expect(invokeMock).toHaveBeenLastCalledWith('apply_setup', { expectedUserPath: 'C:\\a' });
    await undoSetup('C:\\b');
    expect(invokeMock).toHaveBeenLastCalledWith('undo_setup', { expectedUserPath: 'C:\\b' });
  });

  it('run_doctor returns the report', async () => {
    invokeMock.mockResolvedValue({ checks: [] });
    await expect(runDoctor()).resolves.toEqual({ checks: [] });
    expect(invokeMock).toHaveBeenCalledWith('run_doctor', undefined);
  });

  it('open_apps_settings takes no args, and a refusal carries its message', async () => {
    invokeMock.mockResolvedValue(null);
    await openAppsSettings();
    expect(invokeMock).toHaveBeenCalledWith('open_apps_settings', undefined);
    invokeMock.mockRejectedValue({ code: 'io', message: 'no handler', hint: null });
    await expect(openAppsSettings()).rejects.toBeInstanceOf(SetupCallError);
  });

  it('open_install_page names the toolchain, never an address', async () => {
    invokeMock.mockResolvedValue(null);
    await openInstallPage('go');
    expect(invokeMock).toHaveBeenCalledWith('open_install_page', { toolchain: 'go' });
  });

  it('rejections become SetupCallError with the structured error', async () => {
    invokeMock.mockRejectedValue({ code: 'stale-preview', message: 'changed', hint: 'again' });
    const e = await applySetup('x').catch((x: unknown) => x);
    expect(e).toBeInstanceOf(SetupCallError);
    expect((e as SetupCallError).error).toEqual({ code: 'stale-preview', message: 'changed', hint: 'again' });
    invokeMock.mockRejectedValue('plain string');
    await expect(getSetupStatus()).rejects.toMatchObject({ error: { code: 'io', message: 'plain string' } });
  });
});

describe('browser fixtures (outside Tauri)', () => {
  it('starts not set up, with the installer folder shadowing and the old PATH', async () => {
    const s = await getSetupStatus();
    expect(invokeMock).not.toHaveBeenCalled();
    expect(s.state).toBe('not-set-up');
    expect(s.userPath.current).toBe(OLD_USER_PATH);
    expect(s.userPath.proposed).toBe(`${SHIMS_DIR};${OLD_USER_PATH}`);
    expect(s.userPath.afterUndo).toBe(OLD_USER_PATH);
    expect(s.shadowedBy).toEqual([FIXTURE_SHADOW]);
    expect(s.shims.map((x) => x.action)).toEqual(['create', 'create', 'create']);
  });

  it('apply flips to ready, undo flips back', async () => {
    const before = await getSetupStatus();
    const r = await applySetup(before.userPath.current);
    expect(r.pathChanged).toBe(true);
    expect(r.shimsWritten).toEqual(['node.exe', 'npm.exe', 'npx.exe']);
    expect(r.status.state).toBe('ready');
    expect(r.status.userPath.first).toBe(true);
    expect((await getSetupStatus()).state).toBe('ready');

    const u = await undoSetup(r.status.userPath.current);
    expect(u.status.state).toBe('not-set-up');
    expect(u.status.userPath.current).toBe(OLD_USER_PATH);
    expect(u.status.shims.map((x) => x.action)).toEqual(['up-to-date', 'up-to-date', 'up-to-date']);
  });

  it('a second apply on a ready PC changes nothing', async () => {
    const s = await getSetupStatus();
    const r = await applySetup(s.userPath.current);
    const again = await applySetup(r.status.userPath.current);
    expect(again.pathChanged).toBe(false);
    expect(again.shimsWritten).toEqual([]);
  });

  it('refuses a stale preview and leaves the PATH alone', async () => {
    const s = await getSetupStatus();
    const fake = new FakeSetup({ scale: 0 });
    resetFakeSetup(fake);
    fake.editUserPath(`${OLD_USER_PATH};C:\\extra`);
    await expect(applySetup(s.userPath.current)).rejects.toMatchObject({ error: { code: 'stale-preview' } });
    await expect(undoSetup(s.userPath.current)).rejects.toMatchObject({ error: { code: 'stale-preview' } });
    expect((await getSetupStatus()).userPath.current).toBe(`${OLD_USER_PATH};C:\\extra`);
  });

  it('failNext rejects once', async () => {
    const fake = new FakeSetup({ scale: 0 });
    resetFakeSetup(fake);
    fake.failNext(new SetupCallError({ code: 'io', message: 'Access denied', hint: null }));
    await expect(getSetupStatus()).rejects.toMatchObject({ error: { message: 'Access denied' } });
    await expect(getSetupStatus()).resolves.toBeTruthy();
  });

  it('doctor reports fail/warn before setup and ok after', async () => {
    const before = await runDoctor();
    const status = (r: typeof before, id: string) => r.checks.find((c) => c.id === id)?.status;
    expect(status(before, 'shims')).toBe('fail');
    expect(status(before, 'path')).toBe('warn');
    expect(status(before, 'shadowing')).toBe('warn');
    expect(status(before, 'default')).toBe('ok');
    const s = await getSetupStatus();
    await applySetup(s.userPath.current);
    const after = await runDoctor();
    expect(status(after, 'shims')).toBe('ok');
    expect(status(after, 'path')).toBe('ok');
  });

  it('the default singleton is created once and exposed for the console', async () => {
    resetFakeSetup(null);
    await getSetupStatus(); // scale 1: real (short) delay
    expect((globalThis as { riggFakeSetup?: unknown }).riggFakeSetup).toBeInstanceOf(FakeSetup);
  });
});
