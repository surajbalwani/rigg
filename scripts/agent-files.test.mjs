// AGENTS.md is the one set of instructions for AI coding agents. Tools that don't read it
// on their own get a small pointer file; these tests keep the pointers from drifting.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (p) => readFileSync(join(root, p), 'utf8');

test('AGENTS.md exists and points people to CONTRIBUTING.md', () => {
  assert.ok(existsSync(join(root, 'AGENTS.md')));
  assert.match(read('AGENTS.md'), /CONTRIBUTING\.md/);
});

for (const file of ['CLAUDE.md', 'GEMINI.md']) {
  test(`${file} only imports AGENTS.md`, () => {
    assert.equal(read(file).trim(), '@AGENTS.md');
  });
}

test('.aider.conf.yml loads AGENTS.md as read-only context', () => {
  assert.match(read('.aider.conf.yml'), /^read:\s*AGENTS\.md\s*$/m);
});
