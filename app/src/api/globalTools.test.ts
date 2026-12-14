import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { checkGlobalUpdates, scanGlobalTools } from './globalTools';
import { fixtureReport, fixtureUpdates } from './fixtures/globalTools';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

beforeEach(() => {
  resetTauriMocks();
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('browser path (outside Tauri)', () => {
  it('scanGlobalTools resolves the fixture report after a delay, without invoking', async () => {
    const p = scanGlobalTools();
    await vi.advanceTimersByTimeAsync(700);
    await expect(p).resolves.toBe(fixtureReport);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('scanGlobalTools does not resolve before the simulated delay', async () => {
    let done = false;
    void scanGlobalTools().then(() => (done = true));
    await vi.advanceTimersByTimeAsync(699);
    expect(done).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(done).toBe(true);
  });

  it('checkGlobalUpdates resolves the fixture updates after a delay, without invoking', async () => {
    const p = checkGlobalUpdates();
    await vi.advanceTimersByTimeAsync(2500);
    await expect(p).resolves.toBe(fixtureUpdates);
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe('Tauri path', () => {
  beforeEach(() => setTauri(true));

  it('scanGlobalTools invokes scan_global_tools and returns its result', async () => {
    const report = { ...fixtureReport, scannedMs: 1 };
    invokeMock.mockResolvedValue(report);
    await expect(scanGlobalTools()).resolves.toBe(report);
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith('scan_global_tools');
  });

  it('checkGlobalUpdates invokes check_global_updates and returns its result', async () => {
    const r = { updates: [], checkedMs: 5 };
    invokeMock.mockResolvedValue(r);
    await expect(checkGlobalUpdates()).resolves.toBe(r);
    expect(invokeMock).toHaveBeenCalledWith('check_global_updates');
  });

  it('does not use the fixture delay', async () => {
    invokeMock.mockResolvedValue(fixtureReport);
    // Resolves without advancing fake timers.
    await expect(scanGlobalTools()).resolves.toBe(fixtureReport);
  });

  it.each([
    ['scanGlobalTools', scanGlobalTools],
    ['checkGlobalUpdates', checkGlobalUpdates],
  ])('%s turns a rejected string into an Error with that message', async (_n, fn) => {
    invokeMock.mockRejectedValue('npm is not installed');
    const err = await fn().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(Error);
    expect((err as Error).message).toBe('npm is not installed');
  });

  it.each([
    ['scanGlobalTools', scanGlobalTools],
    ['checkGlobalUpdates', checkGlobalUpdates],
  ])('%s passes an existing Error through unchanged', async (_n, fn) => {
    const original = new Error('boom');
    invokeMock.mockRejectedValue(original);
    await expect(fn()).rejects.toBe(original);
  });

  it.each([
    ['scanGlobalTools', scanGlobalTools],
    ['checkGlobalUpdates', checkGlobalUpdates],
  ])('%s turns a non-string, non-Error rejection into "Unknown error"', async (_n, fn) => {
    invokeMock.mockRejectedValue({ code: 1 });
    await expect(fn()).rejects.toThrow('Unknown error');
  });
});

describe('v2 fixture', () => {
  it('matches this PC: npm (5), cargo-llvm-cov, empty .NET/uv, pipx unavailable', () => {
    const installed = (e: string) =>
      fixtureReport.tools.filter((t) => t.installed && t.ecosystem === e).map((t) => t.name);
    expect(installed('npm')).toEqual(['Node.js', 'npm', 'npx', 'Angular CLI', 'playwright']);
    expect(installed('cargo')).toEqual(['cargo-llvm-cov']);
    expect(fixtureReport.tools.find((t) => t.id === 'cargo:cargo-llvm-cov')).toMatchObject({
      version: '0.9.2',
      toolchain: 'rust',
    });
    const byId = Object.fromEntries(fixtureReport.ecosystems.map((e) => [e.id, e]));
    expect(byId['dotnet-tool']).toEqual({ id: 'dotnet-tool', available: true, count: 0 });
    expect(byId['uv-tool']).toEqual({ id: 'uv-tool', available: true, count: 0 });
    expect(byId.pipx.available).toBe(false);
    expect(byId.npm.count).toBe(5);
    expect(byId.cargo.count).toBe(1);
  });
});
