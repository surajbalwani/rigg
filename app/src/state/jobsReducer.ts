import {
  isTerminal,
  type JobError,
  type JobEvent,
  type JobRequest,
  type JobResult,
  type JobState,
  type JobSummary,
  type MoveStep,
  type Stage,
} from '../api/jobs';
import type { ToolchainId } from '../api/toolchains';
import { APP_NAME } from '../brand';
import { doneNotice } from '../pages/move/model';

/** Every stage in the order the CLI runs them (docs/api/actions.md): install uses all but `copy`, adopt only verify, copy, finalize. */
export const STAGE_ORDER: Stage[] = ['index', 'signature', 'download', 'verify', 'extract', 'copy', 'npm', 'finalize'];
const rank = (s: Stage): number => STAGE_ORDER.indexOf(s);

/** `all`: the watcher shows every outcome itself, so no toast. `errors`: the watcher shows failures and cancellations; success still gets a toast. */
export type WatchMode = 'all' | 'errors';

export interface JobView {
  jobId: string;
  /** Null for a moment when events arrive before `start_job` has returned. */
  request: JobRequest | null;
  /** The version this job is about, when known (shown as "Installing..." on its row). */
  version: string | null;
  state: JobState;
  stage: Stage | null;
  /** Stages seen so far, so an optional stage (index) only shows when it ran. */
  seen: Stage[];
  progress: { stage: 'download' | 'extract' | 'copy'; done: number; total: number | null } | null;
  logs: { level: 'info' | 'warn'; message: string }[];
  /** What a move is doing now (docs/api/move.md). */
  step: { step: MoveStep; name: string; index: number; total: number; canStop: boolean } | null;
  result: JobResult | null;
  error: JobError | null;
  /** True once the result/error has been fetched after the job ended. */
  settled: boolean;
  watch: WatchMode | null;
  offerDefault: boolean;
}

export interface Notice {
  id: string;
  jobId: string;
  tone: 'success' | 'error' | 'info';
  title: string;
  detail: string | null;
  /** "Set as default" after a "Move to 24" install. */
  action: { label: string; request: JobRequest } | null;
  /** rigg's default for this toolchain changed; the tray adds why it may not be what runs yet. */
  defaultOf?: ToolchainId;
  /** An adopt finished: the folder of the original, so the tray can add the Shadow fix while it still shadows rigg. */
  adoptedFrom?: string;
}

export interface JobsState {
  jobs: Record<string, JobView>;
  order: string[]; // newest first
  notices: Notice[];
  /** Bumped when a finished job changed `node`, so Global tools rescans. */
  nodeEpoch: number;
}

export const initialJobs: JobsState = { jobs: {}, order: [], notices: [], nodeEpoch: 0 };

export type JobsAction =
  | { type: 'event'; event: JobEvent }
  | {
      type: 'registered';
      jobId: string;
      request: JobRequest;
      version: string | null;
      watch: WatchMode | null;
      offerDefault: boolean;
    }
  | {
      type: 'startFailed';
      jobId: string;
      request: JobRequest;
      version: string | null;
      error: JobError;
      watch: WatchMode | null;
    }
  | { type: 'summary'; jobId: string; summary: JobSummary | null }
  | { type: 'hydrate'; summaries: JobSummary[] }
  | { type: 'changed'; toolchains: string[] }
  | { type: 'dismissNotice'; id: string };

const blank = (jobId: string): JobView => ({
  jobId,
  request: null,
  version: null,
  state: 'queued',
  stage: null,
  seen: [],
  progress: null,
  logs: [],
  step: null,
  result: null,
  error: null,
  settled: false,
  watch: null,
  offerDefault: false,
});

const EXACT = /^v?(\d+\.\d+\.\d+)$/;

/** The version a request is about, when the request says so. */
export function requestVersion(r: JobRequest): string | null {
  if (r.kind === 'uninstall' || r.kind === 'set-default') return r.version;
  if (r.kind === 'install') return EXACT.exec(r.spec.trim())?.[1] ?? null;
  return null;
}

function put(s: JobsState, v: JobView): JobsState {
  const known = v.jobId in s.jobs;
  return { ...s, jobs: { ...s.jobs, [v.jobId]: v }, order: known ? s.order : [v.jobId, ...s.order] };
}

function advance(v: JobView, stage: Stage): JobView {
  if (v.stage !== null && rank(stage) < rank(v.stage)) return v; // late or reordered: never go backwards
  return { ...v, stage, seen: v.seen.includes(stage) ? v.seen : [...v.seen, stage] };
}

function applyEvent(v: JobView, e: JobEvent): JobView {
  if (e.type === 'state') {
    if (isTerminal(v.state) && !isTerminal(e.state)) return v; // terminal states are final
    return { ...v, state: e.state, result: e.result ?? v.result, error: e.error ?? v.error };
  }
  if (e.type === 'step') {
    const { step, name, index, total, canStop } = e;
    // Each step has its own stages and progress.
    return { ...v, step: { step, name, index, total, canStop }, stage: null, seen: [], progress: null };
  }
  if (e.type === 'stage') return advance(v, e.stage);
  if (e.type === 'log') return { ...v, logs: [...v.logs, { level: e.level, message: e.message }] };
  // progress: throttled and possibly reordered, so keep the furthest `done` within a stage
  const moved = advance(v, e.stage);
  if (moved.stage !== e.stage) return v; // belongs to an earlier stage
  const prev = moved.progress;
  const done = prev && prev.stage === e.stage ? Math.max(prev.done, e.done) : e.done;
  return { ...moved, progress: { stage: e.stage, done, total: e.total } };
}

