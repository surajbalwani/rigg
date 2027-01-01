import { useContext, useEffect, useId, useRef, useState, type ComponentProps } from 'react';
import { APP_NAME } from '../brand';
import { OpenSettingsContext, useReadOnly } from '../state/setup';

/**
 * Use this for every button that changes something on the PC. Until the app is on PATH it stays in place but disabled:
 * hovering or focusing it says why, and clicking it leads to Settings, where that is fixed.
 */
export default function ActionButton(props: ComponentProps<'button'>) {
  return useReadOnly() ? <LockedButton {...props} /> : <button type="button" {...props} />;
}

function LockedButton({ children, className = '', 'aria-label': label }: ComponentProps<'button'>) {
  const openSettings = useContext(OpenSettingsContext);
  const [open, setOpen] = useState(false);
  const tipId = useId();
  const closing = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(closing.current), []);
  const show = () => {
    clearTimeout(closing.current);
    setOpen(true);
  };
  // A short wait, so a pointer that slips off on its way to the tooltip doesn't lose it.
  const hideSoon = () => {
    clearTimeout(closing.current);
    closing.current = setTimeout(() => setOpen(false), 150);
  };
  return (
    // The handlers only show and hide the tooltip; what can be pressed are the two real buttons inside.
    <span
      role="presentation"
      className="relative inline-flex"
      onMouseEnter={show}
      onMouseLeave={hideSoon}
      onFocus={show}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setOpen(false)}
      onKeyDown={(e) => e.key === 'Escape' && setOpen(false)}
    >
      <button
        type="button"
        aria-disabled="true"
        aria-label={label}
        aria-describedby={open ? tipId : undefined}
        onClick={openSettings}
        className={`${className} cursor-not-allowed opacity-45 hover:brightness-100`}
      >
        {children}
      </button>
      {open && (
        // The padding bridges the gap, so the pointer can move from the button to the tooltip.
        <span className="absolute right-0 top-full z-30 w-60 pt-1.5">
          <span className="flex flex-col items-start gap-2.5 rounded-xl border border-line-3 bg-raised px-3.5 py-3 text-left text-[12px] font-normal shadow-xl">
            <span id={tipId}>Add {APP_NAME} to PATH to use this.</span>
            <button
              type="button"
              onClick={openSettings}
              className="rounded text-[12px] font-semibold text-accent underline-offset-2 hover:underline"
            >
              Open Settings
            </button>
          </span>
        </span>
      )}
    </span>
  );
}
