import { beforeEach, describe, expect, it, vi } from 'vitest';
import { loadAppInfo } from './appInfo';
import { invokeMock, resetTauriMocks, setTauri } from './test/tauri';

vi.mock('@tauri-apps/api/core', async () => (await import('./test/tauri')).coreMock);

beforeEach(resetTauriMocks);

describe('loadAppInfo', () => {
  it('returns null in a browser without invoking', async () => {
    await expect(loadAppInfo()).resolves.toBeNull();
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('invokes app_info inside Tauri', async () => {
    setTauri(true);
    const info = { version: '0.1.0', data_dir: 'C:\\rigg', node: { spec: '22', source: 'rigg' } };
    invokeMock.mockResolvedValue(info);
    await expect(loadAppInfo()).resolves.toEqual(info);
    expect(invokeMock).toHaveBeenCalledWith('app_info');
  });

  it('returns null when the command fails', async () => {
    setTauri(true);
    invokeMock.mockRejectedValue('nope');
    await expect(loadAppInfo()).resolves.toBeNull();
  });
});
