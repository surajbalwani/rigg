import { describe, expect, it } from 'vitest';
import type { JobError, JobEvent, JobRequest, JobResult, JobSummary } from '../api/jobs';
import {
  initialJobs,
  isActive,
  jobsReducer,
  noticeFor,
  requestVersion,
  type JobsAction,
  type JobsState,
  type JobView,
} from './jobsReducer';

const INSTALL: JobRequest = { kind: 'install', toolchain: 'node', spec: '22' };
const run = (actions: JobsAction[], from: JobsState = initialJobs) => actions.reduce(jobsReducer, from);
const ev = (event: JobEvent): JobsAction => ({ type: 'event', event });
const registered = (
  jobId = 'j',
  request: JobRequest = INSTALL,
  over: Partial<Extract<JobsAction, { type: 'registered' }>> = {},
): JobsAction => ({
  type: 'registered',
  jobId,
  request,
  version: null,
  watch: null,
  offerDefault: false,
  ...over,
});
const stage = (s: Extract<JobEvent, { type: 'stage' }>['stage'], jobId = 'j'): JobsAction =>
  ev({ jobId, type: 'stage', stage: s });
const progress = (
  done: number,
  total: number | null = 100,
  st: 'download' | 'extract' | 'copy' = 'download',
  jobId = 'j',
): JobsAction => ev({ jobId, type: 'progress', stage: st, done, total });
const state = (s: Extract<JobEvent, { type: 'state' }>['state'], jobId = 'j'): JobsAction =>
  ev({ jobId, type: 'state', state: s });
const summary = (over: Partial<JobSummary> = {}): JobSummary => ({
  jobId: 'j',
  request: INSTALL,
  state: 'succeeded',
  startedAt: null,
  finishedAt: null,
  result: { kind: 'install', version: '22.23.5', path: 'p', alreadyInstalled: false, setAsDefault: false },
  error: null,
  ...over,
});
const view = (s: JobsState, id = 'j'): JobView => s.jobs[id];

describe('events', () => {
  it('follows a full install in order', () => {
    let s = run([
      registered(),
      state('running'),
      stage('index'),
      stage('signature'),
      stage('download'),
      progress(10),
      progress(60),
    ]);
    expect(view(s)).toMatchObject({
      state: 'running',
      stage: 'download',
      seen: ['index', 'signature', 'download'],
      progress: { stage: 'download', done: 60, total: 100 },
    });
    s = run([stage('verify'), stage('extract'), progress(5, 20, 'extract'), stage('finalize'), state('succeeded')], s);
    expect(view(s)).toMatchObject({ state: 'succeeded', stage: 'finalize' });
    expect(isActive(view(s))).toBe(false);
  });

  it('index is optional: it is only in `seen` when it ran', () => {
    expect(view(run([stage('signature')])).seen).toEqual(['signature']);
  });

  it('tolerates events for a job it has not heard of yet, then learns the request', () => {
    const s = run([stage('download'), progress(5), registered('j', INSTALL, { version: '22.23.5' })]);
    expect(view(s)).toMatchObject({ request: INSTALL, version: '22.23.5', stage: 'download', progress: { done: 5 } });
    expect(s.order).toEqual(['j']);
  });

  it('a dropped stage event is fine: progress implies its stage', () => {
    const s = run([stage('signature'), progress(40)]);
    expect(view(s)).toMatchObject({ stage: 'download', seen: ['signature', 'download'] });
  });

  it('throttled or reordered progress never moves the bar backwards, and total updates', () => {
    const s = run([progress(50), progress(30), progress(70, 120)]);
    expect(view(s).progress).toEqual({ stage: 'download', done: 70, total: 120 });
  });

  it('progress restarts when the stage changes (extract after download)', () => {
    const s = run([progress(100), progress(3, 40, 'extract')]);
    expect(view(s)).toMatchObject({ stage: 'extract', progress: { stage: 'extract', done: 3, total: 40 } });
  });

  it('a late event from an earlier stage is ignored', () => {
    const s = run([stage('extract'), stage('download'), progress(99, 100, 'download')]);
    expect(view(s)).toMatchObject({ stage: 'extract', progress: null });
  });

  it('an unknown total is kept as null', () => {
    expect(view(run([progress(5, null)])).progress).toEqual({ stage: 'download', done: 5, total: null });
  });

  it('terminal states are final: a late running/queued does not revive the job', () => {
    for (const end of ['succeeded', 'failed', 'cancelled'] as const) {
      const s = run([state(end), state('running'), state('queued')]);
      expect(view(s).state).toBe(end);
    }
    expect(view(run([state('failed'), state('succeeded')])).state).toBe('succeeded'); // terminal to terminal is allowed
  });

  it('keeps log lines', () => {
    const s = run([ev({ jobId: 'j', type: 'log', level: 'warn', message: 'slow mirror' })]);
    expect(view(s).logs).toEqual([{ level: 'warn', message: 'slow mirror' }]);
  });

  it('does not change state for an event that changes nothing', () => {
    const s = run([stage('download')]);
    expect(jobsReducer(s, stage('signature'))).toBe(s);
  });

  it('orders jobs newest first', () => {
    expect(run([registered('a'), registered('b'), registered('a')]).order).toEqual(['b', 'a']);
  });
});

