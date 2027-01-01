import { motion, useReducedMotion } from 'motion/react';
import ToolLogo from '../../components/ToolLogo';
import { ECOSYSTEM, SOURCE_LABEL, type Row, type RowStatus } from './model';
import { APP_NAME } from '../../brand';

export const ROW_GRID = 'grid grid-cols-[minmax(0,2.5fr)_130px_170px_minmax(0,1.4fr)] items-center gap-4';

const PILL: Record<RowStatus, { label: string; cls: string; dot: string }> = {
  installed: { label: 'Installed', cls: 'text-accent bg-accent/10 border-accent/30', dot: 'bg-accent' },
  update: { label: 'Update available', cls: 'text-update bg-update/10 border-update/30', dot: 'bg-update' },
  outside: { label: `Outside ${APP_NAME}`, cls: 'text-outside bg-outside/10 border-outside/30', dot: 'bg-outside' },
  none: { label: 'Not installed', cls: 'text-[#9aa6a1] bg-[#9aa6a1]/10 border-[#9aa6a1]/25', dot: 'bg-[#9aa6a1]' },
};

export default function ToolRow({ row, index }: { row: Row; index: number }) {
  const reduce = useReducedMotion();
  const { tool, status, latest, notes } = row;
  const pill = PILL[status];
  // Non-npm tools are owned by their own manager, so the chip names it ('cargo install').
  const sourceLabel =
    tool.ecosystem !== 'npm' ? ECOSYSTEM[tool.ecosystem].installWith : tool.source && SOURCE_LABEL[tool.source];
  const showPkg = tool.package !== null && tool.package !== tool.name.toLowerCase();

  return (
    <motion.div
      role="row"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      transition={{ duration: 0.18, delay: reduce ? 0 : Math.min(index * 0.02, 0.3) }}
      className={`${ROW_GRID} min-h-16 px-5 py-3 transition-colors hover:bg-raised/60`}
    >
      <div className="flex min-w-0 items-center gap-3.5" role="cell">
        <ToolLogo id={tool.id} inCatalog={tool.inCatalog} />
        <div className="min-w-0">
          <div className="flex flex-wrap items-baseline gap-x-2">
            <span className="text-[14px] font-medium">{tool.name}</span>
            {showPkg && <span className="font-mono text-[12px] text-muted">{tool.package}</span>}
          </div>
          {tool.kind === 'bundled' && <div className="mt-0.5 text-[12px] leading-snug text-muted">Ships with Node</div>}
          {notes.map((n) => (
            <div key={n} className="mt-0.5 break-words text-[12px] leading-snug text-muted">
              {n}
            </div>
          ))}
        </div>
      </div>

      <div role="cell">
        {sourceLabel ? (
          <span className="whitespace-nowrap rounded-md border border-[#232c29] bg-raised px-[7px] py-[3px] font-mono text-[11px] text-[#a9b5b0]">
            {sourceLabel}
          </span>
        ) : (
          <span className="text-[#5f6b67]">{'—'}</span>
        )}
      </div>

      <div role="cell" className="flex items-center gap-1.5 whitespace-nowrap font-mono text-[13px]">
        {tool.version ? (
          <span title={tool.path ?? undefined}>{tool.version}</span>
        ) : (
          <span className="text-[#5f6b67]">{'—'}</span>
        )}
        {latest && (
          <>
            <span className="text-muted" aria-hidden="true">
              {'→'}
            </span>
            <span className="text-update">
              <span className="sr-only">update to </span>
              {latest}
            </span>
          </>
        )}
      </div>

      <div role="cell">
        <span
          className={`inline-flex h-[26px] items-center gap-[7px] whitespace-nowrap rounded-full border px-2.5 text-[12px] font-medium ${pill.cls}`}
        >
          <span className={`size-1.5 rounded-full ${pill.dot}`} aria-hidden="true" />
          {pill.label}
        </span>
      </div>
    </motion.div>
  );
}
