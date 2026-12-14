import { act, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { CHANGED_EVENT } from '../api/jobs';
import { SetupCallError, type SetupResult, type SetupStatus } from '../api/setup';
import { ToolchainsContext } from './toolchains';
import { SETUP_DISMISSED_KEY, SetupProvider, useSetup, type SetupValue } from './setup';
import { ctx } from '../test/toolchains';
import { makeSetup } from '../test/setupBuilders';
import { emitTauriEvent, invokeMock, listenerCount, resetTauriMocks, setTauri } from '../test/tauri';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('../test/tauri')).eventMock);

let value: SetupValue;
const rescan = vi.fn();
function Probe() {
  // The probe hands the hook's value to the test body, which reads it after render.
  // eslint-disable-next-line react-hooks/globals -- test helper, not app code
  value = useSetup();
  return (
    <p>
      {value.state.status === 'ready'
        ? `state:${value.state.setup.state}`
        : value.state.status === 'error'
          ? `error:${value.state.message}`
          : 'loading'}
    </p>
  );
}
const mount = () =>
  render(
    <ToolchainsContext.Provider value={ctx({ status: 'loading' }, { rescan })}>
      <SetupProvider>
        <Probe />
      </SetupProvider>
    </ToolchainsContext.Provider>,
  );

const result = (status: SetupStatus): SetupResult => ({
  status,
  shimsWritten: ['node.exe'],
  pathChanged: true,
  broadcast: true,
});

beforeEach(() => {
  resetTauriMocks();
  setTauri(true);
  rescan.mockReset();
  localStorage.clear();
});

describe('SetupProvider', () => {
  it('loads the status on mount', async () => {
    invokeMock.mockResolvedValue(makeSetup());
    mount();
    expect(screen.getByText('loading')).toBeInTheDocument();
    expect(await screen.findByText('state:not-set-up')).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('setup_status', undefined);
  });

  it('shows the failure and retries on refresh', async () => {
    invokeMock.mockRejectedValueOnce({ code: 'io', message: 'Registry unavailable', hint: null });
    mount();
    expect(await screen.findByText('error:Registry unavailable')).toBeInTheDocument();
    invokeMock.mockResolvedValue(makeSetup({ state: 'ready' }));
    act(() => value.refresh());
    expect(await screen.findByText('state:ready')).toBeInTheDocument();
  });

  it('refreshes when rigg://changed fires, and stops listening on unmount', async () => {
    invokeMock.mockResolvedValue(makeSetup());
    const { unmount } = mount();
    await screen.findByText('state:not-set-up');
    await waitFor(() => expect(listenerCount(CHANGED_EVENT)).toBe(1));
    invokeMock.mockResolvedValue(makeSetup({ state: 'ready' }));
    act(() => emitTauriEvent(CHANGED_EVENT, { toolchains: ['node'] }));
    expect(await screen.findByText('state:ready')).toBeInTheDocument();
    unmount();
    expect(listenerCount(CHANGED_EVENT)).toBe(0);
  });

  it('apply sends the PATH it was given, adopts the fresh status and rescans toolchains', async () => {
    invokeMock.mockResolvedValue(makeSetup());
    mount();
    await screen.findByText('state:not-set-up');
    invokeMock.mockResolvedValue(result(makeSetup({ state: 'ready' })));
    let r: SetupResult | undefined;
    await act(async () => {
      r = await value.apply('C:\\old');
    });
    expect(invokeMock).toHaveBeenLastCalledWith('apply_setup', { expectedUserPath: 'C:\\old' });
    expect(r?.pathChanged).toBe(true);
    expect(screen.getByText('state:ready')).toBeInTheDocument();
    expect(rescan).toHaveBeenCalled();
  });

  it('undo sends undo_setup and adopts the fresh status', async () => {
    invokeMock.mockResolvedValue(makeSetup({ state: 'ready' }));
    mount();
    await screen.findByText('state:ready');
    invokeMock.mockResolvedValue(result(makeSetup()));
    await act(async () => {
      await value.undo('C:\\cur');
    });
    expect(invokeMock).toHaveBeenLastCalledWith('undo_setup', { expectedUserPath: 'C:\\cur' });
    expect(screen.getByText('state:not-set-up')).toBeInTheDocument();
  });

  it('a stale preview reloads the status before rejecting with the error', async () => {
    invokeMock.mockResolvedValue(makeSetup());
    mount();
    await screen.findByText('state:not-set-up');
    const fresh = makeSetup({ userPath: { current: 'C:\\changed', proposed: 'S;C:\\changed' } });
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'apply_setup') throw { code: 'stale-preview', message: 'changed', hint: null };
      return fresh;
    });
    let err: unknown;
    await act(async () => {
      err = await value.apply('C:\\old').catch((e: unknown) => e);
    });
    expect(err).toBeInstanceOf(SetupCallError);
    expect((err as SetupCallError).error.code).toBe('stale-preview');
    expect(value.state.status === 'ready' && value.state.setup.userPath.current).toBe('C:\\changed');
  });

  it('other failures keep the old status and reject', async () => {
    invokeMock.mockResolvedValue(makeSetup());
    mount();
    await screen.findByText('state:not-set-up');
    invokeMock.mockRejectedValue({
      code: 'no-shim-source',
      message: 'rigg-shim.exe is missing',
      hint: 'Reinstall rigg',
    });
    let err: unknown;
    await act(async () => {
      err = await value.apply('x').catch((e: unknown) => e);
    });
    expect((err as SetupCallError).error.code).toBe('no-shim-source');
    expect(screen.getByText('state:not-set-up')).toBeInTheDocument();
  });

  it('treats a response without a state as an error instead of crashing', async () => {
    invokeMock.mockResolvedValue({ scanDir: 'x' });
    mount();
    expect(await screen.findByText('error:rigg returned an unexpected setup status.')).toBeInTheDocument();
  });

  it('remembers "Not now" in localStorage', async () => {
    invokeMock.mockResolvedValue(makeSetup());
    const { unmount } = mount();
    await screen.findByText('state:not-set-up');
    expect(value.dismissed).toBe(false);
    act(() => value.dismiss());
    expect(value.dismissed).toBe(true);
    expect(localStorage.getItem(SETUP_DISMISSED_KEY)).toBe('1');
    expect(SETUP_DISMISSED_KEY).toBe('rigg.setup.dismissed');
    unmount();
    mount();
    expect(value.dismissed).toBe(true);
  });

  it('still works when localStorage throws', async () => {
    invokeMock.mockResolvedValue(makeSetup());
    const get = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('denied');
    });
    const set = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('denied');
    });
    mount();
    await screen.findByText('state:not-set-up');
    expect(value.dismissed).toBe(false);
    act(() => value.dismiss());
    expect(value.dismissed).toBe(true);
    get.mockRestore();
    set.mockRestore();
  });
});
