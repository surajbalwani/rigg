import type { CheckStatus, DoctorCheck, SetupState, SetupStatus, Shadow, ShimAction } from '../../api/setup';
import type { ToolchainId } from '../../api/toolchains';

export const STATE_LABEL: Record<SetupState, string> = {
  'not-set-up': 'Not set up',
  'needs-repair': 'Needs repair',
  ready: 'Ready',
};

export const SHIM_ACTION_LABEL: Record<ShimAction, string> = {
  create: 'Create',
  update: 'Update',
  'up-to-date': 'Up to date',
};

export const CHECK_LABEL: Record<CheckStatus, string> = { ok: 'OK', warn: 'Warning', fail: 'Failed' };

export const TOOLCHAIN_NAME: Record<ToolchainId, string> = {
  node: 'Node.js',
  dotnet: '.NET SDK',
  python: 'Python',
  java: 'Java',
  go: 'Go',
  rust: 'Rust',
  bun: 'Bun',
  deno: 'Deno',
};

export function stateSummary(s: SetupStatus): string {
  if (s.state === 'ready') return "rigg's shims are on your user PATH and up to date.";
  if (s.state === 'needs-repair') return 'The shims folder is on your user PATH, but a shim is missing or out of date.';
  return 'The shims folder is not on your user PATH, so terminals run whatever else is installed.';
}

export const splitPath = (p: string): string[] => p.split(';').filter((e) => e !== '');

const norm = (e: string): string => e.replace(/\\+$/, '').toLowerCase();

export interface PathEntry {
  text: string;
  change: 'same' | 'added' | 'removed';
}

/** Entries of `from` (marked `removed` when `to` lacks them) and of `to` (marked `added` when `from` lacks them). */
export function diffPaths(from: string, to: string): { before: PathEntry[]; after: PathEntry[] } {
  const a = splitPath(from);
  const b = splitPath(to);
  const inA = new Set(a.map(norm));
  const inB = new Set(b.map(norm));
  return {
    before: a.map((text) => ({ text, change: inB.has(norm(text)) ? 'same' : 'removed' })),
    after: b.map((text) => ({ text, change: inA.has(norm(text)) ? 'same' : 'added' })),
  };
}

/**
 * Why rigg's configured default isn't what runs, in one sentence (S2); null only while the setup status
 * isn't known yet. Shared by the Installed row, the install success line and the set-default toast.
 * - shadowed (any state): names what runs first and gives the fix; adds "Then set up rigg." when not ready.
 * - not shadowed, not ready: "Set up rigg to make it active."
 * - not shadowed, ready: "Open a new terminal to use it."
 */
export function inactiveReason(
  setup: SetupStatus | null,
  toolchain: ToolchainId,
  /** True when that shadow's install is already copied into rigg: the reason then uses `fixAdopted` (A2). */
  adopted: (shadow: Shadow) => boolean = () => false,
): string | null {
  if (!setup) return null;
  const ready = setup.state === 'ready';
  const shadow = setup.shadowedBy.find((s) => s.toolchain === toolchain);
  if (shadow) {
    const exe = `${shadow.dir.replace(/[\\/]+$/, '')}\\${toolchain}.exe`;
    const where = shadow.scope === 'machine' ? 'system PATH' : 'user PATH';
    const text = `Not active: ${exe} runs first (${where}). ${adopted(shadow) ? shadow.fixAdopted : shadow.fix}`;
    return ready ? text : `${text} Then set up rigg.`;
  }
  return ready ? 'Open a new terminal to use it.' : 'Set up rigg to make it active.';
}

/**
 * Doctor messages come from the CLI in lowercase; capitalize the first letter (S5). A message that starts
 * with a path or file name (`C:\...`, `~\...`, `node.exe ...`) is left alone, so it is never mangled.
 */
export function capitalizeMessage(message: string): string {
  const first = message.split(/\s/, 1)[0] ?? '';
  if (!/^[a-z]/.test(message) || /[\\/:.~]/.test(first)) return message;
  return message.charAt(0).toUpperCase() + message.slice(1);
}

/** The fix text convention: `Run: <cmd>` is a command; anything else is a sentence (S5). */
export function fixParts(fix: string): { kind: 'command' | 'sentence'; text: string } {
  return fix.startsWith('Run: ')
    ? { kind: 'command', text: fix.slice('Run: '.length) }
    : { kind: 'sentence', text: fix };
}

/** `InstalledVersion.path` is the executable; the uninstall removes its folder. A folder path is returned as is. */
export function parentDir(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, '');
  if (!/\.exe$/i.test(trimmed)) return trimmed;
  const i = Math.max(trimmed.lastIndexOf('\\'), trimmed.lastIndexOf('/'));
  return i > 0 ? trimmed.slice(0, i) : trimmed;
}

export interface CheckGroup {
  title: string;
  checks: DoctorCheck[];
}

/** rigg-wide checks first, then one group per toolchain in the order they first appear. */
export function groupChecks(checks: DoctorCheck[]): CheckGroup[] {
  const wide = checks.filter((c) => c.toolchain === null);
  const groups: CheckGroup[] = wide.length > 0 ? [{ title: 'rigg', checks: wide }] : [];
  for (const c of checks) {
    if (c.toolchain === null) continue;
    const title = TOOLCHAIN_NAME[c.toolchain] ?? c.toolchain;
    const g = groups.find((x) => x.title === title);
    if (g) g.checks.push(c);
    else groups.push({ title, checks: [c] });
  }
  return groups;
}

export function checkCounts(checks: DoctorCheck[]): Record<CheckStatus, number> {
  const out: Record<CheckStatus, number> = { ok: 0, warn: 0, fail: 0 };
  for (const c of checks) out[c.status]++;
  return out;
}
