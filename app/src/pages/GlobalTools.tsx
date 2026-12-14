import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { checkGlobalUpdates, scanGlobalTools, type GlobalToolsReport, type PackageUpdate } from '../api/globalTools';
import { useJobs } from '../state/jobs';
import { useToolchains } from '../state/toolchains';
import AddToolDrawer from './globalTools/AddToolDrawer';
import {
  SOURCE_LABEL,
  deriveRows,
  filterCounts,
  groupByEcosystem,
  installedWith,
  mainList,
  type FilterId,
  type Row,
} from './globalTools/model';
import NeededNote from './globalTools/NeededNote';
import NpmSection from './globalTools/NpmSection';
import { defaultInstallVersion } from './globalTools/npmGlobals';
import {
  defaultSuggestions,
  loadDismissed,
  saveDismissed,
  suggestionKey,
  type Suggestion,
} from './globalTools/suggestions';
import { TableSkeleton, ToolsTable } from './globalTools/ToolsTable';

type Scan = { state: 'loading' } | { state: 'error'; message: string } | { state: 'ready'; report: GlobalToolsReport };
type Check = 'idle' | 'checking' | 'done' | 'failed';

const FILTERS: { id: FilterId; label: string }[] = [
  { id: 'all', label: 'All installed' },
  { id: 'updates', label: 'Updates' },
];

const initialSuggestions = defaultSuggestions();

const hasNpmTools = (rows: Row[]) => rows.some((r) => r.status !== 'none' && r.tool.ecosystem === 'npm');

