import { afterEach, describe, expect, it } from 'vitest';
import { FakeJobRunner, applyFakeChanges, fakeResolve, getFakeRunner, resetFakeRunner } from './fakeJobs';
import { fixtureToolchains } from './fixtures/toolchains';
import type { ChangedEvent, JobEvent, JobRequest, JobSummary, Stage } from './jobs';

afterEach(() => {
  resetFakeRunner();
  window.history.replaceState(null, '', '/');
});

/** Runs a job to its end and returns every event, plus the final summary. */
async function run(r: FakeJobRunner, req: Parameters<FakeJobRunner['start']>[0]) {
  const events: JobEvent[] = [];
  const changed: ChangedEvent[] = [];
  const off = r.subscribe({ onJob: (e) => events.push(e), onChanged: (e) => changed.push(e) });
  const { jobId } = r.start(req);
  await new Promise<void>((resolve) => {
    const poll = () => (r.list().find((j) => j.jobId === jobId)!.finishedAt ? resolve() : setTimeout(poll, 0));
    poll();
  });
  off();
  const summary = r.list().find((j) => j.jobId === jobId) as JobSummary;
  return { jobId, events, changed, summary };
}

/** Resolves when every job the runner knows has finished. */
const idle = async (r: FakeJobRunner) => {
  while (r.list().some((j) => !j.finishedAt)) await new Promise((resolve) => setTimeout(resolve, 5));
};

const install = (spec: string) => ({ kind: 'install', toolchain: 'node', spec }) as const;
const stagesOf = (events: JobEvent[]) => events.flatMap((e) => (e.type === 'stage' ? [e.stage] : []));
const statesOf = (events: JobEvent[]) => events.flatMap((e) => (e.type === 'state' ? [e.state] : []));

describe('fakeResolve', () => {
  it.each([
    ['lts/*', '24.22.3'],
    ['lts', '24.22.3'],
    ['LTS/Jod', '22.23.5'],
    ['latest', '26.13.1'],
    ['current', '26.13.1'],
    ['22', '22.23.5'],
    ['v22', '22.23.5'],
    ['20.19', '20.19.5'],
    ['20.19.5', '20.19.5'],
    ['>=20', '26.13.1'],
    ['>= 24', '26.13.1'],
  ])('%s resolves to %s', (spec, version) => {
    expect(fakeResolve(spec)).toEqual({ version });
  });

  it('empty input asks for a version', () => {
    expect(fakeResolve('  ')).toEqual({ version: null, reason: 'Enter a version, such as 24 or lts/*.' });
  });

  it.each(['23', '22.99', '20.19.9', 'lts/nonesuch', '>=99'])('%s matches nothing', (spec) => {
    expect(fakeResolve(spec).version).toBeNull();
    expect(fakeResolve(spec).reason).toContain(`No Node.js release matches '${spec}'`);
  });

  it('garbage is not a version', () => {
    expect(fakeResolve('banana').reason).toContain('not a version');
  });
});

