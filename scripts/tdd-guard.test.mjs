import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync, execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { classify, checkEdit, toRepoRelative } from './tdd-guard.mjs';

const GUARD = join(dirname(fileURLToPath(import.meta.url)), 'tdd-guard.mjs');

test('classify: tests', () => {
  for (const p of [
    'app/src/App.test.tsx',
    'app/src/api/x.test.ts',
    'scripts/tdd-guard.test.mjs',
    'app/src/test/jobs.tsx',
    'crates/rigg-core/tests/foo.rs',
    'crates/rigg-cli/tests/cli.rs',
    'crates/rigg-core/src/jobs/tests.rs',
    'crates/rigg-core/src/testutil.rs',
    'crates/rigg-core/src/foo_test.rs',
    'crates\\rigg-core\\src\\jobs\\tests.rs',
  ]) assert.equal(classify(p), 'test', p);
});

test('classify: source', () => {
  for (const p of [
    'crates/rigg-core/src/lib.rs',
    'crates/rigg-cli/src/cmd_install.rs',
    'app/src/App.tsx',
    'app/src/api/toolchains.ts',
    'app/src-tauri/src/lib.rs',
    'scripts/tdd-guard.mjs',
    'app\\src\\App.tsx',
  ]) assert.equal(classify(p), 'source', p);
});

test('classify: other', () => {
  for (const p of [
    'README.md',
    'CHANGELOG.md',
    'CLAUDE.md',
    'docs/api/cli.md',
    'Cargo.lock',
    'Cargo.toml',
    'app/package.json',
    'app/src/index.css',
    'scripts/check.ps1',
    '.github/workflows/ci.yml',
    'design/mockups/a.html',
    'crates/rigg-core/src/fixtures/data.json',
    '.githooks/commit-msg',
  ]) assert.equal(classify(p), 'other', p);
});

test('toRepoRelative', () => {
  assert.equal(toRepoRelative('C:\\src\\rigg\\app\\src\\App.tsx', 'C:\\src\\rigg'), 'app/src/App.tsx');
  assert.equal(toRepoRelative('C:/src/rigg/app/src/App.tsx', 'C:/src/rigg/'), 'app/src/App.tsx');
  assert.equal(toRepoRelative('c:/SRC/Rigg/app/src/App.tsx', 'C:\\src\\rigg'), 'app/src/App.tsx');
  assert.equal(toRepoRelative('app/src/App.tsx', 'C:/src/rigg'), 'app/src/App.tsx');
});

test('checkEdit', () => {
  assert.equal(checkEdit({ target: 'docs/a.md', changedFiles: [] }).allow, true);
  assert.equal(checkEdit({ target: 'app/src/App.test.tsx', changedFiles: [] }).allow, true);
  assert.equal(checkEdit({ target: 'app/src/App.tsx', changedFiles: ['README.md'] }).allow, false);
  assert.equal(checkEdit({ target: 'app/src/App.tsx', changedFiles: ['README.md', 'app/src/a.test.ts'] }).allow, true);
  const d = checkEdit({ target: 'app/src/App.tsx', changedFiles: [] });
  assert.match(d.reason, /TDD: write or change a failing test first \(see CONTRIBUTING\.md\)\. No test file has changed in the working tree\./);
});

function tempRepo() {
  const dir = mkdtempSync(join(tmpdir(), 'tdd-guard-'));
  execFileSync('git', ['init', '-q'], { cwd: dir });
  return dir;
}
function hook(dir, stdin, extraEnv = {}) {
  return spawnSync(process.execPath, [GUARD, 'claude-hook'], {
    cwd: dir,
    input: stdin,
    encoding: 'utf8',
    env: { ...process.env, CLAUDE_PROJECT_DIR: dir, ...extraEnv },
  });
}
const edit = (p) => JSON.stringify({ tool_name: 'Edit', tool_input: { file_path: p } });

test('cli claude-hook: denies source edit with exit 2 when no test changed', () => {
  const dir = tempRepo();
  const r = hook(dir, edit(join(dir, 'app', 'src', 'App.tsx')));
  assert.equal(r.status, 2);
  assert.match(r.stderr, /TDD: write or change a failing test first/);
});