const NAME = 'Node.js';

function describe(req: JobRequest | null, version: string | null): string {
  const what = version ? `${NAME} ${version}` : req?.kind === 'install' ? `${NAME} ${req.spec}` : NAME;
  return what;
}

type GlobalRequest = Extract<JobRequest, { kind: 'global-install' | 'global-update' | 'global-uninstall' }>;
const isGlobalRequest = (r: JobRequest | null): r is GlobalRequest =>
  r?.kind === 'global-install' || r?.kind === 'global-update' || r?.kind === 'global-uninstall';

/** "install typescript for Node v24.22.3" / "remove typescript from Node v24.22.3". */
function globalPhrase(r: GlobalRequest): { verb: string; where: string } {
  const remove = r.kind === 'global-uninstall';
  return {
    verb: `${r.kind === 'global-install' ? 'install' : r.kind === 'global-update' ? 'update' : 'remove'} ${r.package}`,
    where: `${remove ? 'from' : 'for'} Node v${r.nodeVersion}`,
  };
}

/** The toast for an npm global job (M2.6): says the package and the Node version, and carries npm's message on failure. */
function globalNotice(v: JobView, req: GlobalRequest, base: Pick<Notice, 'id' | 'jobId' | 'action'>): Notice {
  const { verb, where } = globalPhrase(req);
  const r = v.result;
  if (v.state === 'succeeded') {
    const title =
      r?.kind === 'global-uninstall'
        ? `Removed ${r.package} ${where}`
        : r?.kind === 'global-update'
          ? `Updated ${r.package} to ${r.version} ${where}`
          : r?.kind === 'global-install'
            ? `Installed ${r.package} ${r.version} ${where}`
            : 'Done';
    return { ...base, tone: 'success', title, detail: null };
  }
  if (v.state === 'cancelled')
    return { ...base, tone: 'info', title: `Cancelled: ${verb} ${where}`, detail: 'Nothing was changed.' };
  const e = v.error;
  if (e?.code === 'busy')
    return {
      ...base,
      tone: 'info',
      title: 'Already in progress',
      detail: e.hint ? `${e.message} ${e.hint}` : e.message,
    };
  return {
    ...base,
    tone: 'error',
    title: `Couldn't ${verb} ${where}`,
    detail: e ? (e.hint ? `${e.message} ${e.hint}` : e.message) : 'The job failed.',
  };
}

/** The toast for a move: success when it all moved, else what stopped it. The window shows everything else. */
function moveNotice(v: JobView, base: Pick<Notice, 'id' | 'jobId' | 'action'>): Notice {
  const r = v.result;
  if (v.state === 'succeeded' && r?.kind === 'move')
    return { ...base, tone: 'success', ...doneNotice(r.versions, r.tools) };
  if (v.state === 'cancelled')
    return { ...base, tone: 'info', title: `Cancelled: move ${NAME}`, detail: 'Nothing was removed.' };
  const why = v.error?.message ?? 'The job failed.';
  return { ...base, tone: 'error', title: `Couldn't move ${NAME}`, detail: `${why} Nothing was removed.` };
}

