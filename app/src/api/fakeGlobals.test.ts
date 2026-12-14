import { afterEach, describe, expect, it } from 'vitest';
import { FakeJobRunner, applyFakeGlobals, resetFakeRunner } from './fakeJobs';
import { fixtureReport } from './fixtures/globalTools';
import type { ChangedEvent, JobEvent, JobRequest, JobSummary } from './jobs';

afterEach(() => resetFakeRunner());

async function run(r: FakeJobRunner, req: JobRequest) {
  const events: JobEvent[] = [];
  const changed: ChangedEvent[] = [];
  const off = r.subscribe({ onJob: (e) => events.push(e), onChanged: (e) => changed.push(e) });
  const { jobId } = r.start(req);
  await new Promise<void>((resolve) => {
    const poll = () => (r.list().find((j) => j.jobId === jobId)!.finishedAt ? resolve() : setTimeout(poll, 0));
    poll();
  });
  off();
  return { jobId, events, changed, summary: r.list().find((j) => j.jobId === jobId) as JobSummary };
}

const gi = (pkg: string, nodeVersion = '24.22.3', spec: string | null = null): JobRequest => ({
  kind: 'global-install',
  toolchain: 'node',
  nodeVersion,
  package: pkg,
  spec,
});
const gu = (pkg: string, nodeVersion = '24.22.3'): JobRequest => ({
  kind: 'global-update',
  toolchain: 'node',
  nodeVersion,
  package: pkg,
});
const gr = (pkg: string, nodeVersion = '24.22.3'): JobRequest => ({
  kind: 'global-uninstall',
  toolchain: 'node',
  nodeVersion,
  package: pkg,
});
const stages = (events: JobEvent[]) => events.flatMap((e) => (e.type === 'stage' ? [e.stage] : []));
const names = (r: FakeJobRunner, v: string) =>
  r
    .globals()
    .find((g) => g.nodeVersion === v)!
    .packages.map((p) => p.name);

describe('fixtures', () => {
  it('has two rigg Node versions with different packages plus a shared npm folder', () => {
    const g = fixtureReport.nodeGlobals;
    expect(g.length).toBeGreaterThanOrEqual(2);
    const sets = g.map((x) => x.packages.map((p) => p.name).join());
    expect(new Set(sets).size).toBeGreaterThanOrEqual(2);
    expect(fixtureReport.sharedGlobals?.packages.length).toBeGreaterThan(0);
    expect(fixtureReport.sharedGlobals?.prefix).toContain('npm');
  });
  it('lists nodeGlobals newest first, like the contract', () => {
    const v = fixtureReport.nodeGlobals.map((x) => x.nodeVersion);
    expect(v).toEqual([...v].sort((a, b) => a.localeCompare(b, undefined, { numeric: true })).reverse());
  });
});

describe('global-install', () => {
  it('replays npm (with log lines) then finalize, and returns the installed version and bins', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { events, summary, changed } = await run(r, gi('serve', '22.23.5'));
    expect(stages(events)).toEqual(['npm', 'finalize']);
    expect(events.filter((e) => e.type === 'progress')).toEqual([]);
    expect(events.filter((e) => e.type === 'log').length).toBeGreaterThanOrEqual(2);
    expect(summary.state).toBe('succeeded');
    expect(summary.result).toEqual({
      kind: 'global-install',
      nodeVersion: '22.23.5',
      package: 'serve',
      version: '14.2.4',
      bins: ['serve'],
    });
    expect(changed).toEqual([{ toolchains: ['node'] }]);
    expect(names(r, '22.23.5')).toContain('serve');
  });

  it('a given exact spec is the version installed', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { summary } = await run(r, gi('serve', '24.22.3', '13.0.0'));
    expect(summary.result).toMatchObject({ version: '13.0.0' });
  });

  it('a non-exact spec resolves to the package latest', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { summary } = await run(r, gi('typescript', '22.23.5', 'latest'));
    expect(summary.result).toMatchObject({ version: '6.0.2' });
  });

  it('installing over an existing package replaces its version', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    await run(r, gi('typescript', '24.22.3', '5.0.0'));
    const p = r
      .globals()
      .find((g) => g.nodeVersion === '24.22.3')!
      .packages.filter((x) => x.name === 'typescript');
    expect(p).toHaveLength(1);
    expect(p[0].version).toBe('5.0.0');
  });

  it('a package that does not exist fails with no-match and changes nothing', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const before = names(r, '24.22.3');
    const { summary, events } = await run(r, gi('does-not-exist'));
    expect(summary.state).toBe('failed');
    expect(summary.error).toMatchObject({ code: 'no-match' });
    expect(summary.error?.message).toContain('does-not-exist');
    expect(events.some((e) => e.type === 'log')).toBe(true);
    expect(names(r, '24.22.3')).toEqual(before);
  });

  it('an unknown Node version is not-installed', async () => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), gi('serve', '18.0.0'));
    expect(summary.error).toEqual({
      code: 'not-installed',
      message: 'Node 18.0.0 is not installed by rigg',
      hint: null,
    });
  });

  it.each(['Bad Name', '', 'a;b'])('invalid package %j is invalid-spec', async (pkg) => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), gi(pkg));
    expect(summary.error?.code).toBe('invalid-spec');
  });

  it('a spec with shell metacharacters is invalid-spec', async () => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), gi('serve', '24.22.3', '1.0.0&calc'));
    expect(summary.error?.code).toBe('invalid-spec');
  });

  it('failAt npm injects the failure there', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    r.failAt('npm');
    const { summary, events } = await run(r, gi('serve'));
    expect(summary.state).toBe('failed');
    expect(summary.error?.code).toBe('io');
    expect(stages(events)).toEqual(['npm']);
  });

  it('an identical request while one is running is busy', () => {
    const r = new FakeJobRunner({ scale: 0 });
    r.start(gi('serve'));
    expect(() => r.start(gi('serve'))).toThrowError(expect.objectContaining({ code: 'busy' }));
    expect(() => r.start(gi('serve', '22.23.5'))).not.toThrow();
  });
});

