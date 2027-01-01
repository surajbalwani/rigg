import { describe, expect, it } from 'vitest';
import type { DoctorCheck } from '../../api/setup';
import { makeSetup, makeShadow } from '../../test/setupBuilders';
import {
  STATE_LABEL,
  capitalizeMessage,
  checkCounts,
  diffPaths,
  fixParts,
  groupChecks,
  inactiveReason,
  parentDir,
  splitPath,
  stateSummary,
} from './model';

describe('splitPath', () => {
  it('splits on ; and drops empty segments', () => {
    expect(splitPath('A;;B;')).toEqual(['A', 'B']);
    expect(splitPath('')).toEqual([]);
  });
});

describe('diffPaths', () => {
  it('marks the added entry on the after side', () => {
    const d = diffPaths('C:\\a;C:\\b', 'C:\\shims;C:\\a;C:\\b');
    expect(d.before).toEqual([
      { text: 'C:\\a', change: 'same' },
      { text: 'C:\\b', change: 'same' },
    ]);
    expect(d.after[0]).toEqual({ text: 'C:\\shims', change: 'added' });
    expect(d.after.slice(1).every((e) => e.change === 'same')).toBe(true);
  });

  it('marks the removed entry on the before side (undo)', () => {
    const d = diffPaths('C:\\shims;C:\\a', 'C:\\a');
    expect(d.before[0]).toEqual({ text: 'C:\\shims', change: 'removed' });
    expect(d.after).toEqual([{ text: 'C:\\a', change: 'same' }]);
  });

  it('compares case-insensitively and ignores a trailing backslash', () => {
    const d = diffPaths('C:\\Shims;C:\\a', 'c:\\shims;C:\\a');
    expect(d.before.every((e) => e.change === 'same')).toBe(true);
    expect(d.after.every((e) => e.change === 'same')).toBe(true);
  });

  it('handles an empty PATH', () => {
    expect(diffPaths('', 'C:\\shims')).toEqual({ before: [], after: [{ text: 'C:\\shims', change: 'added' }] });
  });

  it('identical strings have no changes (property over several shapes)', () => {
    for (const p of ['', 'A', 'A;B', 'A;;B;', 'C:\\x y;D:\\z']) {
      const d = diffPaths(p, p);
      expect([...d.before, ...d.after].every((e) => e.change === 'same')).toBe(true);
    }
  });

  it('adding then removing one entry round-trips (property over several shapes)', () => {
    for (const base of ['', 'C:\\a', 'C:\\a;C:\\b', 'C:\\a;C:\\b;C:\\c']) {
      const withShims = ['C:\\shims', ...splitPath(base)].join(';');
      const up = diffPaths(base, withShims);
      expect(up.after.filter((e) => e.change === 'added')).toHaveLength(1);
      const down = diffPaths(withShims, base);
      expect(down.before.filter((e) => e.change === 'removed')).toHaveLength(1);
      expect(down.after.map((e) => e.text)).toEqual(splitPath(base));
    }
  });
});

