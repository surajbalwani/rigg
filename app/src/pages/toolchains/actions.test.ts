import { describe, expect, it } from 'vitest';
import type { JobView } from '../../state/jobsReducer';
import { TODAY, makeLine, makeToolchain, makeVersion } from '../../test/toolchains';
import {
  activityOf,
  canAct,
  errorText,
  formatBytes,
  moveSuggestion,
  presetsFor,
  progressText,
  stepsOf,
} from './actions';

const job = (over: Partial<JobView> = {}): JobView => ({
  jobId: 'j',
  request: null,
  version: null,
  state: 'running',
  stage: null,
  seen: [],
  progress: null,
  step: null,
  logs: [],
  result: null,
  error: null,
  settled: false,
  watch: null,
  offerDefault: false,
  ...over,
});

// TODAY is 2026-11-21.
const SPANS = {
  current: ['2026-01-01', '2027-01-01'],
  active: ['2025-01-01', '2027-06-01'],
  maintenance: ['2024-01-01', '2027-12-01'],
  eol: ['2020-01-01', '2021-01-01'],
} as const;
const line = (id: string, phase: keyof typeof SPANS) =>
  makeLine({
    id,
    label: `Node ${id}`,
    latest: `${id}.1.0`,
    phases: [{ phase: phase === 'eol' ? 'active' : phase, from: SPANS[phase][0], to: SPANS[phase][1] }],
  });

describe('canAct', () => {
  it('only a managed Node toolchain can act', () => {
    expect(canAct(makeToolchain('node', { management: 'managed' }))).toBe(true);
    expect(canAct(makeToolchain('node', { management: 'detected' }))).toBe(false);
    expect(canAct(makeToolchain('python', { management: 'managed' }))).toBe(false);
  });
});

describe('stepsOf', () => {
  const statuses = (j: JobView) => stepsOf(j).map((s) => `${s.stage}:${s.status}`);
  it('hides index unless it ran', () => {
    expect(stepsOf(job()).map((s) => s.stage)).toEqual(['signature', 'download', 'verify', 'extract', 'finalize']);
    expect(stepsOf(job({ seen: ['index'], stage: 'index' })).map((s) => s.stage)[0]).toBe('index');
  });
  it('marks earlier stages done, the current active, later pending', () => {
    expect(statuses(job({ stage: 'download', seen: ['signature', 'download'] }))).toEqual([
      'signature:done',
      'download:active',
      'verify:pending',
      'extract:pending',
      'finalize:pending',
    ]);
  });
  it('nothing started: all pending', () => {
    expect(statuses(job()).every((s) => s.endsWith('pending'))).toBe(true);
  });
  it('a failed or cancelled job stops at its stage', () => {
    expect(statuses(job({ state: 'failed', stage: 'verify' }))).toContain('verify:failed');
    expect(statuses(job({ state: 'cancelled', stage: 'download' }))).toContain('download:failed');
  });
  it('success: everything done', () => {
    expect(statuses(job({ state: 'succeeded', stage: 'finalize' })).every((s) => s.endsWith('done'))).toBe(true);
  });
});

describe('formatting', () => {
  it('formatBytes', () => {
    expect(formatBytes(12_400_000)).toBe('12.4 MB');
    expect(formatBytes(512_000)).toBe('512 KB');
    expect(formatBytes(-5)).toBe('0 KB');
  });
  it('progressText', () => {
    expect(progressText({ stage: 'download', done: 12_400_000, total: 36_400_000 })).toBe('12.4 of 36.4 MB');
    expect(progressText({ stage: 'download', done: 12_400_000, total: null })).toBe('12.4 MB');
    expect(progressText({ stage: 'download', done: 300_000, total: 800_000 })).toBe('300 of 800 KB');
    expect(progressText({ stage: 'extract', done: 320, total: 2840 })).toBe('320 of 2,840 files');
    expect(progressText({ stage: 'extract', done: 320, total: null })).toBe('320 files');
  });
});

describe('errorText', () => {
  it('root cause first, with the hint', () => {
    expect(errorText({ code: 'network', message: 'reset', hint: 'Retry' })).toEqual({
      title: "That didn't work",
      message: 'reset',
      hint: 'Retry',
    });
  });
  it('busy gets a calm title and a fallback hint', () => {
    expect(errorText({ code: 'busy', message: 'busy', hint: null })).toMatchObject({
      title: 'Already in progress',
      hint: expect.stringMatching(/Wait/),
    });
    expect(errorText({ code: 'busy', message: 'busy', hint: 'Mine' }).hint).toBe('Mine');
  });
  it('cancelled and missing errors', () => {
    expect(errorText({ code: 'cancelled', message: 'x', hint: null }).title).toBe('Cancelled');
    expect(errorText(null).message).toMatch(/without saying why/);
  });
});

describe('presetsFor', () => {
  it('lists LTS, Latest, then lines that still get fixes, newest first', () => {
    const t = makeToolchain('node', {
      lines: [line('20', 'eol'), line('22', 'maintenance'), line('24', 'active'), line('26', 'current')],
    });
    expect(presetsFor(t, TODAY).map((p) => `${p.label}=${p.spec}`)).toEqual([
      'Latest LTS=lts/*',
      'Latest=latest',
      'Node 26=26',
      'Node 24=24',
      'Node 22=22',
    ]);
  });
  it('works with no lifecycle data', () => {
    expect(presetsFor(makeToolchain('node'), TODAY)).toHaveLength(2);
  });
});

