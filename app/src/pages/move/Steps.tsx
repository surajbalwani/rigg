import { useEffect, useState } from 'react';
import type { MoveScan } from '../../api/move';
import { asSetupError, SetupCallError } from '../../api/setup';
import { APP_NAME } from '../../brand';
import { BUTTON } from '../../components/Modal';
import { useSetup } from '../../state/setup';
import Card from './Card';
import { Command, OpenWindowsSettings } from './Command';
import { buildSteps } from './model';

/** "Do it myself": numbered steps that a new scan ticks off. */
export default function Steps({
  start,
  now,
  checkFailed,
  onBack,
  onCheck,
  onOpen,
}: {
  /** What was found when the steps were first shown, plus what is new since. */
  start: MoveScan;
  now: MoveScan;
  /** The last check got no answer, so the ticks may be out of date. */
  checkFailed: boolean;
  onBack: () => void;
  onCheck: () => void;
  onOpen: () => void;
}) {
  useEffect(() => {
    window.addEventListener('focus', onCheck);
    return () => window.removeEventListener('focus', onCheck);
  }, [onCheck]);
  const steps = buildSteps(start, now);
  const allDone = steps.every((s) => s.done);

  return (
    <Card
      title="Do it yourself"
      onBack={onBack}
      main={allDone ? { label: `Open ${APP_NAME}`, onClick: onOpen } : { label: 'Check again', onClick: onCheck }}
    >
      <ol aria-label="Steps" className="m-0 mt-3 max-h-[50vh] list-none overflow-y-auto p-0">
        {steps.map((s, i) => (
          <li key={s.id} className="flex gap-3 border-b border-line-2 py-3 last:border-b-0">
            <span aria-hidden="true" className="w-5 shrink-0 text-[14px] text-muted">
              {i + 1}.
            </span>
            <div className="min-w-0 flex-1">
              <div className="flex items-baseline justify-between gap-3">
                <p className={`min-w-0 break-words text-[14px] ${s.done ? 'text-muted' : ''}`}>{s.title}</p>
                {s.done && <span className="shrink-0 text-[13px] text-accent">Done</span>}
              </div>
              {!s.done && s.command && <Command command={s.command} />}
              {!s.done && s.openApps && <OpenWindowsSettings />}
              {!s.done && s.path && <AddToPath onAdded={onCheck} />}
            </div>
          </li>
        ))}
      </ol>
      {checkFailed && (
        <p role="alert" className="mt-3 text-[13px] text-danger">
          That check did not work. Try again.
        </p>
      )}
    </Card>
  );
}

function AddToPath({ onAdded }: { onAdded: () => void }) {
  const { state, apply } = useSetup();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (state.status !== 'ready') return null;
  const add = async () => {
    setBusy(true);
    setError(null);
    try {
      await apply(state.setup.userPath.current);
      onAdded();
    } catch (e) {
      const err = e instanceof SetupCallError ? e.error : asSetupError(e);
      setError(err.code === 'stale-preview' ? 'Your PATH changed. Press the button again.' : err.message);
    }
    setBusy(false);
  };
  return (
    <div className="mt-1.5">
      <button type="button" onClick={() => void add()} disabled={busy} className={BUTTON}>
        Add to PATH
      </button>
      {error && (
        <p role="alert" className="mt-1.5 text-[13px] text-danger">
          {error}
        </p>
      )}
    </div>
  );
}
