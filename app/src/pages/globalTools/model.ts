import type {
  Ecosystem,
  GlobalToolsReport,
  PackageUpdate,
  ToolGroup,
  ToolReport,
  ToolSource,
} from '../../api/globalTools';
import type { ToolchainId } from '../../api/toolchains';
import { APP_NAME } from '../../brand';

export type RowStatus = 'none' | 'installed' | 'update' | 'outside';
// The main list only ever shows what the user has, so there is no "not installed" filter.
export type FilterId = 'all' | 'updates';

export interface Row {
  tool: ToolReport;
  status: RowStatus;
  latest: string | null;
  notes: string[];
}

export const GROUPS: { id: ToolGroup; label: string }[] = [
  { id: 'runtime', label: 'Runtime & package managers' },
  { id: 'framework', label: 'Framework CLIs' },
  { id: 'utility', label: 'Dev utilities' },
];

/** Canonical order (also the tie-break when two ecosystems have the same number of tools). */
export const ECOSYSTEMS: { id: Ecosystem; label: string; installWith: string; logo: ToolchainId | 'npm' }[] = [
  { id: 'npm', label: 'npm', installWith: 'npm -g', logo: 'npm' },
  { id: 'dotnet-tool', label: '.NET tools', installWith: 'dotnet tool', logo: 'dotnet' },
  { id: 'pipx', label: 'pipx', installWith: 'pipx', logo: 'python' },
  { id: 'uv-tool', label: 'uv tools', installWith: 'uv tool', logo: 'python' },
  { id: 'cargo', label: 'Cargo', installWith: 'cargo install', logo: 'rust' },
  { id: 'go-install', label: 'Go', installWith: 'go install', logo: 'go' },
  { id: 'bun-global', label: 'Bun', installWith: 'bun add -g', logo: 'bun' },
];

export const ECOSYSTEM: Record<Ecosystem, (typeof ECOSYSTEMS)[number]> = Object.fromEntries(
  ECOSYSTEMS.map((e) => [e.id, e]),
) as Record<Ecosystem, (typeof ECOSYSTEMS)[number]>;

export const SOURCE_LABEL: Record<ToolSource, string> = {
  rigg: APP_NAME,
  'node-installer': 'Node.js installer',
  'npm-global': 'npm -g',
  'nvm-windows': 'nvm-windows',
  fnm: 'fnm',
  volta: 'Volta',
  chocolatey: 'Chocolatey',
  scoop: 'Scoop',
  winget: 'winget',
  'bun-installer': 'Bun installer',
  'pnpm-standalone': 'pnpm standalone',
  other: 'Other',
};

// "Outside rigg" rule: an installed tool whose source is not rigg and not one of the
// two sources that are expected for a plain Node setup (the official Node installer,
// which owns node/npm/npx/corepack, and `npm -g`, which owns the npm globals). Anything
// else (Chocolatey, Scoop, winget, nvm, a standalone pnpm...) is a different manager
// that rigg does not control, so it can conflict with what rigg installs later.
function isOutside(tool: ToolReport): boolean {
  const s = tool.source;
  return tool.installed && s !== null && s !== 'rigg' && s !== 'npm-global' && s !== 'node-installer';
}

export function deriveRows(report: GlobalToolsReport, updates: PackageUpdate[] | null): Row[] {
  const nodeVersion = report.node?.version ?? null;
  // A tool whose package manager is not on PATH is never shown, anywhere.
  const unavailable = new Set(report.ecosystems.filter((e) => !e.available).map((e) => e.id));
  return report.tools
    .filter((t) => !unavailable.has(t.ecosystem))
    .map((tool) => {
      let status: RowStatus = 'none';
      let latest: string | null = null;
      if (tool.installed) {
        status = 'installed';
        // Outside rigg / updates are npm rules; cargo, pipx and friends own their tools.
        if (tool.ecosystem === 'npm') {
          if (isOutside(tool)) {
            // Updates come from `npm outdated -g`, which says nothing about a tool owned by another manager.
            status = 'outside';
          } else if (tool.package && updates) {
            const u = updates.find((x) => x.package === tool.package && x.latest !== x.current);
            if (u) {
              status = 'update';
              latest = u.latest;
            }
          }
        }
      }

      const notes: string[] = [];
      if (tool.shadowed.length > 0) notes.push(`Also found at ${tool.shadowed.join(', ')}`);
      if (tool.installed && tool.ecosystem === 'npm') {
        if (tool.kind === 'standalone') notes.push('Shared by every Node version');
        // npm's own global folder (%APPDATA%\npm) is not inside any Node version; only globals
        // reached through rigg (or another per-version manager) live under the active Node.
        else if (tool.kind === 'npm-global' && tool.source === 'npm-global')
          notes.push(`In npm's global folder, outside ${APP_NAME}`);
        else if (tool.kind === 'npm-global' && nodeVersion) notes.push(`Installed under Node ${nodeVersion}`);
      }
      if (!tool.inCatalog && tool.ecosystem === 'npm') notes.unshift('Found on PATH');
      return { tool, status, latest, notes };
    });
}

