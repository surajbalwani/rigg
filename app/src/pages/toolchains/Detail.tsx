import { useCallback, useState } from 'react';
import type { InstalledVersion, Toolchain } from '../../api/toolchains';
import AdoptDialog from '../../components/AdoptDialog';
import InstallDialog from '../../components/InstallDialog';
import JobProgress from '../../components/JobProgress';
import { BUTTON } from '../../components/Modal';
import ToolchainLogo from '../../components/ToolchainLogo';
import { TONE_TEXT } from '../../components/tone';
import ActionButton from '../../components/ActionButton';
import { useJobs } from '../../state/jobs';
import { useSetup } from '../../state/setup';
import { isActive, type JobView } from '../../state/jobsReducer';
import { inactiveReason } from '../setup/model';
import { canAct, isRiggDefault, moveSuggestion } from './actions';
import { adoptSourceDir, copiedIntoRigg, shadowAdopted, shadowFor } from './adopt';
import UninstallDialog from './UninstallDialog';
import {
  SOURCE_LABEL,
  activeVersionText,
  managementTone,
  notYet,
  phaseLabel,
  pinStatus,
  showKind,
  type Tone,
} from './model';
import LifecycleTimeline, { phaseDisplayTone } from './LifecycleTimeline';
import { formatDate, parseDate } from './timeline';
import { APP_NAME } from '../../brand';

/** The right side of the Toolchains page: one template for every toolchain. */
export default function Detail({ toolchain: t, today }: { toolchain: Toolchain; today: number }) {
  const [installing, setInstalling] = useState(false);
  const [removing, setRemoving] = useState<InstalledVersion | null>(null);
  const [adopting, setAdopting] = useState<InstalledVersion | null>(null);
  const closeAdopt = useCallback(() => setAdopting(null), []);
  return (
    <section aria-label={t.name} className="flex min-w-0 flex-[999_1_640px] flex-col gap-5">
      <Header toolchain={t} onInstall={() => setInstalling(true)} />
      <Banner toolchain={t} />
      <RunningInstalls toolchain={t} />
      <LifecycleTimeline toolchain={t} today={today} />
      <div className="flex flex-wrap items-start gap-5">
        <InstalledList toolchain={t} today={today} onRemove={setRemoving} onAdopt={setAdopting} />
        <UsedBy toolchain={t} />
      </div>
      {installing && <InstallDialog toolchain={t} today={today} onClose={() => setInstalling(false)} />}
      {adopting && <AdoptDialog toolchain={t} version={adopting} onClose={closeAdopt} />}
      {removing && <UninstallDialog toolchain={t} version={removing} onClose={() => setRemoving(null)} />}
    </section>
  );
}

function DisabledButton({ label, title, small = false }: { label: string; title: string; small?: boolean }) {
  return (
    <button
      type="button"
      aria-disabled="true"
      title={title}
      onClick={(e) => e.preventDefault()}
      className={`cursor-not-allowed whitespace-nowrap border border-[#3a4642] bg-[#141a18] font-semibold opacity-50 ${
        small ? 'h-[34px] rounded-[9px] px-3 text-[13px]' : 'h-10 rounded-control px-4 text-[14px]'
      }`}
    >
      {label}
    </button>
  );
}

function Header({ toolchain: t, onInstall }: { toolchain: Toolchain; onInstall: () => void }) {
  const a = t.active;
  const { jobs, start } = useJobs();
  const ltsRunning = jobs.some(
    (j) => isActive(j) && j.watch === null && j.request?.kind === 'install' && j.request.spec === 'lts/*',
  );
  return (
    <div className="flex flex-wrap items-center justify-between gap-4">
      <div className="flex min-w-0 items-center gap-4">
        <ToolchainLogo id={t.id} size={52} />
        <div className="min-w-0">
          <h1 className="text-[28px] font-semibold leading-tight tracking-tight">{t.name}</h1>
          <p className="mt-1 text-[13px] text-[#94a29c]">
            {a ? (
              <>
                Active: <span className="font-mono text-fg">{activeVersionText(t)}</span> · {SOURCE_LABEL[a.source]}
              </>
            ) : (
              'No active version in the scanned folder'
            )}
          </p>
        </div>
      </div>
      <div className="flex flex-wrap gap-2">
        {canAct(t) ? (
          <>
            <ActionButton
              disabled={ltsRunning}
              onClick={() => void start({ kind: 'install', toolchain: 'node', spec: 'lts/*' })}
              className={`${BUTTON} h-10 rounded-control text-[14px] font-semibold`}
            >
              {ltsRunning ? 'Installing…' : 'Install latest LTS'}
            </ActionButton>
            <ActionButton onClick={onInstall} className={`${BUTTON} h-10 rounded-control text-[14px] font-semibold`}>
              Install version
            </ActionButton>
          </>
        ) : (
          t.management === 'managed' && <DisabledButton label="Install version" title={notYet(t.name)} />
        )}
        {t.management === 'delegated' && t.manager && (
          <DisabledButton label={`Run ${t.manager} update`} title={`Run it from a terminal: ${t.manager} update`} />
        )}
      </div>
    </div>
  );
}

