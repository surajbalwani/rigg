// Checks a release before it is built, and prints its notes from CHANGELOG.md:
//   node scripts/release-check.mjs v0.1.0   the tag has to be the version in the root Cargo.toml,
//                                           and the update key has to be there
//   node scripts/release-check.mjs          a rehearsal, without a tag
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const lines = (text) => text.replaceAll('\r\n', '\n').split('\n');

/** The one version number, from `[workspace.package]` of the root Cargo.toml. */
export function workspaceVersion(toml) {
  const all = lines(toml);
  const start = all.indexOf('[workspace.package]');
  for (const line of start < 0 ? [] : all.slice(start + 1)) {
    if (line.startsWith('[')) break;
    const found = /^version = "(.+)"$/.exec(line);
    if (found) return found[1];
  }
  throw new Error('There is no version in [workspace.package] of Cargo.toml.');
}

export function checkTag(tag, version) {
  if (tag !== `v${version}`) {
    throw new Error(`The tag ${tag} doesn't match the version in Cargo.toml: it should be v${version}.`);
  }
}

/** A released app takes updates only when it was built with the key to check them. */
export function checkPubkey(tauriConf) {
  const pubkey = JSON.parse(tauriConf).plugins?.updater?.pubkey;
  if (typeof pubkey !== 'string' || !pubkey.trim()) {
    throw new Error('plugins.updater.pubkey in app/src-tauri/tauri.conf.json is empty: this release could never update.');
  }
}

/** What `## <version>` says in the changelog, up to the next version. */
export function notesFor(changelog, version) {
  const all = lines(changelog);
  const start = all.indexOf(`## ${version}`);
  const rest = start < 0 ? [] : all.slice(start + 1);
  const end = rest.findIndex((line) => line.startsWith('## '));
  const notes = (end < 0 ? rest : rest.slice(0, end)).join('\n').trim();
  if (!notes) throw new Error(`CHANGELOG.md says nothing about ${version}.`);
  return `${notes}\n`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = join(dirname(fileURLToPath(import.meta.url)), '..');
  const read = (file) => readFileSync(join(root, file), 'utf8');
  const tag = process.argv[2];
  try {
    const version = workspaceVersion(read('Cargo.toml'));
    if (tag !== undefined) {
      checkTag(tag, version);
      checkPubkey(read('app/src-tauri/tauri.conf.json'));
    }
    process.stdout.write(notesFor(read('CHANGELOG.md'), version));
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = 1;
  }
}