export function matchesQuery(row: Row, q: string): boolean {
  if (!q) return true;
  const t = row.tool;
  return [t.name, t.package ?? '', t.bin, t.id].some((s) => s.toLowerCase().includes(q));
}

export function inFilter(row: Row, f: FilterId): boolean {
  if (row.status === 'none') return false;
  return f === 'all' || row.status === 'update';
}

export interface RowGroup {
  id: ToolGroup;
  label: string;
  rows: Row[];
}

/** Rows split into display groups, in GROUPS order. Groups with no rows are dropped. */
export function groupRows(rows: Row[]): RowGroup[] {
  return GROUPS.map((g) => ({ ...g, rows: rows.filter((r) => r.tool.group === g.id) })).filter(
    (g) => g.rows.length > 0,
  );
}

/** The main table: installed tools only, narrowed by search and tab. `q` must be lower-case. */
export function mainList(rows: Row[], q: string, filter: FilterId): Row[] {
  return rows.filter((r) => matchesQuery(r, q) && inFilter(r, filter));
}

/** Tab counts for installed tools, after search. */
export function filterCounts(rows: Row[], q: string): Record<FilterId, number> {
  return { all: mainList(rows, q, 'all').length, updates: mainList(rows, q, 'updates').length };
}

/** The opt-in "Add a tool" list: catalog tools the user does not have. `q` must be lower-case. */
export function browseList(rows: Row[], q: string): Row[] {
  return rows.filter((r) => r.status === 'none' && matchesQuery(r, q));
}

export interface EcosystemSection {
  id: Ecosystem;
  label: string;
  rows: Row[];
  /** npm keeps its Runtime / Framework / Utility split; every other ecosystem is one flat list. */
  groups: RowGroup[];
}

/** Ecosystems ordered by how many installed tools `all` has in each, most first; ties keep canonical order. */
export function ecosystemOrder(all: Row[]): Ecosystem[] {
  const count = new Map<Ecosystem, number>();
  for (const r of all) if (r.status !== 'none') count.set(r.tool.ecosystem, (count.get(r.tool.ecosystem) ?? 0) + 1);
  return ECOSYSTEMS.map((e) => e.id).sort((a, b) => (count.get(b) ?? 0) - (count.get(a) ?? 0));
}

/**
 * Rows split by ecosystem, then (npm only) by group. Sections with no rows are dropped, so an
 * ecosystem the user does not use never appears. Section order comes from `all` (the unfiltered
 * rows) so searching does not reshuffle the page.
 */
export function groupByEcosystem(rows: Row[], all: Row[] = rows): EcosystemSection[] {
  return ecosystemOrder(all)
    .map((id) => {
      const inEco = rows.filter((r) => r.tool.ecosystem === id);
      const meta = ECOSYSTEM[id];
      const groups = id === 'npm' ? groupRows(inEco) : [{ id: 'utility' as const, label: meta.label, rows: inEco }];
      return { id, label: meta.label, rows: inEco, groups };
    })
    .filter((s) => s.rows.length > 0);
}

/** "npm -g", "npm -g and cargo install", "a, b and c": how the shown tools were installed. */
export function installedWith(sections: { id: Ecosystem }[]): string {
  const parts = sections.map((s) => ECOSYSTEM[s.id].installWith);
  if (parts.length <= 1) return parts.join('');
  return `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
}
