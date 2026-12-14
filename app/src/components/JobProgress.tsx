import type { JobView } from '../state/jobsReducer';
import { activityOf, isAdopt, isGlobal, progressText, stepsOf, type StepStatus } from '../pages/toolchains/actions';

/** How many of the latest npm output lines show; the full output is not kept on screen. */
const LOG_LINES = 8;

const DOT: Record<StepStatus, string> = {
  done: 'border-accent bg-accent text-on-accent',
  active: 'border-accent bg-transparent text-accent',
  failed: 'border-danger bg-danger/20 text-danger',
  pending: 'border-line-3 bg-transparent text-muted',
};

/** The stage stepper and, while downloading, extracting or copying, a bar with the amount done. */
export default function JobProgress({ job }: { job: JobView }) {
  const steps = stepsOf(job);
  const p = job.progress;
  const known = p !== null && p.total !== null && p.total > 0;
  const pct = known ? Math.min(100, Math.round((p.done / p.total!) * 100)) : 0;
  const label = p ? { download: 'Download', extract: 'Extraction', copy: 'Copy' }[p.stage] : 'Progress';
  const activity = activityOf(job);

  return (
    <div className="flex flex-col gap-3">
      <p role="status" className="sr-only">
        {job.state === 'running' || job.state === 'queued' ? activity : ''}
      </p>
      <ol
        aria-label={isAdopt(job.request) ? 'Adopt steps' : 'Install steps'}
        className="m-0 flex list-none flex-wrap gap-x-4 gap-y-2 p-0"
      >
        {steps.map((s, i) => (
          <li
            key={s.stage}
            aria-current={s.status === 'active' ? 'step' : undefined}
            className="flex items-center gap-2 text-[12px]"
          >
            <span
              aria-hidden="true"
              className={`grid size-[18px] place-items-center rounded-full border text-[10px] font-bold ${DOT[s.status]} ${
                s.status === 'active' ? 'motion-safe:animate-pulse' : ''
              }`}
            >
              {s.status === 'done' ? '✓' : s.status === 'failed' ? '!' : i + 1}
            </span>
            <span className={s.status === 'pending' ? 'text-muted' : 'text-fg'}>{s.label}</span>
            <span className="sr-only">
              {s.status === 'done'
                ? ' (done)'
                : s.status === 'active'
                  ? ' (in progress)'
                  : s.status === 'failed'
                    ? ' (stopped)'
                    : ' (waiting)'}
            </span>
          </li>
        ))}
      </ol>
      {isGlobal(job.request) && job.logs.length > 0 && (
        <div
          role="log"
          aria-label="npm output"
          className="max-h-28 overflow-y-auto rounded-lg border border-line-2 bg-[#0b0f0e] px-3 py-2 font-mono text-[11px] leading-relaxed text-[#a9b5b0]"
        >
          {job.logs.slice(-LOG_LINES).map((l, i) => (
            <p
              key={job.logs.length - Math.min(LOG_LINES, job.logs.length) + i}
              className={`m-0 break-all ${l.level === 'warn' ? 'text-update' : ''}`}
            >
              {l.message}
            </p>
          ))}
        </div>
      )}
      {p && job.state === 'running' && (
        <div className="flex items-center gap-3">
          <div
            role="progressbar"
            aria-label={label}
            aria-valuemin={0}
            aria-valuemax={known ? p.total! : undefined}
            aria-valuenow={known ? p.done : undefined}
            aria-valuetext={progressText(p)}
            className="h-2 min-w-0 flex-1 overflow-hidden rounded-full bg-raised"
          >
            <div
              className={`h-full rounded-full bg-accent ${known ? 'transition-[width] duration-200' : 'w-1/3 motion-safe:animate-pulse'}`}
              style={known ? { width: `${pct}%` } : undefined}
            />
          </div>
          <span className="whitespace-nowrap font-mono text-[12px] text-[#a9b5b0]">{progressText(p)}</span>
        </div>
      )}
    </div>
  );
}
