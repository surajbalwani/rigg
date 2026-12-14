import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { subscribeJobs } from '../api/jobs';
import {
  SetupCallError,
  applySetup,
  getSetupStatus,
  undoSetup,
  type SetupResult,
  type SetupStatus,
} from '../api/setup';
import { useToolchains } from './toolchains';

export type SetupLoad =
  { status: 'loading' } | { status: 'error'; message: string } | { status: 'ready'; setup: SetupStatus };

export interface SetupValue {
  state: SetupLoad;
  /** Reloads the status (keeps showing the previous one while it loads). */
  refresh: () => void;
  /** Rejects with a `SetupCallError`. A `stale-preview` has already reloaded the status by then. */
  apply: (expectedUserPath: string) => Promise<SetupResult>;
  undo: (expectedUserPath: string) => Promise<SetupResult>;
  /** The user chose "Not now" on the first-run screen. */
  dismissed: boolean;
  dismiss: () => void;
}

export const SETUP_DISMISSED_KEY = 'rigg.setup.dismissed';

export const SetupContext = createContext<SetupValue>({
  state: { status: 'loading' },
  refresh: () => {},
  apply: () => Promise.reject(new Error('No SetupProvider')),
  undo: () => Promise.reject(new Error('No SetupProvider')),
  dismissed: false,
  dismiss: () => {},
});

export const useSetup = (): SetupValue => useContext(SetupContext);

function loadDismissed(): boolean {
  try {
    return localStorage.getItem(SETUP_DISMISSED_KEY) === '1';
  } catch {
    return false;
  }
}

/** Loads `setup_status` once, again on `rigg://changed`, and runs apply/undo. Sits inside `ToolchainsProvider`. */
export function SetupProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<SetupLoad>({ status: 'loading' });
  const [dismissed, setDismissed] = useState(loadDismissed);
  const { rescan } = useToolchains();
  const rescanRef = useRef(rescan);
  // eslint-disable-next-line react-hooks/refs -- latest-callback ref: handlers always call the current callback without re-subscribing
  rescanRef.current = rescan;
  const runId = useRef(0);

  const refresh = useCallback(() => {
    const id = ++runId.current;
    void (async () => {
      try {
        const setup = await getSetupStatus();
        if (id !== runId.current) return;
        if (!setup || typeof setup.state !== 'string') throw new Error('rigg returned an unexpected setup status.');
        setState({ status: 'ready', setup });
      } catch (e) {
        if (id !== runId.current) return;
        const message = e instanceof SetupCallError ? e.error.message : e instanceof Error ? e.message : String(e);
        setState((s) => (s.status === 'ready' ? s : { status: 'error', message }));
      }
    })();
  }, []);

  useEffect(() => {
    refresh();
    let off: (() => void) | null = null;
    let disposed = false;
    void subscribeJobs({ onJob: () => {}, onChanged: refresh }).then(
      (unsubscribe) => {
        if (disposed) unsubscribe();
        else off = unsubscribe;
      },
      () => {}, // no event bus: the status still loads
    );
    return () => {
      disposed = true;
      // eslint-disable-next-line react-hooks/exhaustive-deps -- runId is a run counter, not a DOM ref: bumping it at cleanup drops results that arrive late
      runId.current++;
      off?.();
    };
  }, [refresh]);

  const run = useCallback(
    async (command: (p: string) => Promise<SetupResult>, expected: string): Promise<SetupResult> => {
      try {
        const result = await command(expected);
        runId.current++; // a status load that started before this change is out of date
        setState({ status: 'ready', setup: result.status });
        rescanRef.current();
        return result;
      } catch (e) {
        if (e instanceof SetupCallError && e.error.code === 'stale-preview') refresh();
        throw e;
      }
    },
    [refresh],
  );

  const apply = useCallback((p: string) => run(applySetup, p), [run]);
  const undo = useCallback((p: string) => run(undoSetup, p), [run]);

  const dismiss = useCallback(() => {
    setDismissed(true);
    try {
      localStorage.setItem(SETUP_DISMISSED_KEY, '1');
    } catch {
      // Not remembered across restarts, still dismissed for this session.
    }
  }, []);

  const value = useMemo(
    () => ({ state, refresh, apply, undo, dismissed, dismiss }),
    [state, refresh, apply, undo, dismissed, dismiss],
  );
  return <SetupContext.Provider value={value}>{children}</SetupContext.Provider>;
}
