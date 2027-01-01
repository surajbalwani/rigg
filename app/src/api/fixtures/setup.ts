import type { DoctorCheck, DoctorReport, SetupResult, SetupStatus, Shadow } from '../setup';
import { SetupCallError } from '../setup';
import { savePc, storedPc, type FakePc } from './sandbox';

// Browser-dev stand-in for the Rust setup commands (`npm run dev`, tests): a PC that is not set up yet, with
// the Node.js installer's folder on the machine PATH. apply/undo flip the state in memory.

export const SHIMS_DIR = 'C:\\Users\\you\\AppData\\Local\\rigg\\bin';
export const SHIM_SOURCE = 'C:\\Program Files\\rigg\\rigg-shim.exe';
export const OLD_USER_PATH = [
  'C:\\Users\\you\\AppData\\Local\\Microsoft\\WindowsApps',
  'C:\\Users\\you\\AppData\\Roaming\\npm',
  'C:\\Users\\you\\.cargo\\bin',
].join(';');

export const FIXTURE_SHADOW: Shadow = {
  toolchain: 'node',
  dir: 'C:\\Program Files\\nodejs',
  scope: 'machine',
  source: 'node-installer',
  fix: 'Uninstall Node.js from Windows Settings > Apps (after adopting it into rigg), or remove C:\\Program Files\\nodejs from the system PATH (needs admin).',
  fixAdopted:
    'Uninstall Node.js from Windows Settings > Apps, or remove C:\\Program Files\\nodejs from the system PATH (needs admin).',
};

const SHIM_NAMES = ['node.exe', 'npm.exe', 'npx.exe'];

const splitPath = (p: string): string[] => p.split(';').filter((s) => s !== '');
const same = (a: string, b: string): boolean =>
  a.replace(/\\+$/, '').toLowerCase() === b.replace(/\\+$/, '').toLowerCase();

export interface FakeSetupOptions {
  /** Multiplies the simulated delays; 0 resolves as fast as the event loop allows. */
  scale?: number;
  userPath?: string;
  shadows?: Shadow[];
  /** Already set up: the shims are written and first on the user PATH. */
  ready?: boolean;
  /** Told after apply and undo whether the shims folder is on the user PATH. */
  onPathChange?: (onUserPath: boolean) => void;
}

export class FakeSetup {
  scale: number;
  private path: string;
  private shimsReady = false;
  private shadows: Shadow[];
  private failure: SetupCallError | null = null;
  private onPathChange?: (onUserPath: boolean) => void;

  constructor(opts: FakeSetupOptions = {}) {
    this.scale = opts.scale ?? 1;
    this.path = opts.userPath ?? OLD_USER_PATH;
    this.shadows = opts.shadows ?? [FIXTURE_SHADOW];
    this.onPathChange = opts.onPathChange;
    if (opts.ready) {
      this.path = `${SHIMS_DIR};${this.path}`;
      this.shimsReady = true;
    }
  }

  /** The next command rejects with this error once. */
  failNext(error: SetupCallError): void {
    this.failure = error;
  }

  /** Simulates another program editing the user PATH after the preview was shown. */
  editUserPath(next: string): void {
    this.path = next;
  }

  /** Simulates the user removing (or adding) an install outside the app. */
  setShadows(next: Shadow[]): void {
    this.shadows = next;
  }

  /** rigg's folder is on the pretend user PATH. */
  onUserPath(): boolean {
    return splitPath(this.path).some((e) => same(e, SHIMS_DIR));
  }

  /** What a move does when rigg isn't on PATH yet. */
  addToPath(): void {
    if (this.onUserPath()) return;
    this.path = [SHIMS_DIR, ...splitPath(this.path)].join(';');
    this.shimsReady = true;
    this.onPathChange?.(true);
  }

  /** Stands in for a visit to Windows Settings: the old install is uninstalled, and the window gets focus again. */
  async openAppsSettings(): Promise<void> {
    await this.sleep(800);
    this.maybeFail();
    this.setShadows([]);
    window.dispatchEvent(new Event('focus'));
  }

  /** The browser has no list of addresses, so it searches for the page. */
  async openInstallPage(toolchain: string): Promise<void> {
    window.open(`https://duckduckgo.com/?q=${encodeURIComponent(`${toolchain} official download`)}`, '_blank');
  }

  private sleep(ms: number): Promise<void> {
    return new Promise((r) => setTimeout(r, ms * this.scale));
  }

  private maybeFail(): void {
    if (this.failure) {
      const f = this.failure;
      this.failure = null;
      throw f;
    }
  }

