import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const json = (p) => JSON.parse(readFileSync(join(ROOT, p), 'utf8'));

test('.claude/settings.json: guard hook runs claude-hook and fails closed', () => {
  const entries = json('.claude/settings.json').hooks.PreToolUse.flatMap((g) => g.hooks);
  const guard = entries.filter((h) => /tdd-guard\.mjs"? claude-hook/.test(h.command));
  assert.equal(guard.length, 1);
  assert.equal(guard[0].type, 'command');
  assert.equal(guard[0].onFailure, 'block');
});

test('.codex/hooks.json: PreToolUse apply_patch runs codex-hook', () => {
  const groups = json('.codex/hooks.json').hooks.PreToolUse;
  const g = groups.find((x) => x.hooks.some((h) => /tdd-guard\.mjs codex-hook/.test(h.command)));
  assert.ok(g, 'codex-hook entry');
  assert.match(g.matcher, /apply_patch/);
  assert.equal(g.hooks[0].type, 'command');
  assert.ok(g.hooks[0].timeout > 0);
});

test('.github/hooks: a Copilot preToolUse entry runs copilot-hook', () => {
  const dir = join(ROOT, '.github', 'hooks');
  assert.ok(existsSync(dir));
  const cfgs = readdirSync(dir).filter((f) => f.endsWith('.json')).map((f) => json(`.github/hooks/${f}`));
  const entry = cfgs.flatMap((c) => c.hooks?.preToolUse ?? []).find((h) => /tdd-guard\.mjs copilot-hook/.test(h.bash ?? h.command ?? ''));
  assert.ok(entry, 'copilot-hook entry');
  assert.ok(cfgs.every((c) => c.version === 1));
  assert.equal(entry.type, 'command');
  assert.match(entry.powershell, /tdd-guard\.mjs copilot-hook/);
  assert.ok(entry.timeoutSec > 0);
});

test('.gemini/settings.json: BeforeTool replace|write_file runs gemini-hook', () => {
  const groups = json('.gemini/settings.json').hooks.BeforeTool;
  const g = groups.find((x) => x.hooks.some((h) => /tdd-guard\.mjs gemini-hook/.test(h.command)));
  assert.ok(g, 'gemini-hook entry');
  assert.match(g.matcher, /replace/);
  assert.match(g.matcher, /write_file/);
  assert.equal(g.hooks[0].type, 'command');
  assert.ok(g.hooks[0].timeout >= 1000, 'Gemini timeout is in milliseconds');
});
