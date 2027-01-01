import type {
  InstallSource,
  InstalledVersion,
  Issue,
  Management,
  Phase,
  ProjectPin,
  Toolchain,
  ToolchainId,
} from '../../api/toolchains';
import { currentSpan, formatMonthYear, lifeFraction, lineForVersion, phaseAt } from './timeline';
import { APP_NAME } from '../../brand';

/** Why a disabled action is disabled: plain and honest, no roadmap talk. */
export const notYet = (name: string): string =>
  `${APP_NAME} can't install ${name} yet. Node.js is the first toolchain it manages.`;

/** What the app can install and manage itself. */
export const canInstall = (id: ToolchainId): boolean => id === 'node';

/** The one place "what is present" is decided. Absent toolchains never reach a main screen. */
export const isPresent = (t: Toolchain): boolean => t.management !== 'absent';
export const presentToolchains = (all: Toolchain[]): Toolchain[] => all.filter(isPresent);
export const absentToolchains = (all: Toolchain[]): Toolchain[] => all.filter((t) => !isPresent(t));

// Display labels for lifecycle phases. Rust sends the generic phase; the wording is per toolchain.
const GENERIC_PHASE: Record<Phase, string> = {
  preview: 'Preview',
  current: 'Current',
  active: 'Active',
  maintenance: 'Maintenance',
  eol: 'End of life',
  unknown: 'Unknown',
};

const PHASE_OVERRIDES: Partial<Record<ToolchainId, Partial<Record<Phase, string>>>> = {
  node: { active: 'Active LTS' },
  dotnet: { active: 'Active support' },
  python: { active: 'Bugfix', maintenance: 'Security fixes only' },
};

export function phaseLabel(id: ToolchainId, phase: Phase): string {
  return PHASE_OVERRIDES[id]?.[phase] ?? GENERIC_PHASE[phase];
}

export type Tone = 'info' | 'accent' | 'warn' | 'danger' | 'muted';

export const PHASE_TONE: Record<Phase, Tone> = {
  preview: 'muted',
  current: 'info',
  active: 'accent',
  maintenance: 'warn',
  eol: 'danger',
  unknown: 'muted',
};

export const SOURCE_LABEL: Record<InstallSource, string> = {
  rigg: APP_NAME,
  'node-installer': 'Node.js installer',
  'nvm-windows': 'nvm-windows',
  fnm: 'fnm',
  volta: 'Volta',
  'dotnet-installer': '.NET installer',
  'visual-studio': 'Visual Studio',
  'python-org': 'python.org',
  'py-launcher': 'py launcher',
  uv: 'uv',
  'pyenv-win': 'pyenv-win',
  conda: 'Conda',
  'microsoft-store': 'Microsoft Store',
  rustup: 'rustup',
  chocolatey: 'Chocolatey',
  scoop: 'Scoop',
  winget: 'winget',
  other: 'Other',
};

export const MANAGEMENT_LABEL: Record<Exclude<Management, 'absent'>, string> = {
  managed: `Managed by ${APP_NAME}`,
  detected: 'Detected · read-only',
  delegated: 'Managed by another tool',
};

/** "Managed by rustup" for delegated toolchains that name their manager. */
export function managementLabel(t: Toolchain): string {
  if (t.management === 'absent') return '';
  if (t.management === 'delegated' && t.manager) return `Managed by ${t.manager}`;
  return MANAGEMENT_LABEL[t.management];
}

export function managementTone(m: Management): 'accent' | 'outside' | 'info' | 'muted' {
  return m === 'managed' ? 'accent' : m === 'detected' ? 'outside' : m === 'delegated' ? 'info' : 'muted';
}

/** Home order: most project pins first, then name. */
export function homeOrder(all: Toolchain[]): Toolchain[] {
  return presentToolchains(all).sort((a, b) => b.pins.length - a.pins.length || a.name.localeCompare(b.name));
}

/** "rigg · also 26.13.1 from Node.js installer": where the active version came from, plus any other source. */
export function sourceLine(t: Toolchain): string {
  const a = t.active;
  if (!a) return 'Nothing active in the scanned folder';
  const base = SOURCE_LABEL[a.source];
  const other = t.installed.find((i) => i.source !== a.source);
  return other ? `${base} · also ${other.version} from ${SOURCE_LABEL[other.source]}` : base;
}

export function installedCount(t: Toolchain): string {
  return `${t.installed.length} installed`;
}

export interface LifecycleSummary {
  label: string;
  fraction: number; // 0..1, how far through its life the active line is
  tone: Tone;
}

/** The lifecycle bar on a Home card: the active version's phase and when it ends. */
export function lifecycleSummary(t: Toolchain, today: number): LifecycleSummary {
  const a = t.active;
  const line = a ? lineForVersion(t.lines, a.version) : null;
  if (a && line) {
    const phase = phaseAt(line, today);
    if (phase !== 'unknown') {
      const name = phaseLabel(t.id, phase);
      const span = currentSpan(line, today);
      const label =
        phase === 'eol' ? name : span && span.to !== null ? `${name} until ${formatMonthYear(span.to)}` : name;
      return { label, fraction: lifeFraction(line, today), tone: PHASE_TONE[phase] };
    }
  }
  if (a && a.phase !== 'unknown') {
    return { label: phaseLabel(t.id, a.phase), fraction: 0, tone: PHASE_TONE[a.phase] };
  }
  return { label: 'No lifecycle data', fraction: 0, tone: 'muted' };
}

// ---- Issues ----

const SEVERITY_RANK: Record<Issue['severity'], number> = { error: 0, warn: 1, info: 2 };
export const SEVERITY_LABEL: Record<Issue['severity'], string> = { error: 'Error', warn: 'Warning', info: 'Info' };

