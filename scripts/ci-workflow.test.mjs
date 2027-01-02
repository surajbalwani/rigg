// Tests for the GitHub setup: .github/workflows/ci.yml, .github/dependabot.yml and deny.toml.
// The YAML is read as text with regexes (no dependencies in scripts/), so the workflow has to
// keep the plain block style used today: two-space indents, `- ` steps at six spaces.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const SCRIPTS = dirname(fileURLToPath(import.meta.url));
const ROOT = join(SCRIPTS, '..');
const read = (...p) => readFileSync(join(ROOT, ...p), 'utf8').replace(/\r\n/g, '\n');

// Every workflow file is held to the same hardening rules, so a new one cannot skip them.
const WORKFLOW_FILES = readdirSync(join(ROOT, '.github', 'workflows'))
  .filter((f) => /\.ya?ml$/.test(f))
  .sort();
const WORKFLOWS = Object.fromEntries(WORKFLOW_FILES.map((f) => [f, read('.github', 'workflows', f)]));

const CI = WORKFLOWS['ci.yml'];
const AUDIT = WORKFLOWS['audit.yml'];

// ---- tiny workflow reader ---------------------------------------------------------------

function parseJobs(text, file = 'ci.yml') {
  const lines = text.split('\n');
  const start = lines.findIndex((l) => l === 'jobs:');
  assert.ok(start >= 0, `${file} has a jobs: section`);
  const jobs = {};
  let cur = null;
  for (const line of lines.slice(start + 1)) {
    const header = line.match(/^ {2}([A-Za-z0-9_-]+):\s*$/);
    if (header) {
      cur = { id: header[1], lines: [] };
      jobs[cur.id] = cur;
    } else if (cur) {
      cur.lines.push(line);
    }
  }
  for (const job of Object.values(jobs)) {
    job.body = job.lines.join('\n');
    job.runsOn = job.body.match(/^ {4}runs-on: (.+)$/m)?.[1].trim();
    job.name = job.body.match(/^ {4}name: (.+)$/m)?.[1].trim();
    job.steps = parseSteps(job.lines);
  }
  return jobs;
}

function parseSteps(lines) {
  const steps = [];
  let cur = null;
  for (const line of lines) {
    if (/^ {6}- /.test(line)) {
      cur = { lines: [line] };
      steps.push(cur);
    } else if (cur && (line.startsWith('        ') || line.trim() === '')) {
      cur.lines.push(line);
    } else if (cur && /^ {0,5}\S/.test(line)) {
      cur = null;
    }
  }
  for (const s of steps) {
    s.text = s.lines.join('\n');
    s.name = s.text.match(/^\s*(?:- )?name: (.+)$/m)?.[1].trim();
    s.uses = s.text.match(/^\s*(?:- )?uses: (\S+)/m)?.[1];
    s.workingDirectory = s.text.match(/^\s*working-directory: (\S+)/m)?.[1] ?? '.';
    s.run = runLines(s.lines);
    s.env = stepEnv(s.lines);
  }
  return steps;
}

// The commands of a step's `run:` (single line or `|` block), one per non-empty line.
function runLines(lines) {
  for (let i = 0; i < lines.length; i++) {
    const m = lines[i].match(/^(\s*(?:- )?)run:\s*(.*)$/);
    if (!m) continue;
    const keyIndent = m[1].length;
    if (m[2] !== '|' && m[2] !== '>') return [m[2].trim()];
    const out = [];
    for (const l of lines.slice(i + 1)) {
      if (l.trim() === '') continue;
      if (l.length - l.trimStart().length <= keyIndent) break;
      out.push(l.trim());
    }
    return out;
  }
  return [];
}

function stepEnv(lines) {
  const env = {};
  const at = lines.findIndex((l) => /^ {8}env:\s*$/.test(l));
  if (at < 0) return env;
  for (const l of lines.slice(at + 1)) {
    const m = l.match(/^ {10}([A-Za-z_][A-Za-z0-9_]*): (.+)$/);
    if (!m) break;
    env[m[1]] = m[2].trim();
  }
  return env;
}

const jobs = parseJobs(CI);
const allSteps = Object.values(jobs).flatMap((j) => j.steps.map((s) => ({ job: j.id, ...s })));
const allRunCommands = (ids = Object.keys(jobs)) =>
  ids.flatMap((id) => jobs[id].steps.flatMap((s) => s.run.map((cmd) => ({ job: id, step: s, cmd }))));

// The `uses:` line of the first step using `action` in a workflow's job.
const usesLine = (text, action) => text.split('\n').find((l) => l.includes(`uses: ${action}@`))?.trim();

// ---- 1-5: hardening (every file in .github/workflows/) -----------------------------------

