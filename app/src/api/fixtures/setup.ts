import type { DoctorCheck, DoctorReport, SetupResult, SetupStatus, Shadow } from '../setup';
import { SetupCallError } from '../setup';

// Browser-dev stand-in for the Rust setup commands (`npm run dev`, tests): a PC that is not set up yet, with
// the Node.js installer's folder on the machine PATH. apply/undo flip the state in memory.

export const SHIMS_DIR = 'C:\\Users\\you\\AppData\\Local\\rigg\\shims';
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
}

export class FakeSetup {
  scale: number;
  private path: string;
  private shimsReady = false;
  private shadows: Shadow[];
  private failure: SetupCallError | null = null;

  constructor(opts: FakeSetupOptions = {}) {
    this.scale = opts.scale ?? 1;
    this.path = opts.userPath ?? OLD_USER_PATH;
    this.shadows = opts.shadows ?? [FIXTURE_SHADOW];
  }

  /** The next command rejects with this error once. */
  failNext(error: SetupCallError): void {
    this.failure = error;
  }

  /** Simulates another program editing the user PATH after the preview was shown. */
  editUserPath(next: string): void {
    this.path = next;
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
        ? { id: 'shims', toolchain: null, status: 'ok', message: `Shims are up to date in ${SHIMS_DIR}.`, fix: null }
        : {
            id: 'shims',
            toolchain: null,
            status: 'fail',
            message: `Shims are not set up in ${SHIMS_DIR}.`,
            fix: 'Open Set up rigg and confirm.',
          },
      s.userPath.onUserPath
        ? { id: 'path', toolchain: null, status: 'ok', message: 'The shims folder is on your user PATH.', fix: null }
        : {
            id: 'path',
            toolchain: null,
            status: 'warn',
            message: 'The shims folder is not on your user PATH yet.',
            fix: 'Open Set up rigg and confirm.',
          },
      ...s.shadowedBy.map<DoctorCheck>((d) => ({
        id: 'shadowing',
        toolchain: d.toolchain,
        status: 'warn',
        message: `${d.dir} is on the ${d.scope} PATH and comes before rigg's shims.`,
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

export function getFakeSetup(): FakeSetup {
  if (!fake) {
    fake = new FakeSetup();
    (globalThis as { riggFakeSetup?: FakeSetup }).riggFakeSetup = fake;
  }
  return fake;
}

export function resetFakeSetup(next: FakeSetup | null = null): void {
  fake = next;
}