describe('final state event carries the result or error', () => {
  const ok = { kind: 'install', version: '22.23.5', path: 'p', alreadyInstalled: false, setAsDefault: false } as const;
  const finalEvent = (e: Partial<Extract<JobEvent, { type: 'state' }>>): JobsAction =>
    ev({ jobId: 'j', type: 'state', state: 'succeeded', ...e });

  it('stores result and error from the event', () => {
    expect(view(run([registered(), finalEvent({ result: ok })])).result).toEqual(ok);
    const error: JobError = { code: 'checksum', message: 'bad', hint: null };
    expect(view(run([registered(), finalEvent({ state: 'failed', error })])).error).toEqual(error);
  });

  it('a state event without a payload keeps what is there', () => {
    expect(view(run([registered(), finalEvent({ result: ok }), finalEvent({})])).result).toEqual(ok);
  });

  it('settles from the event alone: a summary of null finishes with the event payload', () => {
    const s = run([registered(), finalEvent({ result: ok }), { type: 'summary', jobId: 'j', summary: null }]);
    expect(view(s)).toMatchObject({ settled: true, result: ok });
    expect(s.notices[0].title).toBe('Installed Node.js 22.23.5');
    const error: JobError = { code: 'extract', message: 'disk full', hint: 'Free space' };
    const f = run([
      registered(),
      finalEvent({ state: 'failed', error }),
      { type: 'summary', jobId: 'j', summary: null },
    ]);
    expect(f.notices[0].detail).toBe('disk full Free space');
  });

  it('if the final event beats start_job, finishing waits for the request, then notifies with the right watch mode', () => {
    const early = run([finalEvent({ result: ok }), { type: 'summary', jobId: 'j', summary: null }]);
    expect(view(early).settled).toBe(false);
    expect(early.notices).toEqual([]);
    const done = jobsReducer(early, registered('j', INSTALL, { watch: 'all' }));
    expect(view(done).settled).toBe(true);
    expect(done.notices).toEqual([]); // watched by a dialog: no toast
    const toasted = jobsReducer(early, registered('j', INSTALL));
    expect(toasted.notices).toHaveLength(1);
  });

  it('a cancelled job from the event reads as cancelled', () => {
    const s = run([
      registered(),
      state('queued'),
      finalEvent({ state: 'cancelled', error: { code: 'cancelled', message: 'Cancelled.', hint: null } }),
      { type: 'summary', jobId: 'j', summary: null },
    ]);
    expect(view(s)).toMatchObject({ state: 'cancelled', settled: true });
    expect(s.notices[0].tone).toBe('info');
  });
});

describe('failure at each stage', () => {
  const err: JobError = { code: 'network', message: 'connection reset', hint: 'Retry' };
  it.each(['index', 'signature', 'download', 'verify', 'extract', 'finalize'] as const)(
    'failing at %s keeps the stage and the error',
    (st) => {
      const s = run([
        registered(),
        state('running'),
        stage(st),
        state('failed'),
        { type: 'summary', jobId: 'j', summary: summary({ state: 'failed', result: null, error: err }) },
      ]);
      expect(view(s)).toMatchObject({ state: 'failed', stage: st, error: err, settled: true });
      expect(s.notices).toHaveLength(1);
      expect(s.notices[0]).toMatchObject({
        tone: 'error',
        title: "Couldn't install Node.js 22",
        detail: 'connection reset Retry',
      });
    },
  );
});

