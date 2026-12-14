import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const conf = JSON.parse(readFileSync(join(ROOT, 'app', 'src-tauri', 'tauri.conf.json'), 'utf8'));

// Tauri accepts the CSP as one string or as a { directive: string | string[] } map.
function directives(csp) {
  if (typeof csp === 'string') {
    return Object.fromEntries(
      csp
        .split(';')
        .map((d) => d.trim())
        .filter(Boolean)
        .map((d) => {
          const [name, ...rest] = d.split(/\s+/);
          return [name, rest];
        }),
    );
  }
  return Object.fromEntries(
    Object.entries(csp).map(([k, v]) => [k, (Array.isArray(v) ? v.join(' ') : v).split(/\s+/).filter(Boolean)]),
  );
}

const csp = conf.app?.security?.csp;
const d = csp ? directives(csp) : {};
const allSources = Object.values(d).flat();

// Origins Tauri 2 itself uses on Windows (IPC and the asset protocol).
const TAURI_ORIGINS = new Set(['ipc:', 'http://ipc.localhost', 'asset:', 'http://asset.localhost']);

test('tauri.conf.json sets a non-null CSP', () => {
  assert.ok(csp !== null && csp !== undefined, 'csp must be set');
  assert.ok(Object.keys(d).length > 0, 'csp must have directives');
});

test('CSP: default-src is exactly self', () => {
  assert.deepEqual(d['default-src'], ["'self'"]);
});

test('CSP: no unsafe-eval anywhere', () => {
  assert.ok(!allSources.includes("'unsafe-eval'"));
});

test('CSP: no wildcards and no http/https sources except Tauri origins', () => {
  for (const s of allSources) {
    assert.ok(!s.includes('*'), `wildcard source ${s}`);
    if (/^https?:/i.test(s)) assert.ok(TAURI_ORIGINS.has(s), `remote source ${s}`);
  }
});

test('CSP: object-src none, base-uri self or none', () => {
  assert.deepEqual(d['object-src'], ["'none'"]);
  assert.ok(["'self'"].concat(["'none'"]).some((v) => d['base-uri']?.length === 1 && d['base-uri'][0] === v));
});

test('CSP: IPC is reachable and nothing else can be connected to', () => {
  const connect = d['connect-src'] ?? [];
  assert.ok(connect.includes('ipc:'));
  assert.ok(connect.includes('http://ipc.localhost'));
  assert.ok(connect.every((s) => TAURI_ORIGINS.has(s) || s === "'self'"));
});

test('CSP: scripts are self only (Tauri adds hashes); inline style attributes allowed separately', () => {
  assert.deepEqual(d['script-src'], ["'self'"]);
  // Tauri adds a nonce to style-src, which makes 'unsafe-inline' there ignored; style="" attributes
  // need their own directive.
  assert.deepEqual(d['style-src-attr'], ["'unsafe-inline'"]);
  assert.ok(!(d['style-src'] ?? []).includes("'unsafe-inline'"), 'no unsafe-inline in style-src');
});

test('CSP: frame-ancestors is omitted (ignored in meta-delivered CSP); frames are blocked instead', () => {
  assert.ok(!('frame-ancestors' in d));
  assert.deepEqual(d['frame-src'], ["'none'"]);
});

test('devCsp (dev server only) keeps the hard limits and only adds the Vite websocket', () => {
  const dev = conf.app?.security?.devCsp;
  assert.ok(dev, 'devCsp must be set: dev needs the Vite HMR websocket and the React refresh inline script');
  const dd = directives(dev);
  assert.deepEqual(dd['default-src'], ["'self'"]);
  assert.deepEqual(dd['object-src'], ["'none'"]);
  assert.ok(!Object.values(dd).flat().includes("'unsafe-eval'"));
  assert.ok(dd['connect-src'].includes('ws://localhost:1420'));
  assert.ok(!Object.values(dd).flat().some((s) => s.includes('*')));
});