test('cli claude-hook: allows source edit once an untracked test exists', () => {
  const dir = tempRepo();
  mkdirSync(join(dir, 'app', 'src'), { recursive: true });
  writeFileSync(join(dir, 'app', 'src', 'App.test.tsx'), 'x');
  assert.equal(hook(dir, edit(join(dir, 'app', 'src', 'App.tsx'))).status, 0);
});

test('cli claude-hook: allows non-source edits', () => {
  const dir = tempRepo();
  assert.equal(hook(dir, edit(join(dir, 'docs', 'a.md'))).status, 0);
});

test('cli claude-hook: fails open on bad JSON', () => {
  const r = hook(tempRepo(), 'not json');
  assert.equal(r.status, 0);
  assert.match(r.stderr, /internal error/);
});

test('cli claude-hook: fails open when git is unavailable', () => {
  const dir = tempRepo();
  const r = hook(dir, edit(join(dir, 'app', 'src', 'App.tsx')), { PATH: dir });
  assert.equal(r.status, 0);
  assert.match(r.stderr, /internal error/);
});

test('cli: commit-msg mode no longer exists', () => {
  const r = spawnSync('node', [GUARD, 'commit-msg', 'x'], { encoding: 'utf8' });
  assert.equal(r.status, 64);
  assert.match(r.stderr, /usage/);
});

// ---- inline Rust tests (rule a: adds test markers; rule b: edit inside the test module) ----

const RS = 'crates/rigg-core/src/doctor.rs';
const RS_TEXT = [
  'pub fn run() -> u32 {',
  '    1',
  '}',
  '',
  'pub fn dup() {}',
  '',
  '#[cfg(test)]',
  'mod tests {',
  '    use super::*;',
  '    #[test]',
  '    fn it_works() {',
  '        assert_eq!(run(), 1);',
  '    }',
  '    pub fn dup() {}',
  '}',
  '',
].join('\n');
const rs = (toolName, toolInput, text = RS_TEXT, target = RS) =>
  checkEdit({ target, changedFiles: [], toolName, toolInput, readFile: () => text });

test('rs rule a: Edit adding a #[test] fn is allowed', () => {
  const r = rs('Edit', {
    old_string: '    fn it_works() {',
    new_string: '    #[test]\n    fn new_one() { assert!(false); }\n    fn it_works() {',
  });
  assert.equal(r.allow, true);
});

test('rs rule a: other markers count (cfg(test), proptest!, tokio::test)', () => {
  for (const m of ['#[cfg(test)]', 'proptest! {', '#[tokio::test]']) {
    const r = rs('Edit', { old_string: 'pub fn run()', new_string: `${m}\npub fn run()` }, 'pub fn run() {}');
    assert.equal(r.allow, true, m);
  }
});

test('rs rule a: keeping an existing marker in a replaced block does not count', () => {
  const text = 'fn prod() {}\n#[test]\nfn a() {}\n'; // no #[cfg(test)] line, so rule b cannot apply
  const kept = rs('Edit', { old_string: '#[test]\nfn a() {}', new_string: '#[test]\nfn a() { x(); }' }, text);
  assert.equal(kept.allow, false);
  const added = rs('Edit', { old_string: '#[test]\nfn a() {}', new_string: '#[test]\nfn a() {}\n#[test]\nfn b() {}' }, text);
  assert.equal(added.allow, true);
});

test('rs rule b: Edit inside mod tests (old_string only after #[cfg(test)]) is allowed', () => {
  const r = rs('Edit', { old_string: '        assert_eq!(run(), 1);', new_string: '        assert_eq!(run(), 2);' });
  assert.equal(r.allow, true);
});

test('rs: Edit in production code above #[cfg(test)] is denied', () => {
  const r = rs('Edit', { old_string: '    1\n}', new_string: '    2\n}' });
  assert.equal(r.allow, false);
  assert.match(r.reason, /TDD/);
});

test('rs rule b: old_string appearing both above and below the cfg(test) line is denied', () => {
  const r = rs('Edit', { old_string: 'pub fn dup() {}', new_string: 'pub fn dup() { x(); }' });
  assert.equal(r.allow, false);
});

