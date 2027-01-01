import { createContext, useCallback, useContext, useEffect, useMemo, useReducer, useRef, type ReactNode } from 'react';
import {
  JobStartError,
  asJobError,
  cancelJob,
  isTerminal,
  listJobs,
  startJob,
  subscribeJobs,
  type JobEvent,
  type JobRequest,
} from '../api/jobs';
import { initialJobs, isActive, jobsReducer, type JobView, type Notice, type WatchMode } from './jobsReducer';
import { APP_NAME } from '../brand';
import { useReadOnly } from './setup';
import { useToolchains } from './toolchains';

export interface StartOptions {
  /** The version this job is about, when the caller knows it (the row shows "Installing..."). */
  version?: string | null;
  /** The caller shows this job's outcome itself, so no toast (or none for success, with `errors`). */
  watch?: WatchMode;
  /** After a successful install that did not become the default, the toast offers "Set as default". */
  offerDefault?: boolean;
}

export interface JobsValue {
  /** Newest first. */
  jobs: JobView[];
  notices: Notice[];
  /** Changes whenever a finished job changed Node, so Global tools can rescan. */
  nodeEpoch: number;
  /** Queues a job and resolves to its id. A start failure (for example `busy`) becomes a failed job. */
  start: (request: JobRequest, options?: StartOptions) => Promise<string>;
  cancel: (jobId: string) => void;
  dismissNotice: (id: string) => void;
}

export const JobsContext = createContext<JobsValue>({
  jobs: [],
  notices: [],
  nodeEpoch: 0,
  start: () => Promise.resolve(''),
  cancel: () => {},
  dismissNotice: () => {},
});

export const useJobs = (): JobsValue => useContext(JobsContext);

/** The live view of one job (undefined until it is known). */
export function useJob(jobId: string | null): JobView | undefined {
  const { jobs } = useJobs();
  return jobId ? jobs.find((j) => j.jobId === jobId) : undefined;
}

let localId = 0;

/** The pages hide their buttons in read-only mode; this stops any that is missed. */
const READ_ONLY = new JobStartError({
  code: 'unsupported',
  message: `${APP_NAME} isn't on your PATH yet.`,
  hint: `Add ${APP_NAME} to PATH in Settings.`,
});

/**
 * Tracks every job and its live stage and progress. Must sit inside `ToolchainsProvider`: when
 * `rigg://changed` arrives it rescans the toolchains, and bumps `nodeEpoch` when Node changed.
 */
export function JobsProvider({ children }: { children: ReactNode }) {
  const [state, dispatch] = useReducer(jobsReducer, initialJobs);
  const { rescan } = useToolchains();
  const readOnly = useReadOnly();
  const rescanRef = useRef(rescan);
  // eslint-disable-next-line react-hooks/refs -- latest-callback ref: handlers always call the current callback without re-subscribing
  rescanRef.current = rescan;

  const settle = useCallback((jobId: string) => {
    void (async () => {
      let summary = null;
      try {
        const all = await listJobs();
        summary = (Array.isArray(all) ? all.find((j) => j.jobId === jobId) : null) ?? null;
      } catch {
        // Fall through: the job still ends, with a generic message when it failed.
      }
      dispatch({ type: 'summary', jobId, summary });
    })();
  }, []);

  useEffect(() => {
    let off: (() => void) | null = null;
    let disposed = false;
    const onJob = (event: JobEvent) => {
      dispatch({ type: 'event', event });
      if (event.type === 'state' && isTerminal(event.state)) {
        // The final event normally carries the result or error; ask list_jobs only when it does not.
        if (event.result || event.error) dispatch({ type: 'summary', jobId: event.jobId, summary: null });
        else settle(event.jobId);
      }
    };
    void subscribeJobs({
      onJob,
      onChanged: (e) => {
        dispatch({ type: 'changed', toolchains: e.toolchains });
        rescanRef.current();
      },
    }).then(
      (unsubscribe) => {
        if (disposed) unsubscribe();
        else off = unsubscribe;
      },
      () => {}, // no event bus: jobs still run, they just don't stream progress
    );
    // Pick up jobs that were already running (a reloaded window).
    void listJobs().then(
      (summaries) => !disposed && Array.isArray(summaries) && dispatch({ type: 'hydrate', summaries }),
      () => {},
    );
    return () => {
      disposed = true;
      off?.();
    };
  }, [settle]);

  const start = useCallback(
    async (request: JobRequest, o: StartOptions = {}): Promise<string> => {
      const watch = o.watch ?? null;
      const version = o.version ?? null;
      try {
        // A move adds the app to PATH itself, so it is the one change allowed before setup.
        if (readOnly && request.kind !== 'move') throw READ_ONLY;
        const { jobId } = await startJob(request);
        dispatch({ type: 'registered', jobId, request, version, watch, offerDefault: o.offerDefault === true });
        return jobId;
      } catch (e) {
        const error = e instanceof JobStartError ? e.error : asJobError(e);
        const jobId = `local-${++localId}`;
        dispatch({ type: 'startFailed', jobId, request, version, error, watch });
        return jobId;
      }
    },
    [readOnly],
  );

  const cancel = useCallback((jobId: string) => {
    void cancelJob(jobId).catch(() => {});
  }, []);

  const dismissNotice = useCallback((id: string) => dispatch({ type: 'dismissNotice', id }), []);

  const jobs = useMemo(() => state.order.map((id) => state.jobs[id]), [state.order, state.jobs]);
  const value = useMemo<JobsValue>(
    () => ({ jobs, notices: state.notices, nodeEpoch: state.nodeEpoch, start, cancel, dismissNotice }),
    [jobs, state.notices, state.nodeEpoch, start, cancel, dismissNotice],
  );
  return <JobsContext.Provider value={value}>{children}</JobsContext.Provider>;
}

export { isActive };
