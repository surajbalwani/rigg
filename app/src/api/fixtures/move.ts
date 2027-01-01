import type { Left } from '../jobs';
import type { MoveGroup, MoveScan, Tool } from '../move';
import { savePc, storedPc, type FakePc } from './sandbox';
import { getFakeSetup } from './setup';

// Browser-dev stand-in for `move_scan` and what the move job changes. `?move=<case>` picks the PC; in developer
// mode it is the situation that was started.

export type MoveCase = 'nvm' | 'installer' | 'both' | 'declined' | 'copy-failed' | 'none';
const CASES: MoveCase[] = ['nvm', 'installer', 'both', 'declined', 'copy-failed', 'none'];

const NVM_ROOT = 'C:\\Users\\you\\AppData\\Roaming\\nvm';
const NODE_DIR = 'C:\\Program Files\\nodejs';
const TOOL_NAMES = [
  'typescript',
  '@angular/cli',
  'nodemon',
  'pm2',
  'serve',
  'eslint',
  'prettier',
  'vite',
  'yarn',
  'pnpm',
  'tsx',
  'cowsay',
];

const tools = (names: string[]): Tool[] => names.map((name) => ({ name, version: null }));
const full = (v: string): string => (v.split('.').length === 3 ? v : `${v}.0.0`);

const nvmGroup = (versions: string[], names: string[]): MoveGroup => ({
  id: `nvm-windows|${NVM_ROOT.toLowerCase()}`,
  toolchain: 'node',
  source: 'nvm-windows',
  name: 'nvm',
  root: NVM_ROOT,
  versions: versions.map((version, i) => ({ version, dir: `${NVM_ROOT}\\v${version}`, active: i === 0 })),
  tools: tools(names),
  wholeManager: true,
  removal: 'auto',
  step: { text: 'Uninstall NVM for Windows in Windows Settings > Apps.', command: null, openApps: true },
});

const installerGroup = (version: string): MoveGroup => ({
  id: `node-installer|${NODE_DIR.toLowerCase()}`,
  toolchain: 'node',
  source: 'node-installer',
  name: 'the Node.js installer',
  root: NODE_DIR,
  versions: [{ version, dir: NODE_DIR, active: false }],
  tools: [],
  wholeManager: true,
  removal: 'auto',
  step: { text: 'Uninstall Node.js in Windows Settings > Apps.', command: null, openApps: true },
});

interface Pc {
  groups: MoveGroup[];
  sharedTools: Tool[];
  /** What goes wrong. */
  copyFails: boolean;
  /** How many more times Windows permission is declined. */
  declines: number;
}

const fine = { copyFails: false, declines: 0 };

function fromCase(name: MoveCase): Pc {
  const nvm = () => nvmGroup(['22.24.0', '20.19.5'], TOOL_NAMES);
  const installer = () => installerGroup('24.22.3');
  const shared = () => tools(['npm-check-updates', 'http-server']);
  switch (name) {
    case 'nvm':
      return { ...fine, groups: [nvm()], sharedTools: [] };
    case 'installer':
      return { ...fine, groups: [installer()], sharedTools: shared() };
    case 'both':
      return { ...fine, groups: [nvm(), installer()], sharedTools: shared() };
    case 'declined':
      return { ...fine, declines: 1, groups: [installer()], sharedTools: shared() };
    case 'copy-failed':
      return { ...fine, copyFails: true, groups: [nvm()], sharedTools: [] };
    case 'none':
      return { ...fine, groups: [], sharedTools: [] };
  }
}

function fromSandbox(pc: FakePc): Pc {
  const nvm = pc.installs.filter((i) => i.kind === 'nvm-windows');
  const node = pc.installs.find((i) => i.kind === 'node-installer');
  const versions = nvm.map((i) => full(i.version)).reverse(); // the one added last is active
  const groups: MoveGroup[] = [];
  if (nvm.length > 0) groups.push(nvmGroup(versions, [...new Set(nvm.flatMap((i) => i.globals))]));
  if (node) groups.push(installerGroup(full(node.version)));
  return {
    groups,
    sharedTools: tools(node?.globals ?? []),
    copyFails: pc.failures.copy,
    declines: pc.failures.permission ? Infinity : 0,
  };
}

function initial(): Pc {
  const sandbox = storedPc();
  if (sandbox) return fromSandbox(sandbox);
  const asked = new URLSearchParams(window.location.search).get('move');
  return fromCase(CASES.find((c) => c === asked) ?? 'nvm');
}

export class FakeMove {
  private pc: Pc;
  private rigg: MoveScan['rigg'] = { versions: [], tools: [], default: null };
  /** Multiplies the simulated delays; 0 resolves as fast as the event loop allows. */
  private scale: number;

  constructor(name?: MoveCase, scale = 1) {
    this.pc = name ? fromCase(name) : initial();
    this.scale = scale;
  }

  get copyFails(): boolean {
    return this.pc.copyFails;
  }

  /** Versions that were installed in the app before. */
  riggHas(...versions: string[]): void {
    this.rigg = { ...this.rigg, versions, default: versions[0] ?? null };
  }

  async scan(): Promise<MoveScan> {
    await new Promise((r) => setTimeout(r, 150 * this.scale));
    const { groups, sharedTools } = this.pc;
    const needsPath = !getFakeSetup().onUserPath();
    return {
      id: JSON.stringify([groups, sharedTools, needsPath]),
      groups,
      sharedTools,
      sharedDir: sharedTools.length > 0 ? 'C:\\Users\\you\\AppData\\Roaming\\npm' : null,
      needsPath,
      asksPermission: groups.length > 0,
      rigg: this.rigg,
    };
  }

  /** The end of a move job: takes away what could be removed and says what is left. */
  finish(versions: string[], names: string[]): Left[] {
    const left: Left[] = [];
    const kept: MoveGroup[] = [];
    for (const group of this.pc.groups) {
      if (group.source !== 'node-installer' || this.pc.declines === 0) continue;
      this.pc.declines--;
      kept.push(group);
      left.push({
        group: group.id,
        name: 'Node.js',
        reason: 'declined',
        message: 'You said no to Windows, so Node.js is still installed.',
        step: group.step,
        retry: true,
      });
    }
    this.pc = { ...this.pc, groups: kept, sharedTools: kept.length > 0 ? this.pc.sharedTools : [] };
    this.rigg = {
      versions: [...new Set([...this.rigg.versions, ...versions])],
      tools: [...new Set([...this.rigg.tools, ...names])],
      default: this.rigg.default ?? versions[0] ?? null,
    };
    const setup = getFakeSetup();
    setup.addToPath();
    if (!kept.some((g) => g.source === 'node-installer')) setup.setShadows([]);
    const sandbox = storedPc();
    if (sandbox) {
      const installs = sandbox.installs.filter((i) => kept.some((g) => g.source === i.kind));
      savePc({ installs, onPath: true });
    }
    return left;
  }
}

let fake: FakeMove | null = null;

export function getFakeMove(): FakeMove {
  fake ??= new FakeMove();
  return fake;
}

export function resetFakeMove(next: FakeMove | null = null): void {
  fake = next;
}
