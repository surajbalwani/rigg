import { useEffect, useRef } from 'react';
import { inactiveReason } from '../pages/setup/model';
import { sameDir, shadowFor } from '../pages/toolchains/adopt';
import { useJobs } from '../state/jobs';
import { useReadOnly, useSetup } from '../state/setup';
import type { Notice } from '../state/jobsReducer';

const TONE: Record<Notice['tone'], string> = {
  success: 'border-accent/30',
  info: 'border-info/30',
  error: 'border-danger/40',
};
const DOT: Record<Notice['tone'], string> = { success: 'bg-accent', info: 'bg-info', error: 'bg-danger' };

/** Success and info toasts go away by themselves; errors stay until dismissed. */
export const AUTO_DISMISS_MS = 8000;

/** Bottom-right toasts for jobs that finished while nobody was watching them. */
export default function NoticeTray() {
  const { notices, dismissNotice, start } = useJobs();
  const setup = useSetup().state;
  const readOnly = useReadOnly();
  const status = setup.status === 'ready' ? setup.setup : null;
  return (
    <div
      role="status"
      aria-live="polite"
      aria-label="Notifications"
      className="pointer-events-none fixed bottom-4 right-4 z-[60] flex w-[340px] max-w-[calc(100vw-2rem)] flex-col gap-2"
    >
      {notices.map((n) => {
        // Right after an adopt, the folder it was copied from is adopted by definition (A2).
        const from = n.adoptedFrom;
        const why = n.defaultOf
          ? inactiveReason(status, n.defaultOf, (s) => from !== undefined && sameDir(s.dir, from))
          : null;
        // A1: the "Not active" reason already carries the fix, so "Next:" appears only without it.
        const next = !why && from ? (shadowFor(status, 'node', from)?.fixAdopted ?? null) : null;
        return (
          <Toast
            key={n.id}
            notice={readOnly ? { ...n, action: null } : n}
            why={why}
            next={next}
            onDismiss={() => dismissNotice(n.id)}
            onAction={() => {
              if (n.action) void start(n.action.request);
              dismissNotice(n.id);
            }}
          />
        );
      })}
    </div>
  );
}

function Toast({
  notice: n,
  why,
  next,
  onDismiss,
  onAction,
}: {
  notice: Notice;
  why: string | null;
  next: string | null;
  onDismiss: () => void;
  onAction: () => void;
}) {
  const dismiss = useRef(onDismiss);
  // eslint-disable-next-line react-hooks/refs -- latest-callback ref: handlers always call the current callback without re-subscribing
  dismiss.current = onDismiss;
  useEffect(() => {
    if (n.tone === 'error') return;
    const t = setTimeout(() => dismiss.current(), AUTO_DISMISS_MS);
    return () => clearTimeout(t);
  }, [n.tone]);

  return (
    <div
      className={`pointer-events-auto flex items-start gap-3 rounded-xl border bg-surface px-4 py-3 shadow-2xl ${TONE[n.tone]}`}
    >
      <span aria-hidden="true" className={`mt-1.5 size-2 shrink-0 rounded-full ${DOT[n.tone]}`} />
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium">{n.title}</p>
        {n.detail && <p className="mt-1 break-words text-[12px] text-muted">{n.detail}</p>}
        {why && <p className="mt-1 break-words text-[12px] text-update">{why}</p>}
        {next && <p className="mt-1 break-words text-[12px] text-update">Next: {next}</p>}
        {n.action && (
          <button
            type="button"
            onClick={onAction}
            className="mt-2 h-8 rounded-[9px] border border-[#2a3430] bg-raised px-3 text-[12px] font-semibold transition hover:brightness-125"
          >
            {n.action.label}
          </button>
        )}
      </div>
      <button
        type="button"
        onClick={onDismiss}
        aria-label={`Dismiss: ${n.title}`}
        className="rounded-md px-1.5 text-[16px] leading-none text-muted transition hover:text-fg"
      >
        <span aria-hidden="true">×</span>
      </button>
    </div>
  );
}
