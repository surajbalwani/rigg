import { useToolchains } from '../state/toolchains';
import { presentToolchains } from '../pages/toolchains/model';
import { NAV, type PageId } from './nav';
import { ToolchainGlyph } from './ToolchainLogo';

export default function Sidebar({ page, onNavigate }: { page: PageId; onNavigate: (p: PageId) => void }) {
  return (
    <aside className="flex w-[232px] shrink-0 flex-col border-r border-line bg-chrome p-3">
      <nav aria-label="Primary" className="flex flex-1 flex-col gap-1">
        {NAV.map((item) => {
          const active = item.id === page;
          return (
            <button
              key={item.id}
              type="button"
              aria-current={active ? 'page' : undefined}
              onClick={() => onNavigate(item.id)}
              className={`flex h-10 items-center gap-3 rounded-control px-3 text-left text-[14px] font-medium transition-colors ${
                active
                  ? 'bg-raised text-fg shadow-[inset_2px_0_0_var(--color-accent)]'
                  : 'text-muted hover:bg-surface hover:text-fg'
              }`}
            >
              <span className={active ? 'text-accent' : ''}>{item.icon}</span>
              {item.label}
            </button>
          );
        })}
      </nav>
      <ActiveHere />
    </aside>
  );
}

/** The active version of every toolchain present, as seen from the scanned folder. */
function ActiveHere() {
  const { state } = useToolchains();
  const report = state.status === 'ready' ? state.report : null;
  const present = report ? presentToolchains(report.toolchains) : [];
  return (
    <section aria-label="Active here" className="rounded-card border border-line-2 bg-[#0e1312] p-3.5">
      <h2 className="text-[12px] font-normal text-muted">Active here</h2>
      {report && (
        <p title={report.scanDir} className="mt-0.5 truncate font-mono text-[11px] text-muted">
          {report.scanDir}
        </p>
      )}
      {state.status === 'loading' ? (
        <div aria-hidden="true" className="mt-3 space-y-2">
          {[0, 1, 2].map((i) => (
            <div key={i} className="h-4 rounded bg-raised motion-safe:animate-pulse" />
          ))}
        </div>
      ) : state.status === 'error' ? (
        <p className="mt-3 text-[12px] text-muted">Couldn&apos;t scan your toolchains.</p>
      ) : present.length === 0 ? (
        <p className="mt-3 text-[12px] text-muted">No toolchains found yet.</p>
      ) : (
        <ul className="m-0 mt-3 flex list-none flex-col gap-2 p-0">
          {present.map((t) => (
            <li key={t.id} className="flex items-center gap-2.5">
              <ToolchainGlyph id={t.id} size={14} />
              <span className="flex-1 text-[12px] text-[#a9b5b0]">{t.name}</span>
              <span className="font-mono text-[12px] font-medium">{t.active?.version ?? 'none'}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
