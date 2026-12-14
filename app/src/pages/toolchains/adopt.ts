import type { AdoptPlan } from '../../api/adopt';
import type { Shadow, SetupStatus } from '../../api/setup';
import type { InstalledVersion, Toolchain, ToolchainId } from '../../api/toolchains';
import { parentDir } from '../setup/model';
import { formatBytes } from './actions';

/** The folder rigg copies from: the dir of the row's node.exe (a folder path is used as is). */
export const adoptSourceDir = (v: InstalledVersion): string => parentDir(v.path);

/** An outside row whose version rigg also holds: it was adopted (or installed separately), so Adopt no longer applies. */
export const copiedIntoRigg = (t: Toolchain, v: InstalledVersion): boolean =>
  v.source !== 'rigg' && t.installed.some((i) => i.source === 'rigg' && i.version === v.version);

const norm = (d: string): string => d.replace(/[\\/]+$/, '').toLowerCase();

/** Same folder, ignoring case and a trailing slash. */
export const sameDir = (a: string, b: string): boolean => norm(a) === norm(b);

/** The shadow (setup status) that still puts `dir` ahead of rigg, if any. Its `fix` is the next step. */
export function shadowFor(setup: SetupStatus | null, toolchain: ToolchainId, dir: string): Shadow | null {
  return setup?.shadowedBy.find((s) => s.toolchain === toolchain && norm(s.dir) === norm(dir)) ?? null;
}

/** The advice for a shadow: `fixAdopted` once the install is copied into rigg, `fix` otherwise (A2). */
export const shadowFix = (s: Shadow, adopted: boolean): string => (adopted ? s.fixAdopted : s.fix);

/** Is the install behind this shadow already copied into rigg? An outside row under `shadow.dir` whose version rigg also has. */
export function shadowAdopted(t: Toolchain | undefined, s: Shadow): boolean {
  if (!t) return false;
  return t.installed.some(
    (v) => v.source !== 'rigg' && norm(adoptSourceDir(v)) === norm(s.dir) && copiedIntoRigg(t, v),
  );
}

/** "1,234 files · 98.4 MB". */
export function adoptSizeText(p: Pick<AdoptPlan, 'files' | 'bytes'>): string {
  const files = `${p.files.toLocaleString('en-US')} ${p.files === 1 ? 'file' : 'files'}`;
  return `${files} · ${formatBytes(p.bytes)}`;
}
