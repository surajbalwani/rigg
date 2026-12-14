import { motion, useReducedMotion } from 'motion/react';
import { useEffect, useId, useRef, type ReactNode } from 'react';

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * A modal dialog: `role="dialog"`, focus moves in (to `[data-autofocus]` or the first control) and is
 * trapped, Escape and a backdrop click call `onRequestClose` (which may refuse), and focus returns to
 * the opener when it unmounts.
 */
export default function Modal({
  title,
  onRequestClose,
  children,
  width = 480,
}: {
  title: string;
  onRequestClose: () => void;
  children: ReactNode;
  width?: number;
}) {
  const reduce = useReducedMotion();
  const titleId = useId();
  const panel = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onRequestClose);
  // eslint-disable-next-line react-hooks/refs -- latest-callback ref: handlers always call the current callback without re-subscribing
  closeRef.current = onRequestClose;

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const p = panel.current;
    (p?.querySelector<HTMLElement>('[data-autofocus]') ?? p?.querySelector<HTMLElement>(FOCUSABLE))?.focus();

    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeRef.current();
        return;
      }
      if (e.key !== 'Tab' || !panel.current) return;
      const items = [...panel.current.querySelectorAll<HTMLElement>(FOCUSABLE)];
      if (items.length === 0) {
        e.preventDefault();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement;
      if (!panel.current.contains(active)) {
        e.preventDefault();
        first.focus();
      } else if (e.shiftKey && active === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && active === last) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
      opener?.focus();
    };
  }, []);

  return (
    <div className="fixed inset-0 z-50 grid place-items-center p-4">
      <div
        data-testid="dialog-backdrop"
        aria-hidden="true"
        onClick={() => closeRef.current()}
        className="absolute inset-0 bg-black/55"
      />
      <motion.div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        initial={reduce ? { opacity: 0 } : { opacity: 0, y: 10 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.16 }}
        style={{ maxWidth: width }}
        className="relative flex max-h-full w-full flex-col rounded-card border border-line-2 bg-surface shadow-2xl"
      >
        <h2 id={titleId} className="px-5 pb-1 pt-5 text-[18px] font-semibold tracking-tight">
          {title}
        </h2>
        <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-5 pt-2">{children}</div>
      </motion.div>
    </div>
  );
}

export const BUTTON =
  'h-9 rounded-[9px] border border-[#2a3430] bg-raised px-4 text-[13px] font-medium transition hover:brightness-125 disabled:cursor-not-allowed disabled:opacity-50';
export const PRIMARY =
  'h-9 rounded-[9px] bg-accent px-4 text-[13px] font-semibold text-on-accent transition hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-50';
export const DANGER =
  'h-9 rounded-[9px] border border-danger/50 bg-danger/10 px-4 text-[13px] font-semibold text-[#ffb4b4] transition hover:brightness-125 disabled:cursor-not-allowed disabled:opacity-50';
