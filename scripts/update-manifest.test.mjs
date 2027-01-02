// latest.json, the file the app reads to learn about a new version (docs/api/updates.md).
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { checkSignature, installerUrl, manifest } from './update-manifest.mjs';

const SCRIPTS = dirname(fileURLToPath(import.meta.url));

// What `tauri build` writes next to the installer: a minisign signature file, in base64. Made up.
const SIGNATURE = Buffer.from('untrusted comment: signature from tauri secret key\nRUQmade+up=\ntrusted comment: x\nbWFkZQ==\n').toString(
  'base64',
);

const REPO = 'someone/rigg';
const NAME = 'rigg_0.2.0_x64-setup.exe';
const DATE = '2027-01-02T03:04:05.000Z';
const CHANGELOG = '# Changelog\n\n## 0.2.0\n\n- Second.\n\n## 0.1.0\n\n- First.\n';

const input = { version: '0.2.0', changelog: CHANGELOG, signature: `${SIGNATURE}\n`, repo: REPO, installer: NAME, date: DATE };

test('the manifest names the version, the notes, the date and the signed installer of that release', () => {
  assert.deepEqual(manifest(input), {
    version: '0.2.0',
    notes: '- Second.',
    pub_date: DATE,
    platforms: {
      'windows-x86_64': {
        signature: SIGNATURE,
        url: 'https://github.com/someone/rigg/releases/download/v0.2.0/rigg_0.2.0_x64-setup.exe',
      },
    },
  });
});

test('a signature file that is not one is refused', () => {
  checkSignature(SIGNATURE);
  for (const bad of ['', '   \n', 'not base64 !', 'AAA', Buffer.from('hello').toString('base64'), `${SIGNATURE}\nsecond`]) {
    assert.throws(() => manifest({ ...input, signature: bad }), /signature/, JSON.stringify(bad));
  }
});

test('a version that is not x.y.z is refused', () => {
  for (const bad of ['', '0.2', 'v0.2.0', '0.2.0 ', '0.2.0/..', '0.2.0-rc.1']) {
    assert.throws(() => manifest({ ...input, version: bad }), /version/, JSON.stringify(bad));
  }
});

test('the installer has to be the one of that version, from a plain repository name', () => {
  assert.throws(() => manifest({ ...input, installer: 'rigg_0.1.0_x64-setup.exe' }), /0\.2\.0/);
  for (const repo of ['', 'rigg', 'a/b/c', 'a b/rigg', undefined]) {
    assert.throws(() => installerUrl(repo, '0.2.0', NAME), /repository/, String(repo));
  }
});

test('a version without notes in CHANGELOG.md is refused', () => {
  assert.throws(() => manifest({ ...input, changelog: '## 0.1.0\n\n- First.\n' }), /CHANGELOG\.md/);
});

// The command line, on a made-up copy of the repository.
function tree(files) {
  const root = mkdtempSync(join(tmpdir(), 'rigg-manifest-'));
  mkdirSync(join(root, 'scripts'));
  for (const name of ['update-manifest.mjs', 'release-check.mjs']) copyFileSync(join(SCRIPTS, name), join(root, 'scripts', name));
  mkdirSync(join(root, 'nsis'));
  writeFileSync(join(root, 'Cargo.toml'), '[workspace.package]\nversion = "0.2.0"\n');
  writeFileSync(join(root, 'CHANGELOG.md'), CHANGELOG);
  for (const [name, text] of Object.entries(files)) writeFileSync(join(root, 'nsis', name), text);
  return root;
}

function run(files, check) {
  const root = tree(files);
  try {
    const result = spawnSync(process.execPath, [join(root, 'scripts', 'update-manifest.mjs'), join(root, 'nsis')], {
      encoding: 'utf8',
      env: { ...process.env, GITHUB_REPOSITORY: REPO },
    });
    const out = join(root, 'nsis', 'latest.json');
    check(result, existsSync(out) ? JSON.parse(readFileSync(out, 'utf8')) : null);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test('on the command line it writes latest.json next to the signed installer', () => {
  run({ [NAME]: 'exe', [`${NAME}.sig`]: SIGNATURE }, (result, json) => {
    assert.equal(result.status, 0, result.stderr);
    assert.equal(json.version, '0.2.0');
    assert.equal(json.platforms['windows-x86_64'].signature, SIGNATURE);
    assert.match(json.platforms['windows-x86_64'].url, /\/v0\.2\.0\/rigg_0\.2\.0_x64-setup\.exe$/);
    assert.ok(Math.abs(Date.parse(json.pub_date) - Date.now()) < 60_000);
  });
});

test('without a signature (a rehearsal without the key) there are no update files', () => {
  run({ [NAME]: 'exe' }, (result, json) => {
    assert.equal(result.status, 0, result.stderr);
    assert.equal(json, null);
    assert.match(result.stdout, /no update files/);
  });
});

test('no installer, or a damaged signature, fails with the reason', () => {
  run({}, (result, json) => {
    assert.equal(result.status, 1);
    assert.match(result.stderr, /rigg_0\.2\.0_x64-setup\.exe/);
    assert.equal(json, null);
  });
  run({ [NAME]: 'exe', [`${NAME}.sig`]: 'junk' }, (result, json) => {
    assert.equal(result.status, 1);
    assert.match(result.stderr, /signature/);
    assert.equal(json, null);
  });
});
