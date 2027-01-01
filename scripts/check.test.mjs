// Tests for scripts/check.ps1, through its -ListSteps switch (prints the plan, runs nothing).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const CHECK = join(dirname(fileURLToPath(import.meta.url)), 'check.ps1');

function listSteps(...args) {
  const r = spawnSync('pwsh', ['-NoProfile', '-File', CHECK, '-ListSteps', ...args], { encoding: 'utf8' });
  assert.equal(r.status, 0, `check.ps1 -ListSteps failed: ${r.stderr}`);
  return JSON.parse(r.stdout);
}

test('-ListSteps prints every step with its command, in order, without running them', () => {
  const steps = listSteps();
  assert.deepEqual(
    steps.map((s) => s.name),
    [
      'guard-test', 'ui-lint', 'ui-format', 'ui-build', 'ui-test', 'ui-coverage',
      'fmt', 'clippy', 'doc', 'rust-test', 'app-build', 'rust-cov', 'deny', 'typos',
    ],
  );
  for (const s of steps) {
    assert.equal(typeof s.cmd, 'string');
    assert.equal(typeof s.dir, 'string');
    assert.equal(typeof s.env, 'object');
  }
});

test('cargo steps that resolve dependencies use --locked, like CI', () => {
  const byName = Object.fromEntries(listSteps().map((s) => [s.name, s.cmd]));
  assert.equal(byName.clippy, 'cargo clippy --workspace --all-targets --locked -- -D warnings');
  assert.equal(byName['rust-test'], 'cargo test --workspace --exclude rigg-app --locked');
  assert.equal(byName['app-build'], 'cargo build -p rigg-app --locked');
  // Only the library: the binaries' doc comments are clap --help text, where [tool] and <spec>
  // are meant literally.
  assert.equal(byName.doc, 'cargo doc -p rigg-core --no-deps --locked');
  assert.match(byName['rust-cov'], /cargo llvm-cov --workspace --exclude rigg-app --exclude rigg-bench --locked --summary-only/);
});

test('the doc step turns rustdoc warnings into errors through its own environment', () => {
  const doc = listSteps().find((s) => s.name === 'doc');
  assert.deepEqual(doc.env, { RUSTDOCFLAGS: '-D warnings' });
});

test('-Quick skips the deny step (it fetches the advisory database)', () => {
  const ps1 = readFileSync(CHECK, 'utf8');
  assert.match(ps1, /Name = 'deny'.*Slow = \$true/);
});

test('rust-cov clears stale llvm-cov builds before measuring', () => {
  // Old instrumented test binaries left in target\llvm-cov-target are merged into the report
  // as never-run code, which faked a coverage drop in M2.6 (jobs/mod.rs 51% instead of 97.6%).
  const cov = listSteps().find((s) => s.name === 'rust-cov');
  assert.match(cov.cmd, /^cargo llvm-cov clean --workspace && cargo llvm-cov --workspace /);
  assert.match(cov.cmd, /--fail-under-lines 90$/);
  assert.match(cov.cmd, /--locked/);
});

test('CI runs the same rust-cov command as check.ps1 (its target cache can hold stale builds too)', () => {
  const ci = readFileSync(join(dirname(CHECK), '..', '.github', 'workflows', 'ci.yml'), 'utf8');
  const cov = listSteps().find((s) => s.name === 'rust-cov');
  const run = ci.match(/- name: Rust coverage summary\r?\n\s+run: (.+)/);
  assert.ok(run, 'ci.yml has a "Rust coverage summary" step');
  assert.equal(run[1].trim(), cov.cmd);
});

test('-ListSteps honours -Repeat for the UI tests', () => {
  const ui = listSteps('-Repeat', '3').find((s) => s.name === 'ui-test');
  assert.equal(ui.cmd, 'npm test && npm test && npm test');
});

// ---- workspace MSRV and lints -------------------------------------------------------------

const ROOT = join(dirname(CHECK), '..');
const readRoot = (...p) => readFileSync(join(ROOT, ...p), 'utf8').replace(/\r\n/g, '\n');
const workspace = readRoot('Cargo.toml');
const members = [...workspace.match(/members = \[([^\]]*)\]/)[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

/** The text of one `[table]` (up to the next table header). */
function table(text, name) {
  text = `\n${text}`;
  const at = text.indexOf(`\n[${name}]\n`);
  assert.ok(at >= 0, `[${name}] exists`);
  const rest = text.slice(at + name.length + 4);
  return rest.split(/\n\[/)[0];
}

test('the workspace declares an MSRV and every crate inherits it', () => {
  assert.match(table(workspace, 'workspace.package'), /^rust-version = "1\.\d+"$/m);
  assert.deepEqual(members.length, 5);
  for (const m of members) {
    const toml = readRoot(m, 'Cargo.toml');
    assert.match(table(toml, 'package'), /^rust-version\.workspace = true$/m, `${m} inherits rust-version`);
  }
});

test('CONTRIBUTING.md names the MSRV that Cargo.toml declares', () => {
  const msrv = table(workspace, 'workspace.package').match(/^rust-version = "([\d.]+)"$/m)[1];
  assert.match(readRoot('CONTRIBUTING.md'), new RegExp(`Rust ${msrv.replace('.', '\\.')}`));
});

test('workspace lints: unsafe code must be explained, and no leftover debugging', () => {
  const rust = table(workspace, 'workspace.lints.rust');
  assert.match(rust, /^unsafe_op_in_unsafe_fn = "warn"$/m);
  const clippy = table(workspace, 'workspace.lints.clippy');
  for (const lint of ['undocumented_unsafe_blocks', 'dbg_macro', 'todo']) {
    assert.match(clippy, new RegExp(`^${lint} = "warn"$`, 'm'), lint);
  }
  // The CLI prints on purpose.
  assert.doesNotMatch(clippy, /print_stdout|print_stderr/);
});

test('every crate opts in to the workspace lints', () => {
  for (const m of members) {
    assert.match(readRoot(m, 'Cargo.toml'), /^\[lints\]\nworkspace = true$/m, `${m} has [lints] workspace = true`);
  }
});

// ---- stray coverage profiles --------------------------------------------------------------

function rustFiles(dir) {
  return readdirSync(join(ROOT, dir), { recursive: true })
    .map((f) => join(dir, String(f)))
    .filter((f) => f.endsWith('.rs'));
}

test('tests that clear a child process environment keep LLVM_PROFILE_FILE', () => {
  // `cargo llvm-cov` points LLVM_PROFILE_FILE at target\llvm-cov-target. A spawned instrumented
  // binary without it falls back to ./default_<hash>_<pid>.profraw in its working directory,
  // which left hundreds of MB of stray files in crates\rigg-cli.
  // In src only the tests count: what rigg itself starts that way (npm) is never instrumented.
  const testCode = (f) =>
    /[\\/]src[\\/]/.test(f) && !/[\\/]tests\.rs$/.test(f) ? readRoot(f).split('#[cfg(test)]').slice(1).join('') : readRoot(f);
  const offenders = ['crates', join('app', 'src-tauri', 'src')]
    .flatMap(rustFiles)
    .filter((f) => /\.env_clear\(\)/.test(testCode(f)) && !testCode(f).includes('LLVM_PROFILE_FILE'));
  assert.deepEqual(offenders, [], 'these files clear the environment but do not pass LLVM_PROFILE_FILE on');
});
