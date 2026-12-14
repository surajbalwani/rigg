import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync, execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync, realpathSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parsePatchPaths } from './tdd-guard.mjs';

const GUARD = join(dirname(fileURLToPath(import.meta.url)), 'tdd-guard.mjs');

function tempRepo() {
  const dir = realpathSync.native(mkdtempSync(join(tmpdir(), 'tdd-adapter-')));
  execFileSync('git', ['init', '-q'], { cwd: dir });
  return dir;
}
function run(mode, dir, payload, extraEnv = {}) {
  return spawnSync(process.execPath, [GUARD, mode], {
    cwd: dir,
    input: typeof payload === 'string' ? payload : JSON.stringify(payload),
    encoding: 'utf8',
    env: { ...process.env, ...extraEnv },
  });
}
const addTest = (dir) => {
  mkdirSync(join(dir, 'app', 'src'), { recursive: true });
  writeFileSync(join(dir, 'app', 'src', 'App.test.tsx'), 'x');
};
const SRC = (dir) => join(dir, 'app', 'src', 'App.tsx');
const DOC = (dir) => join(dir, 'docs', 'a.md');
const TDD = /TDD: write or change a failing test first/;

test('parsePatchPaths: Add/Update/Delete/Move headers', () => {
  const patch = [
    '*** Begin Patch',
    '*** Add File: a/new.ts',
    '+x',
    '*** Update File: b/old.ts',
    '*** Move to: b/renamed.ts',
    '@@',
    '-a',
    '+b',
    '*** Delete File: c/gone.ts',
    '*** End Patch',
    '',
  ].join('\n');
  assert.deepEqual(parsePatchPaths(patch), ['a/new.ts', 'b/old.ts', 'b/renamed.ts', 'c/gone.ts']);
  assert.deepEqual(parsePatchPaths('*** Update File: x.rs\r\n'), ['x.rs']);
  assert.deepEqual(parsePatchPaths('no headers'), []);
  assert.deepEqual(parsePatchPaths(undefined), []);
});

// ---- Gemini CLI: BeforeTool, replace / write_file, exit 2 + stderr ----

const gem = (dir, tool_name, tool_input) => ({ cwd: dir, hook_event_name: 'BeforeTool', tool_name, tool_input });

test('gemini-hook: denies replace/write_file of source with exit 2 and reason on stderr', () => {
  const dir = tempRepo();
  for (const [name, input] of [
    ['replace', { file_path: SRC(dir), old_string: 'a', new_string: 'b' }],
    ['write_file', { file_path: SRC(dir), content: 'b' }],
  ]) {
    const r = run('gemini-hook', dir, gem(dir, name, input));
    assert.equal(r.status, 2, name);
    assert.match(r.stderr, TDD);
  }
});

test('gemini-hook: allows source edit once a test file exists', () => {
  const dir = tempRepo();
  addTest(dir);
  assert.equal(run('gemini-hook', dir, gem(dir, 'replace', { file_path: SRC(dir), old_string: 'a', new_string: 'b' })).status, 0);
});

test('gemini-hook: allows non-source edits and other tools', () => {
  const dir = tempRepo();
  assert.equal(run('gemini-hook', dir, gem(dir, 'write_file', { file_path: DOC(dir), content: 'x' })).status, 0);
  assert.equal(run('gemini-hook', dir, gem(dir, 'run_shell_command', { command: 'ls' })).status, 0);
});

test('gemini-hook: relative file_path resolves against cwd', () => {
  const dir = tempRepo();
  assert.equal(run('gemini-hook', dir, gem(dir, 'write_file', { file_path: 'app/src/App.tsx', content: 'b' })).status, 2);
});

test('gemini-hook: Rust inline-test edit is allowed, production edit denied', () => {
  const dir = tempRepo();
  const rel = join('crates', 'rigg-core', 'src');
  mkdirSync(join(dir, rel), { recursive: true });
  const file = join(dir, rel, 'doctor.rs');
  writeFileSync(file, 'pub fn run() -> u32 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    fn t() { assert_eq!(1, 1); }\n}\n');
  const ok = run('gemini-hook', dir, gem(dir, 'replace', { file_path: file, old_string: 'fn t() {', new_string: '#[test]\n    fn t() {' }));
  assert.equal(ok.status, 0);
  const bad = run('gemini-hook', dir, gem(dir, 'replace', { file_path: file, old_string: '    1\n}', new_string: '    2\n}' }));
  assert.equal(bad.status, 2);
});

test('gemini-hook: fails open on bad JSON and without git', () => {
  const dir = tempRepo();
  const r = run('gemini-hook', dir, 'not json');
  assert.equal(r.status, 0);
  assert.match(r.stderr, /internal error/);
  const g = run('gemini-hook', dir, gem(dir, 'write_file', { file_path: SRC(dir), content: 'b' }), { PATH: dir });
  assert.equal(g.status, 0);
  assert.match(g.stderr, /internal error/);
});

// ---- Codex: PreToolUse apply_patch, patch text in tool_input.command, exit 2 + stderr ----

const patchOf = (...files) =>
  ['*** Begin Patch', ...files.flatMap(([kind, p]) => [`*** ${kind} File: ${p}`, '+x']), '*** End Patch', ''].join('\n');
const cdx = (dir, command, tool_name = 'apply_patch') => ({
  cwd: dir, hook_event_name: 'PreToolUse', tool_name, tool_input: { command },
});

test('codex-hook: denies a patch touching source when no test changed', () => {
  const dir = tempRepo();
  const r = run('codex-hook', dir, cdx(dir, patchOf(['Update', 'app/src/App.tsx'])));
  assert.equal(r.status, 2);
  assert.match(r.stderr, TDD);
});

