import { useState, type ReactNode } from 'react';
import { APP_NAME } from '../../brand';
import { BUTTON } from '../../components/Modal';
import { read, write } from '../../state/move';
import { useAddToPath, useSetup } from '../../state/setup';
import { summary } from '../move/model';
import { useConflict } from './useConflict';

const PATH_KEY = 'rigg.dismissed.path';
const CONFLICT_KEY = 'rigg.dismissed.conflict';

/** What stands between the user and a working setup: at most one alert, the first that applies (docs/api/setup.md). */
export default function Alerts({ onFix }: { onFix: () => void }) {
  const setupState = useSetup().state;
  const setup = setupState.status === 'ready' ? setupState.setup : null;
  const conflict = useConflict();
  const { add, busy, error, missing } = useAddToPath();
  const [added, setAdded] = useState(false);
  const [pathDismissed, setPathDismissed] = useState(() => read(PATH_KEY) === '1');
  const [conflictDismissed, setConflictDismissed] = useState(() => read(CONFLICT_KEY));

  if (setup?.state === 'not-set-up') {
    if (pathDismissed) return null;
    return (
      <Alert
        title={`${APP_NAME} is not on your PATH`}
        detail="Your terminal can't use the versions you install here until it is."
        onDismiss={() => {
          write(PATH_KEY, '1');
          setPathDismissed(true);
        }}
        problem={
          missing
            ? `One of ${APP_NAME}'s own files is missing. Reinstall ${APP_NAME} and try again.`
            : error && [error.message, error.hint].filter(Boolean).join(' ')
        }
      >
        <button
          type="button"
          onClick={() => void add().then(setAdded)}
          disabled={busy || missing}
          className={`${BUTTON} shrink-0`}
        >
          Add to PATH
        </button>
      </Alert>
    );
  }

  if (conflict && conflict.id !== conflictDismissed) {
    return (
      <Alert
        title={`Windows is using another Node.js, not the one in ${APP_NAME}`}
        detail={`Found: ${summary(conflict)}`}
        onDismiss={() => {
          write(CONFLICT_KEY, conflict.id);
          setConflictDismissed(conflict.id);
        }}
      >
        <button type="button" onClick={onFix} className={`${BUTTON} shrink-0`}>
          Fix it
        </button>
      </Alert>
    );
  }

  if (!added) return null;
  return (
    <Alert
      good
      title={`${APP_NAME} is on your PATH now`}
      detail="Open a new terminal to use it."
      onDismiss={() => setAdded(false)}
    />
  );
}

function Alert({
  title,
  detail,
  problem,
  good = false,
  onDismiss,
  children,
}: {
  title: string;
  detail: string;
  problem?: string | null;
  good?: boolean;
  onDismiss: () => void;
  children?: ReactNode;
}) {
  return (
    <section
      aria-label={title}
      className={`flex items-center gap-4 rounded-card border py-3 pl-5 pr-3 ${
        good ? 'border-accent/30 bg-accent/5' : 'border-update/40 bg-update/[0.07]'
      }`}
    >
      <div role={good ? 'status' : undefined} className="min-w-0 flex-1">
        <p className="text-[14px] font-medium">{title}</p>
        <p className="mt-0.5 text-[13px] text-muted">{detail}</p>
        {problem && (
          <p role="alert" className="mt-1.5 text-[13px] text-danger">
            {problem}
          </p>
        )}
      </div>
      {children}
      <button
        type="button"
        aria-label="Dismiss"
        title="Dismiss"
        onClick={onDismiss}
        className="grid size-10 shrink-0 cursor-pointer place-items-center rounded-control text-[18px] leading-none text-muted transition-colors hover:text-fg"
      >
        <span aria-hidden="true">×</span>
      </button>
    </section>
  );
}