describe('summary', () => {
  it('fills the result and raises a success toast', () => {
    const s = run([registered(), state('succeeded'), { type: 'summary', jobId: 'j', summary: summary() }]);
    expect(view(s)).toMatchObject({ settled: true, result: { kind: 'install', version: '22.23.5' } });
    expect(s.notices[0]).toMatchObject({ tone: 'success', title: 'Installed Node.js 22.23.5', action: null });
  });

  it('is applied once', () => {
    const base = run([registered(), state('succeeded'), { type: 'summary', jobId: 'j', summary: summary() }]);
    expect(jobsReducer(base, { type: 'summary', jobId: 'j', summary: summary() })).toBe(base);
  });

  it('ignores a summary for an unknown job', () => {
    expect(jobsReducer(initialJobs, { type: 'summary', jobId: 'zzz', summary: summary() })).toBe(initialJobs);
  });

  it('without a summary a failed job still gets a message', () => {
    const s = run([registered(), state('failed'), { type: 'summary', jobId: 'j', summary: null }]);
    expect(view(s).error).toMatchObject({ code: 'io' });
    expect(s.notices[0].tone).toBe('error');
  });

  it('adopts the summary request when the job had none', () => {
    const s = run([state('succeeded'), { type: 'summary', jobId: 'j', summary: summary() }]);
    expect(view(s).request).toEqual(INSTALL);
  });

  it('the summary state wins when it is terminal', () => {
    const s = run([
      registered(),
      state('running'),
      {
        type: 'summary',
        jobId: 'j',
        summary: summary({ state: 'cancelled', result: null, error: { code: 'cancelled', message: 'x', hint: null } }),
      },
    ]);
    expect(view(s).state).toBe('cancelled');
  });

  it('a non-terminal summary leaves the state alone', () => {
    const s = run([
      registered(),
      state('running'),
      { type: 'summary', jobId: 'j', summary: summary({ state: 'running', result: null }) },
    ]);
    expect(view(s).state).toBe('running');
  });
});

