// TDD guard for rigg. Pure functions (exported, unit-tested) plus thin CLI entry points, one per tool (JSON on stdin):
//   node scripts/tdd-guard.mjs claude-hook | codex-hook | copilot-hook | gemini-hook
// See CONTRIBUTING.md "Test-driven development is mandatory".
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { isAbsolute, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const norm = (p) => String(p).replace(/\\/g, '/');

/** @returns {'source'|'test'|'other'} */
export function classify(path) {
  const p = norm(path).replace(/^\.\//, '');
  const base = p.split('/').pop();
  if (
    /\.test\.(ts|tsx|mjs)$/.test(p) ||
    p.startsWith('app/src/test/') ||
    /^crates\/[^/]+\/tests\//.test(p) ||
    (p.endsWith('.rs') && (base === 'tests.rs' || base === 'testutil.rs' || /(^|\/)tests\//.test(p))) ||
    base.endsWith('_test.rs')
  ) {
    return 'test';
  }
  if (
    /^crates\/[^/]+\/src\/.+\.rs$/.test(p) ||
    /^app\/src\/.+\.(ts|tsx)$/.test(p) ||
    /^app\/src-tauri\/src\/.+\.rs$/.test(p) ||
    /^scripts\/[^/]+\.mjs$/.test(p)
  ) {
    return 'source';
  }
  return 'other';
}

/** Make a possibly-absolute (Windows or POSIX) path relative to the repo root, with forward slashes. */
export function toRepoRelative(path, root) {
  const p = norm(path);
  const r = norm(root).replace(/\/+$/, '');
  if (r && p.toLowerCase().startsWith(r.toLowerCase() + '/')) return p.slice(r.length + 1);
  return p;
}

const TEST_MARKERS = [/#\[test\]/g, /#\[cfg\(test\)\]/g, /\bproptest!/g, /#\[tokio::test\]/g];
const countMarkers = (text) => TEST_MARKERS.reduce((n, re) => n + (String(text ?? '').match(re)?.length ?? 0), 0);
const addsMarkers = (oldText, newText) => countMarkers(newText) > countMarkers(oldText);

/** Offset of the first line that is exactly `#[cfg(test)]`, or -1. */
function testModuleStart(text) {
  const m = /^[ \t]*#\[cfg\(test\)\][ \t]*\r?$/m.exec(text);
  return m ? m.index : -1;
}

/** True when `needle` occurs in `text` at least once and every occurrence lies after `start`. */
function allAfter(text, needle, start) {
  if (typeof needle !== 'string' || needle === '') return false;
  const first = text.indexOf(needle);
  if (first === -1) return false;
  for (let i = first; i !== -1; i = text.indexOf(needle, i + 1)) if (i <= start) return false;
  return true;
}

/** Is this edit of a .rs file a test edit? May throw if readFile throws (caller fails open). */
function isInlineTestEdit(toolName, toolInput, readFile, target) {
  if (!toolInput) return false;
  if (toolName === 'Write') return addsMarkers(readFile(target) ?? '', toolInput.content);
  const edits = toolName === 'MultiEdit' ? toolInput.edits : toolName === 'Edit' ? [toolInput] : null;
  if (!Array.isArray(edits) || edits.length === 0) return false;
  let text;
  let start;
  return edits.every((e) => {
    if (addsMarkers(e?.old_string, e?.new_string)) return true;
    if (text === undefined) {
      text = readFile(target) ?? '';
      start = testModuleStart(text);
    }
    return start !== -1 && allAfter(text, e?.old_string, start);
  });
}

export function checkEdit({ target, changedFiles, toolName, toolInput, readFile }) {
  if (classify(target) !== 'source') return { allow: true, reason: '' };
  if (changedFiles.some((f) => classify(f) === 'test')) return { allow: true, reason: '' };
  if (norm(target).endsWith('.rs') && readFile) {
    try {
      if (isInlineTestEdit(toolName, toolInput, readFile, target)) return { allow: true, reason: '' };
    } catch (e) {
      return { allow: true, reason: `tdd-guard: could not inspect edit, allowing (${e?.message ?? e})` };
    }
  }
  return {
    allow: false,
    reason: 'TDD: write or change a failing test first (see CONTRIBUTING.md). No test file has changed in the working tree.',
  };
}

// ---- thin CLI wrappers ----

const git = (args, cwd) =>
  execFileSync('git', args, { cwd, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'pipe'] });

function changedPaths(cwd) {
  const out = git(['status', '--porcelain', '-uall', '-z'], cwd);
  const parts = out.split('\0').filter(Boolean);
  const paths = [];
  for (let i = 0; i < parts.length; i++) {
    const entry = parts[i];
    paths.push(entry.slice(3));
    if (entry[0] === 'R' || entry[0] === 'C') i++; // skip the original path of a rename/copy
  }
  return paths;
}

function runClaudeHook() {
  try {
    const input = JSON.parse(readFileSync(0, 'utf8'));
    const filePath = input?.tool_input?.file_path;
    if (!filePath) return 0;
    const root = process.env.CLAUDE_PROJECT_DIR || git(['rev-parse', '--show-toplevel'], process.cwd()).trim();
    const target = toRepoRelative(filePath, root);
    const readFile = (t) => {
      try {
        return readFileSync(join(root, t), 'utf8');
      } catch (e) {
        if (e?.code === 'ENOENT') return null;
        throw e;
      }
    };
    const result = checkEdit({
      target,
      changedFiles: changedPaths(root),
      toolName: input.tool_name,
      toolInput: input.tool_input,
      readFile,
    });
    if (!result.allow) {
      console.error(result.reason);
      return 2;
    }
    return 0;
  } catch (e) {
    console.error(`tdd-guard: internal error, allowing edit (${e?.message ?? e})`);
    return 0;
  }
}

// ---- adapters for other tools (Codex, GitHub Copilot, Gemini CLI) ----
// Each adapter maps the tool's PreToolUse-style input to a list of edit targets and reuses checkEdit.
// Where only a patch or unknown arguments are available (no old/new text), the plain rule applies:
// a source edit needs a changed test file in the working tree (or in the same patch).

/** Paths named by `*** Add|Update|Delete File:` and `*** Move to:` headers of an apply_patch patch. */
export function parsePatchPaths(patch) {
  if (typeof patch !== 'string') return [];
  const paths = [];
  for (const m of patch.matchAll(/^\*\*\* (?:(?:Add|Update|Delete) File|Move to): (.+?)\s*$/gm)) paths.push(m[1]);
  return paths;
}

const asObject = (v) => {
  if (typeof v === 'string') {
    try {
      return JSON.parse(v);
    } catch {
      return { command: v };
    }
  }
  return v && typeof v === 'object' ? v : {};
};

/** Each extractor returns [{ path, toolName?, toolInput? }]; an empty list means "not an edit, allow". */
const EXTRACTORS = {
  'gemini-hook': (input) => {
    const ti = asObject(input.tool_input);
    if (!ti.file_path) return [];
    if (input.tool_name === 'replace') return [{ path: ti.file_path, toolName: 'Edit', toolInput: ti }];
    if (input.tool_name === 'write_file') return [{ path: ti.file_path, toolName: 'Write', toolInput: ti }];
    return [];
  },
  'codex-hook': (input) => {
    if (input.tool_name !== 'apply_patch') return [];
    return parsePatchPaths(asObject(input.tool_input).command).map((path) => ({ path }));
  },
  'copilot-hook': (input) => {
    const name = String(input.toolName ?? input.tool_name ?? '');
    if (!/^(edit|create|apply_patch|str_replace_editor|write|multiedit)$/i.test(name)) return [];
    const args = asObject(input.toolArgs ?? input.tool_input);
    const direct = args.path ?? args.file_path ?? args.filePath;
    const fromPatch = [args.command, args.patch, args.input].flatMap(parsePatchPaths);
    return [...(typeof direct === 'string' ? [direct] : []), ...fromPatch].map((path) => ({ path }));
  },
};

function runAdapter(mode) {
  try {
    const input = JSON.parse(readFileSync(0, 'utf8'));
    const targets = EXTRACTORS[mode](input ?? {});
    if (targets.length === 0) return 0;
    const cwd = typeof input.cwd === 'string' && input.cwd ? input.cwd : process.cwd();
    const root = git(['rev-parse', '--show-toplevel'], cwd).trim();
    const rel = (p) => toRepoRelative(isAbsolute(p) ? p : resolve(cwd, p), root);
    const readFile = (t) => {
      try {
        return readFileSync(join(root, t), 'utf8');
      } catch (e) {
        if (e?.code === 'ENOENT') return null;
        throw e;
      }
    };
    // Files named by this very edit count as "changed" so a patch that adds a test and its code passes.
    const changedFiles = [...changedPaths(root), ...targets.map((t) => rel(t.path))];
    for (const t of targets) {
      const result = checkEdit({ target: rel(t.path), changedFiles, toolName: t.toolName, toolInput: t.toolInput, readFile });
      if (!result.allow) return deny(mode, result.reason);
    }
    return 0;
  } catch (e) {
    console.error(`tdd-guard: internal error, allowing edit (${e?.message ?? e})`);
    return 0;
  }
}

function deny(mode, reason) {
  if (mode === 'copilot-hook') {
    console.log(JSON.stringify({ permissionDecision: 'deny', permissionDecisionReason: reason }));
    return 0;
  }
  console.error(reason);
  return 2;
}

if (process.argv[1] && norm(fileURLToPath(import.meta.url)).toLowerCase() === norm(process.argv[1]).toLowerCase()) {
  const [cmd] = process.argv.slice(2);
  if (cmd === 'claude-hook') process.exitCode = runClaudeHook();
  else if (cmd in EXTRACTORS) process.exitCode = runAdapter(cmd);
  else {
    console.error('usage: tdd-guard.mjs claude-hook|codex-hook|copilot-hook|gemini-hook');
    process.exitCode = 64;
  }
}
