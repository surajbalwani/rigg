import type { JobError, Left } from '../../api/jobs';
import Card from './Card';
import { Command, OpenWindowsSettings } from './Command';
import { leftLine } from './model';

/** The job went through, but something is left for the user: one line each. */
export function Leftover({ left, onRetry, onLater }: { left: Left[]; onRetry: () => void; onLater: () => void }) {
  return (
    <Card
      title="Almost done"
      quiet={{ label: 'Finish later', onClick: onLater }}
      main={left.some((l) => l.retry) ? { label: 'Try again', onClick: onRetry } : undefined}
    >
      <ul className="m-0 mt-2 max-h-[50vh] list-none overflow-y-auto p-0">
        {left.map((l, i) => (
          <li key={`${i}:${l.name}`} className="border-b border-line-2 py-3 last:border-b-0">
            <p className="text-[14px] font-medium">{l.name}</p>
            <p className="mt-0.5 break-words text-[13px] text-muted">{leftLine(l)}</p>
            {l.step && (
              <>
                <p className="mt-1.5 text-[13px]">{l.step.text}</p>
                {l.step.command && <Command command={l.step.command} />}
                {l.step.openApps && <OpenWindowsSettings />}
              </>
            )}
          </li>
        ))}
      </ul>
    </Card>
  );
}

/** Job errors come without a full stop. */
const sentence = (text: string) => (/[.!?]$/.test(text) ? text : `${text}.`);

/** The job failed, which only happens before anything is removed. */
export function Failure({
  error,
  onBack,
  onRetry,
  onLater,
}: {
  error: JobError;
  onBack: () => void;
  onRetry: () => void;
  onLater: () => void;
}) {
  return (
    <Card
      title="That didn't work"
      onBack={onBack}
      quiet={{ label: 'Finish later', onClick: onLater }}
      main={{ label: 'Try again', onClick: onRetry }}
    >
      <div role="alert" className="mt-3 rounded-control border border-danger/30 bg-danger/5 px-4 py-3">
        <p className="break-words text-[14px]">{sentence(error.message)}</p>
        {error.hint && <p className="mt-1 break-words text-[13px] text-muted">{sentence(error.hint)}</p>}
        <p className="mt-2 text-[14px]">Nothing was removed.</p>
      </div>
    </Card>
  );
}