describe('notices', () => {
  const done = (
    request: JobRequest,
    result: JobSummary['result'],
    opts: Partial<Extract<JobsAction, { type: 'registered' }>> = {},
  ) =>
    run([
      registered('j', request, opts),
      state('succeeded'),
      { type: 'summary', jobId: 'j', summary: summary({ request, result }) },
    ]).notices[0];

  it('install already present', () => {
    expect(
      done(INSTALL, { kind: 'install', version: '22.23.5', path: 'p', alreadyInstalled: true, setAsDefault: false })
        .title,
    ).toBe('Node.js 22.23.5 was already installed');
  });

  it('a "Move to" install offers Set as default, unless it already became the default', () => {
    const r = { kind: 'install', version: '26.13.1', path: 'p', alreadyInstalled: false, setAsDefault: false } as const;
    expect(done(INSTALL, r, { offerDefault: true }).action).toEqual({
      label: 'Set as default',
      request: { kind: 'set-default', toolchain: 'node', version: '26.13.1' },
    });
    expect(done(INSTALL, { ...r, setAsDefault: true }, { offerDefault: true }).action).toBeNull();
    expect(done(INSTALL, r).action).toBeNull();
  });

  it('uninstall, with and without clearing the default', () => {
    const un: JobRequest = { kind: 'uninstall', toolchain: 'node', version: '20.19.5' };
    expect(done(un, { kind: 'uninstall', version: '20.19.5', clearedDefault: false })).toMatchObject({
      title: 'Removed Node.js 20.19.5',
      detail: null,
    });
    expect(done(un, { kind: 'uninstall', version: '20.19.5', clearedDefault: true }).detail).toMatch(/no default/);
  });

  it("set default says rigg's default (not what runs) and flags it so the tray can add the reason", () => {
    const n = done(
      { kind: 'set-default', toolchain: 'node', version: '22.23.5' },
      { kind: 'set-default', version: '22.23.5' },
    );
    expect(n.title).toBe("rigg's default is now v22.23.5");
    expect(n.defaultOf).toBe('node');
  });

  it('an install that became the default says so in its detail and flags it', () => {
    const r = { kind: 'install', version: '26.13.1', path: 'p', alreadyInstalled: false, setAsDefault: true } as const;
    expect(done(INSTALL, r)).toMatchObject({
      title: 'Installed Node.js 26.13.1',
      detail: "rigg's default is now v26.13.1.",
      defaultOf: 'node',
    });
    expect(done(INSTALL, { ...r, setAsDefault: false }).defaultOf).toBeUndefined();
  });

  it('other results are a plain "Done"', () => {
    expect(done(INSTALL, null).title).toBe('Done');
  });

  it('cancelled is calm, not an error', () => {
    const s = run([
      registered(),
      state('cancelled'),
      { type: 'summary', jobId: 'j', summary: summary({ state: 'cancelled', result: null }) },
    ]);
    expect(s.notices[0]).toMatchObject({
      tone: 'info',
      title: 'Cancelled: install Node.js 22',
      detail: 'Nothing was changed.',
    });
  });

  it('busy is informational and keeps its hint', () => {
    const e: JobError = { code: 'busy', message: 'Node 22 is being installed.', hint: 'Wait for it.' };
    const s = run([
      registered(),
      state('failed'),
      { type: 'summary', jobId: 'j', summary: summary({ state: 'failed', result: null, error: e }) },
    ]);
    expect(s.notices[0]).toMatchObject({
      tone: 'info',
      title: 'Already in progress',
      detail: 'Node 22 is being installed. Wait for it.',
    });
  });

  it('failure wording per kind', () => {
    const fail = (req: JobRequest, version: string | null = null) =>
      noticeFor({
        ...run([registered('j', req, { version })]).jobs.j,
        state: 'failed',
        error: { code: 'io', message: 'm', hint: null },
      }).title;
    expect(fail({ kind: 'uninstall', toolchain: 'node', version: '20.19.5' })).toBe("Couldn't remove Node.js 20.19.5");
    expect(fail({ kind: 'set-default', toolchain: 'node', version: '22.23.5' })).toBe(
      "Couldn't set the default for Node.js 22.23.5",
    );
    expect(fail({ kind: 'adopt', toolchain: 'node', path: 'p' })).toBe("Couldn't adopt Node.js");
    expect(fail(INSTALL, '22.23.5')).toBe("Couldn't install Node.js 22.23.5");
  });

  describe('global (npm) jobs', () => {
    const GI: JobRequest = {
      kind: 'global-install',
      toolchain: 'node',
      nodeVersion: '24.22.3',
      package: 'typescript',
      spec: null,
    };
    const GU: JobRequest = { kind: 'global-update', toolchain: 'node', nodeVersion: '24.22.3', package: 'typescript' };
    const GR: JobRequest = {
      kind: 'global-uninstall',
      toolchain: 'node',
      nodeVersion: '24.22.3',
      package: 'typescript',
    };
    const done = (req: JobRequest, result: JobSummary['result']) =>
      run([
        registered('j', req),
        state('succeeded'),
        { type: 'summary', jobId: 'j', summary: summary({ request: req, result }) },
      ]).notices[0];

    it('install: "Installed <package> <version> for Node vX"', () => {
      expect(
        done(GI, {
          kind: 'global-install',
          nodeVersion: '24.22.3',
          package: 'typescript',
          version: '5.9.3',
          bins: ['tsc'],
        }),
      ).toMatchObject({
        tone: 'success',
        title: 'Installed typescript 5.9.3 for Node v24.22.3',
        detail: null,
      });
    });
    it('update says it was updated', () => {
      expect(
        done(GU, {
          kind: 'global-update',
          nodeVersion: '24.22.3',
          package: 'typescript',
          version: '6.0.2',
          bins: ['tsc'],
        }).title,
      ).toBe('Updated typescript to 6.0.2 for Node v24.22.3');
    });
    it('remove: "Removed <package> from Node vX"', () => {
      expect(
        done(GR, { kind: 'global-uninstall', nodeVersion: '24.22.3', package: 'typescript', removedBins: ['tsc'] })
          .title,
      ).toBe('Removed typescript from Node v24.22.3');
    });
    it('does not offer a default or set the toolchain default flags', () => {
      const n = done(GI, {
        kind: 'global-install',
        nodeVersion: '24.22.3',
        package: 'typescript',
        version: '5.9.3',
        bins: [],
      });
      expect(n.action).toBeNull();
      expect(n.defaultOf).toBeUndefined();
    });
    it('failures name the package and the Node version and carry the npm message', () => {
      const fail = (req: JobRequest) =>
        noticeFor({
          ...run([registered('j', req)]).jobs.j,
          state: 'failed',
          error: { code: 'no-match', message: 'E404 not found', hint: null },
        });
      expect(fail(GI)).toMatchObject({
        tone: 'error',
        title: "Couldn't install typescript for Node v24.22.3",
        detail: 'E404 not found',
      });
      expect(fail(GU).title).toBe("Couldn't update typescript for Node v24.22.3");
      expect(fail(GR).title).toBe("Couldn't remove typescript from Node v24.22.3");
    });
    it('cancelled is calm', () => {
      expect(noticeFor({ ...run([registered('j', GI)]).jobs.j, state: 'cancelled' })).toMatchObject({
        tone: 'info',
        title: 'Cancelled: install typescript for Node v24.22.3',
        detail: 'Nothing was changed.',
      });
    });
    it('the job is not about a Node version row (requestVersion stays null)', () => {
      expect(requestVersion(GI)).toBeNull();
      expect(requestVersion(GR)).toBeNull();
    });
    it('a finished global job bumps the node epoch via `changed`', () => {
      expect(run([{ type: 'changed', toolchains: ['node'] }]).nodeEpoch).toBe(1);
    });
  });

  it('a failure with no error object still reads sensibly', () => {
    expect(noticeFor({ ...run([registered()]).jobs.j, state: 'failed' }).detail).toBe('The job failed.');
  });

  it('a job with no known request is described as an install of Node.js', () => {
    expect(noticeFor({ ...run([state('failed')]).jobs.j, state: 'failed' }).title).toBe("Couldn't install Node.js");
  });

  it('can be dismissed', () => {
    const s = run([registered(), state('succeeded'), { type: 'summary', jobId: 'j', summary: summary() }]);
    expect(jobsReducer(s, { type: 'dismissNotice', id: 'j' }).notices).toEqual([]);
  });

  describe('watch modes', () => {
    const finish = (watch: 'all' | 'errors' | null, end: 'succeeded' | 'failed') =>
      run([
        registered('j', INSTALL, { watch }),
        state(end),
        {
          type: 'summary',
          jobId: 'j',
          summary: summary({
            state: end,
            ...(end === 'failed' ? { result: null, error: { code: 'io', message: 'm', hint: null } } : {}),
          }),
        },
      ]).notices.length;
    it('unwatched jobs always toast', () => {
      expect([finish(null, 'succeeded'), finish(null, 'failed')]).toEqual([1, 1]);
    });
    it('"all" never toasts: the dialog shows the outcome', () => {
      expect([finish('all', 'succeeded'), finish('all', 'failed')]).toEqual([0, 0]);
    });
    it('"errors": the watcher shows failures, success still toasts', () => {
      expect([finish('errors', 'succeeded'), finish('errors', 'failed')]).toEqual([1, 0]);
    });
  });
});