function Banner({ toolchain: t }: { toolchain: Toolchain }) {
  if (t.management !== 'detected' && t.management !== 'delegated') return null;
  const delegated = t.management === 'delegated';
  const manager = t.manager ?? 'another tool';
  return (
    <div
      role="note"
      data-tone={managementTone(t.management)}
      className={`flex items-start gap-3 rounded-xl border px-4 py-3.5 ${
        delegated
          ? 'border-info/25 bg-info/[0.06] text-[#cfe3ff]'
          : 'border-outside/25 bg-outside/[0.06] text-[#e2d8ff]'
      }`}
    >
      <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true" className="mt-px shrink-0">
        <circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeWidth="1.7" />
        <path d="M12 11v5M12 8v.01" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
      </svg>
      <p className="text-[13px] leading-relaxed">
        {delegated
          ? `${manager} manages ${t.name}, and ${APP_NAME} keeps it that way. ${APP_NAME} shows your installs and the projects that pin one; updates still go through ${manager}.`
          : `${APP_NAME} found these ${t.name} installs but doesn't manage ${t.name} yet. For now it shows what's installed and flags versions that no longer get security fixes.`}
      </p>
    </div>
  );
}

const PILL: Record<Tone, string> = {
  accent: 'border-accent/30 bg-accent/10 text-accent',
  info: 'border-info/30 bg-info/10 text-info',
  warn: 'border-update/30 bg-update/10 text-update',
  danger: 'border-danger/30 bg-danger/10 text-danger',
  muted: 'border-[#9aa6a1]/30 bg-[#9aa6a1]/10 text-[#9aa6a1]',
};

/** The label of the one action a row offers, or null. All are disabled for now. */
export function rowAction(t: Toolchain, v: InstalledVersion): string | null {
  if (t.management === 'managed') return v.source !== 'rigg' ? 'Adopt' : v.isDefault ? null : 'Uninstall';
  if (t.management === 'detected' && v.phase === 'eol') return 'How to remove';
  return null;
}

function sourceDetail(t: Toolchain, v: InstalledVersion): string {
  const parts = [SOURCE_LABEL[v.source], v.path];
  if (t.management === 'managed' && v.source !== 'rigg') parts.push(`outside ${APP_NAME}`);
  if (v.phase === 'eol' && v.eolDate) {
    const d = parseDate(v.eolDate);
    if (!Number.isNaN(d)) parts.push(`end of life since ${formatDate(d)}`);
  }
  return parts.join(' · ');
}

/** Installs started with one click (not from the dialog) show their progress here until they finish. */
function RunningInstalls({ toolchain: t }: { toolchain: Toolchain }) {
  const { jobs, cancel } = useJobs();
  const running = jobs.filter(
    (j) => isActive(j) && j.watch === null && j.request?.kind === 'install' && j.request.toolchain === t.id,
  );
  if (running.length === 0) return null;
  return (
    <section
      aria-label="Installing"
      className="flex flex-col gap-4 rounded-card border border-accent/25 bg-accent/[0.04] px-5 py-4"
    >
      {running.map((j) => (
        <div key={j.jobId} className="flex flex-col gap-3">
          <div className="flex items-center justify-between gap-3">
            <p className="text-[14px] font-medium">
              Installing {t.name}{' '}
              <span className="font-mono text-[13px] text-[#a9b5b0]">
                {j.version ? `v${j.version}` : j.request?.kind === 'install' ? j.request.spec : ''}
              </span>
            </p>
            <button type="button" onClick={() => cancel(j.jobId)} className={BUTTON}>
              Cancel
            </button>
          </div>
          <JobProgress job={j} />
        </div>
      ))}
    </section>
  );
}

const BUSY_LABEL = {
  install: 'Installing…',
  uninstall: 'Removing…',
  'set-default': 'Setting default…',
  adopt: 'Adopting…',
} as const;

function busyLabel(jobs: JobView[], v: InstalledVersion): string | null {
  const j = jobs.find((x) => isActive(x) && x.version === v.version && x.request && x.request.kind in BUSY_LABEL);
  return j?.request ? BUSY_LABEL[j.request.kind as keyof typeof BUSY_LABEL] : null;
}

