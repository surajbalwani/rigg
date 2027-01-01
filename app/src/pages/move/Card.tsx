import { useEffect, useRef, type KeyboardEvent, type ReactNode } from 'react';
import { BackIcon } from '../../components/Icons';
import { PRIMARY } from '../../components/Modal';

export interface Action {
  label: string;
  onClick: () => void;
  disabled?: boolean;
}

const QUIET =
  'h-9 cursor-pointer rounded-control px-1 text-[14px] text-muted transition-colors hover:text-fg disabled:cursor-not-allowed disabled:opacity-50';

/**
 * The one installer window: Back left of the title, the content, and a footer with the quiet way out on the left and
 * the main action on the right. Focus moves to the title when the title changes, and Enter presses the main button.
 */
export default function Card({
  title,
  onBack,
  quiet,
  main,
  children,
}: {
  title: string;
  onBack?: () => void;
  quiet?: Action;
  main?: Action;
  children: ReactNode;
}) {
  const heading = useRef<HTMLHeadingElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => heading.current?.focus(), [title]);

  const onKeyDown = (e: KeyboardEvent) => {
    // A focused button or link does its own thing; a held key must not run on into the next screen.
    if (e.key !== 'Enter' || (e.target as Element).closest('button, a')) return;
    e.preventDefault();
    if (!e.repeat) button.current?.click();
  };

  return (
    <div
      role="presentation"
      onKeyDown={onKeyDown}
      className="m-auto w-full max-w-[560px] shrink-0 overflow-hidden rounded-card border border-line-3 bg-surface"
    >
      <div className="px-7 pb-6 pt-7">
        <div className="mb-1.5 flex items-center gap-2">
          {onBack && (
            <button
              type="button"
              aria-label="Back"
              title="Back"
              onClick={onBack}
              className="-ml-3 grid size-10 shrink-0 cursor-pointer place-items-center rounded-control text-muted transition-colors hover:bg-raised hover:text-fg"
            >
              <BackIcon />
            </button>
          )}
          <h1 ref={heading} tabIndex={-1} className="text-[22px] font-medium leading-snug focus-visible:outline-none!">
            {title}
          </h1>
        </div>
        {children}
      </div>
      {(quiet || main) && (
        <div className="flex items-center justify-between gap-4 border-t border-line-2 bg-chrome px-7 py-3.5">
          {quiet ? (
            <button type="button" onClick={quiet.onClick} disabled={quiet.disabled} className={QUIET}>
              {quiet.label}
            </button>
          ) : (
            <span />
          )}
          {main && (
            <button
              ref={button}
              type="button"
              onClick={main.onClick}
              disabled={main.disabled}
              className={`${PRIMARY} min-w-[150px]`}
            >
              {main.label}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
