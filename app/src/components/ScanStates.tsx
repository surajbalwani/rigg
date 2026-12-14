import type { ReactNode } from 'react';

/** Shared look for the states every scan-backed page has: failed, and nothing found. */
export function ErrorPanel({ title, message, onRetry }: { title: string; message: string; onRetry: () => void }) {
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center gap-4 rounded-card border border-danger/30 bg-danger/5 px-5 py-4"
    >
      <div className="min-w-0 flex-1">
        <p className="font-medium text-[#ffb4b4]">{title}</p>
        <p className="mt-1 break-words text-[13px] text-muted">{message}</p>
      </div>
      <button
        type="button"
        onClick={onRetry}
        className="h-9 rounded-[9px] border border-[#3a4642] bg-[#141a18] px-4 text-[13px] font-semibold transition hover:brightness-125"
      >
        Retry
      </button>
    </div>
  );
}

export function NoToolchains({ action }: { action: ReactNode }) {
  return (
    <section
      aria-label="No toolchains"
      className="flex flex-col items-center gap-4 rounded-card border border-dashed border-line-3 bg-surface px-6 py-16 text-center"
    >
      <h2 className="text-[18px] font-semibold tracking-tight">No toolchains found yet</h2>
      <p className="max-w-[420px] text-[13px] leading-relaxed text-muted">
        rigg shows the runtimes it finds on this PC. Add one whenever you like, or rescan after installing something.
      </p>
      {action}
    </section>
  );
}

export const Bone = ({ className }: { className: string }) => (
  <div className={`rounded bg-raised motion-safe:animate-pulse ${className}`} />
);

export const ADD_BUTTON_CLASS =
  'inline-flex h-10 items-center gap-2 rounded-control border border-[#2a3430] bg-transparent px-4 text-[14px] font-medium text-[#c9d3cf] transition hover:text-fg hover:brightness-125';
