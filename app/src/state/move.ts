import { createContext, createElement, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { subscribeJobs } from '../api/jobs';
import { getMoveScan, type MoveScan } from '../api/move';

export const MOVE_SKIPPED_KEY = 'rigg.move.skipped';
const STEPS_KEY = 'rigg.move.steps';

/** `scan` is null when the scan failed: the app then opens as if there were nothing to move. */
export type MoveLoad = { status: 'loading' } | { status: 'ready'; scan: MoveScan | null };

interface MoveValue {
  state: MoveLoad;
  /** Scans again; resolves to the new scan, or null when it failed (the last good one is then kept). */
  rescan: () => Promise<MoveScan | null>;
}

const MoveContext = createContext<MoveValue>({
  state: { status: 'loading' },
  rescan: () => Promise.resolve(null),
});

export const useMove = (): MoveValue => useContext(MoveContext);

/** Loads `move_scan` once, and again on `rigg://changed`. */
export function MoveProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<MoveLoad>({ status: 'loading' });
  const runId = useRef(0);

  const rescan = useCallback(async () => {
    const id = ++runId.current;
    let scan: MoveScan | null = null;
    try {
      const found = await getMoveScan();
      if (Array.isArray(found?.groups)) scan = found;
    } catch {
      // Nothing to show: Settings and the next change ask again.
    }
    if (id === runId.current) {
      setState((s) => ({ status: 'ready', scan: scan ?? (s.status === 'ready' ? s.scan : null) }));
    }
    return scan;
  }, []);

  useEffect(() => {
    void rescan();
    let off: (() => void) | null = null;
    let disposed = false;
    void subscribeJobs({ onJob: () => {}, onChanged: () => void rescan() }).then(
      (unsubscribe) => {
        if (disposed) unsubscribe();
        else off = unsubscribe;
      },
      () => {}, // no event bus: the scan still loads
    );
    return () => {
      disposed = true;
      off?.();
    };
  }, [rescan]);

  const value = useMemo(() => ({ state, rescan }), [state, rescan]);
  // eslint-disable-next-line react-hooks/refs -- `rescan` only reads its run counter when called, never during render
  return createElement(MoveContext.Provider, { value }, children);
}

// localStorage can be unavailable; then nothing is remembered past this run.
export const read = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
export const write = (key: string, value: string | null): void => {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Not remembered.
  }
};

export const isSkipped = (): boolean => read(MOVE_SKIPPED_KEY) === '1';
/** The user chose Skip or Finish later: the app doesn't ask again. */
export const skip = (): void => write(MOVE_SKIPPED_KEY, '1');

/** What was found when "Do it myself" was chosen, so closing halfway picks up there. */
export function loadSteps(): MoveScan | null {
  try {
    const saved = JSON.parse(read(STEPS_KEY) ?? 'null') as MoveScan | null;
    return saved && Array.isArray(saved.groups) ? saved : null;
  } catch {
    return null;
  }
}
export const saveSteps = (scan: MoveScan | null): void => write(STEPS_KEY, scan && JSON.stringify(scan));
