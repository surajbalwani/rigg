import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { scanToolchains, type ToolchainsReport } from '../api/toolchains';

export type ToolchainsState =
  { status: 'loading' } | { status: 'error'; message: string } | { status: 'ready'; report: ToolchainsReport };

export interface ToolchainsValue {
  state: ToolchainsState;
  /** True while a scan is running, including a rescan that keeps showing the previous report. */
  scanning: boolean;
  rescan: () => void;
}

export const ToolchainsContext = createContext<ToolchainsValue>({
  state: { status: 'loading' },
  scanning: false,
  rescan: () => {},
});

export const useToolchains = (): ToolchainsValue => useContext(ToolchainsContext);

/** Scans once on mount and shares the result with every page and the sidebar. */
export function ToolchainsProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<ToolchainsState>({ status: 'loading' });
  const [scanning, setScanning] = useState(true);
  const runId = useRef(0);

  const rescan = useCallback(() => {
    const id = ++runId.current;
    setScanning(true);
    // Keep showing a previous report while rescanning; a failed state goes back to the skeleton.
    setState((s) => (s.status === 'ready' ? s : { status: 'loading' }));
    void (async () => {
      try {
        const report = await scanToolchains();
        if (id !== runId.current) return;
        setState({ status: 'ready', report });
      } catch (e) {
        if (id !== runId.current) return;
        setState({ status: 'error', message: e instanceof Error ? e.message : String(e) });
      }
      setScanning(false);
    })();
  }, []);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- scans on mount; stale runs are dropped through runId
    rescan();
    return () => {
      // eslint-disable-next-line react-hooks/exhaustive-deps -- runId is a run counter, not a DOM ref: bumping it at cleanup drops results that arrive late
      runId.current++; // drop results that arrive after unmount
    };
  }, [rescan]);

  const value = useMemo(() => ({ state, scanning, rescan }), [state, scanning, rescan]);
  return <ToolchainsContext.Provider value={value}>{children}</ToolchainsContext.Provider>;
}
