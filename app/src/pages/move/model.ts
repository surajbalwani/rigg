// What the move window says and decides, from the scan alone (docs/api/move.md).
import type { Left, MoveStep } from '../../api/jobs';
import type { MoveGroup, MoveScan, Tool } from '../../api/move';
import { APP_NAME } from '../../brand';

/** "a", "a and b", "a, b and c", "a, b, c and 2 more". */
export function join(items: string[]): string {
  if (items.length > 3) return `${items.slice(0, 3).join(', ')} and ${items.length - 3} more`;
  if (items.length < 2) return items[0] ?? '';
  return `${items.slice(0, -1).join(', ')} and ${items[items.length - 1]}`;
}

const parts = (v: string): number[] => v.split('.').map(Number);
const byVersion = (a: string, b: string): number => {
  const [x, y] = [parts(a), parts(b)];
  return x[0] - y[0] || (x[1] ?? 0) - (y[1] ?? 0) || (x[2] ?? 0) - (y[2] ?? 0);
};

/** Major versions, oldest first; the full version where two share a major. */
export function versionsLabel(versions: string[]): string {
  const all = [...new Set(versions)].sort(byVersion);
  const shared = (v: string) => all.filter((o) => parts(o)[0] === parts(v)[0]).length > 1;
  return join(all.map((v) => (shared(v) ? v : String(parts(v)[0]))));
}

const plural = (n: number, word: string): string => `${n} ${word}${n === 1 ? '' : 's'}`;
const names = (tools: Tool[]): string[] => [...new Set(tools.map((t) => t.name))];

export const allVersions = (groups: MoveGroup[]): string[] => [
  ...new Set(groups.flatMap((g) => g.versions.map((v) => v.version))),
];
/** Every global tool once: those inside the installs and those in npm's shared folder. */
export const allTools = (scan: MoveScan): string[] =>
  names([...scan.groups.flatMap((g) => g.tools), ...scan.sharedTools]);

/** What was found, in one line. */
export function summary(scan: MoveScan): string {
  const tools = allTools(scan).length;
  const from = join(scan.groups.map((g) => g.name));
  const withTools = tools > 0 ? `, with ${plural(tools, 'global tool')}` : '';
  return `Node ${versionsLabel(allVersions(scan.groups))} from ${from}${withTools}.`;
}

export function question(scan: MoveScan): string {
  const one = allVersions(scan.groups).length === 1 && allTools(scan).length === 0;
  return `${summary(scan)} What should ${APP_NAME} do with ${one ? 'it' : 'them'}?`;
}

/** What removing this group takes away, as part of a sentence. */
export function goes(g: MoveGroup): string {
  if (g.source === 'node-installer') return 'the old Node.js';
  return g.wholeManager ? g.name : `${g.name}'s Node`;
}

const byRemoval = (scan: MoveScan, removal: MoveGroup['removal']) => scan.groups.filter((g) => g.removal === removal);

function byHand(scan: MoveScan): string {
  const manual = byRemoval(scan, 'manual');
  return manual.length > 0 ? ` You remove ${join(manual.map(goes))} yourself.` : '';
}

export function moveLine(scan: MoveScan): string {
  const versions = allVersions(scan.groups).length;
  const tools = allTools(scan).length;
  const theVersions = versions === 1 ? 'The version' : versions === 2 ? 'Both versions' : `All ${versions} versions`;
  const theTools =
    tools === 0 ? '' : tools === 1 ? ' and 1 tool' : tools === 2 ? ' and both tools' : ` and all ${tools} tools`;
  const come = versions === 1 && tools === 0 ? 'comes' : 'come';
  const auto = byRemoval(scan, 'auto');
  const removed = auto.length > 0 ? ` Then ${join(auto.map(goes))} ${auto.length > 1 ? 'are' : 'is'} removed.` : '';
  return `${theVersions}${theTools} ${come} along.${removed}${byHand(scan)}`;
}