  private snapshot(): SetupStatus {
    const entries = splitPath(this.path);
    const on = entries.some((e) => same(e, SHIMS_DIR));
    const state = !on ? 'not-set-up' : this.shimsReady ? 'ready' : 'needs-repair';
    return {
      state,
      shimsDir: SHIMS_DIR,
      shimSource: SHIM_SOURCE,
      shims: SHIM_NAMES.map((name) => ({ name, action: this.shimsReady ? 'up-to-date' : 'create' })),
      userPath: {
        current: this.path,
        proposed: on ? this.path : [SHIMS_DIR, ...entries].join(';'),
        afterUndo: entries.filter((e) => !same(e, SHIMS_DIR)).join(';'),
        onUserPath: on,
        first: entries.length > 0 && same(entries[0], SHIMS_DIR),
      },
      inThisProcess: false,
      shadowedBy: this.shadows,
      configuredDefaults: { node: '24.22.3' },
    };
  }

  async status(): Promise<SetupStatus> {
    await this.sleep(120);
    this.maybeFail();
    return this.snapshot();
  }

  async apply(expected: string): Promise<SetupResult> {
    await this.sleep(400);
    this.maybeFail();
    if (expected !== this.path) throw stale();
    const before = this.snapshot();
    this.path = before.userPath.proposed;
    const shimsWritten = before.shims.filter((s) => s.action !== 'up-to-date' || !this.shimsReady).map((s) => s.name);
    this.shimsReady = true;
    this.onPathChange?.(true);
    return {
      status: this.snapshot(),
      shimsWritten,
      pathChanged: before.userPath.proposed !== before.userPath.current,
      broadcast: true,
    };
  }

  async undo(expected: string): Promise<SetupResult> {
    await this.sleep(300);
    this.maybeFail();
    if (expected !== this.path) throw stale();
    const before = this.snapshot();
    this.path = before.userPath.afterUndo;
    this.onPathChange?.(false);
    return {
      status: this.snapshot(),
      shimsWritten: [],
      pathChanged: before.userPath.afterUndo !== before.userPath.current,
      broadcast: true,
    };
  }

  async doctor(): Promise<DoctorReport> {
    await this.sleep(500);
    this.maybeFail();
    const s = this.snapshot();
    const checks: DoctorCheck[] = [
      s.state === 'ready'
        ? { id: 'shims', toolchain: null, status: 'ok', message: "rigg's files are up to date", fix: null }
        : {
            id: 'shims',
            toolchain: null,
            status: 'fail',
            message: `some of rigg's files are missing: ${SHIM_NAMES.join(', ')}`,
            fix: 'Open Settings and press Add to PATH.',
          },
      s.userPath.onUserPath
        ? { id: 'path', toolchain: null, status: 'ok', message: 'rigg is on your PATH', fix: null }
        : {
            id: 'path',
            toolchain: null,
            status: 'warn',
            message: "rigg isn't on your PATH",
            fix: 'Open Settings and press Add to PATH.',
          },
      ...s.shadowedBy.map<DoctorCheck>((d) => ({
        id: 'shadowing',
        toolchain: d.toolchain,
        status: 'warn',
        message: `Windows finds ${d.dir}\\node.exe before rigg (source: ${d.source})`,
        fix: d.fix,
      })),
      { id: 'config', toolchain: null, status: 'ok', message: 'config.toml is valid.', fix: null },
      { id: 'default', toolchain: 'node', status: 'ok', message: "rigg's default Node.js is 24.22.3.", fix: null },
      {
        id: 'project',
        toolchain: 'node',
        status: 'warn',
        message: '~\\legacy\\shop pins Node.js 20.19.5, which reached end of life.',
        fix: 'Run: rigg pin 24 --dir ~\\legacy\\shop',
      },
    ];
    return { checks };
  }
}

const stale = () =>
  new SetupCallError({
    code: 'stale-preview',
    message: 'Your user PATH changed since the preview was shown.',
    hint: 'Review the new change and confirm again.',
  });

let fake: FakeSetup | null = null;

/** With developer mode on in the browser, the fake reports the situation that was started. */
function sandboxOptions(pc: FakePc | null): FakeSetupOptions {
  const onPathChange = (onPath: boolean) => {
    if (storedPc()) savePc({ onPath });
  };
  if (!pc) return { onPathChange };
  // Only the Node installer is on the system PATH, which is searched first; nvm's entries come after the shims.
  const shadows = pc.installs.some((i) => i.kind === 'node-installer') ? [FIXTURE_SHADOW] : [];
  return { shadows, ready: pc.onPath, onPathChange };
}

export function getFakeSetup(): FakeSetup {
  if (!fake) {
    fake = new FakeSetup(sandboxOptions(storedPc()));
    (globalThis as { riggFakeSetup?: FakeSetup }).riggFakeSetup = fake;
  }
  return fake;
}

export function resetFakeSetup(next: FakeSetup | null = null): void {
  fake = next;
}
