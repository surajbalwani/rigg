import { motion, useReducedMotion } from 'motion/react';
import { useEffect, useId, useRef } from 'react';
import type { Toolchain } from '../api/toolchains';
import { absentToolchains, notYet } from '../pages/toolchains/model';
import ToolchainLogo from './ToolchainLogo';

const FOCUSABLE = 'button, [href], input, [tabindex]:not([tabindex="-1"])';

/**
 * Opt-in browsing of toolchains the user does not have. This dialog is the only place absent
 * toolchains are listed. Modal: focus is trapped, Escape closes, and focus returns to the opener.
 */
export default function AddToolchainDialog({ toolchains, onClose }: { toolchains: Toolchain[]; onClose: () => void }) {
  const reduce = useReducedMotion();
  const titleId = useId();
  const panel = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  // eslint-disable-next-line react-hooks/refs -- latest-callback ref: handlers always call the current callback without re-subscribing
  onCloseRef.current = onClose;
  const absent = absentToolchains(toolchains);

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    panel.current?.querySelector<HTMLElement>(FOCUSABLE)?.focus();

    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onCloseRef.current();
        return;
      }
      if (e.key !== 'Tab' || !panel.current) return;
      const items = [...panel.current.querySelectorAll<HTMLElement>(FOCUSABLE)];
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
        onClick={onClose}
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
        className="relative flex max-h-full w-full max-w-[460px] flex-col rounded-card border border-line-2 bg-surface shadow-2xl"
      >
        <div className="flex items-center justify-between gap-4 px-5 pb-3 pt-5">
          <h2 id={titleId} className="text-[18px] font-semibold tracking-tight">
            Add a toolchain
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="h-9 rounded-[9px] border border-[#2a3430] bg-raised px-3 text-[13px] font-medium transition hover:brightness-125"
          >
            Close
          </button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-5">
          {absent.length === 0 ? (
            <p className="py-8 text-center text-[13px] text-muted">
              rigg already shows every toolchain it knows about.
            </p>
          ) : (
            <ul className="m-0 list-none p-0">
              {absent.map((t) => (
                <li key={t.id} className="flex min-h-14 items-center gap-3 py-2">
                  <ToolchainLogo id={t.id} size={34} />
                  <span className="min-w-0 flex-1 text-[14px] font-medium">{t.name}</span>
                  <button
                    type="button"
                    aria-disabled="true"
                    title={notYet(t.name)}
                    aria-label={`Install ${t.name}. ${notYet(t.name)}`}
                    onClick={(e) => e.preventDefault()}
                    className="h-8 min-w-20 cursor-not-allowed rounded-[9px] border border-[#3a4642] bg-[#141a18] px-3 text-[13px] font-semibold opacity-50"
                  >
                    Install
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </motion.div>
    </div>
  );
}
