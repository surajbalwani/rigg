import { SandboxCallError, type Failures, type SandboxKind, type SandboxStatus } from '../sandbox';

// Browser-dev stand-in for the sandbox commands: active only with `?dev=1` in the URL. The pretend PC is kept in
// sessionStorage, so it is still there after the page reloads into the chosen situation.

const KEY = 'rigg.fakeSandbox';
const NONE: Failures = { copy: false, permission: false, offline: false };

export interface FakePc {
  installs: SandboxStatus['installs'];
  failures: Failures;
  /** rigg's shims are on the pretend user PATH. */
  onPath: boolean;
}

const active = (): boolean => new URLSearchParams(window.location.search).get('dev') === '1';

const emptyPc = (): FakePc => ({ installs: [], failures: NONE, onPath: false });

/** The pretend PC, or null when developer mode is off or nothing has been started yet. */
export function storedPc(): FakePc | null {
  if (!active()) return null;
  const raw = sessionStorage.getItem(KEY);
  return raw ? (JSON.parse(raw) as FakePc) : null;
}

export function savePc(change: Partial<FakePc>): FakePc {
  const pc = { ...(storedPc() ?? emptyPc()), ...change };
  sessionStorage.setItem(KEY, JSON.stringify(pc));
  return pc;
}

export class FakeSandbox {
  /** Multiplies the simulated delays; 0 resolves as fast as the event loop allows. */
  constructor(private scale = 1) {}

  async status(): Promise<SandboxStatus> {
    return this.snapshot();
  }

  async reset(): Promise<SandboxStatus> {
    await this.change(500);
    savePc(emptyPc());
    return this.snapshot();
  }

  async add(kind: SandboxKind, version: string, globals: boolean): Promise<SandboxStatus> {
    await this.change(1200);
    const dir =
      kind === 'node-installer' ? 'C:\\dev\\sandbox\\Program Files\\nodejs' : `C:\\dev\\sandbox\\nvm\\v${version}`;
    // Only one Node installer can exist; nvm keeps every version.
    const others = (storedPc() ?? emptyPc()).installs.filter(
      (i) => i.kind !== kind || (kind === 'nvm-windows' && i.version !== version),
    );
    savePc({ installs: [...others, { kind, version, dir, globals: globals ? ['cowsay', 'semver'] : [] }] });
    return this.snapshot();
  }

  async fail(failures: Failures): Promise<SandboxStatus> {
    await this.change(100);
    savePc({ failures });
    return this.snapshot();
  }

  private async change(ms: number): Promise<void> {
    if (!active()) throw new SandboxCallError({ code: 'not-active', message: 'Developer mode is off.', hint: null });
    await new Promise((r) => setTimeout(r, ms * this.scale));
  }

  private snapshot(): SandboxStatus {
    const { installs, failures } = storedPc() ?? emptyPc();
    return { active: active(), root: active() ? 'C:\\dev\\sandbox' : null, installs, failures };
  }
}

let fake: FakeSandbox | null = null;

export function getFakeSandbox(): FakeSandbox {
  fake ??= new FakeSandbox();
  return fake;
}

export function resetFakeSandbox(next: FakeSandbox | null = null): void {
  fake = next;
}