describe('the install sequence', () => {
  it('runs index, signature, download with progress, verify, extract, finalize, then succeeds', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { events, summary, changed } = await run(r, install('18'));
    expect(stagesOf(events)).toEqual(['index', 'signature', 'download', 'verify', 'extract', 'finalize']);
    expect(statesOf(events)).toEqual(['queued', 'running', 'succeeded']);
    const last = events.at(-1) as Extract<JobEvent, { type: 'state' }>;
    expect(last.result).toMatchObject({ kind: 'install', version: '18.20.8' }); // the final event carries the result
    expect(events.filter((e) => e.type === 'state' && e.state !== 'succeeded').every((e) => !('result' in e))).toBe(
      true,
    );
    const dl = events.flatMap((e) => (e.type === 'progress' && e.stage === 'download' ? [e.done] : []));
    expect(dl.length).toBeGreaterThan(5);
    expect([...dl].sort((a, b) => a - b)).toEqual(dl);
    expect(dl[dl.length - 1]).toBe(36_400_000);
    const ex = events.filter((e) => e.type === 'progress' && e.stage === 'extract');
    expect(ex.length).toBeGreaterThan(0);
    expect(summary.state).toBe('succeeded');
    expect(summary.result).toMatchObject({ kind: 'install', version: '18.20.8', alreadyInstalled: false });
    expect(changed).toEqual([{ toolchains: ['node'] }]);
  });

  it('installs a new version, adds it to the scan, and does not take over the default', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { summary } = await run(r, install('18'));
    expect(summary.result).toMatchObject({ version: '18.20.8', alreadyInstalled: false, setAsDefault: false });
    const node = r.apply(fixtureToolchains).toolchains.find((t) => t.id === 'node')!;
    expect(node.installed.map((v) => v.version)).toContain('18.20.8');
    expect(node.installed.find((v) => v.version === '18.20.8')).toMatchObject({
      source: 'rigg',
      isDefault: false,
      phase: 'unknown',
    });
    expect(node.active?.version).toBe('24.22.3');
  });

  it("tracks rigg's configured default alongside the scan", async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const cfg = () => r.apply(fixtureToolchains).toolchains.find((t) => t.id === 'node')!.configuredDefault;
    expect(cfg()).toBe('24.22.3');
    await run(r, { kind: 'set-default', toolchain: 'node', version: '22.23.5' });
    expect(cfg()).toBe('22.23.5');
  });

  it('leaves the report alone until something changed', () => {
    expect(applyFakeChanges(fixtureToolchains)).toBe(fixtureToolchains);
    expect(new FakeJobRunner().apply(fixtureToolchains)).toBe(fixtureToolchains);
  });

  it('an install of a version rigg already has skips the download and says so', async () => {
    const { events, summary } = await run(new FakeJobRunner({ scale: 0 }), install('22'));
    expect(stagesOf(events)).toEqual(['index', 'signature']);
    expect(summary.result).toMatchObject({ version: '22.23.5', alreadyInstalled: true, setAsDefault: false });
  });

  it('an unknown version fails with no-match after the release list', async () => {
    const { events, summary } = await run(new FakeJobRunner({ scale: 0 }), install('23'));
    expect(stagesOf(events)).toEqual(['index']);
    expect(summary).toMatchObject({ state: 'failed', error: { code: 'no-match' } });
  });

  it.each(['banana', ''])('"%s" fails with invalid-spec', async (spec) => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), install(spec));
    expect(summary.error?.code).toBe('invalid-spec');
  });

  it('different specs for the same version queue behind each other; the second finds it installed', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const first = r.start(install('18'));
    const second = r.start(install('18.20'));
    await idle(r);
    const done = (id: string) => r.list().find((j) => j.jobId === id)!;
    expect(done(first.jobId).state).toBe('succeeded');
    // Serialised: the second sees it already installed instead of racing it.
    expect(done(second.jobId).result).toMatchObject({ alreadyInstalled: true });
  });

  it('start rejects an identical request that is queued or running with busy, and creates no job', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    r.start(install('18'));
    expect(() => r.start(install(' 18 '))).toThrow(expect.objectContaining({ code: 'busy' }));
    r.start({ kind: 'uninstall', toolchain: 'node', version: '22.23.5' });
    expect(() => r.start({ kind: 'uninstall', toolchain: 'node', version: '22.23.5' })).toThrow();
    expect(() => r.start({ kind: 'uninstall', toolchain: 'node', version: '22.23.5', force: true })).not.toThrow();
    expect(r.list()).toHaveLength(3);
    await idle(r);
    expect(() => r.start(install('18'))).not.toThrow(); // finished: allowed again
    await idle(r);
  });

  it('job ids look like job-N and list is oldest first', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    r.start(install('22'));
    r.start(install('20'));
    expect(r.list().map((j) => j.jobId)).toEqual(['job-1', 'job-2']);
    await idle(r);
  });

  it('emits state queued first, and a cancel while queued skips running and carries the cancelled error', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const events: JobEvent[] = [];
    r.subscribe({ onJob: (e) => events.push(e), onChanged: () => {} });
    r.start(install('18'));
    const b = r.start(install('20'));
    r.cancel(b.jobId);
    await idle(r);
    const mine = events.filter((e) => e.jobId === b.jobId);
    expect(mine.map((e) => (e.type === 'state' ? e.state : e.type))).toEqual(
      ['state', 'cancelled'].map((x) => (x === 'state' ? 'queued' : x)),
    );
    expect((mine[1] as Extract<JobEvent, { type: 'state' }>).error?.code).toBe('cancelled');
  });

  it('every finished job is followed by rigg://changed', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const changed: ChangedEvent[] = [];
    r.subscribe({ onJob: () => {}, onChanged: (e) => changed.push(e) });
    r.start(install('banana'));
    r.start({ kind: 'uninstall', toolchain: 'node', version: '1.2.3' });
    await idle(r);
    expect(changed).toHaveLength(2);
  });

  it('every job kind of Node is supported; a non-Node toolchain reports unsupported', async () => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), {
      kind: 'adopt',
      toolchain: 'python',
      path: 'C:\\x',
    } as never);
    expect(summary).toMatchObject({ state: 'failed', error: { code: 'unsupported' } });
  });

  it('a job kind the fake does not run fails as unsupported, in plain words (no milestone talk)', async () => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), {
      kind: 'something-new',
      toolchain: 'node',
    } as unknown as JobRequest);
    expect(summary).toMatchObject({
      state: 'failed',
      error: { code: 'unsupported', message: '"something-new" isn\'t supported yet.' },
    });
  });
});