test('rs rule b: old_string not found in the file is denied', () => {
  assert.equal(rs('Edit', { old_string: 'nope', new_string: 'yes' }).allow, false);
});

test('rs rule b: file without #[cfg(test)] never qualifies', () => {
  const text = 'fn a() {}\nmod tests { fn b() {} }\n';
  assert.equal(rs('Edit', { old_string: 'fn b() {}', new_string: 'fn b() { 1; }' }, text).allow, false);
});

test('rs MultiEdit: all edits must be test edits', () => {
  const testEdit = { old_string: '        assert_eq!(run(), 1);', new_string: '        assert_eq!(run(), 3);' };
  const prodEdit = { old_string: '    1\n}', new_string: '    9\n}' };
  assert.equal(rs('MultiEdit', { edits: [testEdit, testEdit] }).allow, true);
  assert.equal(rs('MultiEdit', { edits: [testEdit, prodEdit] }).allow, false);
  const addTest = { old_string: 'pub fn run()', new_string: '#[test]\nfn t() {}\npub fn run()' };
  assert.equal(rs('MultiEdit', { edits: [addTest, testEdit] }).allow, true);
  assert.equal(rs('MultiEdit', { edits: [] }).allow, false);
});

test('rs Write: allowed only when content adds a test marker', () => {
  assert.equal(rs('Write', { content: 'fn a() {}\n#[cfg(test)]\nmod tests { #[test] fn t() {} }\n' }, 'fn a() {}').allow, true);
  assert.equal(rs('Write', { content: 'fn a() { 2; }\n' }, 'fn a() {}').allow, false);
  // rewriting a file that already has tests, without adding any, is denied (rule b never applies to Write)
  assert.equal(rs('Write', { content: RS_TEXT.replace('1\n}', '5\n}') }).allow, false);
});

test('rs Write: new file (readFile returns null) with a test is allowed', () => {
  const r = checkEdit({
    target: RS, changedFiles: [], toolName: 'Write',
    toolInput: { content: '#[test]\nfn t() {}' }, readFile: () => null,
  });
  assert.equal(r.allow, true);
});

test('rs: readFile throwing fails open', () => {
  const r = checkEdit({
    target: RS, changedFiles: [], toolName: 'Edit',
    toolInput: { old_string: 'a', new_string: 'b' }, readFile: () => { throw new Error('boom'); },
  });
  assert.equal(r.allow, true);
});

test('ts source with test-looking text is still denied', () => {
  const r = checkEdit({
    target: 'app/src/App.tsx', changedFiles: [], toolName: 'Edit',
    toolInput: { old_string: 'a', new_string: '#[test] it("x")' }, readFile: () => '#[cfg(test)]\na',
  });
  assert.equal(r.allow, false);
});

test('rs: a changed test file in the tree still allows everything', () => {
  const r = checkEdit({
    target: RS, changedFiles: ['app/src/a.test.ts'], toolName: 'Edit',
    toolInput: { old_string: '    1\n}', new_string: '    2\n}' }, readFile: () => RS_TEXT,
  });
  assert.equal(r.allow, true);
});

test('rs: without tool info behaves as before (denied)', () => {
  assert.equal(checkEdit({ target: RS, changedFiles: [] }).allow, false);
});

test('cli claude-hook: inline-test Edit to a .rs file exits 0, production Edit exits 2', () => {
  const dir = tempRepo();
  const rel = join('crates', 'rigg-core', 'src');
  mkdirSync(join(dir, rel), { recursive: true });
  const file = join(dir, rel, 'doctor.rs');
  writeFileSync(file, 'pub fn run() -> u32 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    fn t() { assert_eq!(1, 1); }\n}\n');
  const mk = (old_string, new_string) =>
    JSON.stringify({ tool_name: 'Edit', tool_input: { file_path: file, old_string, new_string } });
  assert.equal(hook(dir, mk('fn t() {', '#[test]\n    fn t() {')).status, 0);
  assert.equal(hook(dir, mk('assert_eq!(1, 1);', 'assert_eq!(1, 2);')).status, 0);
  const r = hook(dir, mk('    1\n}', '    2\n}'));
  assert.equal(r.status, 2);
  assert.match(r.stderr, /TDD/);
});
