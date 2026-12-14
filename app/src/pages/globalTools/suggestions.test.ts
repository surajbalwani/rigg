import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fixtureSuggestions } from '../../api/fixtures/globalTools';
import { DISMISSED_KEY, defaultSuggestions, loadDismissed, saveDismissed, suggestionKey } from './suggestions';

const tauri = vi.hoisted(() => ({ isTauri: vi.fn(() => false) }));
vi.mock('@tauri-apps/api/core', () => ({ isTauri: tauri.isTauri, invoke: vi.fn() }));

const S = { toolId: 'angular-cli', toolName: 'Angular CLI', reason: 'uses `ng`', projectPath: '~\\code\\web' };

beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllEnvs();
  tauri.isTauri.mockReturnValue(false);
});

describe('suggestionKey', () => {
  it('is keyed by tool and project', () => {
    expect(suggestionKey(S)).not.toBe(suggestionKey({ ...S, projectPath: '~\\code\\api' }));
    expect(suggestionKey(S)).not.toBe(suggestionKey({ ...S, toolId: 'nx' }));
    expect(suggestionKey(S)).toBe(suggestionKey({ ...S, reason: 'other reason' }));
  });
});

describe('dismissed storage', () => {
  it('round-trips', () => {
    saveDismissed(new Set(['a', 'b']));
    expect([...loadDismissed()].sort()).toEqual(['a', 'b']);
  });

  it('is empty when nothing is stored', () => {
    expect(loadDismissed().size).toBe(0);
  });

  it('ignores corrupt or wrongly shaped data', () => {
    localStorage.setItem(DISMISSED_KEY, '{nope');
    expect(loadDismissed().size).toBe(0);
    localStorage.setItem(DISMISSED_KEY, '{"a":1}');
    expect(loadDismissed().size).toBe(0);
    localStorage.setItem(DISMISSED_KEY, '["a", 3, null]');
    expect([...loadDismissed()]).toEqual(['a']);
  });

  it('does not throw when storage throws', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('full');
    });
    expect(loadDismissed().size).toBe(0);
    expect(() => saveDismissed(new Set(['a']))).not.toThrow();
  });
});

describe('defaultSuggestions', () => {
  it('is empty under test (no demo data leaks into real behavior)', () => {
    expect(defaultSuggestions()).toEqual([]);
  });

  it('uses the fixture in browser dev mode only', () => {
    vi.stubEnv('MODE', 'development');
    expect(defaultSuggestions()).toBe(fixtureSuggestions);
    tauri.isTauri.mockReturnValue(true);
    expect(defaultSuggestions()).toEqual([]);
  });
});
