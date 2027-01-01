import { useId, useMemo, useRef, useState } from 'react';
import type { Issue, Toolchain, ToolchainId, ToolchainsReport } from '../api/toolchains';
import { Bone, ErrorPanel, NoToolchains } from '../components/ScanStates';
import ToolchainLogo, { ToolchainGlyph } from '../components/ToolchainLogo';
import { TONE_BG, TONE_TEXT } from '../components/tone';
import { useToolchains } from '../state/toolchains';
import {
  SEVERITY_LABEL,
  activeVersionText,
  attentionIssues,
  canInstall,
  homeOrder,
  installedCount,
  lifecycleSummary,
  loadDismissedIssues,
  loadDismissedNeeded,
  neededNotes,
  neededText,
  pinTitle,
  managementLabel,
  managementTone,
  type NeededNote,
  presentToolchains,
  projectRows,
  saveDismissedIssues,
  saveDismissedNeeded,
  sourceLine,
} from './toolchains/model';
import { APP_NAME } from '../brand';
import Alerts from './home/Alerts';
import Browse from './home/Browse';
import { useConflict } from './home/useConflict';

const SEVERITY_DOT = { error: 'bg-danger', warn: 'bg-update', info: 'bg-outside' } as const;

export default function Home({
  onOpenToolchain,
  onOpenDoctor,
  onFix = () => {},
  browse = false,
  now,
}: {
  onOpenToolchain: (id: ToolchainId) => void;
  onOpenDoctor?: () => void;
  /** Opens the window that moves the Node.js from outside into the app. */
  onFix?: () => void;
  /** Opens on Browse; a toolchain's id also opens how to install it. */
  browse?: boolean | ToolchainId;
  /** "Today" in UTC ms; defaults to the current time. Tests pin it. */
  now?: number;
}) {
  const { state, scanning, rescan } = useToolchains();
  const [tab, setTab] = useState<Tab>(browse ? 'browse' : 'installed');
  const [row, setRow] = useState(typeof browse === 'string' ? browse : null);
  const tabs = useRef<Record<Tab, HTMLButtonElement | null>>({ installed: null, browse: null });
  const panelId = useId();
  /** Focus goes along, since what was pressed may be gone. */
  const open = (next: Tab, toolchain: ToolchainId | null = null) => {
    setTab(next);
    setRow(toolchain);
    tabs.current[next]?.focus();
  };
  // eslint-disable-next-line react-hooks/purity -- `now` is injected by tests; the app reads the clock at render on purpose
  const today = now ?? Date.now();

  return (
    <div className="flex flex-col gap-7">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div className="min-w-0">
          <p className="font-mono text-[12px] uppercase tracking-[0.08em] text-muted">Home</p>
          <h1 className="mt-2 text-[30px] font-semibold leading-tight tracking-tight">Your tools</h1>
        </div>
        <RescanButton scanning={scanning} onClick={rescan} />
      </div>

      <Alerts onFix={onFix} />

      {state.status === 'error' ? (
        <ErrorPanel title="Couldn't scan your toolchains" message={state.message} onRetry={rescan} />
      ) : (
        <>
          <div role="tablist" aria-label="Your tools" className="flex gap-1">
            {TABS.map(({ id, label }) => (
              <button
                key={id}
                ref={(el) => void (tabs.current[id] = el)}
                type="button"
                role="tab"
                id={`${panelId}-${id}`}
                aria-selected={tab === id}
                aria-controls={panelId}
                tabIndex={tab === id ? 0 : -1}
                onClick={() => open(id)}
                onKeyDown={(e) => {
                  if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
                  e.preventDefault();
                  open(id === 'installed' ? 'browse' : 'installed'); // there are two, so both arrows lead to the other
                }}
                className={`h-9 rounded-control px-4 text-[14px] font-medium transition-colors ${
                  tab === id ? 'bg-selected text-fg' : 'text-muted hover:text-fg'
                }`}
              >
                {label}
              </button>
            ))}
          </div>
          <div role="tabpanel" id={panelId} aria-labelledby={`${panelId}-${tab}`} className="flex flex-col gap-7">
            {state.status === 'loading' ? (
              <HomeSkeleton />
            ) : tab === 'browse' ? (
              <Browse toolchains={state.report.toolchains} initial={row} now={today} />
            ) : (
              <Installed
                report={state.report}
                now={today}
                onOpenToolchain={onOpenToolchain}
                onOpenDoctor={onOpenDoctor}
                onBrowse={(id) => open('browse', id)}
              />
            )}
          </div>
        </>
      )}
    </div>
  );
}

