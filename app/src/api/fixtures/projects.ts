import { fakeResolve, getFakeRunner } from '../fakeJobs';
import type { NeededInstall, Project, ProjectFolders, ProjectsReport } from '../projects';

/** The browser stand-in for `projects_*`. `?projects=none|empty|ready|many` in the URL picks the situation. */
export type ProjectsCase = 'none' | 'empty' | 'ready' | 'many' | 'mixed';

const CASES: ProjectsCase[] = ['none', 'empty', 'ready', 'many', 'mixed'];
const ROOT = 'C:\\code';

type Wanted = [name: string, spec: string | null];

const READY: Wanted[] = [
  ['admin-panel', '24'],
  ['billing', '22'],
  ['blog', 'lts/*'],
  ['design-system', '>=20'],
  ['docs-site', '22.23.5'],
  ['mobile-api', '20'],
  ['storefront', '24.22.3'],
  ['web-app', '22'],
  ['worker', '20.19.5'],
];
const MISSING: Wanted[] = [
  ['legacy-shop', '18'],
  ['reports', '18'],
  ['preview-lab', '26'],
];
const UNSET: Wanted[] = [
  ['notes', null],
  ['playground', null],
  ['scripts', null],
  ['sketches', null],
];

function wanted(mode: ProjectsCase): Wanted[] {
  if (mode === 'none' || mode === 'empty') return [];
  if (mode === 'ready')
    return [
      ...READY,
      ...READY.slice(0, 7).map(([n, s]): Wanted => [`${n}-next`, s]), // 16 in all
    ];
  if (mode === 'many') {
    const pool = [...MISSING, ...READY, ...UNSET];
    return Array.from({ length: 100 }, (_, i): Wanted => {
      const [name, spec] = pool[i % pool.length];
      return [`${name}-${String(i + 1).padStart(3, '0')}`, spec];
    });
  }
  return [...MISSING, ...READY, ...UNSET];
}

const byName = (a: Project, b: Project) =>
  a.name.toLowerCase().localeCompare(b.name.toLowerCase()) || a.path.toLowerCase().localeCompare(b.path.toLowerCase());

export class FakeProjects {
  private folders: string[];
  private mode: ProjectsCase;
  constructor(mode: ProjectsCase = 'mixed') {
    this.mode = mode;
    this.folders = mode === 'none' ? [] : [ROOT];
  }

  addFolder(): ProjectFolders {
    if (!this.folders.includes(ROOT)) this.folders.push(ROOT);
    if (this.mode === 'none') this.mode = 'mixed';
    return { folders: [...this.folders] };
  }

  removeFolder(path: string): ProjectFolders {
    this.folders = this.folders.filter((f) => f !== path);
    return { folders: [...this.folders] };
  }

  scan(): ProjectsReport {
    const runner = getFakeRunner();
    const installed = runner
      .installed()
      .filter((v) => v.source === 'rigg')
      .map((v) => v.version);
    const projects = (this.folders.includes(ROOT) ? wanted(this.mode) : [])
      .map(([name, written]): Project => {
        const path = `${ROOT}\\${name}`;
        const spec = runner.pins.get(path) ?? written;
        const base = { toolchain: 'node' as const, name, path, spec, file: spec && `${path}\\.nvmrc`, version: null };
        if (spec === null) return { ...base, status: 'unset' };
        const resolved = fakeResolve(spec);
        if (resolved.version === null) return { ...base, status: 'unclear' };
        const version = newestMatch(spec, installed);
        return version ? { ...base, status: 'ready', version } : { ...base, status: 'missing' };
      })
      .sort(byName);

    const installs: NeededInstall[] = [];
    for (const p of projects) {
      if (p.status !== 'missing') continue;
      const version = fakeResolve(p.spec!).version!;
      const same = installs.find((i) => i.version === version);
      if (same) same.projects.push(p.path);
      else installs.push({ spec: version, version, projects: [p.path] });
    }
    installs.sort((a, b) => b.spec.localeCompare(a.spec, undefined, { numeric: true }));

    return { folders: this.folders.map((path) => ({ path, found: true })), projects, installs, truncated: false };
  }
}

/** The newest installed version the spec accepts. */
function newestMatch(spec: string, installed: string[]): string | null {
  const s = spec.trim().toLowerCase().replace(/^v/, '');
  const min = /^>=\s*(\d+)$/.exec(s)?.[1];
  const ok = installed.filter((v) => {
    if (min) return Number(v.split('.')[0]) >= Number(min);
    if (/^\d+(\.\d+){0,2}$/.test(s)) return v === s || v.startsWith(`${s}.`);
    return v === fakeResolve(spec).version;
  });
  return ok.sort((a, b) => a.localeCompare(b, undefined, { numeric: true })).at(-1) ?? null;
}

let fake: FakeProjects | null = null;

export function getFakeProjects(): FakeProjects {
  if (!fake) {
    const asked = new URLSearchParams(globalThis.location?.search ?? '').get('projects');
    fake = new FakeProjects(CASES.find((c) => c === asked) ?? 'mixed');
  }
  return fake;
}

export function resetFakeProjects(next: FakeProjects | null = null): void {
  fake = next;
}
