import { beforeEach, describe, expect, it } from 'vitest';
import { adoptPreview, type AdoptPlan } from './adopt';
import { FakeJobRunner, resetFakeRunner } from './fakeJobs';
import { JobStartError } from './jobs';
import { invokeMock, resetTauriMocks, setTauri } from '../test/tauri';
import { vi } from 'vitest';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);

const PLAN: AdoptPlan = {
  version: '26.13.1',
  from: 'C:\\Program Files\\nodejs',
  to: 'C:\\rigg\\versions\\node\\26.13.1',
  bytes: 98_000_000,
  files: 1234,
  alreadyInstalled: false,
  willSetDefault: false,
  warnings: [],
};

beforeEach(() => {
  resetTauriMocks();
  resetFakeRunner(new FakeJobRunner({ scale: 0 }));
});

describe('adoptPreview in the app', () => {
  it('calls adopt_preview with the toolchain and path and returns the plan', async () => {
    setTauri(true);
    invokeMock.mockResolvedValue(PLAN);
    await expect(adoptPreview('node', 'C:\\Program Files\\nodejs')).resolves.toEqual(PLAN);
    expect(invokeMock).toHaveBeenCalledWith('adopt_preview', { toolchain: 'node', path: 'C:\\Program Files\\nodejs' });
  });

  it('turns a refusal into a JobStartError with code, message and hint', async () => {
    setTauri(true);
    invokeMock.mockRejectedValue({
      code: 'invalid-path',
      message: 'no node.exe in C:\\x',
      hint: 'Pick the folder that holds node.exe.',
    });
    const err = await adoptPreview('node', 'C:\\x').catch((e) => e);
    expect(err).toBeInstanceOf(JobStartError);
    expect(err.error).toEqual({
      code: 'invalid-path',
      message: 'no node.exe in C:\\x',
      hint: 'Pick the folder that holds node.exe.',
    });
  });
});

describe('adoptPreview in the browser', () => {
  it('returns a normal plan for a scanned outside install', async () => {
    const plan = await adoptPreview('node', 'C:\\Program Files\\nodejs');
    expect(plan).toMatchObject({
      version: '26.13.1',
      from: 'C:\\Program Files\\nodejs',
      alreadyInstalled: false,
      willSetDefault: false,
    });
    expect(plan.to).toMatch(/versions\\node\\26\.13\.1$/);
    expect(plan.bytes).toBeGreaterThan(1_000_000);
    expect(plan.files).toBeGreaterThan(0);
    expect(plan.warnings.length).toBeGreaterThan(0);
  });

  it('accepts the node.exe path too', async () => {
    await expect(adoptPreview('node', 'C:\\Program Files\\nodejs\\node.exe')).resolves.toMatchObject({
      version: '26.13.1',
    });
  });

  it('refuses a folder without node.exe with invalid-path', async () => {
    const err = await adoptPreview('node', 'D:\\nowhere').catch((e) => e);
    expect(err).toBeInstanceOf(JobStartError);
    expect(err.error).toMatchObject({ code: 'invalid-path', message: 'no node.exe in D:\\nowhere' });
    expect(err.error.hint).toEqual(expect.any(String));
  });

  it('refuses a toolchain other than node with unsupported', async () => {
    const err = await adoptPreview('python' as 'node', 'C:\\x').catch((e) => e);
    expect(err.error.code).toBe('unsupported');
  });

  it('says alreadyInstalled once rigg holds that version', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    resetFakeRunner(r);
    r.start({ kind: 'adopt', toolchain: 'node', path: 'C:\\Program Files\\nodejs' });
    while (r.list().some((j) => !j.finishedAt)) await new Promise((res) => setTimeout(res, 2));
    await expect(adoptPreview('node', 'C:\\Program Files\\nodejs')).resolves.toMatchObject({ alreadyInstalled: true });
  });
});
