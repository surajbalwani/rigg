import { PRIMARY } from './Modal';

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

export function NoToolchains({ onBrowse }: { onBrowse: () => void }) {
  return (
    <section aria-label="No tools" className="flex flex-col items-center px-6 py-20 text-center">
      <h2 className="text-[18px] font-semibold tracking-tight">It&apos;s quiet in here</h2>
      <p className="mb-5 mt-1.5 text-[14px] text-muted">Tools you install will show up here.</p>
      <button type="button" onClick={onBrowse} className={PRIMARY}>
        Browse tools
      </button>
    </section>
  );
}

export const Bone = ({ className }: { className: string }) => (
  <div className={`rounded bg-raised motion-safe:animate-pulse ${className}`} />
);