describe('global-update and global-uninstall', () => {
  it('update installs latest', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { summary, events } = await run(r, gu('typescript'));
    expect(stages(events)).toEqual(['npm', 'finalize']);
    expect(summary.result).toMatchObject({
      kind: 'global-update',
      nodeVersion: '24.22.3',
      package: 'typescript',
      version: '6.0.2',
    });
    expect(
      r
        .globals()
        .find((g) => g.nodeVersion === '24.22.3')!
        .packages.find((p) => p.name === 'typescript')?.version,
    ).toBe('6.0.2');
  });

  it('updating a package that is not installed there is not-installed', async () => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), gu('serve'));
    expect(summary.error?.code).toBe('not-installed');
  });

  it('uninstall removes the package and reports its bins', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { summary } = await run(r, gr('typescript'));
    expect(summary.result).toEqual({
      kind: 'global-uninstall',
      nodeVersion: '24.22.3',
      package: 'typescript',
      removedBins: ['tsc', 'tsserver'],
    });
    expect(names(r, '24.22.3')).not.toContain('typescript');
    expect(names(r, '22.23.5')).toContain('typescript'); // other versions untouched
  });

  it('uninstalling a package that is not installed is not-installed', async () => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), gr('serve'));
    expect(summary.error?.code).toBe('not-installed');
  });
});

describe('cancel', () => {
  it('cancelling during npm ends cancelled and changes nothing', async () => {
    const r = new FakeJobRunner({ scale: 1 });
    const before = names(r, '24.22.3');
    const { jobId } = r.start(gi('serve'));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(r.cancel(jobId)).toEqual({ cancelled: true });
    while (!r.list()[0].finishedAt) await new Promise((resolve) => setTimeout(resolve, 5));
    expect(r.list()[0].state).toBe('cancelled');
    expect(names(r, '24.22.3')).toEqual(before);
  });
});

describe('applyFakeGlobals', () => {
  it('returns the report unchanged when the runner changed nothing', () => {
    expect(applyFakeGlobals(fixtureReport)).toBe(fixtureReport);
    resetFakeRunner(new FakeJobRunner({ scale: 0 }));
    expect(applyFakeGlobals(fixtureReport)).toBe(fixtureReport);
  });

  it('shows what jobs changed', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    resetFakeRunner(r);
    await run(r, gi('serve', '22.23.5'));
    const out = applyFakeGlobals(fixtureReport);
    expect(out).not.toBe(fixtureReport);
    expect(out.nodeGlobals.find((g) => g.nodeVersion === '22.23.5')!.packages.map((p) => p.name)).toContain('serve');
    expect(out.sharedGlobals).toEqual(fixtureReport.sharedGlobals);
    expect(
      fixtureReport.nodeGlobals.find((g) => g.nodeVersion === '22.23.5')!.packages.map((p) => p.name),
    ).not.toContain('serve');
  });
});
