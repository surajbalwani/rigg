import type { ActionToolchainId, JobError, JobRequest, Stage } from '../../api/jobs';
import type { InstalledVersion, Toolchain } from '../../api/toolchains';
import { STAGE_ORDER, type JobView } from '../../state/jobsReducer';
import { phaseAt } from './timeline';
import { APP_NAME } from '../../brand';

/** Node is the only toolchain with actions in M2; everything else stays disabled. */
export const canAct = (t: Toolchain): t is Toolchain & { id: ActionToolchainId } =>
  t.id === 'node' && t.management === 'managed';

/** rigg's configured default that is not what runs yet (not set up, or shadowed): it gets a tag instead of "Set default". */
export const isRiggDefault = (t: Toolchain, v: InstalledVersion): boolean =>
  t.configuredDefault !== null && v.source === 'rigg' && v.version === t.configuredDefault && !v.isDefault;

export const STAGE_LABEL: Record<Stage, string> = {
  index: 'Release list',
  signature: 'Signature',
  download: 'Download',
  verify: 'Verify',
  extract: 'Extract',
  copy: 'Copy',
  npm: 'npm',
  finalize: 'Finish',
};

/** What a screen reader hears while a stage runs. */
export const STAGE_ACTIVITY: Record<Stage, string> = {
  index: 'Reading the release list',
  signature: 'Checking the release signature',
  download: 'Downloading',
  verify: 'Verifying the download',
  extract: 'Unpacking',
  copy: `Copying the folder into ${APP_NAME}`,
  npm: 'Running npm',
  finalize: 'Finishing up',
};

/** Adopt runs only these stages; install runs the others (never `copy` or `npm`). */
export const ADOPT_STAGES: Stage[] = ['verify', 'copy', 'finalize'];
export const isAdopt = (request: JobRequest | null): boolean => request?.kind === 'adopt';

/** npm globals (M2.6): npm runs, then the bin index and shims are rebuilt. */
export const GLOBAL_STAGES: Stage[] = ['npm', 'finalize'];
export const isGlobal = (request: JobRequest | null): boolean =>
  request?.kind === 'global-install' || request?.kind === 'global-update' || request?.kind === 'global-uninstall';

/** What a screen reader hears for a stage of this job (adopt's verify checks a folder, not a download). */
export function activityOf(job: JobView): string {
  if (job.state === 'queued') return 'Waiting for its turn';
  if (!job.stage) return 'Starting';
  return isAdopt(job.request) && job.stage === 'verify' ? 'Checking the folder' : STAGE_ACTIVITY[job.stage];
}

export type StepStatus = 'done' | 'active' | 'failed' | 'pending';

export interface Step {
  stage: Stage;
  label: string;
  status: StepStatus;
}

/** The stepper for a job. The optional `index` stage only shows when it ran. */
export function stepsOf(job: JobView): Step[] {
  const at = job.stage ? STAGE_ORDER.indexOf(job.stage) : -1;
  const shown = isAdopt(job.request)
    ? ADOPT_STAGES
    : isGlobal(job.request)
      ? GLOBAL_STAGES
      : STAGE_ORDER.filter((s) => s !== 'copy' && s !== 'npm' && (s !== 'index' || job.seen.includes('index')));
  return shown.map((stage) => {
    const i = STAGE_ORDER.indexOf(stage);
    let status: StepStatus;
    if (job.state === 'succeeded') status = 'done';
    else if (i < at) status = 'done';
    else if (i === at) status = job.state === 'failed' || job.state === 'cancelled' ? 'failed' : 'active';
    else status = 'pending';
    return { stage, label: STAGE_LABEL[stage], status };
  });
}

/** "12.4 MB" (or KB for tiny sizes). */
export function formatBytes(n: number): string {
  if (n < 1_000_000) return `${Math.max(0, Math.round(n / 1000))} KB`;
  return `${(n / 1_000_000).toFixed(1)} MB`;
}

/** "12.4 of 36.4 MB", "12.4 MB" when the total is unknown, or "320 of 2,840 files" for extraction. */
export function progressText(p: NonNullable<JobView['progress']>): string {
  const n = (x: number) => x.toLocaleString('en-US');
  if (p.stage === 'extract') return p.total === null ? `${n(p.done)} files` : `${n(p.done)} of ${n(p.total)} files`;
  if (p.total === null) return formatBytes(p.done);
  const mb = p.total >= 1_000_000;
  const [unit, div] = mb ? ['MB', 1_000_000] : ['KB', 1000];
  const fmt = (x: number) => (mb ? (x / div).toFixed(1) : String(Math.round(x / div)));
  return `${fmt(p.done)} of ${fmt(p.total)} ${unit}`;
}

export interface ErrorText {
  title: string;
  message: string;
  hint: string | null;
}

/** Root cause first, then the hint. `busy` and `cancelled` are not failures, so they get calm wording. */
export function errorText(error: JobError | null): ErrorText {
  if (!error) return { title: "That didn't work", message: 'The job failed without saying why.', hint: null };
  if (error.code === 'busy') {
    return {
      title: 'Already in progress',
      message: error.message,
      hint: error.hint ?? 'Wait for the other job on Node.js to finish, then try again.',
    };
  }
  if (error.code === 'cancelled') return { title: 'Cancelled', message: error.message, hint: null };
  if (error.code === 'invalid-path') {
    return {
      title: "That folder can't be adopted",
      message: error.message,
      hint: error.hint ?? 'Pick the folder that holds node.exe.',
    };
  }
  return { title: "That didn't work", message: error.message, hint: error.hint };
}

export interface Preset {
  id: string;
  label: string;
  spec: string;
}

/** Latest LTS, Latest, then one chip per release line that still gets fixes. */
export function presetsFor(t: Toolchain, today: number): Preset[] {
  const lines = t.lines
    .filter((l) => {
      const p = phaseAt(l, today);
      return p === 'current' || p === 'active' || p === 'maintenance';
    })
    .sort((a, b) => Number(b.id) - Number(a.id))
    .map((l) => ({ id: `line-${l.id}`, label: l.label, spec: l.id }));
  return [
    { id: 'lts', label: 'Latest LTS', spec: 'lts/*' },
    { id: 'latest', label: 'Latest', spec: 'latest' },
    ...lines,
  ];
}

export interface Suggestion {
  label: string;
  /** Install this spec, or only set this installed version as the default. */
  action: { kind: 'install'; spec: string; version: string | null } | { kind: 'set-default'; version: string };
}

/**
 * "Move to 26" on an end-of-life row: the newest line that is in active support (else maintenance).
 * Null when the row is not end of life or nothing better exists. When rigg already has a version of
 * that line, the suggestion is to make it the default instead of installing again.
 */
export function moveSuggestion(t: Toolchain, v: InstalledVersion, today: number): Suggestion | null {
  if (v.phase !== 'eol') return null;
  const ranked = (phase: 'active' | 'maintenance') =>
    t.lines.filter((l) => phaseAt(l, today) === phase).sort((a, b) => Number(b.id) - Number(a.id))[0];
  const line = ranked('active') ?? ranked('maintenance');
  if (!line) return null;
  const have = t.installed.find(
    (i) => i.source === 'rigg' && (i.version === line.id || i.version.startsWith(`${line.id}.`)),
  );
  const label = `Move to ${line.id}`;
  if (have) {
    return have.isDefault ? null : { label, action: { kind: 'set-default', version: have.version } };
  }
  return { label, action: { kind: 'install', spec: line.id, version: line.latest } };
}