test('the workflow files are ci.yml, audit.yml, clean-windows.yml and release.yml', () => {
  assert.deepEqual(WORKFLOW_FILES, ['audit.yml', 'ci.yml', 'clean-windows.yml', 'release.yml']);
});

test('workflow permissions are read-only at the top and only the release draft widens them', () => {
  for (const [file, text] of Object.entries(WORKFLOWS)) {
    assert.match(text, /^permissions:\n {2}contents: read\n/m, `${file}: top-level permissions`);
    assert.doesNotMatch(text.slice(0, text.indexOf('\njobs:')), /:\s*write\b/, `${file}: nothing is "write" for every job`);
    for (const job of Object.values(parseJobs(text, file))) {
      if (file === 'release.yml' && job.id === 'draft') continue; // its own test is below
      assert.doesNotMatch(job.body, /:\s*write\b/, `${file}: no permission is ever "write"`);
      assert.doesNotMatch(job.body, /^ {4}permissions:/m, `${file}: job ${job.id} must not set its own permissions`);
    }
  }
});

test('every `uses:` is pinned to a full commit SHA with a trailing `# vX.Y.Z` comment', () => {
  for (const [file, text] of Object.entries(WORKFLOWS)) {
    const uses = text.split('\n').filter((l) => /^\s*(- )?uses:/.test(l));
    assert.ok(uses.length >= (file === 'ci.yml' ? 6 : 1), `${file} uses actions`);
    for (const line of uses) {
      assert.match(line, /uses: [\w.-]+\/[\w./-]+@[0-9a-f]{40} # v\d+\.\d+\.\d+$/, `${file} unpinned: ${line.trim()}`);
    }
  }
});

test('every actions/checkout step has persist-credentials: false', () => {
  let seen = 0;
  for (const [file, text] of Object.entries(WORKFLOWS)) {
    for (const job of Object.values(parseJobs(text, file))) {
      for (const s of job.steps.filter((s) => s.uses?.startsWith('actions/checkout@'))) {
        seen++;
        assert.match(s.text, /^\s+persist-credentials: false$/m, `${file}: checkout in job ${job.id} keeps the token`);
      }
    }
  }
  assert.ok(seen >= 2);
});

test('every job has a timeout', () => {
  for (const [file, text] of Object.entries(WORKFLOWS)) {
    for (const job of Object.values(parseJobs(text, file))) {
      assert.match(job.body, /^ {4}timeout-minutes: \d+$/m, `${file}: job ${job.id} has no timeout-minutes`);
    }
  }
});

test('only pull requests cancel in-progress runs; pushes to main always finish', () => {
  assert.match(CI, /^concurrency:\n {2}group: .+\n {2}cancel-in-progress: \$\{\{ github\.event_name == 'pull_request' \}\}\n/m);
});

// ---- 6: --locked ------------------------------------------------------------------------

test('cargo commands that resolve dependencies use --locked', () => {
  let seen = 0;
  for (const { job, cmd } of allRunCommands()) {
    for (const part of cmd.split('&&').map((p) => p.trim())) {
      if (!/^cargo (test|clippy|build|check|doc|llvm-cov)\b/.test(part)) continue;
      if (/^cargo llvm-cov clean\b/.test(part)) continue;
      seen++;
      assert.match(part, /--locked\b/, `job ${job}: "${part}" must use --locked`);
    }
  }
  assert.ok(seen >= 7, `expected at least 7 locked cargo commands, saw ${seen}`);
});

// ---- 7: jobs ----------------------------------------------------------------------------

test('jobs: ui, lint, test, app, coverage, deny, zizmor, typos, portability and ci-ok', () => {
  assert.deepEqual(
    Object.keys(jobs).sort(),
    ['app', 'ci-ok', 'coverage', 'deny', 'lint', 'portability', 'test', 'typos', 'ui', 'zizmor'],
  );
});

test('jobs run on the expected operating systems', () => {
  assert.equal(jobs.ui.runsOn, 'ubuntu-latest');
  assert.equal(jobs.deny.runsOn, 'ubuntu-latest');
  assert.equal(jobs.zizmor.runsOn, 'ubuntu-latest');
  assert.equal(jobs.typos.runsOn, 'ubuntu-latest');
  assert.equal(jobs['ci-ok'].runsOn, 'ubuntu-latest');
  for (const id of ['lint', 'test', 'app', 'coverage']) assert.equal(jobs[id].runsOn, 'windows-latest', id);
});

const commandsOf = (id) => allRunCommands([id]).map((c) => c.cmd);

test('ui job: npm ci, lint, format check, build and test:coverage in app/', () => {
  assert.deepEqual(commandsOf('ui'), [
    'npm ci',
    'npm run lint',
    'npm run format:check',
    'npm run build',
    'npm run test:coverage',
  ]);
  for (const { step } of allRunCommands(['ui'])) assert.equal(step.workingDirectory, 'app');
  assert.ok(jobs.ui.steps.some((s) => s.uses?.startsWith('actions/setup-node@')));
  assert.match(jobs.ui.body, /cache: npm/);
});

test('lint job: fmt, clippy with -D warnings, and docs with RUSTDOCFLAGS=-D warnings', () => {
  assert.ok(commandsOf('lint').includes('cargo fmt --all --check'));
  assert.ok(commandsOf('lint').includes('cargo clippy --workspace --all-targets --locked -- -D warnings'));
  const doc = jobs.lint.steps.find((s) => s.run.includes('cargo doc -p rigg-core --no-deps --locked'));
  assert.ok(doc, 'lint runs cargo doc -p rigg-core --no-deps --locked');
  assert.equal(doc.env.RUSTDOCFLAGS, '-D warnings');
});

test('test job: scripts tests and the Rust workspace tests', () => {
  const cmds = commandsOf('test');
  // A glob, not the folder: Node 24 (CI) loads `scripts/` as a module and fails.
  assert.ok(cmds.includes('node --test scripts/*.test.mjs'));
  assert.ok(cmds.includes('cargo test --workspace --exclude rigg-app --locked'));
});

test('app job builds the UI before the desktop app', () => {
  const cmds = commandsOf('app');
  const ui = cmds.indexOf('npm run build');
  const app = cmds.indexOf('cargo build -p rigg-app --locked');
  assert.ok(ui >= 0 && app > ui, `got ${JSON.stringify(cmds)}`);
  assert.ok(cmds.includes('npm ci'));
});

test('coverage job keeps the clean-first command and the 90% floor', () => {
  const cov = commandsOf('coverage').find((c) => c.startsWith('cargo llvm-cov clean'));
  assert.ok(cov, 'coverage runs cargo llvm-cov clean first');
  assert.match(cov, /^cargo llvm-cov clean --workspace && cargo llvm-cov --workspace /);
  assert.match(cov, /--locked/);
  assert.match(cov, /--fail-under-lines 90$/);
});

test('deny job uses the pinned official cargo-deny action', () => {
  const step = jobs.deny.steps.find((s) => s.uses?.startsWith('EmbarkStudios/cargo-deny-action@'));
  assert.ok(step, 'deny job uses EmbarkStudios/cargo-deny-action');
  assert.match(step.text, /command: check/);
});

test('zizmor job lints the workflows without extra permissions', () => {
  const uses = jobs.zizmor.steps.map((s) => s.uses ?? '').join('\n');
  assert.match(uses, /zizmorcore\/zizmor-action@|taiki-e\/install-action@/);
  // Code-scanning upload needs security-events: write; the top-level read-only token stays.
  assert.match(jobs.zizmor.body, /advanced-security: false/);
});

test('portability job compiles (not tests) on Linux and macOS', () => {
  const j = jobs.portability;
  assert.match(j.body, /^ {4}runs-on: \$\{\{ matrix\.os \}\}$/m);
  assert.match(j.body, /os: \[ubuntu-latest, macos-latest\]/);
  assert.match(j.body, /fail-fast: false/);
  assert.equal(j.name, 'Compiles on ${{ matrix.os }}');
  const cmds = commandsOf('portability');
  // rigg-bench measures Windows junctions and Ctrl+C handling; it is Windows-only by design.
  assert.ok(cmds.includes('cargo check --workspace --exclude rigg-app --exclude rigg-bench --all-targets --locked'));
  assert.ok(
    cmds.includes(
      'cargo clippy --workspace --exclude rigg-app --exclude rigg-bench --all-targets --locked -- -D warnings',
    ),
  );
  assert.ok(!cmds.some((c) => /^cargo test/.test(c)), 'tests hard-code Windows paths; porting work, not CI yet');
});

test('Rust jobs use the pinned rust-cache', () => {
  for (const [id, job] of Object.entries(jobs)) {
    const usesCargo = allRunCommands([id]).some((c) => /^cargo /.test(c.cmd));
    if (!usesCargo) continue;
    assert.ok(job.steps.some((s) => s.uses?.startsWith('Swatinem/rust-cache@')), `${id} caches cargo`);
  }
});

test('ci-ok needs every other job, always runs, and fails unless all of them succeeded', () => {
  const ok = jobs['ci-ok'];
  const needs = ok.body.match(/^ {4}needs: \[(.+)\]$/m)?.[1].split(',').map((s) => s.trim()).sort();
  assert.deepEqual(needs, Object.keys(jobs).filter((id) => id !== 'ci-ok').sort());
  assert.match(ok.body, /^ {4}if: always\(\)$/m);
  assert.match(ok.body, /needs\.\*\.result/);
  assert.match(ok.body, /contains\(needs\.\*\.result, 'failure'\)/);
  assert.match(ok.body, /contains\(needs\.\*\.result, 'cancelled'\)/);
  assert.match(ok.body, /contains\(needs\.\*\.result, 'skipped'\)/);
});

// ---- 8: dependabot ----------------------------------------------------------------------

test('dependabot updates actions, cargo and npm weekly, grouped', () => {
  const dep = read('.github', 'dependabot.yml');
  assert.match(dep, /^version: 2$/m);
  const blocks = dep.split(/^ {2}- package-ecosystem: /m).slice(1);
  const byEco = Object.fromEntries(blocks.map((b) => [b.split('\n')[0].replace(/["']/g, '').trim(), b]));
  assert.deepEqual(Object.keys(byEco).sort(), ['cargo', 'github-actions', 'npm']);
  const dirs = { 'github-actions': '/', cargo: '/', npm: '/app' };
  for (const [eco, b] of Object.entries(byEco)) {
    assert.match(b, new RegExp(`directory: "${dirs[eco]}"`), `${eco} directory`);
    assert.match(b, /interval: "weekly"/, `${eco} schedule`);
    assert.match(b, /cooldown:\n\s+default-days: 7\b/, `${eco} cooldown (zizmor dependabot-cooldown)`);
    assert.match(b, /update-types:\s*\n\s+- "minor"\n\s+- "patch"/, `${eco} groups minor+patch`);
  }
});
// ---- 9: deny.toml -----------------------------------------------------------------------

test('deny.toml covers advisories, licenses, bans and sources', () => {
  const deny = read('deny.toml');
  assert.match(deny, /^\[advisories\]/m);
  assert.match(deny, /^yanked = "deny"/m);
  assert.match(deny, /^\[licenses\]/m);
  for (const lic of [
    'MIT', 'Apache-2.0', 'Apache-2.0 WITH LLVM-exception', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC',
    'Unicode-3.0', 'Zlib', 'MPL-2.0', 'CC0-1.0', 'BSL-1.0', '0BSD', 'Unlicense', 'GPL-3.0-only',
    'CDLA-Permissive-2.0', // webpki-roots (ureq -> rigg-core): the Mozilla CA list, a permissive data license
  ]) {
    assert.ok(deny.includes(`"${lic}"`), `license allow-list has ${lic}`);
  }
  assert.match(deny, /^\[bans\]/m);
  assert.match(deny, /^multiple-versions = "warn"/m);
  assert.match(deny, /^\[sources\]/m);
  assert.match(deny, /^unknown-registry = "deny"/m);
  assert.match(deny, /^unknown-git = "deny"/m);
  assert.match(deny, /allow-registry = \["https:\/\/github\.com\/rust-lang\/crates\.io-index"\]/);
  assert.doesNotMatch(deny, /^allow-git/m);
});

test('our own crates are GPL-3.0-only, which deny.toml accepts', () => {
  assert.match(read('Cargo.toml'), /^license = "GPL-3\.0-only"$/m);
  assert.ok(read('deny.toml').includes('"GPL-3.0-only"'));
});

test('deny.toml ignores only the reviewed pgp advisories, each with a reason', () => {
  // rigg only verifies signatures with public keys and builds on stable Rust; see the reasons.
  const ignore = read('deny.toml').match(/^ignore = \[\n([\s\S]*?)^\]/m);
  assert.ok(ignore, 'deny.toml [advisories] has an ignore list');
  const entries = [...ignore[1].matchAll(/\{ id = "(RUSTSEC-\d{4}-\d{4})", reason = "([^"]+)" \}/g)];
  assert.deepEqual(entries.map((e) => e[1]).sort(), ['RUSTSEC-2023-0071', 'RUSTSEC-2026-0387', 'RUSTSEC-2026-0620']);
  for (const [, id, reason] of entries) assert.ok(reason.length > 40, `${id} needs a real reason`);
});

// ---- 10: check.ps1 mirrors CI -----------------------------------------------------------

function listSteps() {
  const r = spawnSync('pwsh', ['-NoProfile', '-File', join(SCRIPTS, 'check.ps1'), '-ListSteps'], { encoding: 'utf8' });
  assert.equal(r.status, 0, `check.ps1 -ListSteps failed: ${r.stderr}`);
  return JSON.parse(r.stdout);
}

test('every cargo/npm/node command CI runs for the mirrored jobs is an identical check.ps1 step', () => {
  const steps = listSteps();
  const mirrored = ['ui', 'lint', 'test', 'app', 'coverage'];
  let seen = 0;
  for (const { job, step, cmd } of allRunCommands(mirrored)) {
    if (!/^(cargo|npm run|node) /.test(cmd) || /^cargo install\b/.test(cmd)) continue;
    seen++;
    const match = steps.find((s) => s.cmd === cmd && s.dir === step.workingDirectory);
    assert.ok(match, `job ${job}: "${cmd}" (in ${step.workingDirectory}) has no identical check.ps1 step`);
    assert.deepEqual(match.env, step.env, `job ${job}: env of "${cmd}" differs from check.ps1 step ${match.name}`);
  }
  assert.ok(seen >= 13, `expected to compare at least 13 commands, compared ${seen}`);
});

test('the ui job runs lint and the format check before the build, like check.ps1 does', () => {
  const cmds = commandsOf('ui');
  assert.ok(cmds.indexOf('npm run lint') < cmds.indexOf('npm run build'));
  assert.ok(cmds.indexOf('npm run format:check') < cmds.indexOf('npm run build'));
  const names = listSteps().map((s) => s.name);
  assert.ok(names.indexOf('ui-lint') < names.indexOf('ui-build'));
  assert.ok(names.indexOf('ui-format') < names.indexOf('ui-build'));
});

// ---- 11: spelling (typos) ----------------------------------------------------------------

test('typos job uses the pinned crate-ci/typos action, and ci-ok waits for it', () => {
  const step = jobs.typos.steps.find((s) => s.uses?.startsWith('crate-ci/typos@'));
  assert.ok(step, 'typos job uses crate-ci/typos');
  assert.ok(jobs.typos.steps.some((s) => s.uses?.startsWith('actions/checkout@')));
  assert.match(jobs['ci-ok'].body, /needs: \[.*\btypos\b.*\]/);
});

test('check.ps1 runs the same spell check as CI: `typos` at the repository root', () => {
  const typos = listSteps().find((s) => s.name === 'typos');
  assert.ok(typos, 'check.ps1 has a typos step');
  assert.equal(typos.cmd, 'typos');
  assert.equal(typos.dir, '.');
});

test('_typos.toml excludes generated, vendored and data files, and keeps its word list explicit', () => {
  const cfg = read('_typos.toml');
  assert.match(cfg, /^\[files\]/m);
  for (const glob of [
    '*.lock',
    'package-lock.json',
    'crates/rigg-core/keys/**',
    '**/fixtures/**',
    'design/**',
    'docs/bench/*.json',
    'proptest-regressions/**',
  ]) {
    assert.ok(cfg.includes(`"${glob}"`), `_typos.toml excludes ${glob}`);
  }
  assert.match(cfg, /^\[default\.extend-words\]/m);
});

// ---- 12: scheduled audit (.github/workflows/audit.yml) ------------------------------------

const eventBlock = (text, event) => text.match(new RegExp(`^ {2}${event}:\\n((?: {4}.*\\n)+)`, 'm'))?.[1] ?? '';

test('audit.yml runs weekly, on demand, and when dependency files change', () => {
  assert.ok(AUDIT, 'audit.yml exists');
  assert.match(AUDIT, /^on:\n/m);
  assert.match(AUDIT, /^ {2}schedule:\n {4}- cron: "\d{1,2} \d{1,2} \* \* [0-6]"( #.*)?$/m, 'a fixed weekly time');
  assert.match(AUDIT, /^ {2}workflow_dispatch:\s*$/m);
  for (const event of ['push', 'pull_request']) {
    const block = eventBlock(AUDIT, event);
    assert.ok(block, `${event} trigger`);
    for (const p of ['**/Cargo.lock', '**/Cargo.toml', 'deny.toml', 'app/package-lock.json', 'app/package.json']) {
      assert.ok(block.includes(`"${p}"`), `${event} paths include ${p}`);
    }
  }
});

test('audit.yml has the cargo-deny advisories job and the npm audit job', () => {
  const aj = parseJobs(AUDIT, 'audit.yml');
  assert.deepEqual(Object.keys(aj).sort(), ['cargo-deny', 'npm-audit']);
  // Same pinned action as ci.yml (one SHA to keep up to date).
  const ciDeny = usesLine(CI, 'EmbarkStudios/cargo-deny-action');
  assert.ok(ciDeny);
  const deny = aj['cargo-deny'].steps.find((s) => s.uses?.startsWith('EmbarkStudios/cargo-deny-action@'));
  assert.ok(deny, 'cargo-deny job uses the action');
  assert.equal(usesLine(AUDIT, 'EmbarkStudios/cargo-deny-action'), ciDeny);
  assert.match(deny.text, /command: check advisories$/m);

  const npm = aj['npm-audit'];
  assert.equal(npm.runsOn, 'ubuntu-latest');
  assert.equal(usesLine(AUDIT, 'actions/setup-node'), usesLine(CI, 'actions/setup-node'));
  assert.deepEqual(
    npm.steps.flatMap((s) => s.run),
    ['npm ci', 'npm audit --audit-level=high'],
  );
  for (const s of npm.steps.filter((s) => s.run.length)) assert.equal(s.workingDirectory, 'app');
});

// ---- 12b: real installs on a throwaway machine (.github/workflows/clean-windows.yml) --------

test('clean-windows.yml runs every case of the script on its own GitHub machine', () => {
  const text = WORKFLOWS['clean-windows.yml'];
  const cw = parseJobs(text, 'clean-windows.yml');
  assert.deepEqual(Object.keys(cw).sort(), ['installer', 'move']);
  for (const j of Object.values(cw)) assert.equal(j.runsOn, 'windows-latest');
  const script = read('scripts', 'clean-windows.ps1');
  const cases = script.match(/ValidateSet\(([^)]+)\)/)[1].match(/[\w-]+/g).sort();
  const matrix = text.match(/case: \[(.+)\]/)[1].split(',').map((c) => c.trim());
  assert.deepEqual(['installer', ...matrix].sort(), cases);
  assert.match(text, /fail-fast: false/);
});

test('the scripts that change the machine refuse to run anywhere but on a GitHub machine', () => {
  const script = read('scripts', 'clean-windows.ps1');
  const guard = script.indexOf("$env:RUNNER_ENVIRONMENT -ne 'github-hosted'");
  assert.ok(guard > 0 && guard < script.indexOf('function '), 'the check comes before everything else');
  assert.match(read('crates', 'rigg-core', 'tests', 'clean_windows.rs'), /RUNNER_ENVIRONMENT/);
});

// ---- 12c: releases (.github/workflows/release.yml) ---------------------------------------

const release = () => {
  const text = WORKFLOWS['release.yml'];
  return { text, jobs: parseJobs(text, 'release.yml') };
};

test('release.yml runs for version tags, and by hand as a rehearsal', () => {
  const { text } = release();
  assert.match(text, /^on:\n {2}workflow_dispatch:\n {2}push:\n {4}tags: \["v\*"\]\n/m);
  assert.match(text, /^ {2}cancel-in-progress: false$/m);
});

test('release.yml checks, builds, tries the installer, and only then drafts', () => {
  const { jobs: r } = release();
  assert.deepEqual(Object.keys(r), ['check', 'build', 'try', 'draft']);
  const needs = (id) => r[id].body.match(/^ {4}needs: (.+)$/m)?.[1];
  assert.equal(needs('build'), 'check');
  assert.equal(needs('try'), 'build');
  assert.equal(needs('draft'), '[check, build, try]');
  const run = (id) => r[id].steps.flatMap((s) => s.run).join('\n');
  assert.match(run('check'), /node scripts\/release-check\.mjs/);
  assert.match(run('check'), /git merge-base --is-ancestor "\$GITHUB_SHA" origin\/main/);
  assert.match(run('build'), /build-installer\.ps1/);
  assert.match(run('try'), /clean-windows\.ps1 -Case installer/);
  assert.doesNotMatch(run('try'), /build-installer/, 'it tries the file that is released, not another build of it');
});

test('a release is only ever a draft, only for a tag, and only that job can write', () => {
  const { jobs: r } = release();
  assert.match(r.draft.body, /^ {4}if: github\.event_name == 'push'$/m);
  assert.match(r.draft.body, /^ {4}permissions:\n {6}contents: write\b.*\n(?! {6}\S)/m);
  const create = r.draft.steps.flatMap((s) => s.run).join(' ');
  assert.match(create, /gh release create .*--draft\b/);
  assert.match(create, /--verify-tag\b/);
  assert.doesNotMatch(create, /--draft=false|gh release edit/);
  assert.ok(!r.draft.steps.some((s) => s.uses?.startsWith('actions/checkout@')), 'no repository code runs there');
});

test('release.yml builds without caches, which other runs could have written to', () => {
  const { text, jobs: r } = release();
  assert.doesNotMatch(text, /rust-cache|^\s+cache:/m);
  for (const s of Object.values(r).flatMap((j) => j.steps)) {
    if (s.uses?.startsWith('actions/setup-node@')) assert.match(s.text, /package-manager-cache: false/);
  }
});

// ---- 12d: updates (docs/api/updates.md) ----------------------------------------------------

const KEY_ENV = ['TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD'];

test('the signing secrets are only in the environment of the step that builds', () => {
  const { text, jobs: r } = release();
  const build = r.build.steps.find((s) => s.run.some((c) => c.includes('build-installer.ps1')));
  assert.deepEqual(build.env, Object.fromEntries(KEY_ENV.map((k) => [k, `\${{ secrets.${k} }}`])));
  assert.equal([...text.matchAll(/secrets\./g)].length, KEY_ENV.length, 'no secret anywhere else');
  for (const [file, other] of Object.entries(WORKFLOWS)) {
    if (file !== 'release.yml') assert.doesNotMatch(other, /TAURI_SIGNING/, file);
  }
});

test('release.yml puts no ${{ }} into a run script', () => {
  for (const s of Object.values(release().jobs).flatMap((j) => j.steps)) {
    for (const cmd of s.run) assert.ok(!cmd.includes('${{'), cmd);
  }
});

test('the update files are made only when the key is there', () => {
  const extra = JSON.parse(read('app', 'src-tauri', 'tauri.updater.conf.json'));
  assert.equal(extra.bundle.createUpdaterArtifacts, true);
  for (const file of ['tauri.conf.json', 'tauri.bundle.conf.json']) {
    assert.doesNotMatch(read('app', 'src-tauri', file), /createUpdaterArtifacts/, file);
  }
  const script = read('scripts', 'build-installer.ps1');
  assert.match(script, /if \(\$env:TAURI_SIGNING_PRIVATE_KEY\) \{[^}]*tauri\.updater\.conf\.json/);
});

test('the build writes latest.json and hands it on with the signature', () => {
  const { jobs: r } = release();
  const run = r.build.steps.flatMap((s) => s.run);
  const at = (part) => run.findIndex((c) => c.includes(part));
  assert.ok(at('build-installer.ps1') >= 0 && at('node scripts/update-manifest.mjs target/release/bundle/nsis') > at('build-installer.ps1'));
  const upload = r.build.steps.find((s) => s.uses?.startsWith('actions/upload-artifact@'));
  for (const path of ['*-setup.exe', '*-setup.exe.sig', 'latest.json']) {
    assert.ok(upload.text.includes(`target/release/bundle/nsis/${path}\n`), path);
  }
});

test('the draft is a normal release with the update files, and the checksums of the installer', () => {
  const run = release().jobs.draft.steps.flatMap((s) => s.run);
  const create = run.find((c) => c.startsWith('gh release create'));
  assert.doesNotMatch(create, /--prerelease/, '"latest" skips pre-releases');
  assert.match(create, / installer\/\* /);
  assert.ok(run.some((c) => c.includes('sha256sum -- *-setup.exe > SHA256SUMS.txt')));
  const needed = run.findIndex((c) => c.startsWith('test -f installer/latest.json'));
  assert.ok(needed >= 0 && needed < run.indexOf(create), 'no release without update files');
});

test('the app looks for updates at the latest release, checks a key, and runs the installer passively', () => {
  const conf = JSON.parse(read('app', 'src-tauri', 'tauri.conf.json'));
  const updater = conf.plugins.updater;
  assert.deepEqual(updater.endpoints, ['https://github.com/surajbalwani/rigg/releases/latest/download/latest.json']);
  assert.equal(typeof updater.pubkey, 'string');
  assert.equal(updater.windows.installMode, 'passive');
  assert.doesNotMatch(read('app', 'src-tauri', 'capabilities', 'default.json'), /updater|dialog/);
});

test('the installer opens the app again after a passive update (/P /UPDATE /R)', () => {
  const nsi = read('app', 'src-tauri', 'windows', 'installer.nsi');
  const success = nsi.match(/^Function \.onInstSuccess\n[\s\S]*?^FunctionEnd$/m)?.[0] ?? '';
  assert.match(success, /\$PassiveMode = 1[\s\S]*GetOptions\} \$CMDLINE "\/R"[\s\S]*RunAsUser "\$INSTDIR\\\$\{MAINBINARYNAME\}\.exe"/);
});

// ---- 13: optional git hook (lefthook) -----------------------------------------------------

test('lefthook.yml: fast, parallel, staged-files-only pre-commit checks', () => {
  const hook = read('lefthook.yml');
  assert.match(hook, /^pre-commit:\n {2}parallel: true$/m);
  assert.ok(hook.includes('{staged_files}'));
  assert.match(hook, /prettier --check \{staged_files\}/);
  assert.match(hook, /eslint .*\{staged_files\}/);
  assert.match(hook, /glob: "\*\.\{ts,tsx,js,css,json\}"/);
  assert.match(hook, /root: app\//);
  assert.match(hook, /cargo fmt --all -- --check/);
  assert.match(hook, /glob: "\*\.rs"/);
  assert.match(hook, /typos .*\{staged_files\}/);
  const commands = hook.split('\n').filter((l) => /^\s*(- )?run:/.test(l)).join('\n');
  assert.doesNotMatch(commands, /cargo (test|clippy|build|deny)|npm (run )?test|npm ci|npm install/, 'slow or networked steps stay in CI');
});

test('git hooks are opt-in: the app does not depend on lefthook or run install scripts', () => {
  const pkg = JSON.parse(read('app', 'package.json'));
  const deps = { ...pkg.dependencies, ...pkg.devDependencies };
  assert.ok(!('lefthook' in deps), 'lefthook is not a dependency (its package installs hooks on npm install)');
  for (const hookName of ['preinstall', 'install', 'postinstall', 'prepare']) {
    assert.ok(!(hookName in (pkg.scripts ?? {})), `no ${hookName} script`);
  }
});

// ---- 14: front-end lint and format --------------------------------------------------------

test('app/package.json has the lint and format scripts', () => {
  const { scripts } = JSON.parse(read('app', 'package.json'));
  assert.equal(scripts.lint, 'eslint . --max-warnings 0');
  assert.equal(scripts.format, 'prettier --write .');
  assert.equal(scripts['format:check'], 'prettier --check .');
});

test('check.ps1 has ui-lint and ui-format steps in app/, not Slow', () => {
  const steps = listSteps();
  const lint = steps.find((s) => s.name === 'ui-lint');
  const format = steps.find((s) => s.name === 'ui-format');
  assert.deepEqual([lint?.cmd, lint?.dir], ['npm run lint', 'app']);
  assert.deepEqual([format?.cmd, format?.dir], ['npm run format:check', 'app']);
  const ps1 = readFileSync(join(SCRIPTS, 'check.ps1'), 'utf8');
  assert.doesNotMatch(ps1, /Name = 'ui-(lint|format)'.*Slow = \$true/);
});

test('prettier and eslint config files exist, and prettier skips build output and the Rust side', () => {
  const ignore = read('app', '.prettierignore').split('\n').map((l) => l.trim());
  for (const p of ['dist', 'coverage', 'node_modules', 'src-tauri', 'package-lock.json']) {
    assert.ok(ignore.includes(p), `.prettierignore has ${p}`);
  }
  assert.ok(JSON.parse(read('app', '.prettierrc.json')).singleQuote === true);
  const eslint = read('app', 'eslint.config.js');
  for (const name of ['typescript-eslint', 'react-hooks', 'react-refresh', 'jsx-a11y', 'eslint-config-prettier']) {
    assert.ok(eslint.includes(name), `eslint.config.js uses ${name}`);
  }
});

// ---- 15: docs -----------------------------------------------------------------------------

test('README and CONTRIBUTING document the new checks, the opt-in hook and the AI policy', () => {
  const readme = read('README.md');
  const contributing = read('CONTRIBUTING.md');
  assert.ok(contributing.includes('cargo install typos-cli --locked'));
  // People who only want to use rigg never see build commands.
  assert.doesNotMatch(readme, /cargo (run|build|test)|npm --prefix/);
  assert.ok(readme.includes('AI-assisted contributions are welcome under the rules in [AI_POLICY.md](AI_POLICY.md).'));
  assert.ok(
    contributing.includes('as described in [SECURITY.md](SECURITY.md). If you use AI tools, read the [AI policy](AI_POLICY.md) first.'),
  );
  for (const cmd of ['npm run lint', 'npm run format:check', 'npm run format', 'typos']) {
    assert.ok(contributing.includes(cmd), `CONTRIBUTING mentions ${cmd}`);
  }
  assert.match(contributing, /^## Optional git hook$/m);
  assert.ok(contributing.includes('npx lefthook install'));
  assert.ok(contributing.includes('npx lefthook uninstall'));
  assert.match(contributing, /CI is the real gate/);
});

test('no doc or workflow says how rigg itself is developed', () => {
  for (const file of ['README.md', 'CONTRIBUTING.md', 'lefthook.yml', '_typos.toml', '.github/workflows/audit.yml']) {
    const text = read(...file.split('/'));
    assert.doesNotMatch(text, /\bClaude\b|\bAnthropic\b|co-authored-by/i, `${file} stays silent on that`);
  }
});

test('check.ps1 has the doc and deny steps (deny is Slow, doc sets RUSTDOCFLAGS)', () => {
  const steps = listSteps();
  const doc = steps.find((s) => s.name === 'doc');
  assert.equal(doc.cmd, 'cargo doc -p rigg-core --no-deps --locked');
  assert.deepEqual(doc.env, { RUSTDOCFLAGS: '-D warnings' });
  const deny = steps.find((s) => s.name === 'deny');
  assert.equal(deny.cmd, 'cargo deny check');
  const ps1 = readFileSync(join(SCRIPTS, 'check.ps1'), 'utf8');
  assert.match(ps1, /Name = 'deny'.*Slow = \$true/);
});
