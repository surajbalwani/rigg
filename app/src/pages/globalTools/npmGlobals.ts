import type { GlobalPackage, NodeGlobals, SharedGlobals } from '../../api/globalTools';
import { isActive, type JobView } from '../../state/jobsReducer';

// Pure logic for the npm section of Global tools (docs/api/global-tools.md, "v3 (M2.6)").

const PARTS = (v: string): number[] => {
  const m = /^v?(\d+)(?:\.(\d+))?(?:\.(\d+))?/.exec(v.trim());
  return m ? [Number(m[1]), Number(m[2] ?? 0), Number(m[3] ?? 0)] : [-1, 0, 0];
};

/** Numeric semver-ish comparison; a prerelease suffix sorts below the release. Junk sorts lowest. */
export function compareVersions(a: string, b: string): number {
  const [x, y] = [PARTS(a), PARTS(b)];
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] - y[i];
  const pre = (v: string) => /^v?\d+(?:\.\d+){0,2}-/.test(v.trim());
  return Number(!pre(a)) - Number(!pre(b));
}

/** Active rigg version, else rigg's default, else the newest; only versions rigg has count. */
export function defaultNodeVersion(
  versions: string[],
  active: string | null,
  riggDefault: string | null,
): string | null {
  if (active !== null && versions.includes(active)) return active;
  if (riggDefault !== null && versions.includes(riggDefault)) return riggDefault;
  return versions.reduce<string | null>((best, v) => (best === null || compareVersions(v, best) > 0 ? v : best), null);
}

/**
 * The rigg Node version npm installs go into by default: what the npm section's picker starts on, and what
 * the "Install into Node vX" buttons in the Add drawer and the needed-by-projects note use. One function so
 * they can never disagree. Null when rigg has no Node version.
 */
export function defaultInstallVersion(
  nodeGlobals: NodeGlobals[],
  active: string | null,
  riggDefault: string | null,
): string | null {
  return defaultNodeVersion(
    nodeGlobals.map((g) => g.nodeVersion),
    active,
    riggDefault,
  );
}

const byName = (a: GlobalPackage, b: GlobalPackage) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

/** The packages of one Node version, by name. */
export function packagesOf(globals: NodeGlobals[], nodeVersion: string): GlobalPackage[] {
  return [...(globals.find((g) => g.nodeVersion === nodeVersion)?.packages ?? [])].sort(byName);
}

export interface CopyCandidate {
  name: string;
  /** The exact version to install; null when the source did not say (then the latest is installed). */
  version: string | null;
  bins: string[];
  /** "Node v22.23.5" or "Shared npm folder". */
  from: string;
}

export interface CopyGroups {
  otherVersions: CopyCandidate[];
  shared: CopyCandidate[];
}

const better = (a: CopyCandidate, b: CopyCandidate): boolean => {
  if (a.version === null || b.version === null) return b.version === null && a.version !== null;
  return compareVersions(a.version, b.version) > 0;
};

/**
 * What the picked version lacks but another rigg version or the shared npm folder has. One candidate
 * per package name: the highest package version, ties going to the newest Node version. A package
 * that other versions already offer is not repeated under the shared folder.
 */
export function copyCandidates(globals: NodeGlobals[], shared: SharedGlobals | null, picked: string): CopyGroups {
  const have = new Set(packagesOf(globals, picked).map((p) => p.name));
  const others = [...globals]
    .filter((g) => g.nodeVersion !== picked)
    .sort((a, b) => compareVersions(b.nodeVersion, a.nodeVersion));
  const found = new Map<string, CopyCandidate>();
  for (const g of others) {
    for (const p of g.packages) {
      if (have.has(p.name)) continue;
      const c: CopyCandidate = { name: p.name, version: p.version, bins: p.bins, from: `Node v${g.nodeVersion}` };
      const cur = found.get(p.name);
      if (!cur || better(c, cur)) found.set(p.name, c);
    }
  }
  const otherVersions = [...found.values()].sort(byName);
  const taken = new Set([...have, ...found.keys()]);
  const sharedList = (shared?.packages ?? [])
    .filter((p) => !taken.has(p.name))
    .map((p): CopyCandidate => ({ name: p.name, version: p.version, bins: p.bins, from: 'Shared npm folder' }))
    .sort(byName);
  return { otherVersions, shared: sharedList };
}

export { validatePackageName, validateSpec } from './npmValidate';

/** The queued or running global job for this package on this Node version, if any. */
export function activeGlobalJob(jobs: JobView[], nodeVersion: string, pkg: string): JobView | undefined {
  return jobs.find((j) => {
    const r = j.request;
    if (!r || !isActive(j)) return false;
    return (
      (r.kind === 'global-install' || r.kind === 'global-update' || r.kind === 'global-uninstall') &&
      r.nodeVersion === nodeVersion &&
      r.package === pkg
    );
  });
}