describe('the adopt sequence', () => {
  const adopt = (path = 'C:\\Program Files\\nodejs') => ({ kind: 'adopt', toolchain: 'node', path }) as const;

  it('runs verify, copy with byte progress, finalize, then succeeds with the new result shape', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { events, summary, changed } = await run(r, adopt());
    expect(stagesOf(events)).toEqual(['verify', 'copy', 'finalize']);
    expect(statesOf(events)).toEqual(['queued', 'running', 'succeeded']);
    const copy = events.flatMap((e) => (e.type === 'progress' ? [e] : []));
    expect(copy.length).toBeGreaterThan(3);
    expect(copy.every((e) => e.stage === 'copy')).toBe(true);
    const done = copy.map((e) => e.done);
    expect([...done].sort((a, b) => a - b)).toEqual(done);
    expect(copy.at(-1)).toMatchObject({ done: copy.at(-1)!.total, total: expect.any(Number) });
    expect(summary.result).toEqual({
      kind: 'adopt',
      version: '26.13.1',
      from: 'C:\\Program Files\\nodejs',
      to: '~\\AppData\\Local\\rigg\\versions\\node\\26.13.1',
      alreadyInstalled: false,
      setAsDefault: false,
    });
    expect(changed).toEqual([{ toolchains: ['node'] }]);
  });

  it('adds a rigg copy next to the original and leaves the original in place', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    await run(r, adopt());
    const node = r.apply(fixtureToolchains).toolchains.find((t) => t.id === 'node')!;
    const same = node.installed.filter((v) => v.version === '26.13.1');
    expect(same.map((v) => v.source).sort()).toEqual(['node-installer', 'rigg']);
    expect(node.active?.version).toBe('24.22.3');
  });

  it('adopting twice finishes at once with alreadyInstalled and no copy', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    await run(r, adopt());
    const { events, summary } = await run(r, adopt());
    expect(summary.result).toMatchObject({ kind: 'adopt', alreadyInstalled: true, setAsDefault: false });
    expect(events.some((e) => e.type === 'progress')).toBe(false);
  });

  it('a path without node.exe fails with invalid-path', async () => {
    const { summary } = await run(new FakeJobRunner({ scale: 0 }), adopt('D:\\nowhere'));
    expect(summary).toMatchObject({
      state: 'failed',
      error: { code: 'invalid-path', message: 'no node.exe in D:\\nowhere' },
    });
  });

  it('a second adopt of the same folder while one runs is busy', () => {
    const r = new FakeJobRunner({ scale: 0 });
    r.start(adopt());
    let err: unknown = null;
    try {
      r.start(adopt());
    } catch (e) {
      err = e;
    }
    expect(err).toMatchObject({ code: 'busy' });
  });

  it('can fail at the copy stage, part-way through', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    r.failAt('copy');
    const { summary, events } = await run(r, adopt());
    expect(summary.error?.code).toBe('io');
    expect(stagesOf(events)).toEqual(['verify', 'copy']);
  });

  it('cancel stops it and leaves the scan unchanged', async () => {
    const r = new FakeJobRunner({ scale: 1 });
    const { jobId } = r.start(adopt());
    r.cancel(jobId);
    await idle(r);
    expect(r.list()[0]).toMatchObject({ state: 'cancelled', error: { code: 'cancelled' } });
    expect(r.apply(fixtureToolchains)).toEqual(fixtureToolchains);
  });
});