export function freshLine(scan: MoveScan): string {
  const auto = byRemoval(scan, 'auto');
  const latest = 'you get the latest Node';
  if (auto.length === 0) return `Nothing comes along. You get the latest Node.${byHand(scan)}`;
  const versions = allVersions(auto).length;
  const tools = names([...auto.flatMap((g) => g.tools), ...scan.sharedTools]).length;
  const theVersions = versions === 1 ? 'version' : 'versions';
  const many = versions > 1 || tools > 0;
  const manager = auto.length === 1 && auto[0].wholeManager && auto[0].source !== 'node-installer' ? auto[0] : null;
  const what = manager
    ? tools > 0
      ? `${manager.name}, its ${theVersions} and tools are removed`
      : `${manager.name} and its ${theVersions} are removed`
    : `The old ${theVersions}${tools > 0 ? ' and tools' : ''} ${many ? 'are' : 'is'} removed`;
  return `Nothing comes along. ${what}, and ${latest}.${byHand(scan)}`;
}

/** The one notice after everything moved. */
export function doneNotice(versions: string[], tools: string[]): { title: string; detail: string } {
  const withTools = tools.length > 0 ? ` and ${plural(tools.length, 'tool')}` : '';
  const many = versions.length > 1 || tools.length > 0;
  return {
    title: `Node ${versionsLabel(versions)}${withTools} ${many ? 'are' : 'is'} in ${APP_NAME} now.`,
    detail: `Open a new terminal to use ${many ? 'them' : 'it'}.`,
  };
}

const DOING: Record<MoveStep, (name: string) => string> = {
  install: (name) => `Installing ${name}`,
  copy: (name) => `Copying ${name}`,
  tools: () => 'Copying your global tools',
  path: () => `Adding ${APP_NAME} to PATH`,
  remove: (name) => `Removing ${name}`,
};
export const stepText = (step: MoveStep, name: string): string => DOING[step](name);

/** One thing to do by hand. */
export interface HandStep {
  id: string;
  title: string;
  command: string | null;
  done: boolean;
  /** The app can do this one itself, with a button. */
  path: boolean;
  openApps: boolean;
}

/** `start` is what was found when the steps were shown; `now` is the latest scan, which ticks them off. */
export function buildSteps(start: MoveScan, now: MoveScan): HandStep[] {
  const step = (s: Partial<HandStep> & Pick<HandStep, 'id' | 'title' | 'done'>): HandStep => ({
    command: null,
    path: false,
    openApps: false,
    ...s,
  });
  const tools = allTools(start);
  const { rigg: inApp } = now;
  // The order matters: the command only works once it is on PATH, and `npm` is the old one until that is gone.
  return [
    ...(start.needsPath
      ? [step({ id: 'path', title: `Add ${APP_NAME} to PATH`, path: true, done: !now.needsPath })]
      : []),
    ...allVersions(start.groups).map((v) =>
      step({
        id: `version ${v}`,
        title: `Get Node ${v}`,
        command: `${APP_NAME} install ${v}`,
        done: inApp.versions.includes(v),
      }),
    ),
    ...start.groups.map((g) =>
      step({
        id: g.id,
        title: g.step.text,
        command: g.step.command,
        openApps: g.step.openApps,
        done: !now.groups.some((n) => n.id === g.id),
      }),
    ),
    ...(tools.length > 0
      ? [
          step({
            id: 'tools',
            title: 'Get your global tools',
            command: `npm install -g ${tools.join(' ')}`,
            done: tools.every((t) => inApp.tools.includes(t)),
          }),
        ]
      : []),
  ];
}

/** What was found when the steps were first shown, plus whatever is new since. */
export function mergeScans(saved: MoveScan, now: MoveScan): MoveScan {
  const groups = [...saved.groups, ...now.groups.filter((g) => !saved.groups.some((s) => s.id === g.id))];
  const shared = [
    ...saved.sharedTools,
    ...now.sharedTools.filter((t) => !saved.sharedTools.some((s) => s.name === t.name)),
  ];
  return { ...now, groups, sharedTools: shared, needsPath: saved.needsPath || now.needsPath };
}

export function leftLine(left: Left): string {
  if (left.reason === 'declined' && left.group?.startsWith('node-installer|'))
    return 'Node.js is still installed, so Windows will keep using it.';
  return left.message;
}
