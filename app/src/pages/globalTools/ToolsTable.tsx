import type { ReactNode } from 'react';
import EcosystemLogo from './EcosystemLogo';
import { groupByEcosystem, type Row } from './model';
import ToolRow, { ROW_GRID } from './ToolRow';

function TableShell({ children }: { children: ReactNode }) {
  return (
    <div className="overflow-x-auto rounded-card border border-line-2 bg-[#0d1110]">
      <div className="min-w-[860px]" role="table" aria-label="Global tools">
        <div role="row" className={`${ROW_GRID} border-b border-line-2 px-5 py-3 text-[12px] tracking-wide text-muted`}>
          <span role="columnheader">Tool</span>
          <span role="columnheader">Source</span>
          <span role="columnheader">Version</span>
          <span role="columnheader">Status</span>
        </div>
        {children}
        <div className="h-2" />
      </div>
    </div>
  );
}

/** `all` is the unfiltered row list; it fixes the section order so searching never reshuffles it. */
export function ToolsTable({ rows, all = rows }: { rows: Row[]; all?: Row[] }) {
  if (rows.length === 0) {
    return (
      <TableShell>
        <p className="px-5 py-12 text-center text-muted">Nothing matches. Try another filter or search.</p>
      </TableShell>
    );
  }
  let n = 0;
  return (
    <TableShell>
      {groupByEcosystem(rows, all).map((e) => (
        <div key={e.id} data-ecosystem={e.id}>
          <div className="flex items-center gap-2.5 px-5 pb-1 pt-5">
            <EcosystemLogo id={e.id} />
            <h2 className="text-[13px] font-semibold tracking-wide text-fg">{e.label}</h2>
            <span className="font-mono text-[11px] text-muted">{e.rows.length}</span>
            <span className="h-px flex-1 bg-line-2" aria-hidden="true" />
          </div>
          {e.groups.map((g) => (
            <div key={g.id} role="rowgroup" aria-label={g.label}>
              {e.id === 'npm' && (
                <div className="flex items-center gap-2.5 px-5 pb-2 pt-3">
                  <h3 className="text-[12px] font-semibold uppercase tracking-[0.06em] text-[#a9b5b0]">{g.label}</h3>
                  <span className="font-mono text-[11px] text-muted">{g.rows.length}</span>
                  <span className="h-px flex-1 bg-line" aria-hidden="true" />
                </div>
              )}
              {g.rows.map((r) => (
                <ToolRow key={r.tool.id} row={r} index={n++} />
              ))}
            </div>
          ))}
        </div>
      ))}
    </TableShell>
  );
}

export function TableSkeleton() {
  return (
    <TableShell>
      <div aria-hidden="true" className="py-2">
        {Array.from({ length: 8 }, (_, i) => (
          <div key={i} className={`${ROW_GRID} min-h-16 px-5 py-3`}>
            <div className="flex items-center gap-3.5">
              <div className="size-10 rounded-[11px] bg-raised motion-safe:animate-pulse" />
              <div className="space-y-2">
                <div className="h-3.5 w-28 rounded bg-raised motion-safe:animate-pulse" />
                <div className="h-3 w-40 rounded bg-raised/70 motion-safe:animate-pulse" />
              </div>
            </div>
            <div className="h-5 w-20 rounded-md bg-raised motion-safe:animate-pulse" />
            <div className="h-4 w-16 rounded bg-raised motion-safe:animate-pulse" />
            <div className="h-6 w-28 rounded-full bg-raised motion-safe:animate-pulse" />
          </div>
        ))}
      </div>
    </TableShell>
  );
}
