import { useState } from 'react';
import type { MoveMode } from '../../api/move';
import { APP_NAME } from '../../brand';
import type { JobView } from '../../state/jobsReducer';
import Card from './Card';
import { stepText } from './model';

export default function Progress({ mode, job, onStop }: { mode: MoveMode; job: JobView | null; onStop: () => void }) {
  const [stopping, setStopping] = useState(false);
  const step = job?.step ?? null;
  const part = job?.progress?.total ? job.progress.done / job.progress.total : 0;
  const finished = job?.state === 'succeeded';
  const percent = finished ? 100 : step ? Math.round(((step.index - 1 + part) / step.total) * 100) : 0;
  const stop = () => {
    setStopping(true);
    onStop();
  };
  return (
    <Card
      title={mode === 'fresh' ? 'Starting fresh' : `Moving into ${APP_NAME}`}
      quiet={
        !finished && (!step || step.canStop)
          ? { label: stopping ? 'Stopping…' : 'Stop', onClick: stop, disabled: stopping || !job }
          : undefined
      }
    >
      <p role="status" className="mt-3 text-[14px]">
        {finished ? 'Finishing…' : step ? stepText(step.step, step.name) : 'Starting…'}
      </p>
      <div
        role="progressbar"
        aria-label="Progress"
        aria-valuenow={percent}
        aria-valuemin={0}
        aria-valuemax={100}
        className="mt-3 h-1.5 overflow-hidden rounded-full bg-selected"
      >
        <div
          className="h-full rounded-full bg-accent motion-safe:transition-[width]"
          style={{ width: `${percent}%` }}
        />
      </div>
      {step && (
        <p className="mt-2 text-[13px] text-muted">
          Step {step.index} of {step.total}
        </p>
      )}
    </Card>
  );
}
