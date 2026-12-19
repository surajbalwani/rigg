// The Rust `tauri` crate is held on 2.12: tauri 2.13 needs Rust 1.92, and the workspace
// rust-version is lower, so cargo's MSRV-aware resolver keeps 2.12. The Tauri CLI refuses to
// build when the npm packages and the crate differ in major.minor (scripts/tauri-versions.test.mjs),
// so .github/dependabot.yml holds @tauri-apps/api and @tauri-apps/cli on 2.12 too. These tests keep
// that hold honest: it must be there while it is needed, and CI fails as soon as it is not.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (...p) => readFileSync(join(ROOT, ...p), 'utf8').replace(/\r\n/g, '\n');

// The next Tauri release line and the Rust it needs (`cargo info tauri@2.13.0`: rust-version 1.92).
const TAURI_NEXT = '2.13';
const RUST_FOR_TAURI_NEXT = '1.92';
const TAURI_NPM = ['@tauri-apps/api', '@tauri-apps/cli'];

test('two-part version comparison', () => {
  assert.equal(cmpMajorMinor('1.90', '1.92') < 0, true);
  assert.equal(cmpMajorMinor('1.92', '1.92'), 0);
  assert.equal(cmpMajorMinor('1.100', '1.92') > 0, true);
  assert.equal(cmpMajorMinor('2.12.7', '2.13') < 0, true);
  assert.equal(cmpMajorMinor('2.13.1', '2.13'), 0);
  assert.equal(cmpMajorMinor('3.0.0', '2.13') > 0, true);
  assert.throws(() => cmpMajorMinor('banana', '2.13'), /cannot read/);
});

test('decision: hold Tauri npm only while the crate is behind and the MSRV keeps it there', () => {
  assert.equal(holdNeeded({ crate: '2.12.7', rustVersion: '1.90' }), true);
  assert.equal(holdNeeded({ crate: '2.12.7', rustVersion: '1.92' }), false);
  assert.equal(holdNeeded({ crate: '2.13.0', rustVersion: '1.90' }), false);
  assert.equal(holdNeeded({ crate: '2.13.0', rustVersion: '1.92' }), false);
});

test('dependabot.yml holds the Tauri npm packages exactly while the tauri crate cannot move', () => {
  const npmBlock = read('.github', 'dependabot.yml')
    .split(/^ {2}- package-ecosystem: /m)
    .find((b) => b.startsWith('"npm"'));
  assert.ok(npmBlock, 'npm entry in dependabot.yml');
  const held = TAURI_NPM.map((name) =>
    new RegExp(
      `- dependency-name: "${name}"\\s*\\n\\s+update-types:\\s*\\n` +
        '\\s+- "version-update:semver-minor"\\s*\\n\\s+- "version-update:semver-major"',
    ).test(npmBlock),
  );

  const crate = crateVersion(read('Cargo.lock'), 'tauri');
  assert.ok(crate, 'tauri crate in Cargo.lock');
  const rustVersion = read('Cargo.toml').match(/^rust-version = "([^"]+)"$/m)?.[1];
  assert.ok(rustVersion, 'workspace rust-version in Cargo.toml');

  if (holdNeeded({ crate, rustVersion })) {
    TAURI_NPM.forEach((name, i) =>
      assert.ok(
        held[i],
        `tauri crate ${crate} cannot reach ${TAURI_NEXT} on Rust ${rustVersion}: ` +
          `dependabot.yml must hold ${name} on its current minor`,
      ),
    );
  } else {
    assert.ok(
      !held.some(Boolean),
      `the tauri crate can move to ${TAURI_NEXT} now (crate ${crate}, rust-version ${rustVersion}). ` +
        'Remove the @tauri-apps ignores from .github/dependabot.yml, run `cargo update -p tauri -p tauri-build`, ' +
        `and bump TAURI_NEXT and RUST_FOR_TAURI_NEXT in ${'scripts/dependabot-tauri.test.mjs'}.`,
    );
  }
});

function holdNeeded({ crate, rustVersion }) {
  return cmpMajorMinor(crate, TAURI_NEXT) < 0 && cmpMajorMinor(rustVersion, RUST_FOR_TAURI_NEXT) < 0;
}

function crateVersion(cargoLock, name) {
  const block = cargoLock.split('[[package]]').find((b) => new RegExp(`^\\s*name = "${name}"\\s*$`, 'm').test(b));
  return block?.match(/^version = "([^"]+)"$/m)?.[1];
}

function cmpMajorMinor(a, b) {
  const [x, y] = [a, b].map((v) => {
    const m = v.match(/^(\d+)\.(\d+)(?:\.\d+)?$/);
    if (!m) throw new Error(`cannot read version "${v}"`);
    return [Number(m[1]), Number(m[2])];
  });
  return x[0] - y[0] || x[1] - y[1];
}