test('codex-hook: allows after a test file exists', () => {
  const dir = tempRepo();
  addTest(dir);
  assert.equal(run('codex-hook', dir, cdx(dir, patchOf(['Update', 'app/src/App.tsx']))).status, 0);
});

test('codex-hook: allows a patch touching only non-source files', () => {
  const dir = tempRepo();
  assert.equal(run('codex-hook', dir, cdx(dir, patchOf(['Add', 'docs/a.md'], ['Update', 'README.md']))).status, 0);
});

test('codex-hook: multi-file patch is denied if ANY file is source and no test changed', () => {
  const dir = tempRepo();
  const r = run('codex-hook', dir, cdx(dir, patchOf(['Add', 'docs/a.md'], ['Update', 'README.md'], ['Delete', 'crates/rigg-core/src/lib.rs'])));
  assert.equal(r.status, 2);
});

test('codex-hook: a patch that also adds a test file counts as test-first', () => {
  const dir = tempRepo();
  const r = run('codex-hook', dir, cdx(dir, patchOf(['Add', 'app/src/App.test.tsx'], ['Update', 'app/src/App.tsx'])));
  assert.equal(r.status, 0);
});

test('codex-hook: Move to a source path is guarded', () => {
  const dir = tempRepo();
  const patch = '*** Begin Patch\n*** Update File: docs/a.md\n*** Move to: scripts/x.mjs\n*** End Patch\n';
  assert.equal(run('codex-hook', dir, cdx(dir, patch)).status, 2);
});

test('codex-hook: ignores other tools and patches without headers', () => {
  const dir = tempRepo();
  assert.equal(run('codex-hook', dir, cdx(dir, 'ls', 'Bash')).status, 0);
  assert.equal(run('codex-hook', dir, cdx(dir, 'garbage')).status, 0);
});

test('codex-hook: fails open on bad JSON and without git', () => {
  const dir = tempRepo();
  const r = run('codex-hook', dir, 'not json');
  assert.equal(r.status, 0);
  assert.match(r.stderr, /internal error/);
  const g = run('codex-hook', dir, cdx(dir, patchOf(['Update', 'app/src/App.tsx'])), { PATH: dir });
  assert.equal(g.status, 0);
  assert.match(g.stderr, /internal error/);
});

// ---- GitHub Copilot: preToolUse, JSON deny on stdout (permissionDecision), camelCase or PascalCase payload ----

const cop = (dir, toolName, toolArgs) => ({ cwd: dir, toolName, toolArgs });

test('copilot-hook: denies source edit with permissionDecision JSON on stdout', () => {
  const dir = tempRepo();
  const r = run('copilot-hook', dir, cop(dir, 'edit', { path: SRC(dir), old_str: 'a', new_str: 'b' }));
  assert.equal(r.status, 0);
  const out = JSON.parse(r.stdout);
  assert.equal(out.permissionDecision, 'deny');
  assert.match(out.permissionDecisionReason, TDD);
});

test('copilot-hook: toolArgs as a JSON string and the PascalCase payload also work', () => {
  const dir = tempRepo();
  const a = run('copilot-hook', dir, cop(dir, 'create', JSON.stringify({ path: SRC(dir), file_text: 'b' })));
  assert.equal(JSON.parse(a.stdout).permissionDecision, 'deny');
  const b = run('copilot-hook', dir, { cwd: dir, hook_event_name: 'PreToolUse', tool_name: 'Edit', tool_input: { file_path: SRC(dir) } });
  assert.equal(JSON.parse(b.stdout).permissionDecision, 'deny');
});

test('copilot-hook: apply_patch text is parsed for every touched file', () => {
  const dir = tempRepo();
  const r = run('copilot-hook', dir, cop(dir, 'apply_patch', { command: patchOf(['Add', 'docs/a.md'], ['Update', 'app/src/App.tsx']) }));
  assert.equal(JSON.parse(r.stdout).permissionDecision, 'deny');
});

test('copilot-hook: allows after a test file exists; no output', () => {
  const dir = tempRepo();
  addTest(dir);
  const r = run('copilot-hook', dir, cop(dir, 'edit', { path: SRC(dir) }));
  assert.equal(r.status, 0);
  assert.equal(r.stdout, '');
});

test('copilot-hook: allows non-source edits, other tools, and unknown arg shapes', () => {
  const dir = tempRepo();
  assert.equal(run('copilot-hook', dir, cop(dir, 'edit', { path: DOC(dir) })).stdout, '');
  assert.equal(run('copilot-hook', dir, cop(dir, 'bash', { command: 'ls' })).stdout, '');
  assert.equal(run('copilot-hook', dir, cop(dir, 'edit', { something: 'else' })).stdout, '');
});

test('copilot-hook: fails open (exit 0, no deny) on bad JSON and without git', () => {
  const dir = tempRepo();
  const r = run('copilot-hook', dir, 'not json');
  assert.equal(r.status, 0);
  assert.equal(r.stdout, '');
  assert.match(r.stderr, /internal error/);
  const g = run('copilot-hook', dir, cop(dir, 'edit', { path: SRC(dir) }), { PATH: dir });
  assert.equal(g.status, 0);
  assert.equal(g.stdout, '');
});

test('usage lists every mode', () => {
  const r = spawnSync(process.execPath, [GUARD, 'nope'], { encoding: 'utf8' });
  assert.equal(r.status, 64);
  for (const m of ['claude-hook', 'codex-hook', 'copilot-hook', 'gemini-hook']) assert.match(r.stderr, new RegExp(m));
});
