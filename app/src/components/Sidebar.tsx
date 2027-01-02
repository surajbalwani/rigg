import { useToolchains } from '../state/toolchains';
import { presentToolchains } from '../pages/toolchains/model';
import { DEV_NAV, NAV, type PageId } from './nav';
import { ToolchainGlyph } from './ToolchainLogo';
import UpdateLine from './UpdateLine';

const ITEM = 'flex h-10 items-center gap-3 rounded-control px-3 text-left text-[14px] font-medium transition-colors';
const itemTone = (selected: boolean) => (selected ? 'bg-selected text-fg' : 'text-muted hover:text-fg');

interface SidebarProps {
  page: PageId | 'dev';
  onNavigate: (p: PageId) => void;
  /** Developer mode's own page. */
  devOptions?: { onOpen: () => void };
}

export default function Sidebar({ page, onNavigate, devOptions }: SidebarProps) {
  return (
    <aside className="flex w-[232px] shrink-0 flex-col border-r border-line bg-chrome p-3">
      <nav aria-label="Primary" className="flex flex-1 flex-col gap-1">
        {NAV.map((item) => (
          <button
            key={item.id}
            type="button"
            aria-current={item.id === page ? 'page' : undefined}
            onClick={() => onNavigate(item.id)}
            className={`${ITEM} ${itemTone(item.id === page)}`}
          >
            {item.icon}
            {item.label}
          </button>
        ))}
        {devOptions && (
          <button
            type="button"
            aria-current={page === 'dev' ? 'page' : undefined}
            onClick={devOptions.onOpen}
            className={`${ITEM} ${itemTone(page === 'dev')}`}
          >
            {DEV_NAV.icon}
            {DEV_NAV.label}
          </button>
        )}
      </nav>
      <ActiveHere />
      <UpdateLine />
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
