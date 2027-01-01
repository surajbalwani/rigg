// rigg has one version number, in the root Cargo.toml. Everything else takes it from there, so the app, the
// `rigg` command and the installer can never say different things.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (file) => readFileSync(join(root, file), 'utf8').replaceAll('\r\n', '\n');
const json = (file) => JSON.parse(read(file));
/** The lines of one `[section]` of a Cargo.toml. */
const section = (toml, name) => toml.split(/^(?=\[)/m).find((s) => s.startsWith(`[${name}]`)) ?? '';

const workspace = read('Cargo.toml');
const version = /^version = "(.+)"$/m.exec(section(workspace, 'workspace.package'))?.[1];
const members = [...section(workspace, 'workspace').matchAll(/^\s+"(.+)",?$/gm)].map((m) => m[1]);

test('the root Cargo.toml has a plain version', () => {
  assert.match(version ?? '', /^\d+\.\d+\.\d+$/);
});

test('every crate takes its version from there', () => {
  assert.ok(members.length >= 5, `found only ${members}`);
  for (const member of members) {
    assert.match(section(read(`${member}/Cargo.toml`), 'package'), /^version\.workspace = true$/m, member);
  }
});

test('the lock file agrees, so a release build with --locked works', () => {
  const lock = read('Cargo.lock');
  const names = [...lock.matchAll(/^name = "(rigg-.+)"\nversion = "(.+)"$/gm)];
  assert.equal(names.length, members.length);
  for (const [, name, locked] of names) assert.equal(locked, version, name);
});

test('the UI package and the installer settings carry no number of their own', () => {
  assert.equal(json('app/package.json').version, undefined);
  assert.equal(json('app/package-lock.json').version, undefined);
  assert.equal(json('app/package-lock.json').packages[''].version, undefined);
  assert.equal(json('app/src-tauri/tauri.conf.json').version, undefined);
});