function RowActions({
  toolchain: t,
  version: v,
  today,
  onRemove,
  onAdopt,
}: {
  toolchain: Toolchain;
  version: InstalledVersion;
  today: number;
  onRemove: (v: InstalledVersion) => void;
  onAdopt: (v: InstalledVersion) => void;
}) {
  const { jobs, start } = useJobs();
  const small = `${BUTTON} h-[34px] whitespace-nowrap px-3`;
  if (!canAct(t)) {
    const action = rowAction(t, v);
    return action ? <DisabledButton small label={action} title={notYet(t.name)} /> : null;
  }
  // An outside install is never removed by rigg: it is adopted (copied), or already copied.
  if (copiedIntoRigg(t, v)) return null;
  const busy = busyLabel(jobs, v);
  if (busy) {
    return (
      <button type="button" disabled className={small}>
        {busy}
      </button>
    );
  }
  const suggestion = moveSuggestion(t, v, today);
  return (
    <div className="flex flex-wrap justify-end gap-2">
      {suggestion && (
        <ActionButton
          className={small}
          onClick={() => {
            const a = suggestion.action;
            void (a.kind === 'install'
              ? start({ kind: 'install', toolchain: 'node', spec: a.spec }, { version: a.version, offerDefault: true })
              : start({ kind: 'set-default', toolchain: 'node', version: a.version }, { version: a.version }));
          }}
        >
          {suggestion.label}
        </ActionButton>
      )}
      {v.source !== 'rigg' ? (
        <ActionButton className={small} onClick={() => onAdopt(v)}>
          Adopt
        </ActionButton>
      ) : (
        !v.isDefault && (
          <>
            {!isRiggDefault(t, v) && (
              <ActionButton
                className={small}
                onClick={() =>
                  void start({ kind: 'set-default', toolchain: 'node', version: v.version }, { version: v.version })
                }
              >
                Set default
              </ActionButton>
            )}
            <ActionButton className={small} onClick={() => onRemove(v)}>
              Uninstall
            </ActionButton>
          </>
        )
      )}
    </div>
  );
}

function InstalledList({
  toolchain: t,
  today,
  onRemove,
  onAdopt,
}: {
  toolchain: Toolchain;
  today: number;
  onRemove: (v: InstalledVersion) => void;
  onAdopt: (v: InstalledVersion) => void;
}) {
  const setup = useSetup().state;
  const why = inactiveReason(setup.status === 'ready' ? setup.setup : null, t.id, (s) => shadowAdopted(t, s));
  return (
    <section aria-label="Installed" className="min-w-0 flex-[1_1_400px] rounded-card border border-line-2 bg-[#0d1110]">
      <h2 className="border-b border-line-2 px-5 py-3.5 text-[15px] font-semibold">Installed</h2>
      {t.installed.length === 0 ? (
        <p className="px-5 py-4 text-[13px] text-muted">No installed versions were found.</p>
      ) : (
        <ul className="m-0 list-none p-0">
          {t.installed.map((v) => {
            const shadow = shadowFor(setup.status === 'ready' ? setup.setup : null, t.id, adoptSourceDir(v));
            return (
              <li
                key={`${v.version}:${v.path}`}
                className="flex items-center gap-3 border-b border-[#121816] px-5 py-3 last:border-b-0"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-mono text-[14px] font-medium">{v.version}</span>
                    {showKind(t, v) && (
                      <span className="rounded-md border border-[#262f2c] px-1.5 py-px text-[11px] capitalize text-[#a9b5b0]">
                        {v.kind}
                      </span>
                    )}
                    {v.phase !== 'unknown' && (
                      <span
                        className={`rounded-[10px] border px-2 py-0.5 text-[11px] font-semibold ${PILL[phaseDisplayTone(v.phase)]}`}
                      >
                        {phaseLabel(t.id, v.phase)}
                      </span>
                    )}
                    {v.isDefault && <span className={`text-[11px] font-semibold ${TONE_TEXT.accent}`}>active</span>}
                    {isRiggDefault(t, v) && (
                      <span className={`text-[11px] font-semibold ${TONE_TEXT.accent}`}>{APP_NAME} default</span>
                    )}
                  </div>
                  <p className="mt-1 break-words text-[12px] text-muted">{sourceDetail(t, v)}</p>
                  {isRiggDefault(t, v) && why && <p className="mt-1 break-words text-[12px] text-update">{why}</p>}
                  {t.management === 'managed' && copiedIntoRigg(t, v) && (
                    <>
                      <p className="mt-1 text-[12px] text-accent">copied into {APP_NAME}</p>
                      {shadow && <p className="mt-1 break-words text-[12px] text-update">{shadow.fixAdopted}</p>}
                    </>
                  )}
                </div>
                <RowActions toolchain={t} version={v} today={today} onRemove={onRemove} onAdopt={onAdopt} />
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function UsedBy({ toolchain: t }: { toolchain: Toolchain }) {
  return (
    <section
      aria-label="Used by projects"
      className="min-w-0 flex-[1_1_320px] rounded-card border border-line-2 bg-[#0d1110]"
    >
      <h2 className="border-b border-line-2 px-5 py-3.5 text-[15px] font-semibold">Used by projects</h2>
      {t.pins.length === 0 ? (
        <p className="px-5 py-4 text-[13px] text-muted">No scanned project pins a {t.name} version.</p>
      ) : (
        <ul className="m-0 list-none p-0">
          {t.pins.map((p) => {
            const status = pinStatus(t, p);
            const tail =
              status === 'missing' ? 'not installed' : `uses ${p.resolved}${status === 'eol' ? ' · end of life' : ''}`;
            return (
              <li key={`${p.projectPath}:${p.file}`} className="border-b border-[#121816] px-5 py-3 last:border-b-0">
                <p className="font-mono text-[13px] font-medium">{p.projectPath}</p>
                <p className={`mt-1 text-[12px] ${status === 'ok' ? 'text-[#9eaba6]' : 'text-update'}`}>
                  {p.file} → {p.spec} · {tail}
                </p>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