type Tab = 'installed' | 'browse';
const TABS: { id: Tab; label: string }[] = [
  { id: 'installed', label: 'Installed' },
  { id: 'browse', label: 'Browse' },
];

export function RescanButton({ scanning, onClick }: { scanning: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={scanning}
      aria-busy={scanning}
      className="inline-flex h-10 items-center gap-2 rounded-control border border-[#2a3430] bg-raised px-4 text-[14px] font-medium transition hover:brightness-125 disabled:cursor-default disabled:opacity-60 disabled:hover:brightness-100"
    >
      <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
        <path
          d="M20 12a8 8 0 1 1-2.34-5.66M20 4v5h-5"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.8"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
      Rescan
    </button>
  );
}

function HomeSkeleton() {
  return (
    <div role="status" aria-label="Scanning your toolchains" className="flex flex-col gap-7">
      <div aria-hidden="true" className="grid gap-3.5 [grid-template-columns:repeat(auto-fill,minmax(250px,1fr))]">
        {[0, 1, 2, 3].map((i) => (
          <Bone key={i} className="h-[190px] rounded-card" />
        ))}
      </div>
      <div aria-hidden="true" className="flex flex-wrap gap-6">
        <Bone className="h-48 min-w-[300px] flex-1 rounded-card" />
        <Bone className="h-48 min-w-[300px] flex-1 rounded-card" />
      </div>
    </div>
  );
}

function Installed({
  report,
  now,
  onOpenToolchain,
  onOpenDoctor,
  onBrowse,
}: {
  report: ToolchainsReport;
  now: number;
  onOpenToolchain: (id: ToolchainId) => void;
  onOpenDoctor?: () => void;
  onBrowse: (id?: ToolchainId) => void;
}) {
  const cards = useMemo(() => homeOrder(report.toolchains), [report]);
  if (presentToolchains(report.toolchains).length === 0) return <NoToolchains onBrowse={() => onBrowse()} />;
  return (
    <>
      <ul
        aria-label="Toolchains"
        className="m-0 grid list-none gap-3.5 p-0 [grid-template-columns:repeat(auto-fill,minmax(250px,1fr))]"
      >
        {cards.map((t) => (
          <li key={t.id} className="flex">
            <ToolchainCard toolchain={t} now={now} onOpen={() => onOpenToolchain(t.id)} />
          </li>
        ))}
      </ul>
      <div className="flex flex-wrap items-start gap-6">
        <NeedsAttention toolchains={report.toolchains} onOpenDoctor={onOpenDoctor} onBrowse={onBrowse} />
        <ProjectsPanel toolchains={report.toolchains} />
      </div>
    </>
  );
}

function ToolchainCard({ toolchain: t, now, onOpen }: { toolchain: Toolchain; now: number; onOpen: () => void }) {
  const life = lifecycleSummary(t, now);
  return (
    <button
      type="button"
      onClick={onOpen}
      className="flex min-h-[190px] w-full flex-col gap-3.5 rounded-[14px] border border-line-2 bg-[#0d1110] p-[18px] text-left transition-colors hover:border-[#2c3733] hover:bg-[#101513]"
    >
      <span className="flex items-center gap-3">
        <ToolchainLogo id={t.id} size={40} />
        <span className="min-w-0 flex-1">
          <span className="block text-[15px] font-semibold">{t.name}</span>
          <span className={`mt-0.5 block text-[12px] ${TONE_TEXT[managementTone(t.management)]}`}>
            {managementLabel(t)}
          </span>
        </span>
      </span>
      <span className="block">
        <span className="block font-mono text-[22px] font-medium tracking-tight">{activeVersionText(t)}</span>
        <span className="mt-1 block text-[12px] text-muted">{sourceLine(t)}</span>
      </span>
      <span className="mt-auto block">
        <span aria-hidden="true" className="block h-1.5 overflow-hidden rounded-[3px] bg-line">
          <span
            data-testid="life-bar"
            className={`block h-1.5 rounded-[3px] ${TONE_BG[life.tone]}`}
            style={{ width: `${Math.round(life.fraction * 100)}%` }}
          />
        </span>
        <span className="mt-2 flex justify-between gap-2 text-[12px] text-[#9eaba6]">
          <span>{life.label}</span>
          <span className="font-mono">{installedCount(t)}</span>
        </span>
      </span>
    </button>
  );
}

