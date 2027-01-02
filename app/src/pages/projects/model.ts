import type { NeededInstall, Project } from '../../api/projects';
import type { JobView } from '../../state/jobsReducer';
import { isActive } from '../../state/jobsReducer';

const major = (s: string): string => /^v?(\d+)/.exec(s)?.[1] ?? s;

/** "a", "a and b", "a, b and c". */
const list = (items: string[]): string =>
  items.length < 2 ? items.join('') : `${items.slice(0, -1).join(', ')} and ${items.at(-1)}`;

/** The short name of each needed version: the major number, or the full version when two share it. */
export function installNames(installs: NeededInstall[]): string[] {
  const full = installs.map((i) => i.version ?? i.spec);
  const majors = full.map(major);
  return full.map((v, i) => (majors.indexOf(majors[i]) === majors.lastIndexOf(majors[i]) ? majors[i] : v));
}

export const installLine = (installs: NeededInstall[]): string => `Installs Node.js ${list(installNames(installs))}.`;

export const installLabel = (count: number): string =>
  count === 1 ? 'Install' : count === 2 ? 'Install both' : 'Install all';

export const missingHeading = (count: number): string =>
  count === 1 ? "1 project needs a Node.js you don't have" : `${count} projects need a Node.js you don't have`;

export const unsaidLine = (count: number): string =>
  count === 1
    ? "1 project doesn't say which version it needs."
    : `${count} projects don't say which version they need.`;

export function statusText(p: Project): string {
  if (p.status === 'ready') return p.version ?? '';
  if (p.status === 'missing') return `Needs ${p.spec}`;
  return p.status === 'unclear' ? `Says ${p.spec}` : 'No version set';
}

export function matches(p: Project, query: string): boolean {
  const q = query.trim().toLowerCase();
  return [p.name, p.path, p.spec ?? '', p.version ?? ''].some((s) => s.toLowerCase().includes(q));
}

/** The job that says how each needed install is going: a running one, else the latest that really started. */
export function installJobs(installs: NeededInstall[], jobs: JobView[]): { spec: string; job: JobView }[] {
  return installs.flatMap(({ spec }) => {
    const mine = jobs.filter((j) => j.request?.kind === 'install' && j.request.spec === spec);
    const job = mine.find(isActive) ?? mine.find((j) => j.error?.code !== 'busy');
    return job ? [{ spec, job }] : [];
  });
}
