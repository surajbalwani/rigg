import { isTauri } from '@tauri-apps/api/core';
import { fixtureSuggestions } from '../../api/fixtures/globalTools';

/**
 * A tool the user does not have but a scanned project needs. The Projects scan (M3) will produce
 * these; until then the page takes them as an optional input and defaults to none.
 */
export interface Suggestion {
  toolId: string; // catalog id ("angular-cli")
  toolName: string; // display name ("Angular CLI")
  reason: string; // "uses `ng` in package.json scripts" (backticks mark commands)
  projectPath: string; // "~\code\web"
}

export const DISMISSED_KEY = 'rigg.dismissedSuggestions';

export const suggestionKey = (s: Suggestion) => `${s.toolId}::${s.projectPath}`;

/** Dismissed suggestion keys. Storage can be blocked or corrupt, so this never throws. */
export function loadDismissed(): Set<string> {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(DISMISSED_KEY) ?? '[]');
    return new Set(Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === 'string') : []);
  } catch {
    return new Set();
  }
}

export function saveDismissed(keys: Set<string>): void {
  try {
    localStorage.setItem(DISMISSED_KEY, JSON.stringify([...keys]));
  } catch {
    // Not remembered across restarts, but dismissal still works for this session.
  }
}

/** Demo suggestions for `npm run dev` in a browser; the real app and tests start with none. */
export function defaultSuggestions(): Suggestion[] {
  return import.meta.env.MODE === 'development' && !isTauri() ? fixtureSuggestions : [];
}