function NeedsAttention({
  toolchains,
  onOpenDoctor,
  onBrowse,
}: {
  toolchains: Toolchain[];
  onOpenDoctor?: () => void;
  onBrowse: (id: ToolchainId) => void;
}) {
  const [dismissed, setDismissed] = useState<Set<string>>(loadDismissedIssues);
  const conflict = useConflict() !== null; // the alert above says it already, or was dismissed
  const all = useMemo(
    () => attentionIssues(toolchains).filter((i) => !(conflict && i.id === 'node.shadows-rigg')),
    [toolchains, conflict],
  );
  const shown = all.filter((i) => !dismissed.has(i.id));

  const [dismissedNeeded, setDismissedNeeded] = useState<Set<string>>(loadDismissedNeeded);
  const allNeeded = useMemo(() => neededNotes(toolchains), [toolchains]);
  const shownNeeded = allNeeded.filter((n) => !dismissedNeeded.has(n.key));
  const hidden = all.length - shown.length + allNeeded.length - shownNeeded.length;

  const update = (next: Set<string>) => {
    setDismissed(next);
    saveDismissedIssues(next);
  };
  const dismiss = (i: Issue) => update(new Set(dismissed).add(i.id));
  const dismissNeeded = (n: NeededNote) => {
    const next = new Set(dismissedNeeded).add(n.key);
    setDismissedNeeded(next);
    saveDismissedNeeded(next);
  };
  const restore = () => {
    update(new Set([...dismissed].filter((id) => !all.some((i) => i.id === id))));
    const nextNeeded = new Set([...dismissedNeeded].filter((k) => !allNeeded.some((n) => n.key === k)));
    setDismissedNeeded(nextNeeded);
    saveDismissedNeeded(nextNeeded);
  };

  return (
    <section
      aria-label="Needs attention"
      className="min-w-0 flex-[1_1_460px] rounded-card border border-line-2 bg-[#0d1110]"
    >
      <div className="flex items-center justify-between gap-3 border-b border-line-2 px-5 py-4">
        <h2 className="text-[15px] font-semibold">Needs attention</h2>
        <div className="flex items-center gap-4">
          {hidden > 0 && (
            <button
              type="button"
              onClick={restore}
              className="rounded text-[13px] font-medium text-muted underline-offset-2 hover:text-fg hover:underline"
            >
              Show {hidden} dismissed
            </button>
          )}
          {onOpenDoctor && (
            <button
              type="button"
              onClick={onOpenDoctor}
              className="rounded text-[13px] font-medium text-accent underline-offset-2 hover:underline"
            >
              Open Doctor
            </button>
          )}
        </div>
      </div>
      {shownNeeded.length > 0 && (
        <div
          role="group"
          aria-label="Needed by your projects"
          className="border-b border-[#121816] bg-update/[0.05] px-5 py-3.5"
        >
          <p className="font-mono text-[11px] uppercase tracking-[0.08em] text-update">Needed by your projects</p>
          {shownNeeded.map((n) => (
            <div key={n.key} className="mt-2 flex items-center gap-3.5">
              <p className="min-w-0 flex-1 text-[13px] leading-snug text-[#c9d3cf]">{neededText(n)}</p>
              <button
                type="button"
                onClick={() => onBrowse(n.toolchain.id)}
                className="h-[34px] whitespace-nowrap rounded-[9px] border border-[#3a4642] bg-[#141a18] px-3 text-[13px] font-semibold transition hover:brightness-125"
              >
                {canInstall(n.toolchain.id) ? 'Install' : 'How to install'} {n.toolchain.name}
              </button>
              <button
                type="button"
                onClick={() => dismissNeeded(n)}
                aria-label={`Dismiss: ${n.toolchain.name} needed by ${n.projectPath}`}
                className="h-[34px] whitespace-nowrap rounded-[9px] border border-[#3a4642] bg-[#141a18] px-3 text-[13px] font-semibold transition hover:brightness-125"
              >
                Dismiss
              </button>
            </div>
          ))}
        </div>
      )}
      {shown.length === 0 ? (
        shownNeeded.length === 0 && (
          <p className="px-5 py-6 text-[13px] text-muted">Nothing needs attention right now.</p>
        )
      ) : (
        <ul className="m-0 list-none p-0">
          {shown.map((i) => (
            <li key={i.id} className="flex items-start gap-3.5 border-b border-[#121816] px-5 py-3.5 last:border-b-0">
              <span aria-hidden="true" className={`mt-1.5 size-2 shrink-0 rounded-full ${SEVERITY_DOT[i.severity]}`} />
              <div className="min-w-0 flex-1">
                <p className="text-[14px] font-medium">
                  <span className="sr-only">{SEVERITY_LABEL[i.severity]}: </span>
                  {i.title}
                </p>
                <p className="mt-0.5 text-[12px] leading-snug text-muted">{i.detail}</p>
                {i.fix && <p className="mt-1.5 font-mono text-[12px] text-[#a9b5b0]">{i.fix}</p>}
              </div>
              <button
                type="button"
                onClick={() => dismiss(i)}
                aria-label={`Dismiss: ${i.title}`}
                className="h-[34px] whitespace-nowrap rounded-[9px] border border-[#3a4642] bg-[#141a18] px-3 text-[13px] font-semibold transition hover:brightness-125"
              >
                Dismiss
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function ProjectsPanel({ toolchains }: { toolchains: Toolchain[] }) {
  const rows = useMemo(() => projectRows(toolchains), [toolchains]);
  return (
    <section aria-label="Projects" className="min-w-0 flex-[1_1_380px] rounded-card border border-line-2 bg-[#0d1110]">
      <div className="flex items-center justify-between gap-3 border-b border-line-2 px-5 py-4">
        <h2 className="text-[15px] font-semibold">Projects</h2>
        <span className="font-mono text-[12px] text-muted">
          {rows.length === 1 ? '1 project' : `${rows.length} projects`}
        </span>
      </div>
      {rows.length === 0 ? (
        <p className="px-5 py-6 text-[13px] text-muted">
          No project pins yet. Folders with .nvmrc, global.json or .python-version will list here once {APP_NAME} scans
          projects.
        </p>
      ) : (
        <ul className="m-0 list-none p-0">
          {rows.map((p) => (
            <li key={p.path} className="border-b border-[#121816] px-5 py-3.5 last:border-b-0">
              <p className="font-mono text-[13px] font-medium">{p.path}</p>
              <ul className="m-0 mt-2 flex list-none flex-wrap gap-1.5 p-0">
                {p.pins.map(({ toolchain, pin, status }) => (
                  <li
                    key={`${toolchain.id}:${pin.file}`}
                    title={pinTitle(toolchain, pin, status)}
                    className={`inline-flex h-6 items-center gap-1.5 rounded-[7px] border px-2 font-mono text-[11px] ${
                      status === 'ok'
                        ? 'border-[#232c29] bg-raised text-[#c9d3cf]'
                        : 'border-update/30 bg-update/[0.08] text-update'
                    }`}
                  >
                    <ToolchainGlyph id={toolchain.id} size={12} />
                    <span className="sr-only">{toolchain.name}: </span>
                    {pin.spec} · {pin.file}
                    {status === 'missing' && toolchain.management === 'absent' ? (
                      <span> · not installed</span>
                    ) : (
                      status !== 'ok' && (
                        <span className="sr-only"> ({status === 'missing' ? 'not installed' : 'end of life'})</span>
                      )
                    )}
                  </li>
                ))}
              </ul>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
