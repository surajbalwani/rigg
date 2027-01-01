import { useCallback, useEffect, useRef, useState } from 'react';
import type { MoveMode, MoveScan } from '../../api/move';
import { useJobs } from '../../state/jobs';
import { isActive } from '../../state/jobsReducer';
import { loadSteps, saveSteps, skip, useMove } from '../../state/move';
import Choice, { type Way } from './Choice';
import { Failure, Leftover } from './Ending';
import FreshList from './FreshList';
import { mergeScans } from './model';
import Progress from './Progress';
import Steps from './Steps';

interface Run {
  jobId: string;
  mode: MoveMode;
  /** What the user had seen when this run started. */
  seen: MoveScan;
}

/**
 * The one flow for installs from outside the app (docs/api/move.md): a question, then the job or the steps, then what
 * is left. `onClose` leaves it; `onDone` is for when there is nothing left to do.
 */
export default function MoveWindow({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const { state, rescan } = useMove();
  const scan = state.status === 'ready' ? state.scan : null;
  const { jobs, start, cancel } = useJobs();

  const [saved, setSaved] = useState(loadSteps);
  const [screen, setScreen] = useState<'choice' | 'fresh' | 'steps'>(saved ? 'steps' : 'choice');
  const [way, setWay] = useState<Way>('move');
  const [changed, setChanged] = useState(false);
  const [run, setRun] = useState<Run | null>(null);
  const [starting, setStarting] = useState<MoveMode | null>(null);
  const busy = useRef(false);

  // A job that was already running (a reloaded window) is picked up too.
  const job =
    jobs.find((j) => j.jobId === run?.jobId) ?? jobs.find((j) => j.request?.kind === 'move' && isActive(j)) ?? null;
  const mode: MoveMode = job?.request?.kind === 'move' ? job.request.mode : (run?.mode ?? starting ?? 'everything');
  const running = starting !== null || (job !== null && (isActive(job) || !job.settled));
  const ended = !running ? job : null;
  const left = ended?.result?.kind === 'move' ? ended.result.left : null;
  const stale = ended?.state === 'failed' && ended.error?.code === 'stale-preview';
  const failed = ended?.state === 'failed' && !stale ? ended.error : null;
  const stopped = ended?.state === 'cancelled';
  const done = ended?.state === 'succeeded' && left?.length === 0;
  const asking = !running && !done && !failed && !left && screen !== 'steps';
  const empty = asking && scan !== null && scan.groups.length === 0;

  const finished = useRef(false);
  useEffect(() => {
    if (!done || finished.current) return;
    finished.current = true;
    saveSteps(null);
    onDone();
  }, [done, onDone]);
  useEffect(() => {
    if (stale) void rescan();
  }, [stale, rescan]);
  useEffect(() => {
    if (empty) onClose();
  }, [empty, onClose]);

  const [checkFailed, setCheckFailed] = useState(false);
  const check = useCallback(() => {
    void (async () => setCheckFailed((await rescan()) === null))();
  }, [rescan]);

  const begin = async (next: MoveMode, seen: MoveScan) => {
    if (busy.current) return;
    busy.current = true;
    setChanged(false);
    setRun(null);
    setStarting(next);
    saveSteps(null);
    const jobId = await start({ kind: 'move', toolchain: 'node', mode: next, scan: seen.id }, { watch: 'errors' });
    setRun({ jobId, mode: next, seen });
    setStarting(null);
    setScreen('choice');
    busy.current = false;
  };

  const backToChoice = () => {
    setRun(null);
    setScreen('choice');
    saveSteps(null);
    setSaved(null);
  };

  /** Runs the same mode again, unless the scan now shows something the user has not seen. */
  const retry = async () => {
    const now = await rescan();
    if (!now || !run) return backToChoice();
    if (now.groups.length === 0) return onDone();
    const unseen = failed
      ? now.id !== run.seen.id
      : now.groups.some((g) => !run.seen.groups.some((s) => s.id === g.id));
    if (unseen) {
      setChanged(true);
      return backToChoice();
    }
    await begin(run.mode, now);
  };

  const later = () => {
    skip();
    onClose();
  };

  // Also when done, until the app opens in its place.
  if (running || done) return <Progress key="progress" mode={mode} job={job} onStop={() => job && cancel(job.jobId)} />;
  if (failed)
    return <Failure key="failed" error={failed} onBack={backToChoice} onRetry={() => void retry()} onLater={later} />;
  if (left && left.length > 0) return <Leftover key="left" left={left} onRetry={() => void retry()} onLater={later} />;
  if (!scan) return null;

  if (screen === 'steps' && saved)
    return (
      <Steps
        key="steps"
        start={mergeScans(saved, scan)}
        now={scan}
        onBack={backToChoice}
        checkFailed={checkFailed}
        onCheck={check}
        onOpen={() => {
          saveSteps(null);
          onDone();
        }}
      />
    );
  if (screen === 'fresh')
    return <FreshList key="fresh" scan={scan} onBack={backToChoice} onRemove={() => void begin('fresh', scan)} />;

  const next = () => {
    setChanged(false);
    if (way === 'move') void begin('everything', scan);
    else {
      setRun(null);
      if (way === 'self') {
        saveSteps(scan);
        setSaved(scan);
      }
      setScreen(way === 'self' ? 'steps' : 'fresh');
    }
  };
  return (
    <Choice
      key="choice"
      scan={scan}
      way={way}
      onWay={setWay}
      note={changed || stale ? 'changed' : stopped ? 'stopped' : null}
      onNext={next}
      onSkip={later}
    />
  );
}