describe('failures at each stage', () => {
  it.each<[Stage, string]>([
    ['index', 'network'],
    ['signature', 'signature'],
    ['download', 'network'],
    ['verify', 'checksum'],
    ['extract', 'extract'],
    ['finalize', 'io'],
  ])('failing at %s ends failed with a %s error and installs nothing', async (stage, code) => {
    const r = new FakeJobRunner({ scale: 0, failAt: { stage } });
    const { events, summary } = await run(r, install('18'));
    expect(summary.state).toBe('failed');
    expect(summary.error?.code).toBe(code);
    expect(summary.error?.message).not.toBe('');
    expect(stagesOf(events).at(-1)).toBe(stage);
    expect(statesOf(events)).toEqual(['queued', 'running', 'failed']);
    expect((events.at(-1) as Extract<JobEvent, { type: 'state' }>).error?.code).toBe(code);
    expect(r.apply(fixtureToolchains)).toBe(fixtureToolchains);
  });

  it('a download failure happens part-way, after some progress', async () => {
    const { events } = await run(new FakeJobRunner({ scale: 0, failAt: { stage: 'download' } }), install('18'));
    const progress = events.filter((e) => e.type === 'progress');
    expect(progress.length).toBeGreaterThan(0);
    expect(progress.length).toBeLessThan(12);
  });

  it('a custom error can be injected and cleared', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    r.failAt('verify', { code: 'checksum', message: 'custom', hint: 'h' });
    expect((await run(r, install('18'))).summary.error).toEqual({ code: 'checksum', message: 'custom', hint: 'h' });
    r.failAt(null);
    expect((await run(r, install('18'))).summary.state).toBe('succeeded');
  });

  it('the failure from the URL (?fail=verify) applies to the shared runner; an unknown stage is ignored', () => {
    window.history.replaceState(null, '', '/?fail=verify');
    expect(getFakeRunner().failure).toEqual({ stage: 'verify', error: undefined });
    resetFakeRunner();
    window.history.replaceState(null, '', '/?fail=nope');
    expect(getFakeRunner().failure).toBeNull();
    expect(getFakeRunner()).toBe(getFakeRunner());
  });
});

describe('cancel', () => {
  it('cancelling mid-download ends cancelled, removes nothing, and stops the progress events', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const events: JobEvent[] = [];
    let id = '';
    r.subscribe({
      onJob: (e) => {
        events.push(e);
        if (e.type === 'progress' && e.stage === 'download' && e.done > 10_000_000)
          expect(r.cancel(id)).toEqual({ cancelled: true });
      },
      onChanged: () => {},
    });
    id = r.start(install('18')).jobId;
    await idle(r);
    const s = r.list()[0];
    expect(s).toMatchObject({ state: 'cancelled', error: { code: 'cancelled' } });
    expect(stagesOf(events)).toEqual(['index', 'signature', 'download']);
    expect(events.filter((e) => e.type === 'progress').length).toBeLessThan(12);
    expect(r.apply(fixtureToolchains)).toBe(fixtureToolchains);
  });

  it('cancelling a queued job never runs it', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const a = r.start(install('18'));
    const b = r.start(install('20'));
    expect(r.cancel(b.jobId)).toEqual({ cancelled: true });
    await idle(r);
    const jobs = r.list();
    expect(jobs.find((j) => j.jobId === a.jobId)?.state).toBe('succeeded');
    expect(jobs.find((j) => j.jobId === b.jobId)).toMatchObject({ state: 'cancelled', startedAt: null });
  });

  it('cancelling a finished or unknown job reports false', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { jobId } = await run(r, install('22'));
    expect(r.cancel(jobId)).toEqual({ cancelled: false });
    expect(r.cancel('nope')).toEqual({ cancelled: false });
  });
});

