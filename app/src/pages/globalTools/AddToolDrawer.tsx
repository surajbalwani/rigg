import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { motion, useReducedMotion } from 'motion/react';
import ToolLogo from '../../components/ToolLogo';
import EcosystemLogo from './EcosystemLogo';
import InstallAction from './InstallAction';
import { browseList, groupByEcosystem, type Row } from './model';

const FOCUSABLE = 'button:not([disabled]), input:not([disabled]), [href], [tabindex]:not([tabindex="-1"])';

/**
 * Opt-in browsing of tools the user does not have. This is the only place not-installed tools are
 * listed. Modal: focus is trapped, Escape closes, and focus returns to whatever opened it.
 */
export default function AddToolDrawer({
  rows,
  installNode,
  onClose,
}: {
  rows: Row[];
  /** The rigg Node version npm tools install into (`defaultInstallVersion`); null when rigg has none. */
  installNode: string | null;
  onClose: () => void;
}) {
  const reduce = useReducedMotion();
  const titleId = useId();
  const panel = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState('');
  const onCloseRef = useRef(onClose);
  // eslint-disable-next-line react-hooks/refs -- latest-callback ref: handlers always call the current callback without re-subscribing
  onCloseRef.current = onClose;

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    search.current?.focus();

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

  const q = query.trim().toLowerCase();
  // `rows` already leaves out ecosystems whose manager is not available.
  const sections = useMemo(() => groupByEcosystem(browseList(rows, q), rows), [rows, q]);

  return (
    <div className="fixed inset-0 z-50 flex justify-end">
      <div
        data-testid="drawer-backdrop"
        aria-hidden="true"
        onClick={onClose}
        className="absolute inset-0 bg-black/55"
      />
      <motion.div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        initial={reduce ? { opacity: 0 } : { opacity: 0, x: 24 }}
        animate={{ opacity: 1, x: 0 }}
        transition={{ duration: 0.18 }}
        className="relative flex h-full w-full max-w-[460px] flex-col border-l border-line-2 bg-surface shadow-2xl"
      >
        <div className="flex items-center justify-between gap-4 px-5 pb-3 pt-5">
          <h2 id={titleId} className="text-[18px] font-semibold tracking-tight">
            Add a tool
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="h-9 rounded-[9px] border border-[#2a3430] bg-raised px-3 text-[13px] font-medium transition hover:brightness-125"
          >
            Close
          </button>
        </div>

        <div className="px-5 pb-3">
          <label className="flex h-10 items-center gap-2 rounded-control border border-line-3 bg-[#0d1110] px-3 text-muted has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-accent">
            <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
              <circle cx="11" cy="11" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.8" />
              <path d="m16 16 4 4" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
            </svg>
            <input
              ref={search}
              type="search"
              aria-label="Search tools to add"
              placeholder="Search by name, package or command"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              className="h-full min-w-0 flex-1 border-0 bg-transparent text-[14px] text-fg outline-none placeholder:text-muted focus-visible:outline-none"
            />
          </label>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-5">
          {sections.length === 0 ? (
            <p className="py-10 text-center text-[13px] text-muted">
              {q ? `No tools match "${query.trim()}".` : 'You already have everything in the catalog.'}
            </p>
          ) : (
            sections.map((eco) => (
              <section key={eco.id} aria-label={eco.label}>
                <div className="flex items-center gap-2 pt-5">
                  <EcosystemLogo id={eco.id} size={16} />
                  <h3 className="text-[13px] font-semibold tracking-wide text-fg">{eco.label}</h3>
                  <span className="font-mono text-[11px] text-muted">{eco.rows.length}</span>
                  <span className="h-px flex-1 bg-line-2" aria-hidden="true" />
                </div>
                {eco.groups.map((g) => (
                  <section key={g.id} aria-label={eco.id === 'npm' ? g.label : undefined}>
                    {eco.id === 'npm' && (
                      <div className="flex items-center gap-2.5 pb-1 pt-3">
                        <h4 className="text-[12px] font-semibold uppercase tracking-[0.06em] text-[#a9b5b0]">
                          {g.label}
                        </h4>
                        <span className="font-mono text-[11px] text-muted">{g.rows.length}</span>
                        <span className="h-px flex-1 bg-line" aria-hidden="true" />
                      </div>
                    )}
                    <ul className="m-0 list-none p-0">
                      {g.rows.map(({ tool }) => (
                        <li key={tool.id} className="flex min-h-14 items-center gap-3 py-2">
                          <ToolLogo id={tool.id} inCatalog={tool.inCatalog} />
                          <div className="min-w-0 flex-1">
                            <span className="text-[14px] font-medium">{tool.name}</span>
                            {tool.package !== null && tool.package !== tool.name.toLowerCase() && (
                              <span className="ml-2 font-mono text-[12px] text-muted">{tool.package}</span>
                            )}
                          </div>
                          <InstallAction tool={tool} nodeVersion={installNode} />
                        </li>
                      ))}
                    </ul>
                  </section>
                ))}
              </section>
            ))
          )}
        </div>
      </motion.div>
    </div>
  );
}
