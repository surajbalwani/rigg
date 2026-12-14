import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';
import { fixtureToolchains } from './fixtures/toolchains';
import { scanToolchains } from './toolchains';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

beforeEach(() => {
  resetTauriMocks();
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('browser path (outside Tauri)', () => {
  it('resolves the fixture report after a short delay, without invoking', async () => {
    const p = scanToolchains();
    await vi.advanceTimersByTimeAsync(350);
    await expect(p).resolves.toBe(fixtureToolchains);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('does not resolve before the simulated delay', async () => {
    let done = false;
    void scanToolchains().then(() => (done = true));
    await vi.advanceTimersByTimeAsync(349);
    expect(done).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(done).toBe(true);
  });
});

describe('Tauri path', () => {
  beforeEach(() => setTauri(true));

  it('invokes scan_toolchains and returns its result', async () => {
    const report = { ...fixtureToolchains, scannedMs: 1 };
    invokeMock.mockResolvedValue(report);
    await expect(scanToolchains()).resolves.toBe(report);
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith('scan_toolchains');
  });

  it('does not use the fixture delay', async () => {
    invokeMock.mockResolvedValue(fixtureToolchains);
    let done = false;
    void scanToolchains().then(() => (done = true));
    await vi.advanceTimersByTimeAsync(0);
    expect(done).toBe(true);
  });

  it('turns a string error from Rust into an Error', async () => {
    invokeMock.mockRejectedValue('scan failed');
    await expect(scanToolchains()).rejects.toThrow('scan failed');
  });

  it('passes an Error through unchanged', async () => {
    const err = new Error('boom');
    invokeMock.mockRejectedValue(err);
    await expect(scanToolchains()).rejects.toBe(err);
  });

  it('gives a generic message for a non-string, non-Error rejection', async () => {
    invokeMock.mockRejectedValue({ code: 1 });
    await expect(scanToolchains()).rejects.toThrow('Unknown error');
  });
});

describe('fixture mirrors this PC', () => {
  const byId = (id: string) => fixtureToolchains.toolchains.find((t) => t.id === id)!;

  it('lists all eight ids in the contract order', () => {
    expect(fixtureToolchains.toolchains.map((t) => t.id)).toEqual([
      'node',
      'dotnet',
      'python',
      'java',
      'go',
      'rust',
      'bun',
      'deno',
    ]);
  });

  it('Java, Go, Bun and Deno are absent', () => {
    for (const id of ['java', 'go', 'bun', 'deno']) {
      const t = byId(id);
      expect(t.management).toBe('absent');
      expect(t.active).toBeNull();
      expect(t.installed).toEqual([]);
    }
  });

  it('Bun is absent but ~\\code\\web pins it in package.json', () => {
    expect(byId('bun').pins).toEqual([
      { projectPath: '~\\code\\web', file: 'package.json', spec: '1.3', resolved: null },
    ]);
  });

  it('Node is managed with 24.22.3 as default plus 26.13.1 from outside rigg', () => {
    const t = byId('node');
    expect(t.management).toBe('managed');
    expect(t.active?.version).toBe('24.22.3');
    expect(t.installed.map((i) => i.version)).toEqual(['24.22.3', '22.23.5', '20.19.5', '26.13.1']);
    expect(t.installed.find((i) => i.version === '26.13.1')?.source).toBe('node-installer');
    expect(t.installed.find((i) => i.version === '20.19.5')?.phase).toBe('eol');
  });

  it('.NET is detected with SDK 10.0.401 and runtimes 10.0.12 and 8.0.21 (EOL 2026-11-10)', () => {
    const t = byId('dotnet');
    expect(t.management).toBe('detected');
    expect(t.active).toMatchObject({ version: '10.0.401', kind: 'sdk' });
    expect(t.installed.map((i) => [i.version, i.kind])).toEqual([
      ['10.0.401', 'sdk'],
      ['10.0.12', 'runtime'],
      ['8.0.21', 'runtime'],
    ]);
    expect(t.installed[2]).toMatchObject({ phase: 'eol', eolDate: '2026-11-10' });
  });

  it('Python is detected with 3.12.10 (python.org, default) and 3.14.7 (uv)', () => {
    const t = byId('python');
    expect(t.management).toBe('detected');
    expect(t.active).toMatchObject({ version: '3.12.10', source: 'python-org', isDefault: true });
    expect(t.installed.find((i) => i.version === '3.14.7')?.source).toBe('uv');
  });

  it('Rust is delegated to rustup with stable 1.100.0', () => {
    const t = byId('rust');
    expect(t).toMatchObject({ management: 'delegated', manager: 'rustup' });
    expect(t.active?.version).toBe('1.100.0');
  });

  it('has lifecycle lines, project pins and issues for the present toolchains', () => {
    expect(byId('node').lines.map((l) => l.id)).toEqual(['26', '24', '22', '20']);
    expect(byId('node').pins).toHaveLength(3);
    expect(byId('node').issues.length).toBeGreaterThan(0);
    expect(byId('dotnet').lines.map((l) => l.id)).toEqual(['10.0', '9.0', '8.0']);
    expect(byId('python').lines.map((l) => l.id)).toEqual(['3.15', '3.14', '3.13', '3.12']);
    expect(byId('rust').lines).toEqual([]);
  });

  it('every issue belongs to the toolchain that lists it', () => {
    for (const t of fixtureToolchains.toolchains) for (const i of t.issues) expect(i.toolchain).toBe(t.id);
  });
});