describe('uninstall and set default', () => {
  const sd = (version: string) => ({ kind: 'set-default', toolchain: 'node', version }) as const;
  const un = (version: string, force?: boolean) =>
    ({ kind: 'uninstall', toolchain: 'node', version, ...(force ? { force } : {}) }) as const;
  const node = (r: FakeJobRunner) => r.apply(fixtureToolchains).toolchains.find((t) => t.id === 'node')!;

  it('uninstalls a non-default rigg version', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const { summary } = await run(r, un('22.23.5'));
    expect(summary.result).toEqual({ kind: 'uninstall', version: '22.23.5', clearedDefault: false });
    expect(node(r).installed.map((v) => v.version)).not.toContain('22.23.5');
  });

  it('refuses the default with is-default and a hint, then removes it when forced', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const refused = (await run(r, un('24.22.3'))).summary;
    expect(refused.error).toMatchObject({ code: 'is-default' });
    expect(refused.error?.message).toBe('node v24.22.3 is the global default'); // same wording as the core
    expect(refused.error?.hint).toBe('Set another default first, or uninstall with force');
    const forced = (await run(r, un('24.22.3', true))).summary;
    expect(forced.result).toEqual({ kind: 'uninstall', version: '24.22.3', clearedDefault: true });
    expect(node(r).active).toBeNull();
    expect(node(r).installed.some((v) => v.isDefault)).toBe(false);
  });

  it('cannot remove what rigg did not install', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    expect((await run(r, un('26.13.1'))).summary.error?.code).toBe('not-installed');
    expect((await run(r, un('1.2.3'))).summary.error?.code).toBe('not-installed');
  });

  it('sets the default, and rejects a version that is not installed', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    expect((await run(r, sd('22.23.5'))).summary.result).toEqual({ kind: 'set-default', version: '22.23.5' });
    const n = node(r);
    expect(n.active?.version).toBe('22.23.5');
    expect(n.installed.filter((v) => v.isDefault).map((v) => v.version)).toEqual(['22.23.5']);
    expect((await run(r, sd('1.2.3'))).summary.error?.code).toBe('not-installed');
  });

  it('after the default is gone, the next install becomes the default', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    await run(r, un('24.22.3', true));
    const { summary } = await run(r, install('18'));
    expect(summary.result).toMatchObject({ setAsDefault: true });
    expect(node(r).active?.version).toBe('18.20.8');
  });

  it('reinstalling a removed version brings it back', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    await run(r, un('22.23.5'));
    await run(r, install('22'));
    expect(node(r).installed.map((v) => v.version)).toContain('22.23.5');
  });
});

describe('resolve and subscribe', () => {
  it('resolve previews Node and refuses other toolchains', () => {
    const r = new FakeJobRunner();
    expect(r.resolve('node', 'lts/*')).toEqual({ version: '24.22.3' });
    expect(r.resolve('python', '3')).toMatchObject({ version: null });
  });

  it('unsubscribing stops delivery', async () => {
    const r = new FakeJobRunner({ scale: 0 });
    const seen: JobEvent[] = [];
    const off = r.subscribe({ onJob: (e) => seen.push(e), onChanged: () => {} });
    off();
    await new Promise<void>((resolve) => {
      r.start(install('22'));
      setTimeout(resolve, 100);
    });
    expect(seen).toEqual([]);
  });
});
