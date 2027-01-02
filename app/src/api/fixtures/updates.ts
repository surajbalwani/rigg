import { getFakeRunner } from '../fakeJobs';
import type { UpdateStatus } from '../updates';

/** The browser stand-in for `update_*`. `?update=off|idle|available|downloading|ready|failed` picks where it starts. */
export type UpdateCase = 'off' | 'idle' | 'available' | 'downloading' | 'ready' | 'failed';

const CASES: UpdateCase[] = ['off', 'idle', 'available', 'downloading', 'ready', 'failed'];
const CURRENT = '0.1.0';
const NEXT = '0.2.0';

const START: Record<UpdateCase, UpdateStatus['state']> = {
  off: { kind: 'off' },
  idle: { kind: 'idle', checked: false },
  available: { kind: 'available', version: NEXT },
  downloading: { kind: 'downloading', version: NEXT, percent: 40 },
  ready: { kind: 'ready', version: NEXT },
  failed: { kind: 'failed', message: 'Could not reach github.com. Check your connection.' },
};

export class FakeUpdates {
  private current = CURRENT;
  private auto: boolean;
  private state: UpdateStatus['state'];
  private scale: number;
  private subs = new Set<(s: UpdateStatus) => void>();

  constructor(kind: UpdateCase = 'idle', scale = 1) {
    this.state = START[kind];
    this.auto = kind !== 'available'; // something found and not downloaded means downloading by itself is off
    this.scale = scale;
  }

  status(): UpdateStatus {
    return { current: this.current, auto: this.auto, state: this.state };
  }

  subscribe(cb: (s: UpdateStatus) => void): () => void {
    this.subs.add(cb);
    return () => {
      this.subs.delete(cb);
    };
  }

  private set(state: UpdateStatus['state']): void {
    this.state = state;
    for (const cb of [...this.subs]) cb(this.status());
  }

  private wait(ms: number): Promise<void> {
    return new Promise((resolve) => setTimeout(resolve, ms * this.scale));
  }

  check(): UpdateStatus {
    this.set({ kind: 'checking' });
    void this.wait(700).then(() => this.set({ kind: 'idle', checked: true }));
    return this.status();
  }

  download(): UpdateStatus {
    this.set({ kind: 'downloading', version: NEXT, percent: 0 });
    void (async () => {
      for (const percent of [25, 50, 75, 100]) {
        await this.wait(400);
        this.set({ kind: 'downloading', version: NEXT, percent });
      }
      this.set({ kind: 'ready', version: NEXT });
    })();
    return this.status();
  }

  restart(): Promise<void> {
    const busy = getFakeRunner()
      .list()
      .some((j) => j.state === 'queued' || j.state === 'running');
    if (busy) return Promise.reject('Wait for the running job to finish, then restart.');
    if (this.state.kind === 'ready') this.current = this.state.version;
    this.set({ kind: 'idle', checked: false });
    return Promise.resolve();
  }

  setAuto(auto: boolean): UpdateStatus {
    this.auto = auto;
    this.set(this.state);
    return this.status();
  }
}

let fake: FakeUpdates | null = null;

export function getFakeUpdates(): FakeUpdates {
  if (!fake) {
    const asked = new URLSearchParams(globalThis.location?.search ?? '').get('update');
    fake = new FakeUpdates(CASES.find((c) => c === asked) ?? 'idle');
  }
  return fake;
}

export function resetFakeUpdates(next: FakeUpdates | null = null): void {
  fake = next;
}