/** An issue of an absent toolchain is relevant when it is a warning or error, or names a project that pins it. */
function relevantAbsentIssue(t: Toolchain, issue: Issue): boolean {
  if (issue.severity !== 'info') return true;
  const text = `${issue.title} ${issue.detail}`;
  return t.pins.some((p) => text.includes(p.projectPath));
}

/**
 * Issues for the Needs-attention list: errors first, then warnings, then info. Present toolchains
 * contribute all of theirs; absent ones only the relevant ones. Ties keep the report's toolchain order,
 * then the issue id, so the order never jumps between scans.
 */
export function attentionIssues(all: Toolchain[]): Issue[] {
  return all
    .flatMap((t, ti) =>
      t.issues.filter((i) => isPresent(t) || relevantAbsentIssue(t, i)).map((issue) => ({ issue, ti })),
    )
    .sort(
      (a, b) =>
        SEVERITY_RANK[a.issue.severity] - SEVERITY_RANK[b.issue.severity] ||
        a.ti - b.ti ||
        a.issue.id.localeCompare(b.issue.id),
    )
    .map((x) => x.issue);
}

function loadIdSet(key: string): Set<string> {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
    return new Set(Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === 'string') : []);
  } catch {
    return new Set();
  }
}

function saveIdSet(key: string, ids: Set<string>): void {
  try {
    localStorage.setItem(key, JSON.stringify([...ids]));
  } catch {
    // Not remembered across restarts, but dismissal still works for this session.
  }
}

export const DISMISSED_KEY = 'rigg.dismissedIssues';

/** Dismissed issue ids. Storage can be blocked or corrupt, so this never throws. */
export const loadDismissedIssues = (): Set<string> => loadIdSet(DISMISSED_KEY);
export const saveDismissedIssues = (ids: Set<string>): void => saveIdSet(DISMISSED_KEY, ids);

// ---- Needed by your projects ----

export interface NeededNote {
  /** "bun:~\code\web": toolchain + project, what a dismissal is remembered by. */
  key: string;
  toolchain: Toolchain;
  projectPath: string;
  pins: ProjectPin[];
}

/** One note per absent toolchain and project that pins it, sorted by project path then toolchain order. */
export function neededNotes(all: Toolchain[]): NeededNote[] {
  const notes: NeededNote[] = [];
  for (const toolchain of absentToolchains(all)) {
    const byProject = new Map<string, ProjectPin[]>();
    for (const pin of toolchain.pins) byProject.set(pin.projectPath, [...(byProject.get(pin.projectPath) ?? []), pin]);
    for (const [projectPath, pins] of byProject) {
      notes.push({ key: `${toolchain.id}:${projectPath}`, toolchain, projectPath, pins });
    }
  }
  return notes.sort((a, b) => a.projectPath.localeCompare(b.projectPath));
}

/** "~\code\web uses Bun 1.3 (package.json), not installed" */
export function neededText(n: NeededNote): string {
  const [first, ...rest] = n.pins;
  const specs = [`${n.toolchain.name} ${first.spec} (${first.file})`, ...rest.map((p) => `${p.spec} (${p.file})`)];
  return `${n.projectPath} uses ${specs.join(', ')}, not installed`;
}

export const DISMISSED_NEEDED_KEY = 'rigg.dismissedNeeded';
export const loadDismissedNeeded = (): Set<string> => loadIdSet(DISMISSED_NEEDED_KEY);
export const saveDismissedNeeded = (ids: Set<string>): void => saveIdSet(DISMISSED_NEEDED_KEY, ids);

// ---- Projects ----

export type PinStatus = 'ok' | 'missing' | 'eol';

/** A pin is `missing` when nothing installed satisfies it, `eol` when what satisfies it is end of life. */
export function pinStatus(t: Toolchain, pin: ProjectPin): PinStatus {
  if (pin.resolved === null || !isPresent(t)) return 'missing';
  const hit: InstalledVersion | undefined = t.installed.find((i) => i.version === pin.resolved);
  return hit && hit.phase === 'eol' ? 'eol' : 'ok';
}

export interface ProjectRow {
  path: string;
  pins: { toolchain: Toolchain; pin: ProjectPin; status: PinStatus }[];
}

/** Pins grouped by project, projects sorted by path. Pins to absent toolchains are `missing`. */
export function projectRows(all: Toolchain[]): ProjectRow[] {
  const byPath = new Map<string, ProjectRow>();
  for (const toolchain of all) {
    for (const pin of toolchain.pins) {
      const row = byPath.get(pin.projectPath) ?? { path: pin.projectPath, pins: [] };
      row.pins.push({ toolchain, pin, status: pinStatus(toolchain, pin) });
      byPath.set(pin.projectPath, row);
    }
  }
  return [...byPath.values()].sort((a, b) => a.path.localeCompare(b.path));
}

export function pinTitle(t: Toolchain, pin: ProjectPin, status: PinStatus): string {
  const what = `${t.name} ${pin.spec} from ${pin.file}`;
  if (status === 'missing') return `${what}: not installed`;
  if (status === 'eol') return `${what}: end of life`;
  return what;
}

/** "SDK 10.0.401" style heading for the active version of a toolchain. */
export function activeVersionText(t: Toolchain): string {
  const a = t.active;
  if (!a) return 'None';
  return a.kind === 'sdk' ? `SDK ${a.version}` : a.version;
}

/** The kind pill is noise when every version is the same plain kind, so only show it where it tells them apart. */
export function showKind(t: Toolchain, v: InstalledVersion): boolean {
  return new Set(t.installed.map((i) => i.kind)).size > 1 || v.kind === 'toolchain';
}