describe('labels', () => {
  it('covers every state and shim action with words', () => {
    expect(STATE_LABEL).toEqual({ 'not-set-up': 'Not set up', 'needs-repair': 'Needs repair', ready: 'Ready' });
  });

  it('stateSummary explains each state', () => {
    expect(stateSummary(makeSetup({ state: 'not-set-up' }))).toMatch(/isn't on your PATH/);
    expect(stateSummary(makeSetup({ state: 'needs-repair' }))).toMatch(/missing or out of date/);
    expect(stateSummary(makeSetup({ state: 'ready' }))).toMatch(/is on your PATH/);
  });
});

describe('inactiveReason', () => {
  const SHADOW_FIX = 'Remove it from PATH.';
  const shadow = (over = {}) =>
    makeShadow({ dir: 'C:\\Program Files\\nodejs', scope: 'machine', fix: SHADOW_FIX, ...over });
  it('is null while the status is unknown', () => {
    expect(inactiveReason(null, 'node')).toBeNull();
  });
  it('not set up, nothing shadowing: says to add rigg to PATH', () => {
    expect(inactiveReason(makeSetup({ state: 'not-set-up' }), 'node')).toBe(
      'Add rigg to PATH in Settings to make it active.',
    );
    expect(inactiveReason(makeSetup({ state: 'needs-repair' }), 'node')).toBe(
      'Repair rigg in Settings to make it active.',
    );
  });
  it('ready and shadowed: names what runs first, then the fix, and never points at Settings', () => {
    const s = makeSetup({ state: 'ready', shadowedBy: [shadow()] });
    expect(inactiveReason(s, 'node')).toBe(
      `Not active: C:\\Program Files\\nodejs\\node.exe runs first (system PATH). ${SHADOW_FIX}`,
    );
  });
  it('not ready and shadowed: names the shadow and adds what to do in Settings', () => {
    const s = makeSetup({ state: 'not-set-up', shadowedBy: [shadow()] });
    expect(inactiveReason(s, 'node')).toBe(
      `Not active: C:\\Program Files\\nodejs\\node.exe runs first (system PATH). ${SHADOW_FIX} Then add rigg to PATH in Settings.`,
    );
  });
  it('a user-scope shadow says user PATH', () => {
    const s = makeSetup({ state: 'ready', shadowedBy: [shadow({ dir: 'C:\\nvm\\nodejs\\', scope: 'user' })] });
    expect(inactiveReason(s, 'node')).toBe(
      `Not active: C:\\nvm\\nodejs\\node.exe runs first (user PATH). ${SHADOW_FIX}`,
    );
  });
  it('an adopted shadow uses fixAdopted, an unadopted one fix (A2)', () => {
    const s = makeSetup({ state: 'ready', shadowedBy: [shadow({ fixAdopted: 'Uninstall it from Apps.' })] });
    const head = 'Not active: C:\\Program Files\\nodejs\\node.exe runs first (system PATH).';
    expect(inactiveReason(s, 'node', () => true)).toBe(`${head} Uninstall it from Apps.`);
    expect(inactiveReason(s, 'node', () => false)).toBe(`${head} ${SHADOW_FIX}`);
    expect(inactiveReason(s, 'node')).toBe(`${head} ${SHADOW_FIX}`);
  });
  it('the adopted predicate gets the shadow, and the Settings step still follows', () => {
    const s = makeSetup({ state: 'not-set-up', shadowedBy: [shadow({ fixAdopted: 'Uninstall it from Apps.' })] });
    const seen: string[] = [];
    const text = inactiveReason(s, 'node', (sh) => (seen.push(sh.dir), true));
    expect(seen).toEqual(['C:\\Program Files\\nodejs']);
    expect(text).toMatch(/ Uninstall it from Apps\. Then add rigg to PATH in Settings\.$/);
  });
  it('ready and not shadowed: open a new terminal', () => {
    expect(inactiveReason(makeSetup({ state: 'ready' }), 'node')).toBe('Open a new terminal to use it.');
    expect(
      inactiveReason(makeSetup({ state: 'ready', shadowedBy: [makeShadow({ toolchain: 'python' })] }), 'node'),
    ).toBe('Open a new terminal to use it.');
  });
});

describe('capitalizeMessage (S5)', () => {
  it('upper-cases the first letter', () => {
    expect(capitalizeMessage('shims are not set up')).toBe('Shims are not set up');
    // The product name is always written in lower case.
    expect(capitalizeMessage("rigg's default Node.js is 24")).toBe("rigg's default Node.js is 24");
    expect(capitalizeMessage('rigg is on your PATH')).toBe('rigg is on your PATH');
    expect(capitalizeMessage('rigging is fine')).toBe('Rigging is fine');
  });
  it('leaves messages that start with a path, digit or capital alone', () => {
    expect(capitalizeMessage('C:\\Program Files\\nodejs\\node.exe runs instead')).toBe(
      'C:\\Program Files\\nodejs\\node.exe runs instead',
    );
    expect(capitalizeMessage('c:\\x runs')).toBe('c:\\x runs');
    expect(capitalizeMessage('~\\legacy\\shop pins')).toBe('~\\legacy\\shop pins');
    expect(capitalizeMessage('/usr/bin/node is first')).toBe('/usr/bin/node is first');
    expect(capitalizeMessage('22 is old')).toBe('22 is old');
    expect(capitalizeMessage('Already fine')).toBe('Already fine');
    expect(capitalizeMessage('')).toBe('');
  });
  it('does not touch a leading file name, and capitalizes when a dot or colon only comes later', () => {
    expect(capitalizeMessage('node.exe runs first')).toBe('node.exe runs first');
    expect(capitalizeMessage('config.toml is valid.')).toBe('config.toml is valid.');
    expect(capitalizeMessage('shims dir C:\\x is missing')).toBe('Shims dir C:\\x is missing');
  });
});

describe('fixParts (S5)', () => {
  it('splits a "Run: " fix into a command', () => {
    expect(fixParts('Run: rigg setup')).toEqual({ kind: 'command', text: 'rigg setup' });
    expect(fixParts('Run: rigg setup, then open a new terminal')).toEqual({
      kind: 'command',
      text: 'rigg setup, then open a new terminal',
    });
  });
  it('treats anything else as a sentence', () => {
    expect(fixParts('Open Settings and press Add to PATH.')).toEqual({
      kind: 'sentence',
      text: 'Open Settings and press Add to PATH.',
    });
    expect(fixParts('Uninstall Node.js from Windows Settings.')).toEqual({
      kind: 'sentence',
      text: 'Uninstall Node.js from Windows Settings.',
    });
  });
});

describe('parentDir', () => {
  it('drops the executable name', () => {
    expect(parentDir('C:\\Users\\me\\rigg\\versions\\node\\22.24.0\\node.exe')).toBe(
      'C:\\Users\\me\\rigg\\versions\\node\\22.24.0',
    );
    expect(parentDir('/opt/node/22.24.0/NODE.EXE')).toBe('/opt/node/22.24.0');
  });
  it('leaves a folder path alone, minus a trailing separator', () => {
    expect(parentDir('~\\rigg\\versions\\node\\22.24.0')).toBe('~\\rigg\\versions\\node\\22.24.0');
    expect(parentDir('C:\\x\\22.24.0\\')).toBe('C:\\x\\22.24.0');
  });
  it('keeps a bare executable name as is', () => {
    expect(parentDir('node.exe')).toBe('node.exe');
  });
});

const chk = (id: string, toolchain: DoctorCheck['toolchain'], status: DoctorCheck['status']): DoctorCheck => ({
  id,
  toolchain,
  status,
  message: id,
  fix: null,
});

describe('doctor grouping', () => {
  const checks = [
    chk('node.default', 'node', 'ok'),
    chk('setup.shims', null, 'fail'),
    chk('py.x', 'python', 'warn'),
    chk('config', null, 'ok'),
    chk('node.project', 'node', 'warn'),
  ];

  it('puts rigg-wide first, then toolchains in first-seen order', () => {
    const groups = groupChecks(checks);
    expect(groups.map((g) => g.title)).toEqual(['rigg', 'Node.js', 'Python']);
    expect(groups[0].checks.map((c) => c.id)).toEqual(['setup.shims', 'config']);
    expect(groups[1].checks.map((c) => c.id)).toEqual(['node.default', 'node.project']);
  });

  it('has no rigg group when every check belongs to a toolchain', () => {
    expect(groupChecks([chk('a', 'node', 'ok')]).map((g) => g.title)).toEqual(['Node.js']);
    expect(groupChecks([])).toEqual([]);
  });

  it('counts by status', () => {
    expect(checkCounts(checks)).toEqual({ ok: 2, warn: 2, fail: 1 });
  });
});
