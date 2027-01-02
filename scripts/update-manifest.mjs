// Writes latest.json, the file the app reads to learn about a new version (docs/api/updates.md),
// next to the signed installer:
//   node scripts/update-manifest.mjs target/release/bundle/nsis
// `tauri build` signs the installer only when it has the key. Without a signature there is
// nothing to write.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { notesFor, workspaceVersion } from './release-check.mjs';

/** A Tauri `.sig` file is a minisign signature file in base64, on one line. */
export function checkSignature(signature) {
  const plain = /^[A-Za-z0-9+/]+={0,2}$/.test(signature) && signature.length % 4 === 0;
  if (!plain || !Buffer.from(signature, 'base64').toString('utf8').startsWith('untrusted comment:')) {
    throw new Error('The signature file is not a signature made by `tauri build`.');
  }
}

const installerName = (version) => `rigg_${version}_x64-setup.exe`;

export function installerUrl(repo, version, installer) {
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo ?? '')) throw new Error(`"${repo}" is not a repository (owner/name).`);
  return `https://github.com/${repo}/releases/download/v${version}/${installer}`;
}

export function manifest({ version, changelog, signature, repo, installer, date }) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`"${version}" is not a version (x.y.z).`);
  if (installer !== installerName(version)) throw new Error(`${installer} is not the installer of ${version}.`);
  const trimmed = signature.trim();
  checkSignature(trimmed);
  return {
    version,
    notes: notesFor(changelog, version).trim(),
    pub_date: date,
    platforms: { 'windows-x86_64': { signature: trimmed, url: installerUrl(repo, version, installer) } },
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = join(dirname(fileURLToPath(import.meta.url)), '..');
  const read = (file) => readFileSync(join(root, file), 'utf8');
  try {
    const folder = process.argv[2];
    const version = workspaceVersion(read('Cargo.toml'));
    const installer = installerName(version);
    if (!folder || !existsSync(join(folder, installer))) throw new Error(`There is no ${installer} in ${folder}.`);
    const sig = join(folder, `${installer}.sig`);
    if (!existsSync(sig)) {
      process.stdout.write('The installer is not signed for updates: no update files.\n');
    } else {
      const json = manifest({
        version,
        changelog: read('CHANGELOG.md'),
        signature: readFileSync(sig, 'utf8'),
        repo: process.env.GITHUB_REPOSITORY,
        installer,
        date: new Date().toISOString(),
      });
      writeFileSync(join(folder, 'latest.json'), `${JSON.stringify(json, null, 2)}\n`);
      process.stdout.write(`Wrote latest.json for ${version}.\n`);
    }
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = 1;
  }
}