describe('start failures', () => {
  it('become a failed job with a toast, unless watched', () => {
    const error: JobError = { code: 'busy', message: 'busy', hint: null };
    const a: JobsAction = {
      type: 'startFailed',
      jobId: 'local-1',
      request: INSTALL,
      version: null,
      error,
      watch: null,
    };
    const s = run([a]);
    expect(view(s, 'local-1')).toMatchObject({ state: 'failed', settled: true, error });
    expect(s.notices).toHaveLength(1);
    expect(run([{ ...a, watch: 'all' }]).notices).toHaveLength(0);
  });
});

describe('hydrate', () => {
  it('adds jobs it did not know, keeps live ones untouched', () => {
    const live = run([registered('a'), stage('download', 'a')]);
    const s = jobsReducer(live, {
      type: 'hydrate',
      summaries: [
        summary({ jobId: 'a', state: 'queued' }),
        summary({ jobId: 'old', request: { kind: 'uninstall', toolchain: 'node', version: '20.19.5' } }),
        summary({ jobId: 'run', state: 'running', result: null }),
      ],
    });
    expect(view(s, 'a')).toMatchObject({ stage: 'download' });
    expect(view(s, 'old')).toMatchObject({ settled: true, version: '20.19.5' });
    expect(view(s, 'run')).toMatchObject({ settled: false, state: 'running' });
    expect(s.notices).toEqual([]);
  });
});