export default function GlobalTools({
  onOpenDoctor,
  suggestions = initialSuggestions,
}: {
  onOpenDoctor?: () => void;
  /** Tools the user's projects need but the PC lacks. Comes from the Projects scan (M3); none until then. */
  suggestions?: Suggestion[];
}) {
  const [scan, setScan] = useState<Scan>({ state: 'loading' });
  const [updates, setUpdates] = useState<PackageUpdate[] | null>(null);
  const [check, setCheck] = useState<Check>('idle');
  const [filter, setFilter] = useState<FilterId>('all');
  const [query, setQuery] = useState('');
  const [adding, setAdding] = useState(false);
  const [dismissed, setDismissed] = useState<Set<string>>(loadDismissed);
  const runId = useRef(0);
  const { nodeEpoch } = useJobs();
  const epoch = useRef(nodeEpoch);

  /** `keep`: refresh in place (after a job) so open forms and progress are not replaced by the skeleton. */
  const load = useCallback(async (keep = false) => {
    const id = ++runId.current;
    setScan((s) => (keep && s.state === 'ready' ? s : { state: 'loading' }));
    setUpdates(null);
    setCheck('idle');
    let report: GlobalToolsReport;
    try {
      report = await scanGlobalTools();
      if (id !== runId.current) return;
      setScan({ state: 'ready', report });
    } catch (e) {
      if (id !== runId.current) return;
      setScan({ state: 'error', message: e instanceof Error ? e.message : String(e) });
      return;
    }
    // The updates check is npm-only (`npm outdated -g`): skip it when the user has no npm tools.
    if (!hasNpmTools(deriveRows(report, null))) return;
    // Slow (hits the registry): fire after the scan and never block the page on it.
    setCheck('checking');
    try {
      const r = await checkGlobalUpdates();
      if (id !== runId.current) return;
      setUpdates(r.updates);
      setCheck('done');
    } catch {
      if (id !== runId.current) return;
      setCheck('failed');
    }
  }, []);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- loads data on mount; stale runs are dropped through runId
    void load();
    return () => {
      // eslint-disable-next-line react-hooks/exhaustive-deps -- runId is a run counter, not a DOM ref: bumping it at cleanup drops results that arrive late
      runId.current++; // drop results that arrive after unmount
    };
  }, [load]);

  // A job changed Node (install, uninstall, default): rescan so the Node row is current.
  useEffect(() => {
    if (nodeEpoch === epoch.current) return;
    epoch.current = nodeEpoch;
    void load(true);
  }, [nodeEpoch, load]);

  const report = scan.state === 'ready' ? scan.report : null;
  const rows = useMemo(() => (report ? deriveRows(report, updates) : []), [report, updates]);
  const q = query.trim().toLowerCase();
  const visible = useMemo(() => mainList(rows, q, filter), [rows, q, filter]);
  const counts = useMemo(() => filterCounts(rows, q), [rows, q]);
  const hasInstalled = rows.some((r) => r.status !== 'none');
  const npmPresent = hasNpmTools(rows);
  const installedWithText = installedWith(groupByEcosystem(rows.filter((r) => r.status !== 'none')));

  // Relevance only: a tool the user already has, or a note they dismissed, is not shown.
  const needed = useMemo(() => {
    const have = new Set(rows.filter((r) => r.status !== 'none').map((r) => r.tool.id));
    return suggestions.filter((s) => !have.has(s.toolId) && !dismissed.has(suggestionKey(s)));
  }, [suggestions, rows, dismissed]);
  const dismiss = (s: Suggestion) => {
    const next = new Set(dismissed).add(suggestionKey(s));
    setDismissed(next);
    saveDismissed(next);
  };

  // The Node on PATH when it is rigg's; else what the toolchains scan says runs, when that is rigg's.
  const toolchains = useToolchains().state;
  const toolchainNode =
    toolchains.status === 'ready' ? toolchains.report.toolchains.find((t) => t.id === 'node') : undefined;
  const riggActive =
    report?.node?.source === 'rigg'
      ? report.node.version
      : toolchainNode?.active?.source === 'rigg'
        ? toolchainNode.active.version
        : null;
  // The rigg Node version npm installs go into: the same one the npm section starts on.
  const installNode = report
    ? defaultInstallVersion(report.nodeGlobals, riggActive, toolchainNode?.configuredDefault ?? null)
    : null;
  const catalog = useMemo(() => new Map(rows.map((r) => [r.tool.id, r.tool])), [rows]);
  const shadowedTools = rows.filter((r) => r.tool.shadowed.length > 0).map((r) => r.tool);

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div className="min-w-0">
          <p className="font-mono text-[12px] uppercase tracking-[0.08em] text-muted">Global tools</p>
          <h1 className="mt-2 text-[30px] font-semibold leading-tight tracking-tight">What&apos;s on your PATH</h1>
          <p className="mt-2 max-w-[640px] leading-relaxed text-[#94a29c]">
            Every command-line tool you have globally{installedWithText && `, installed with ${installedWithText}`}.
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <AddToolButton onClick={() => setAdding(true)} disabled={!report} />
          <button
            type="button"
            onClick={() => void load()}
            disabled={scan.state === 'loading'}
            className="inline-flex h-10 items-center gap-2 rounded-control border border-[#2a3430] bg-raised px-4 text-[14px] font-medium transition hover:brightness-125 disabled:cursor-default disabled:opacity-60 disabled:hover:brightness-100"
          >
            <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
              <path
                d="M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.8"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
            Rescan
          </button>
        </div>
      </div>

      {scan.state === 'error' ? (
        <div
          role="alert"
          className="flex flex-wrap items-center gap-4 rounded-card border border-[#ff7a7a]/30 bg-[#ff7a7a]/5 px-5 py-4"
        >
          <div className="min-w-0 flex-1">
            <p className="font-medium text-[#ffb4b4]">Couldn&apos;t scan your tools</p>
            <p className="mt-1 break-words text-[13px] text-muted">{scan.message}</p>
          </div>
          <button
            type="button"
            onClick={() => void load()}
            className="h-9 rounded-[9px] border border-[#3a4642] bg-[#141a18] px-4 text-[13px] font-semibold transition hover:brightness-125"
          >
            Retry
          </button>
        </div>
      ) : (
        <>
          {(!report || npmPresent) && (
            <section
              aria-label="Environment"
              className="flex flex-col gap-2.5 rounded-card border border-line-2 bg-surface p-4"
            >
              {report ? (
                <>
                  <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-[13px]">
                    <span className="w-28 text-muted">Active Node</span>
                    {report.node ? (
                      <>
                        <span className="font-mono text-[14px] font-medium">v{report.node.version}</span>
                        <span className="text-[#a9b5b0]">{SOURCE_LABEL[report.node.source]}</span>
                        <span className="min-w-0 break-all font-mono text-[12px] text-muted">{report.node.path}</span>
                      </>
                    ) : (
                      <span className="text-muted">No Node found on PATH</span>
                    )}
                  </div>
                  <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-[13px]">
                    <span className="w-28 text-muted">npm global prefix</span>
                    {report.npmPrefix ? (
                      <span className="min-w-0 break-all font-mono text-[12px]">{report.npmPrefix}</span>
                    ) : (
                      <span className="text-muted">Unknown</span>
                    )}
                  </div>
                  <p className="flex items-start gap-2.5 border-t border-line pt-2.5 text-[12px] leading-relaxed text-muted">
                    <svg
                      width="14"
                      height="14"
                      viewBox="0 0 24 24"
                      aria-hidden="true"
                      className="mt-0.5 shrink-0 text-info"
                    >
                      <circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeWidth="1.7" />
                      <path
                        d="M12 11v5M12 8v.01"
                        fill="none"
                        stroke="currentColor"
                        strokeWidth="2"
                        strokeLinecap="round"
                      />
                    </svg>
                    npm -g packages live inside each Node version, so switching versions changes which ones you have.
                    Standalone tools like pnpm are shared by every version.
                  </p>
                </>
              ) : (
                <div aria-hidden="true" className="space-y-2.5">
                  <div className="h-4 w-80 rounded bg-raised motion-safe:animate-pulse" />
                  <div className="h-4 w-96 max-w-full rounded bg-raised motion-safe:animate-pulse" />
                </div>
              )}
            </section>
          )}

          {shadowedTools.length > 0 && (
            <div
              role="status"
              className="flex items-center gap-3.5 rounded-xl border border-outside/25 bg-outside/[0.06] px-4 py-3"
            >
              <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true" className="shrink-0 text-outside">
                <path
                  d="M12 3 2.5 20h19L12 3Z"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.7"
                  strokeLinejoin="round"
                />
                <path d="M12 10v4M12 17v.01" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
              </svg>
              <p className="min-w-0 flex-1 text-[13px] leading-relaxed text-[#d6ccf5]">
                {shadowedTools.map((t, i) => (
                  <span key={t.id}>
                    {i > 0 && ', '}
                    <strong className="font-semibold text-[#e9e1ff]">{t.bin}</strong>
                  </span>
                ))}{' '}
                {shadowedTools.length === 1 ? 'has' : 'have'} more than one copy on your PATH. The extra copies may
                shadow each other, so the one that runs depends on PATH order.
              </p>
              {onOpenDoctor && (
                <button
                  type="button"
                  onClick={onOpenDoctor}
                  className="whitespace-nowrap rounded text-[13px] font-medium text-outside underline-offset-2 hover:underline"
                >
                  Open Doctor
                </button>
              )}
            </div>
          )}

          {needed.length > 0 && report && (
            <NeededNote items={needed} tools={catalog} installNode={installNode} onDismiss={dismiss} />
          )}

          {report && report.nodeGlobals.length > 0 && (
            <NpmSection
              nodeGlobals={report.nodeGlobals}
              sharedGlobals={report.sharedGlobals}
              activeVersion={riggActive}
              riggDefault={toolchainNode?.configuredDefault ?? null}
            />
          )}

          {!(report && !hasInstalled) && (
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div role="group" aria-label="Filter" className="flex flex-wrap gap-1">
                {FILTERS.map((f) => {
                  const active = filter === f.id;
                  return (
                    <button
                      key={f.id}
                      type="button"
                      aria-pressed={active}
                      onClick={() => setFilter(f.id)}
                      disabled={!report}
                      className={`inline-flex h-9 items-center gap-2 rounded-[9px] border px-3 text-[13px] font-medium transition-colors ${
                        active
                          ? 'border-[#2c3733] bg-[#18201d] text-[#f1f5f3]'
                          : 'border-transparent text-[#a9b5b0] hover:text-fg'
                      }`}
                    >
                      {f.label}
                      <span
                        className={`rounded-md px-1.5 py-px font-mono text-[11px] ${
                          active ? 'bg-accent/15 text-accent' : 'bg-[#151b19] text-muted'
                        }`}
                      >
                        {report ? counts[f.id] : '-'}
                      </span>
                    </button>
                  );
                })}
              </div>
              <label className="flex h-10 min-w-50 flex-[0_1_300px] items-center gap-2 rounded-control border border-line-3 bg-surface px-3 text-muted has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-accent">
                <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
                  <circle cx="11" cy="11" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.8" />
                  <path d="m16 16 4 4" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
                </svg>
                <input
                  type="search"
                  aria-label="Search tools"
                  placeholder="Search by name, package or command"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  className="h-full min-w-0 flex-1 border-0 bg-transparent text-[14px] text-fg outline-none placeholder:text-muted focus-visible:outline-none"
                />
              </label>
            </div>
          )}

          <p
            aria-live="polite"
            className={`-mt-3 min-h-4 text-[12px] ${check === 'failed' ? 'text-update' : 'text-muted'}`}
          >
            {check === 'checking' && 'Checking for updates…'}
            {check === 'failed' && "Couldn't check for updates. The list below is still accurate for what's installed."}
          </p>

          {report && !hasInstalled ? (
            <section
              aria-label="Nothing installed"
              className="flex flex-col items-center gap-4 rounded-card border border-line-2 bg-[#0d1110] px-6 py-16 text-center"
            >
              <h2 className="text-[18px] font-semibold tracking-tight">No global tools found on this PC</h2>
              <p className="max-w-[420px] text-[13px] leading-relaxed text-muted">
                Tools you install will show up here. You can add one whenever you like.
              </p>
              <AddToolButton onClick={() => setAdding(true)} />
            </section>
          ) : scan.state === 'loading' ? (
            <div role="status" aria-label="Scanning your tools">
              <TableSkeleton />
            </div>
          ) : (
            <ToolsTable rows={visible} all={rows} />
          )}

          {npmPresent && (
            <p className="m-0 text-[12px] leading-relaxed text-muted">
              Extra npm globals found on your PATH that rigg doesn&apos;t know are listed under Dev utilities.
            </p>
          )}
        </>
      )}
      {adding && report && <AddToolDrawer rows={rows} installNode={installNode} onClose={() => setAdding(false)} />}
    </div>
  );
}

function AddToolButton({ onClick, disabled = false }: { onClick: () => void; disabled?: boolean }) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      aria-label="Add a tool"
      className="inline-flex h-10 items-center gap-2 rounded-control border border-[#2a3430] bg-transparent px-4 text-[14px] font-medium text-[#a9b5b0] transition hover:text-fg disabled:cursor-default disabled:opacity-60 disabled:hover:text-[#a9b5b0]"
    >
      <span aria-hidden="true">+</span>
      Add a tool
    </button>
  );
}
