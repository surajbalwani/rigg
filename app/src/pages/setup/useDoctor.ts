import { useCallback, useEffect, useRef, useState } from 'react';
import { SetupCallError, runDoctor, type DoctorReport } from '../../api/setup';
import { APP_NAME } from '../../brand';

export type DoctorLoad =
  { status: 'loading' } | { status: 'error'; message: string } | { status: 'ready'; report: DoctorReport };

/** Runs `run_doctor` on mount and again on `rerun`. */
export function useDoctor(): { state: DoctorLoad; rerun: () => void } {
  const [state, setState] = useState<DoctorLoad>({ status: 'loading' });
  const runId = useRef(0);

  const rerun = useCallback(() => {
    const id = ++runId.current;
    setState({ status: 'loading' });
    void (async () => {
      try {
        const report = await runDoctor();
        if (id !== runId.current) return;
        if (!Array.isArray(report?.checks)) throw new Error(`${APP_NAME} returned an unexpected Doctor report.`);
        setState({ status: 'ready', report });
      } catch (e) {
        if (id !== runId.current) return;
        const message = e instanceof SetupCallError ? e.error.message : e instanceof Error ? e.message : String(e);
        setState({ status: 'error', message });
      }
    })();
  }, []);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- runs the checks on mount; stale runs are dropped through runId
    rerun();
    return () => {
      // eslint-disable-next-line react-hooks/exhaustive-deps -- runId is a run counter, not a DOM ref: bumping it at cleanup drops results that arrive late
      runId.current++;
    };
  }, [rerun]);

  return { state, rerun };
}