describe('changed', () => {
  it('bumps the node epoch only when node changed', () => {
    const s = run([{ type: 'changed', toolchains: ['python'] }]);
    expect(s.nodeEpoch).toBe(0);
    expect(run([{ type: 'changed', toolchains: ['node', 'python'] }], s).nodeEpoch).toBe(1);
  });
});

describe('requestVersion', () => {
  it.each<[JobRequest, string | null]>([
    [{ kind: 'uninstall', toolchain: 'node', version: '20.19.5' }, '20.19.5'],
    [{ kind: 'set-default', toolchain: 'node', version: '22.23.5' }, '22.23.5'],
    [{ kind: 'install', toolchain: 'node', spec: 'v22.23.5' }, '22.23.5'],
    [{ kind: 'install', toolchain: 'node', spec: '22' }, null],
    [{ kind: 'adopt', toolchain: 'node', path: 'p' }, null],
  ])('%j -> %s', (req, expected) => expect(requestVersion(req)).toBe(expected));
});

describe('adopt jobs', () => {
  const ADOPT: JobRequest = { kind: 'adopt', toolchain: 'node', path: 'C:\\Program Files\\nodejs' };
  const result = (over: Partial<Extract<NonNullable<JobSummary['result']>, { kind: 'adopt' }>> = {}) =>
    ({
      kind: 'adopt',
      version: '26.13.1',
      from: 'C:\\Program Files\\nodejs',
      to: 'C:\\rigg\\versions\\node\\26.13.1',
      alreadyInstalled: false,
      setAsDefault: false,
      ...over,
    }) as const;
  const done = (res: JobSummary['result'], opts: Partial<Extract<JobsAction, { type: 'registered' }>> = {}) =>
    run([
      registered('j', ADOPT, { version: '26.13.1', watch: 'errors', ...opts }),
      state('succeeded'),
      { type: 'summary', jobId: 'j', summary: summary({ request: ADOPT, result: res }) },
    ]);

  it('follows verify, copy (bytes), finalize and keeps the copy progress', () => {
    const s = run([
      registered('j', ADOPT),
      stage('verify'),
      stage('copy'),
      progress(40, 100, 'copy'),
      progress(30, 100, 'copy'),
      stage('finalize'),
    ]);
    expect(view(s).seen).toEqual(['verify', 'copy', 'finalize']);
    const mid = run([
      registered('j', ADOPT),
      stage('verify'),
      stage('copy'),
      progress(40, 100, 'copy'),
      progress(30, 100, 'copy'),
    ]);
    expect(view(mid).progress).toEqual({ stage: 'copy', done: 40, total: 100 });
  });

  it('a late copy progress after finalize is dropped', () => {
    const s = run([registered('j', ADOPT), stage('finalize'), progress(5, 100, 'copy')]);
    expect(view(s).progress).toBeNull();
  });

  it('the success toast says Adopted Node.js vX into rigg and remembers the original folder', () => {
    const n = done(result()).notices[0];
    expect(n).toMatchObject({
      tone: 'success',
      title: 'Adopted Node.js v26.13.1 into rigg',
      adoptedFrom: 'C:\\Program Files\\nodejs',
    });
    expect(n.detail).toBe('The original stays where it is; nothing was deleted.');
  });

  it('says when it became the default, and flags it so the tray adds why it may not be active', () => {
    const n = done(result({ setAsDefault: true })).notices[0];
    expect(n.detail).toContain("rigg's default is now v26.13.1.");
    expect(n.defaultOf).toBe('node');
  });

  it('an adopt that finds the version already in rigg says so', () => {
    const n = done(result({ alreadyInstalled: true })).notices[0];
    expect(n.title).toBe('Node.js v26.13.1 is already in rigg');
    expect(n.adoptedFrom).toBe('C:\\Program Files\\nodejs');
  });

  it('a failed adopt reads "Couldn\'t adopt"', () => {
    const s = run([
      registered('j', ADOPT, { version: '26.13.1' }),
      state('failed'),
      {
        type: 'summary',
        jobId: 'j',
        summary: summary({
          request: ADOPT,
          state: 'failed',
          result: null,
          error: { code: 'invalid-path', message: 'no node.exe in D:\\x', hint: null },
        }),
      },
    ]);
    expect(s.notices[0]).toMatchObject({
      tone: 'error',
      title: "Couldn't adopt Node.js 26.13.1",
      detail: 'no node.exe in D:\\x',
    });
  });
});

