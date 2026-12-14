import { invoke, isTauri } from '@tauri-apps/api/core';

export interface AppInfo {
  version: string;
  data_dir: string;
  node: { spec: string; source: string } | null;
}

export async function loadAppInfo(): Promise<AppInfo | null> {
  if (!isTauri()) return null;
  try {
    return await invoke<AppInfo>('app_info');
  } catch {
    return null;
  }
}