describe('moveSuggestion', () => {
  const lines = [line('20', 'eol'), line('22', 'maintenance'), line('24', 'active'), line('26', 'current')];
  const eol = makeVersion({ version: '20.19.5', phase: 'eol', source: 'rigg' });
  it('only end-of-life rows get one', () => {
    const t = makeToolchain('node', { lines, installed: [eol] });
    expect(moveSuggestion(t, makeVersion({ version: '22.1.0', phase: 'maintenance' }), TODAY)).toBeNull();
  });
  it('suggests installing the newest actively supported line', () => {
    const t = makeToolchain('node', { lines, installed: [eol] });
    expect(moveSuggestion(t, eol, TODAY)).toEqual({
      label: 'Move to 24',
      action: { kind: 'install', spec: '24', version: '24.1.0' },
    });
  });
  it('falls back to a maintenance line', () => {
    const t = makeToolchain('node', { lines: [line('20', 'eol'), line('22', 'maintenance')], installed: [eol] });
    expect(moveSuggestion(t, eol, TODAY)?.label).toBe('Move to 22');
  });
  it('suggests setting the default when rigg already has that line, and nothing when it already is the default', () => {
    const have = makeVersion({ version: '24.3.0', source: 'rigg' });
    expect(moveSuggestion(makeToolchain('node', { lines, installed: [eol, have] }), eol, TODAY)?.action).toEqual({
      kind: 'set-default',
      version: '24.3.0',
    });
    expect(
      moveSuggestion(makeToolchain('node', { lines, installed: [eol, { ...have, isDefault: true }] }), eol, TODAY),
    ).toBeNull();
  });
  it('an install of that line outside rigg does not count', () => {
    const outside = makeVersion({ version: '24.3.0', source: 'node-installer' });
    expect(moveSuggestion(makeToolchain('node', { lines, installed: [eol, outside] }), eol, TODAY)?.action.kind).toBe(
      'install',
    );
  });
  it('nothing to suggest without a supported line', () => {
    expect(
      moveSuggestion(makeToolchain('node', { lines: [line('20', 'eol')], installed: [eol] }), eol, TODAY),
    ).toBeNull();
  });
});

describe('adopt jobs in the stepper', () => {
  const adopt = (over: Partial<JobView> = {}) =>
    job({ request: { kind: 'adopt', toolchain: 'node', path: 'C:\\n' }, ...over });

  it('shows verify, copy, finalize only, in that order', () => {
    expect(
      stepsOf(adopt({ stage: 'copy', seen: ['verify', 'copy'] })).map((s) => [s.stage, s.label, s.status]),
    ).toEqual([
      ['verify', 'Verify', 'done'],
      ['copy', 'Copy', 'active'],
      ['finalize', 'Finish', 'pending'],
    ]);
  });

  describe('global (npm) jobs', () => {
    const global = (over: Partial<JobView> = {}) =>
      job({
        request: {
          kind: 'global-install',
          toolchain: 'node',
          nodeVersion: '24.22.3',
          package: 'typescript',
          spec: null,
        },
        ...over,
      });
    it.each([
      { kind: 'global-install', toolchain: 'node', nodeVersion: '24.22.3', package: 'a', spec: null },
      { kind: 'global-update', toolchain: 'node', nodeVersion: '24.22.3', package: 'a' },
      { kind: 'global-uninstall', toolchain: 'node', nodeVersion: '24.22.3', package: 'a' },
    ] as const)('%j shows only npm then finalize', (request) => {
      expect(stepsOf(job({ request })).map((s) => [s.stage, s.label])).toEqual([
        ['npm', 'npm'],
        ['finalize', 'Finish'],
      ]);
    });
    it('follows the stage and ends done', () => {
      expect(stepsOf(global({ stage: 'npm' })).map((s) => s.status)).toEqual(['active', 'pending']);
      expect(stepsOf(global({ stage: 'finalize' })).map((s) => s.status)).toEqual(['done', 'active']);
      expect(stepsOf(global({ state: 'succeeded', stage: 'finalize' })).map((s) => s.status)).toEqual(['done', 'done']);
      expect(stepsOf(global({ state: 'failed', stage: 'npm' })).map((s) => s.status)).toEqual(['failed', 'pending']);
    });
    it('install jobs never show the npm step', () => {
      expect(stepsOf(job({ stage: 'extract' })).map((s) => s.stage)).not.toContain('npm');
    });
    it('the screen reader activity says npm is running', () => {
      expect(activityOf(global({ stage: 'npm' }))).toBe('Running npm');
    });
  });

  it('install jobs never show the copy step', () => {
    expect(stepsOf(job({ stage: 'extract' })).map((s) => s.stage)).not.toContain('copy');
  });

  it('a failed copy marks the copy step', () => {
    expect(stepsOf(adopt({ stage: 'copy', state: 'failed' })).map((s) => s.status)).toEqual([
      'done',
      'failed',
      'pending',
    ]);
  });

  it('all done on success', () => {
    expect(stepsOf(adopt({ stage: 'finalize', state: 'succeeded' })).every((s) => s.status === 'done')).toBe(true);
  });

  it('copy progress is in bytes', () => {
    expect(progressText({ stage: 'copy', done: 49_000_000, total: 98_000_000 })).toBe('49.0 of 98.0 MB');
    expect(progressText({ stage: 'copy', done: 2_000_000, total: null })).toBe('2.0 MB');
  });
});

describe('errorText for invalid-path', () => {
  it('keeps the root cause first and offers a way forward when there is no hint', () => {
    expect(errorText({ code: 'invalid-path', message: 'no node.exe in D:\\x', hint: null })).toEqual({
      title: "That folder can't be adopted",
      message: 'no node.exe in D:\\x',
      hint: 'Pick the folder that holds node.exe.',
    });
  });
  it('prefers the core hint', () => {
    expect(errorText({ code: 'invalid-path', message: 'm', hint: 'h' }).hint).toBe('h');
  });
});