describe('the move job', () => {
  const MOVE: JobRequest = { kind: 'move', toolchain: 'node', mode: 'everything', scan: 's' };
  const moveStep = (index: number, st: 'copy' | 'remove' = 'copy'): JobsAction =>
    ev({ jobId: 'j', type: 'step', step: st, name: 'nvm', index, total: 3, canStop: st !== 'remove' });
  const end = (over: Partial<Extract<JobResult, { kind: 'move' }>> = {}): JobsAction =>
    ev({
      jobId: 'j',
      type: 'state',
      state: 'succeeded',
      result: { kind: 'move', mode: 'everything', versions: ['22.24.0'], tools: ['serve'], left: [], ...over },
    });
  const settle: JobsAction = { type: 'summary', jobId: 'j', summary: null };
  const finished = (last: JobsAction) => run([registered('j', MOVE, { watch: 'errors' }), last, settle]);

  it('keeps the current step, and each one starts its own progress', () => {
    const s = run([registered('j', MOVE), moveStep(1), progress(90, 100, 'copy'), moveStep(2)]);
    expect(view(s).step).toMatchObject({ step: 'copy', name: 'nvm', index: 2, total: 3, canStop: true });
    expect(view(s).progress).toBeNull();
    const next = run([progress(10, 100, 'copy')], s);
    expect(view(next).progress).toMatchObject({ done: 10 });
  });

  it('says what is in rigg now when nothing is left', () => {
    expect(finished(end()).notices).toMatchObject([
      { tone: 'success', title: 'Node 22 and 1 tool are in rigg now.', detail: 'Open a new terminal to use them.' },
    ]);
  });

  it('has no notice when something is left: the window shows it', () => {
    const left = [{ group: null, name: 'x', reason: 'manual' as const, message: 'm', step: null, retry: false }];
    expect(finished(end({ left })).notices).toEqual([]);
  });

  it('a failure nobody watches says that nothing was removed', () => {
    const s = run([
      registered('j', MOVE),
      ev({ jobId: 'j', type: 'state', state: 'failed', error: { code: 'io', message: 'Disk full.', hint: null } }),
      settle,
    ]);
    expect(s.notices).toMatchObject([
      { tone: 'error', title: "Couldn't move Node.js", detail: 'Disk full. Nothing was removed.' },
    ]);
  });
});

describe('pin-project jobs', () => {
  const PIN: JobRequest = { kind: 'pin-project', toolchain: 'node', dir: 'C:\\code\\alpha', spec: '24' };

  it('say which project now uses which version', () => {
    const s = run([registered('j', PIN)]).jobs.j;
    const result: JobResult = { kind: 'pin-project', file: 'C:\\code\\alpha\\.nvmrc', spec: '24', installed: false };
    expect(noticeFor({ ...s, state: 'succeeded', result })).toMatchObject({
      tone: 'success',
      title: 'alpha now uses Node.js 24',
    });
  });

  it('say the version could not be changed when nobody watches', () => {
    const s = run([registered('j', PIN)]).jobs.j;
    expect(noticeFor({ ...s, state: 'failed' }).title).toBe("Couldn't change the version");
  });
});
