import { describe, expect, it } from 'vitest';

/**
 * Guard: no UI copy names a milestone ("M1", "M3", "arrives in", "milestone"). A button either works or is
 * not shown; where nothing can be done, the copy says so plainly. Comments may still mention milestones.
 */

// Every non-test source file, as text. (Vite inlines this; no node:fs needed.)
const SOURCES = import.meta.glob(['/src/**/*.{ts,tsx}', '!/src/**/*.test.{ts,tsx}', '!/src/test/**'], {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>;

const FORBIDDEN = /arrives in|\bM[0-9]\b|milestone/i;

/** SVG path data such as "M3 11l9-7 9 7" is not copy, even though "M3" looks like a milestone. */
const PATH_DATA = /^[MmLlHhVvCcSsQqTtAaZz0-9\s.,+-]+$/;

/** The last non-space character before `i` ('' at the start). */
function prevSignificant(src: string, i: number): string {
  let j = i - 1;
  while (j >= 0 && /\s/.test(src[j])) j--;
  return j >= 0 ? src[j] : ';';
}

/**
 * The string literals of a TypeScript/TSX source, with comments removed. A small scanner rather than a
 * regex so `//` inside a string (a URL) is not taken for a comment and quotes inside comments are ignored.
 */
export function stringLiterals(src: string): string[] {
  const out: string[] = [];
  let i = 0;
  // Template literals nest through `${ ... }`; this stack remembers how many braces each one has open.
  const templates: number[] = [];
  let tpl = false; // currently inside template text
  let cur = '';

  const flush = () => {
    out.push(cur);
    cur = '';
  };

  while (i < src.length) {
    const c = src[i];
    const n = src[i + 1];
    if (tpl) {
      if (c === '\\') {
        cur += src.slice(i, i + 2);
        i += 2;
      } else if (c === '`') {
        flush();
        tpl = false;
        i++;
      } else if (c === '$' && n === '{') {
        flush();
        templates.push(0);
        tpl = false;
        i += 2;
      } else {
        cur += c;
        i++;
      }
      continue;
    }
    if (c === '/' && n === '/') {
      while (i < src.length && src[i] !== '\n') i++;
    } else if (c === '/' && n === '*') {
      const end = src.indexOf('*/', i + 2);
      i = end === -1 ? src.length : end + 2;
    } else if (c === '/' && /[(,=:[!&|?;]/.test(prevSignificant(src, i))) {
      // A regex literal (it may hold quotes or backticks that are not strings): skip it whole.
      i++;
      let inClass = false;
      while (i < src.length && src[i] !== '\n' && (inClass || src[i] !== '/')) {
        if (src[i] === '\\') i++;
        else if (src[i] === '[') inClass = true;
        else if (src[i] === ']') inClass = false;
        i++;
      }
      i++;
    } else if (c === "'" || c === '"') {
      i++;
      while (i < src.length && src[i] !== c && src[i] !== '\n') {
        cur += src[i] === '\\' ? src.slice(i, (i += 2)) : src[i++];
      }
      i++;
      flush();
    } else if (c === '`') {
      tpl = true;
      i++;
    } else if (c === '{' && templates.length > 0) {
      templates[templates.length - 1]++;
      i++;
    } else if (c === '}' && templates.length > 0) {
      if (templates[templates.length - 1] === 0) {
        templates.pop();
        tpl = true; // back into the template text
      } else {
        templates[templates.length - 1]--;
      }
      i++;
    } else {
      i++;
    }
  }
  return out;
}

describe('stringLiterals (the scanner behind the guard)', () => {
  it('finds quoted and template text and skips comments', () => {
    const src = `const a = 'one'; // 'no'\n/* "no" */ const b = "two"; const c = \`three \${x ? 'four' : 'five'} six\`;`;
    expect(stringLiterals(src)).toEqual(['one', 'two', 'three ', 'four', 'five', ' six']);
  });

  it('does not take // inside a string for a comment', () => {
    expect(stringLiterals(`const u = 'https://example.com'; const v = 'after';`)).toEqual([
      'https://example.com',
      'after',
    ]);
  });

  it('skips regex literals that contain quotes or backticks, but not JSX closing tags', () => {
    const src = "const p = t.split(/`([^`]+)`/); const q = 'kept'; const j = <a b={c} />; const k = 'also';";
    expect(stringLiterals(src)).toEqual(['kept', 'also']);
  });

  it('handles escaped quotes', () => {
    expect(stringLiterals(`const a = 'it\\'s';`)).toEqual(["it\\'s"]);
  });
});

describe('no UI copy names a milestone', () => {
  it('scans the source (a sanity check that the glob found files)', () => {
    expect(Object.keys(SOURCES).length).toBeGreaterThan(50);
  });

  it('has no string literal matching /arrives in|M<digit>|milestone/', () => {
    const hits: string[] = [];
    for (const [file, text] of Object.entries(SOURCES)) {
      for (const lit of stringLiterals(text)) {
        if (FORBIDDEN.test(lit) && !PATH_DATA.test(lit.trim())) hits.push(`${file}: ${lit.trim().slice(0, 100)}`);
      }
    }
    expect(hits).toEqual([]);
  });
});
