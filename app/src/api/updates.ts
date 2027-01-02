import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getFakeUpdates } from './fixtures/updates';

// Types mirror docs/api/updates.md exactly. Change the doc first. Errors are a plain sentence.

export interface UpdateStatus {
  current: string;
  auto: boolean;
  state:
    | { kind: 'off' }
    | { kind: 'idle'; checked: boolean }
    | { kind: 'checking' }
    | { kind: 'available'; version: string }
    | { kind: 'downloading'; version: string; percent: number | null }
    | { kind: 'ready'; version: string }
    | { kind: 'failed'; message: string };
}

export const UPDATE_EVENT = 'rigg://update';

export async function getUpdateStatus(): Promise<UpdateStatus> {
  if (isTauri()) return invoke('update_status');
  return getFakeUpdates().status();
}

export async function checkForUpdates(): Promise<UpdateStatus> {
  if (isTauri()) return invoke('update_check');
  return getFakeUpdates().check();
}

export async function downloadUpdate(): Promise<UpdateStatus> {
  if (isTauri()) return invoke('update_download');
  return getFakeUpdates().download();
}

/** The app closes, updates and opens again. Rejects with a sentence when it can't yet. */
export async function restartToUpdate(): Promise<void> {
  if (isTauri()) return invoke('update_restart');
  return getFakeUpdates().restart();
}

export async function setAutoUpdate(auto: boolean): Promise<UpdateStatus> {
  if (isTauri()) return invoke('update_set_auto', { auto });
  return getFakeUpdates().setAuto(auto);
}

/** Opens the release page in the browser. Rust knows the address. */
export async function openReleaseNotes(): Promise<void> {
  if (isTauri()) return invoke('open_release_notes');
}

export async function subscribeUpdates(cb: (s: UpdateStatus) => void): Promise<() => void> {
  if (isTauri()) return listen<UpdateStatus>(UPDATE_EVENT, (e) => cb(e.payload));
  return getFakeUpdates().subscribe(cb);
}
