import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import {
  checkForUpdates,
  downloadUpdate,
  getUpdateStatus,
  openReleaseNotes,
  restartToUpdate,
  setAutoUpdate,
  subscribeUpdates,
  type UpdateStatus,
} from '../api/updates';
import { UpdatesContext, type UpdatesValue } from './updatesContext';

const isStatus = (s: unknown): s is UpdateStatus =>
  typeof (s as UpdateStatus | null | undefined)?.state?.kind === 'string';

const sentence = (e: unknown): string => (e instanceof Error ? e.message : String(e));

/** Reads `update_status` once, follows `rigg://update`, and runs the update commands. */
export function UpdatesProvider({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [error, setError] = useState<UpdatesValue['error']>(null);
  // Counts events, so a command's late reply never overwrites something newer.
  const events = useRef(0);

  const take = useCallback(async (reply: Promise<UpdateStatus>) => {
    const before = events.current;
    const next = await reply;
    if (before === events.current && isStatus(next)) setStatus(next);
  }, []);

  const reload = useCallback(() => {
    void take(getUpdateStatus()).then(
      () => setLoadError(null),
      (e) => setLoadError(sentence(e)),
    );
  }, [take]);

  useEffect(() => {
    let off: (() => void) | null = null;
    let disposed = false;
    void subscribeUpdates((s) => {
      if (!isStatus(s)) return;
      events.current++;
      setLoadError(null);
      setStatus(s);
    }).then(
      (unsubscribe) => {
        if (disposed) unsubscribe();
        else off = unsubscribe;
      },
      () => {}, // no event bus: the status still loads
    );
    reload();
    return () => {
      disposed = true;
      off?.();
    };
  }, [reload]);

  const actions = useMemo(() => {
    const run = (from: 'action' | 'restart' | 'auto', call: () => Promise<unknown>) => {
      setError(null);
      call().catch((e) => setError({ from, message: sentence(e) }));
    };
    return {
      check: () => run('action', () => take(checkForUpdates())),
      download: () => run('action', () => take(downloadUpdate())),
      restart: () => run('restart', restartToUpdate),
      setAuto: (auto: boolean) => run('auto', () => take(setAutoUpdate(auto))),
      openNotes: () => run('action', openReleaseNotes),
    };
  }, [take]);

  const value = useMemo<UpdatesValue>(
    () => ({ status, loadError, error, reload, ...actions }),
    [status, loadError, error, reload, actions],
  );
  return <UpdatesContext.Provider value={value}>{children}</UpdatesContext.Provider>;
}
