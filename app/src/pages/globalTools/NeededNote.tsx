import { Fragment, useId, useState } from 'react';
import type { ToolReport } from '../../api/globalTools';
import InstallAction from './InstallAction';
import { suggestionKey, type Suggestion } from './suggestions';

/** "uses `ng` in scripts" -> text with the backticked parts as <code>. */
function Reason({ text }: { text: string }) {
  return (
    <>
      {text.split(/`([^`]+)`/).map((part, i) =>
        i % 2 === 1 ? (
          <code key={i} className="rounded bg-raised px-1 py-px font-mono text-[12px] text-fg">
            {part}
          </code>
        ) : (
          <Fragment key={i}>{part}</Fragment>
        ),
      )}
    </>
  );
}

/**
 * One compact, dismissible note for tools the user's projects need but the PC lacks. Relevance only:
 * the parent passes already-filtered items, and with none this renders nothing.
 */
export default function NeededNote({
  items,
  tools,
  installNode,
  onDismiss,
}: {
  items: Suggestion[];
  /** The scan's catalog by tool id: says whether a needed tool is an npm package or another ecosystem's. */
  tools: Map<string, ToolReport>;
  /** The rigg Node version npm tools install into (`defaultInstallVersion`); null when rigg has none. */
  installNode: string | null;
  onDismiss: (s: Suggestion) => void;
}) {
  const [open, setOpen] = useState(false);
  const listId = useId();
  if (items.length === 0) return null;
  const n = items.length;

  return (
    <section aria-label="Needed by your projects" className="rounded-xl border border-line-2 bg-surface">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={listId}
        onClick={() => setOpen((o) => !o)}
        className="flex w-full items-center gap-3 rounded-xl px-4 py-3 text-left text-[13px] font-medium"
      >
        <svg
          width="14"
          height="14"
          viewBox="0 0 24 24"
          aria-hidden="true"
          className={`shrink-0 text-muted transition-transform motion-reduce:transition-none ${open ? 'rotate-90' : ''}`}
        >
          <path
            d="m9 5 7 7-7 7"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
        {n} {n === 1 ? 'tool is' : 'tools are'} needed by your projects
      </button>
      {open && (
        <ul id={listId} aria-label="Tools your projects need" className="m-0 list-none border-t border-line p-0">
          {items.map((s) => (
            <li key={suggestionKey(s)} className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-2.5">
              <p className="m-0 min-w-0 flex-1 text-[13px] leading-snug text-[#a9b5b0]">
                <strong className="font-semibold text-fg">{s.toolName}</strong> {'·'}{' '}
                <span className="font-mono text-[12px]">{s.projectPath}</span> <Reason text={s.reason} />
              </p>
              <div className="flex gap-2">
                {tools.get(s.toolId) && (
                  <InstallAction tool={{ ...tools.get(s.toolId)!, name: s.toolName }} nodeVersion={installNode} />
                )}
                <button
                  type="button"
                  aria-label={`Dismiss ${s.toolName} for ${s.projectPath}`}
                  onClick={() => onDismiss(s)}
                  className="h-8 rounded-[9px] border border-transparent px-3 text-[13px] font-medium text-muted transition-colors hover:text-fg"
                >
                  Dismiss
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
