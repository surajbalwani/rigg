// The Tauri CLI refuses to build or run the app when the Tauri npm packages and the Rust
// `tauri` crate are on different major.minor releases. CI builds the app with cargo, which
// does not check this, so this test does.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');

function crateVersion(cargoLock, name) {
  const block = cargoLock.split('[[package]]').find((b) => new RegExp(`^\\s*name = "${name}"\\s*$`, 'm').test(b));
  return block?.match(/^version = "([^"]+)"$/m)?.[1];
}

const majorMinor = (v) => v.split('.').slice(0, 2).join('.');

test('Tauri npm packages and the tauri crate share a major.minor release', () => {
  const cargoLock = readFileSync(join(ROOT, 'Cargo.lock'), 'utf8');
  const npmLock = JSON.parse(readFileSync(join(ROOT, 'app', 'package-lock.json'), 'utf8'));
  const crate = crateVersion(cargoLock, 'tauri');
  assert.ok(crate, 'tauri crate in Cargo.lock');
  for (const pkg of ['@tauri-apps/api', '@tauri-apps/cli']) {
    const v = npmLock.packages[`node_modules/${pkg}`]?.version;
    assert.ok(v, `${pkg} in app/package-lock.json`);
    assert.equal(majorMinor(v), majorMinor(crate), `${pkg} ${v} vs tauri crate ${crate}`);
  }
});
