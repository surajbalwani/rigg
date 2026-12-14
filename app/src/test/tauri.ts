import { vi } from 'vitest';

/**
 * Shared Tauri mock. A test file opts in with:
 *
 *   vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);
 *   vi.mock('@tauri-apps/api/window', async () => (await import('../test/tauri')).windowMock);
 *
 *   vi.mock('@tauri-apps/api/event', async () => (await import('../test/tauri')).eventMock);
 *
 * Then use `setTauri(true|false)` and `invokeMock` / `windowHandle` in tests.
 * (vi.mock factories are hoisted, hence the dynamic import.)
 */
export const invokeMock = vi.fn();
export const isTauriMock = vi.fn(() => false);

export const windowHandle = {
  minimize: vi.fn(() => Promise.resolve()),
  toggleMaximize: vi.fn(() => Promise.resolve()),
  close: vi.fn(() => Promise.resolve()),
};

export const coreMock = {
  invoke: invokeMock,
  isTauri: isTauriMock,
};

/** Event bus mock for `@tauri-apps/api/event`: `listen` registers, `emitTauriEvent` delivers `{ payload }`. */
const listeners = new Map<string, Set<(e: { payload: unknown }) => void>>();
export const listenMock = vi.fn(async (name: string, cb: (e: { payload: unknown }) => void) => {
  const set = listeners.get(name) ?? new Set();
  set.add(cb);
  listeners.set(name, set);
  return () => {
    set.delete(cb);
  };
});
export const eventMock = { listen: listenMock };

export function emitTauriEvent(name: string, payload: unknown): void {
  for (const cb of [...(listeners.get(name) ?? [])]) cb({ payload });
}

export const listenerCount = (name: string): number => listeners.get(name)?.size ?? 0;

export const windowMock = {
  getCurrentWindow: () => windowHandle,
};

/** Pretend to run inside (true) or outside (false) the Tauri webview. */
export function setTauri(inside: boolean): void {
  isTauriMock.mockReturnValue(inside);
}

/** Reset call history and implementations; defaults to the browser path. */
export function resetTauriMocks(): void {
  listeners.clear();
  listenMock.mockClear();
  invokeMock.mockReset();
  isTauriMock.mockReset();
  isTauriMock.mockReturnValue(false);
  for (const fn of Object.values(windowHandle)) {
    fn.mockReset();
    fn.mockResolvedValue(undefined);
  }
}
