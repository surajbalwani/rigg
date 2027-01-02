// A release stops before anything is built when its git tag, the version in the root Cargo.toml and
// CHANGELOG.md don't agree.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { checkPubkey, checkTag, notesFor, workspaceVersion } from './release-check.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (file) => readFileSync(join(root, file), 'utf8');

const CHANGELOG = '# Changelog\n\n## 0.2.0\n\n- Second.\n\n### Fixed\n\n- A bug.\n\n## 0.1.0\n\n- First.\n';

test('the version is the one of the workspace, not of a dependency', () => {
  const toml = '[workspace.dependencies]\nversion = "9.9.9"\n\n[workspace.package]\nversion = "0.1.0"\n';
  assert.equal(workspaceVersion(toml), '0.1.0');
  assert.equal(workspaceVersion(toml.replaceAll('\n', '\r\n')), '0.1.0');
  assert.throws(() => workspaceVersion('[package]\nversion = "1.0.0"\n'), /no version/);
});

test('only the tag v<version> is accepted', () => {
  checkTag('v0.1.0', '0.1.0');
  for (const tag of ['0.1.0', 'v0.1.1', 'v0.1.0-rc.1', 'v0.1', 'V0.1.0', 'v0.1.0 ', '']) {
    assert.throws(() => checkTag(tag, '0.1.0'), /v0\.1\.0/, JSON.stringify(tag));
  }
});

test('the notes are the section of that version, with its own subsections', () => {
  assert.equal(notesFor(CHANGELOG, '0.2.0'), '- Second.\n\n### Fixed\n\n- A bug.\n');
  assert.equal(notesFor(CHANGELOG, '0.1.0'), '- First.\n');
  assert.equal(notesFor(CHANGELOG.replaceAll('\n', '\r\n'), '0.1.0'), '- First.\n');
});

test('a version without notes is refused', () => {
  assert.throws(() => notesFor(CHANGELOG, '0.3.0'), /CHANGELOG\.md.*0\.3\.0/);
  assert.throws(() => notesFor(CHANGELOG, '0.1'), /CHANGELOG\.md/, 'a part of a version is not that version');
  assert.throws(() => notesFor('## 0.1.0\n\n## 0.0.9\n\n- Old.\n', '0.1.0'), /CHANGELOG\.md/, 'an empty section');
});

const config = (pubkey) => JSON.stringify({ plugins: { updater: { pubkey } } });

test('a release needs the public key the app checks its updates with', () => {
  checkPubkey(config('dW50cnVzdGVk'));
  for (const text of [config(''), config('  '), config(undefined), config(5), '{}', '{"plugins":{}}']) {
    assert.throws(() => checkPubkey(text), /plugins\.updater\.pubkey/, text);
  }
  assert.throws(() => checkPubkey('not json'));
});

// The command line, on a made-up copy of the repository, so it does not depend on the real key.
function runOn(pubkey, ...args) {
  const copy = mkdtempSync(join(tmpdir(), 'rigg-release-'));
  try {
    mkdirSync(join(copy, 'scripts'));
    mkdirSync(join(copy, 'app', 'src-tauri'), { recursive: true });
    copyFileSync(join(root, 'scripts', 'release-check.mjs'), join(copy, 'scripts', 'release-check.mjs'));
    writeFileSync(join(copy, 'Cargo.toml'), '[workspace.package]\nversion = "0.2.0"\n');
    writeFileSync(join(copy, 'CHANGELOG.md'), CHANGELOG);
    writeFileSync(join(copy, 'app', 'src-tauri', 'tauri.conf.json'), config(pubkey));
    return spawnSync(process.execPath, [join(copy, 'scripts', 'release-check.mjs'), ...args], { encoding: 'utf8' });
  } finally {
    rmSync(copy, { recursive: true, force: true });
  }
}

test('on the command line: the notes for the right tag, exit 1 with the reason for a wrong one', () => {
  const good = runOn('key', 'v0.2.0');
  assert.equal(good.status, 0, good.stderr);
  assert.equal(good.stdout, notesFor(CHANGELOG, '0.2.0'));
  const bad = runOn('key', 'v99.0.0');
  assert.equal(bad.status, 1);
  assert.equal(bad.stdout, '');
  assert.match(bad.stderr, /^The tag v99\.0\.0 /);
});

test('on the command line: a tag is refused while the public key is empty, a rehearsal is not', () => {
  const tagged = runOn('', 'v0.2.0');
  assert.equal(tagged.status, 1);
  assert.equal(tagged.stdout, '');
  assert.match(tagged.stderr, /plugins\.updater\.pubkey/);
  assert.equal(runOn('').status, 0, 'without a tag (a rehearsal) only the notes are checked');
  const real = workspaceVersion(read('Cargo.toml'));
  assert.equal(spawnSync(process.execPath, [join(root, 'scripts', 'release-check.mjs')]).status, 0, real);
});
