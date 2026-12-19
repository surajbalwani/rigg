// The app stays on TypeScript 6 because typescript-eslint does not accept TypeScript 7 yet, and
// .github/dependabot.yml skips TypeScript major updates meanwhile. These tests keep that skip
// honest: it must be there while it is needed, and CI fails as soon as it is not, which is the
// reminder to remove it. The weekly npm Dependabot PR that brings a typescript-eslint accepting
// TypeScript 7 is the one that fails.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (...p) => readFileSync(join(ROOT, ...p), 'utf8').replace(/\r\n/g, '\n');

// Packages whose `typescript` peer range decides whether the app can move to TypeScript 7.
const TS_ESLINT = ['typescript-eslint', '@typescript-eslint/parser', '@typescript-eslint/eslint-plugin'];
const NEXT_MAJOR = '7.0.0';

test('semver range check covers the forms npm peer ranges use', () => {
  assert.equal(admits('>=4.8.4 <6.1.0', '6.0.3'), true);
  assert.equal(admits('>=4.8.4 <6.1.0', '7.0.0'), false);
  assert.equal(admits('>=4.8.4 <7.1.0', '7.0.0'), true);
  assert.equal(admits('>=4.8.4', '7.0.0'), true);
  assert.equal(admits('>4.8.4 <=7.0.0', '7.0.0'), true);
  assert.equal(admits('>7.0.0', '7.0.0'), false);
  assert.equal(admits('^5.0.0 || ^7.0.0', '7.0.0'), true);
  assert.equal(admits('^5.0.0 || ^6.0.0', '7.0.0'), false);
  assert.equal(admits('~7.0.0', '7.0.5'), true);
  assert.equal(admits('~7.0.0', '7.1.0'), false);
  assert.equal(admits('7.x', '7.2.1'), true);
  assert.equal(admits('6.x', '7.0.0'), false);
  assert.equal(admits('*', '7.0.0'), true);
  assert.equal(admits('', '7.0.0'), true);
  assert.equal(admits('=7.0.0', '7.0.0'), true);
  assert.equal(admits('7.0.0', '7.0.1'), false);
});

test('semver range check refuses what it cannot read', () => {
  assert.throws(() => admits('banana', '7.0.0'), /cannot read/);
  assert.throws(() => admits('>=4.8', '7.0.0'), /cannot read/);
  assert.throws(() => admits('>=4.8.4 - 5.0.0', '7.0.0'), /cannot read/);
});

test('decision: skip TypeScript 7 only while the app is on 6 and typescript-eslint rejects 7', () => {
  assert.equal(skipNeeded({ onSix: true, eslintAcceptsNext: false }), true);
  assert.equal(skipNeeded({ onSix: true, eslintAcceptsNext: true }), false);
  assert.equal(skipNeeded({ onSix: false, eslintAcceptsNext: false }), false);
  assert.equal(skipNeeded({ onSix: false, eslintAcceptsNext: true }), false);
});

test('dependabot.yml skips TypeScript majors exactly when the app still needs it', () => {
  const npmBlock = read('.github', 'dependabot.yml')
    .split(/^ {2}- package-ecosystem: /m)
    .find((b) => b.startsWith('"npm"'));
  assert.ok(npmBlock, 'npm entry in dependabot.yml');
  const skipping =
    /ignore:\s*\n\s+- dependency-name: "typescript"\s*\n\s+update-types:\s*\n\s+- "version-update:semver-major"/.test(
      npmBlock,
    );

  const lock = JSON.parse(read('app', 'package-lock.json')).packages;
  const ranges = TS_ESLINT.map((p) => {
    const range = lock[`node_modules/${p}`]?.peerDependencies?.typescript;
    assert.ok(range !== undefined, `${p} records a typescript peer range in app/package-lock.json`);
    return range;
  });
  const eslintAcceptsNext = ranges.every((r) => admits(r, NEXT_MAJOR));
  const onSix = /^6\./.test(lock['node_modules/typescript']?.version ?? '');

  if (skipNeeded({ onSix, eslintAcceptsNext })) {
    assert.ok(skipping, 'typescript-eslint rejects TypeScript 7: dependabot.yml must skip TypeScript majors');
  } else if (eslintAcceptsNext) {
    assert.ok(
      !skipping,
      `typescript-eslint now accepts TypeScript ${NEXT_MAJOR} (${ranges.join(', ')}). ` +
        'Remove the TypeScript ignore from .github/dependabot.yml so Dependabot proposes the upgrade.',
    );
  } else {
    assert.ok(!skipping, 'the app has left TypeScript 6: remove the TypeScript ignore from .github/dependabot.yml');
  }
});

function skipNeeded({ onSix, eslintAcceptsNext }) {
  return onSix && !eslintAcceptsNext;
}

// Just enough semver for npm peer ranges: `||` alternatives of space-separated comparators
// (>=, >, <=, <, =, bare), ^, ~, x-ranges and `*`. Anything else throws, so an unfamiliar
// range fails the test instead of being misread.
function admits(range, version) {
  const v = parse(version, range);
  return range.split('||').some((set) => {
    const parts = set.trim().split(/\s+/).filter(Boolean);
    return parts.every((part) => comparatorAdmits(part, v, range));
  });
}

function comparatorAdmits(part, v, range) {
  if (part === '*') return true;
  const x = part.match(/^(\d+)\.(?:[xX*])(?:\.[xX*])?$/);
  if (x) return v[0] === Number(x[1]);
  const m = part.match(/^(>=|>|<=|<|=|\^|~)?(.+)$/);
  const op = m[1] ?? '=';
  const w = parse(m[2], range);
  const c = cmp(v, w);
  switch (op) {
    case '>=':
      return c >= 0;
    case '>':
      return c > 0;
    case '<=':
      return c <= 0;
    case '<':
      return c < 0;
    case '=':
      return c === 0;
    case '^':
      return c >= 0 && (w[0] > 0 ? v[0] === w[0] : w[1] > 0 ? v[0] === 0 && v[1] === w[1] : c === 0);
    case '~':
      return c >= 0 && v[0] === w[0] && v[1] === w[1];
  }
}

function parse(text, range) {
  const m = text.match(/^(\d+)\.(\d+)\.(\d+)$/);
  if (!m) throw new Error(`cannot read semver range "${range}" (at "${text}")`);
  return m.slice(1).map(Number);
}

function cmp(a, b) {
  for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return a[i] - b[i];
  return 0;
}