/** Builds the toast for a finished job. */
export function noticeFor(v: JobView): Notice {
  const base = { id: v.jobId, jobId: v.jobId, action: null as Notice['action'] };
  const req = v.request;
  if (isGlobalRequest(req)) return globalNotice(v, req, base);
  if (req?.kind === 'move') return moveNotice(v, base);
  if (req?.kind === 'pin-project' && v.state !== 'cancelled') {
    if (v.state !== 'succeeded') {
      const why = v.error?.message ?? 'The job failed.';
      return { ...base, tone: 'error', title: "Couldn't change the version", detail: why };
    }
    const name = req.dir.split(/[\\/]/).filter(Boolean).at(-1) ?? req.dir;
    return { ...base, tone: 'success', title: `${name} now uses ${NAME} ${req.spec}`, detail: null };
  }
  const kind = req?.kind ?? 'install';
  const verb =
    kind === 'install'
      ? 'install'
      : kind === 'uninstall'
        ? 'remove'
        : kind === 'set-default'
          ? 'set the default for'
          : kind;
  if (v.state === 'succeeded') {
    const r = v.result;
    const ver = r && 'version' in r ? r.version : v.version;
    const name = describe(req, ver);
    if (r?.kind === 'install') {
      const action =
        v.offerDefault && !r.setAsDefault
          ? {
              label: 'Set as default',
              request: { kind: 'set-default', toolchain: 'node', version: r.version } as JobRequest,
            }
          : null;
      return {
        ...base,
        tone: 'success',
        title: r.alreadyInstalled ? `${name} was already installed` : `Installed ${name}`,
        detail: r.setAsDefault ? `${APP_NAME}'s default is now v${r.version}.` : null,
        action,
        ...(r.setAsDefault ? { defaultOf: req?.toolchain ?? 'node' } : {}),
      };
    }
    if (r?.kind === 'uninstall') {
      return {
        ...base,
        tone: 'success',
        title: `Removed ${name}`,
        detail: r.clearedDefault ? 'It was the default, so no default is set now.' : null,
      };
    }
    if (r?.kind === 'set-default') {
      return {
        ...base,
        tone: 'success',
        title: `${APP_NAME}'s default is now v${r.version}`,
        detail: null,
        defaultOf: req?.toolchain ?? 'node',
      };
    }
    if (r?.kind === 'adopt') {
      const kept = 'The original stays where it is; nothing was deleted.';
      return {
        ...base,
        tone: 'success',
        title: r.alreadyInstalled
          ? `${NAME} v${r.version} is already in ${APP_NAME}`
          : `Adopted ${NAME} v${r.version} into ${APP_NAME}`,
        detail: r.setAsDefault ? `${kept} ${APP_NAME}'s default is now v${r.version}.` : kept,
        adoptedFrom: r.from,
        ...(r.setAsDefault ? { defaultOf: req?.toolchain ?? 'node' } : {}),
      };
    }
    return { ...base, tone: 'success', title: 'Done', detail: null };
  }
  if (v.state === 'cancelled') {
    return {
      ...base,
      tone: 'info',
      title: `Cancelled: ${verb} ${describe(req, v.version)}`,
      detail: 'Nothing was changed.',
    };
  }
  const e = v.error;
  if (e?.code === 'busy') {
    return {
      ...base,
      tone: 'info',
      title: 'Already in progress',
      detail: e.hint ? `${e.message} ${e.hint}` : e.message,
    };
  }
  return {
    ...base,
    tone: 'error',
    title: `Couldn't ${verb} ${describe(req, v.version)}`,
    detail: e ? (e.hint ? `${e.message} ${e.hint}` : e.message) : 'The job failed.',
  };
}

const silenced = (v: JobView): boolean =>
  v.watch === 'all' ||
  (v.watch === 'errors' && v.state !== 'succeeded') ||
  (v.result?.kind === 'move' && v.result.left.length > 0); // the window shows what is left

function finish(s: JobsState, v: JobView): JobsState {
  const next = put(s, { ...v, settled: true });
  const notices = silenced(v) ? s.notices : [...s.notices.filter((n) => n.id !== v.jobId), noticeFor(v)];
  return { ...next, notices };
}

export function jobsReducer(s: JobsState, a: JobsAction): JobsState {
  switch (a.type) {
    case 'event': {
      const cur = s.jobs[a.event.jobId] ?? blank(a.event.jobId);
      const next = applyEvent(cur, a.event);
      return next === cur && a.event.jobId in s.jobs ? s : put(s, next);
    }
    case 'registered': {
      const cur = s.jobs[a.jobId] ?? blank(a.jobId);
      const next = {
        ...cur,
        request: a.request,
        version: a.version ?? requestVersion(a.request),
        watch: a.watch,
        offerDefault: a.offerDefault,
      };
      // The final state event can beat start_job's reply; it was held until the request is known.
      return isTerminal(next.state) && !next.settled && (next.result || next.error) ? finish(s, next) : put(s, next);
    }
    case 'startFailed':
      return finish(s, {
        ...blank(a.jobId),
        request: a.request,
        version: a.version ?? requestVersion(a.request),
        state: 'failed',
        error: a.error,
        watch: a.watch,
      });
    case 'summary': {
      const cur = s.jobs[a.jobId];
      if (!cur || cur.settled) return s;
      if (!cur.request && a.summary === null) return s; // the final event came first: wait for `registered`
      const sum = a.summary;
      const state = sum && isTerminal(sum.state) ? sum.state : cur.state;
      const error =
        sum?.error ??
        cur.error ??
        (state === 'failed'
          ? { code: 'io' as const, message: 'The job failed without saying why.', hint: null }
          : null);
      return finish(s, {
        ...cur,
        request: cur.request ?? sum?.request ?? null,
        state,
        result: sum?.result ?? cur.result,
        error,
      });
    }
    case 'hydrate': {
      let next = s;
      for (const sum of a.summaries) {
        if (sum.jobId in next.jobs) continue;
        next = put(next, {
          ...blank(sum.jobId),
          request: sum.request,
          version: requestVersion(sum.request),
          state: sum.state,
          result: sum.result,
          error: sum.error,
          settled: isTerminal(sum.state),
        });
      }
      return next;
    }
    case 'changed':
      return a.toolchains.includes('node') ? { ...s, nodeEpoch: s.nodeEpoch + 1 } : s;
    case 'dismissNotice':
      return { ...s, notices: s.notices.filter((n) => n.id !== a.id) };
  }
}

export const isActive = (v: JobView): boolean => !isTerminal(v.state);
