import { describe, expect, it } from 'vitest';
import type { ToolReport, ToolSource } from '../../api/globalTools';
import { makeMissing, makeReport, makeTool, upd } from '../../test/builders';
import {
  ECOSYSTEM,
  ECOSYSTEMS,
  GROUPS,
  SOURCE_LABEL,
  browseList,
  deriveRows,
  ecosystemOrder,
  filterCounts,
  groupByEcosystem,
  groupRows,
  installedWith,
  inFilter,
  mainList,
  matchesQuery,
  type FilterId,
  type Row,
} from './model';

type Updates = Parameters<typeof deriveRows>[1];
const rowOf = (tool: ToolReport, updates: Updates = null) => deriveRows(makeReport([tool]), updates)[0];

describe('constants', () => {
  it('lists groups in display order', () => {
    expect(GROUPS.map((g) => g.id)).toEqual(['runtime', 'framework', 'utility']);
    expect(GROUPS.map((g) => g.label)).toEqual(['Runtime & package managers', 'Framework CLIs', 'Dev utilities']);
  });

  it.each<[ToolSource, string]>([
    ['rigg', 'rigg'],
    ['node-installer', 'Node.js installer'],
    ['npm-global', 'npm -g'],
    ['nvm-windows', 'nvm-windows'],
    ['fnm', 'fnm'],
    ['volta', 'Volta'],
    ['chocolatey', 'Chocolatey'],
    ['scoop', 'Scoop'],
    ['winget', 'winget'],
    ['bun-installer', 'Bun installer'],
    ['pnpm-standalone', 'pnpm standalone'],
    ['other', 'Other'],
  ])('source label for %s is %s', (source, label) => {
    expect(SOURCE_LABEL[source]).toBe(label);
  });

  it('has a label for every ToolSource in the contract (12)', () => {
    expect(Object.keys(SOURCE_LABEL)).toHaveLength(12);
  });
});

describe('deriveRows status', () => {
  it('not installed -> none', () => {
    const r = rowOf(makeMissing());
    expect(r.status).toBe('none');
    expect(r.latest).toBeNull();
  });

  it('installed npm-global with no update info -> installed', () => {
    expect(rowOf(makeTool()).status).toBe('installed');
  });

  it('installed with a matching update -> update with latest', () => {
    const r = rowOf(makeTool(), [upd('typescript', '5.9.3', '6.0.2')]);
    expect(r.status).toBe('update');
    expect(r.latest).toBe('6.0.2');
  });

  it('ignores updates where latest equals current', () => {
    const r = rowOf(makeTool(), [upd('typescript', '5.9.3', '5.9.3')]);
    expect(r.status).toBe('installed');
    expect(r.latest).toBeNull();
  });

  it('ignores updates for other packages', () => {
    expect(rowOf(makeTool(), [upd('vercel', '1.0.0', '2.0.0')]).status).toBe('installed');
  });

  it('empty updates array -> installed', () => {
    expect(rowOf(makeTool(), []).status).toBe('installed');
  });

  it('tools without a package never get an update', () => {
    const r = rowOf(makeTool({ id: 'node', package: null, kind: 'runtime', source: 'node-installer' }), [
      upd('node', '1', '2'),
    ]);
    expect(r.status).toBe('installed');
  });

  it('not installed tool with an update entry stays none', () => {
    expect(rowOf(makeMissing(), [upd('typescript', '1.0.0', '2.0.0')]).status).toBe('none');
  });

  it.each<ToolSource>([
    'nvm-windows',
    'fnm',
    'volta',
    'chocolatey',
    'scoop',
    'winget',
    'bun-installer',
    'pnpm-standalone',
    'other',
  ])('installed from %s -> outside (even when an update exists)', (source) => {
    const r = rowOf(makeTool({ source }), [upd('typescript', '5.9.3', '6.0.2')]);
    expect(r.status).toBe('outside');
    expect(r.latest).toBeNull();
  });

  it.each<ToolSource>(['rigg', 'npm-global', 'node-installer'])('installed from %s is not outside', (source) => {
    expect(rowOf(makeTool({ source })).status).toBe('installed');
  });

  it('installed with null source is not outside', () => {
    expect(rowOf(makeTool({ source: null })).status).toBe('installed');
  });

  it('bundled tools (npm) from the Node installer are installed, and can show updates', () => {
    const npm = makeTool({
      id: 'npm',
      name: 'npm',
      package: 'npm',
      bin: 'npm',
      kind: 'bundled',
      source: 'node-installer',
    });
    expect(rowOf(npm).status).toBe('installed');
    expect(rowOf(npm, [upd('npm', '11.8.0', '11.9.0')]).status).toBe('update');
  });

  it('keeps one row per tool in report order', () => {
    const rows = deriveRows(makeReport([makeTool({ id: 'a' }), makeMissing({ id: 'b' }), makeTool({ id: 'c' })]), null);
    expect(rows.map((r) => r.tool.id)).toEqual(['a', 'b', 'c']);
  });

  it('empty tool list -> no rows', () => {
    expect(deriveRows(makeReport([]), null)).toEqual([]);
  });
});

describe('deriveRows update merge', () => {
  it('npm and npx share package npm: both rows get the update', () => {
    const tools = [
      makeTool({ id: 'npm', package: 'npm', bin: 'npm', kind: 'bundled', source: 'node-installer' }),
      makeTool({ id: 'npx', package: 'npm', bin: 'npx', kind: 'bundled', source: 'node-installer' }),
    ];
    const rows = deriveRows(makeReport(tools), [upd('npm', '11.8.0', '11.9.0')]);
    expect(rows.map((r) => r.status)).toEqual(['update', 'update']);
    expect(rows.map((r) => r.latest)).toEqual(['11.9.0', '11.9.0']);
  });

  it('with several entries for one package, the first non-equal entry wins', () => {
    const r = rowOf(makeTool(), [
      upd('typescript', '5.9.3', '5.9.3'),
      upd('typescript', '5.9.3', '6.0.0'),
      upd('typescript', '5.9.3', '7.0.0'),
    ]);
    expect(r.latest).toBe('6.0.0');
  });

  it('updates for packages that are not installed or not in the report are ignored', () => {
    const rows = deriveRows(makeReport([makeTool(), makeMissing({ id: 'vercel', package: 'vercel', bin: 'vercel' })]), [
      upd('left-pad', '1.0.0', '2.0.0'),
      upd('vercel', '1.0.0', '2.0.0'),
    ]);
    expect(rows.map((r) => r.status)).toEqual(['installed', 'none']);
  });

  it('is pure: does not mutate its inputs', () => {
    const report = makeReport([makeTool()]);
    const snapshot = JSON.stringify(report);
    deriveRows(report, [upd('typescript', '1', '2')]);
    expect(JSON.stringify(report)).toBe(snapshot);
  });
});

describe('deriveRows notes', () => {
  const SHARED_NOTE = "In npm's global folder, outside rigg";

  it("a global in npm's own folder says so, not a Node version (it is not inside one)", () => {
    expect(rowOf(makeTool()).notes).toEqual([SHARED_NOTE]);
  });

  it("npm's folder note shows even when Node is unknown", () => {
    const r = deriveRows(makeReport([makeTool()], { node: null }), null)[0];
    expect(r.notes).toEqual([SHARED_NOTE]);
  });

  it('a global that rigg runs (inside a rigg Node version) notes that version', () => {
    expect(rowOf(makeTool({ source: 'rigg' })).notes).toEqual(['Installed under Node 26.13.1']);
  });

  it('a global from another Node manager (nvm-windows) still notes the Node version', () => {
    expect(rowOf(makeTool({ source: 'nvm-windows' })).notes).toEqual(['Installed under Node 26.13.1']);
  });

  it('standalone tools are shared by every Node version', () => {
    const r = rowOf(makeTool({ id: 'pnpm', kind: 'standalone', source: 'pnpm-standalone' }));
    expect(r.notes).toEqual(['Shared by every Node version']);
  });

  it('standalone note shows even when Node is unknown', () => {
    const r = deriveRows(makeReport([makeTool({ kind: 'standalone' })], { node: null }), null)[0];
    expect(r.notes).toEqual(['Shared by every Node version']);
  });

  it.each(['runtime', 'bundled'] as const)('%s tools get no kind note', (kind) => {
    expect(rowOf(makeTool({ kind })).notes).toEqual([]);
  });

  it('not installed tools get no kind note', () => {
    expect(rowOf(makeMissing()).notes).toEqual([]);
  });

  it('shadowed paths are joined into one note, listed first', () => {
    const r = rowOf(makeTool({ shadowed: ['C:\\a\\tsc.cmd', 'D:\\b\\tsc.exe'] }));
    expect(r.notes).toEqual(['Also found at C:\\a\\tsc.cmd, D:\\b\\tsc.exe', SHARED_NOTE]);
  });

  it('extra globals (inCatalog: false) get "Found on PATH" first', () => {
    const r = rowOf(makeTool({ id: 'playwright', inCatalog: false, shadowed: ['C:\\x'] }));
    expect(r.notes).toEqual(['Found on PATH', 'Also found at C:\\x', SHARED_NOTE]);
  });

  it('extra global that is not installed still gets "Found on PATH"', () => {
    expect(rowOf(makeMissing({ inCatalog: false })).notes).toEqual(['Found on PATH']);
  });
});

describe('matchesQuery', () => {
  const row = rowOf(makeTool({ id: 'angular-cli', name: 'Angular CLI', package: '@angular/cli', bin: 'ng' }));

  it('empty query matches everything', () => {
    expect(matchesQuery(row, '')).toBe(true);
  });

  it.each([
    ['name', 'angular'],
    ['package', '@angular'],
    ['package fragment', '/cli'],
    ['bin', 'ng'],
    ['id', 'angular-cli'],
    ['partial name with a space', 'gular c'],
  ])('matches by %s (%s)', (_label, q) => {
    expect(matchesQuery(row, q)).toBe(true);
  });

  it('lower-case needle matches mixed-case fields (name is "Angular CLI")', () => {
    expect(matchesQuery(row, 'angular cli')).toBe(true);
  });

  it('expects callers to lower-case the query: an upper-case needle does not match', () => {
    expect(matchesQuery(row, 'ANGULAR')).toBe(false);
  });

  it('does not match unrelated text', () => {
    expect(matchesQuery(row, 'react')).toBe(false);
  });

  it('handles a null package', () => {
    const r = rowOf(makeTool({ id: 'node', name: 'Node.js', package: null, bin: 'node' }));
    expect(matchesQuery(r, 'null')).toBe(false);
    expect(matchesQuery(r, 'node')).toBe(true);
  });
});

describe('inFilter (installed only)', () => {
  const mk = (status: Row['status']): Row => ({ tool: makeTool(), status, latest: null, notes: [] });
  const table: [Row['status'], Record<FilterId, boolean>][] = [
    ['none', { all: false, updates: false }],
    ['installed', { all: true, updates: false }],
    ['update', { all: true, updates: true }],
    ['outside', { all: true, updates: false }],
  ];
  for (const [status, expected] of table) {
    for (const f of Object.keys(expected) as FilterId[]) {
      it(`${status} in "${f}" -> ${expected[f]}`, () => {
        expect(inFilter(mk(status), f)).toBe(expected[f]);
      });
    }
  }
});

describe('groupRows', () => {
  const rows = deriveRows(
    makeReport([
      makeTool({ id: 'a', group: 'utility' }),
      makeTool({ id: 'b', group: 'runtime' }),
      makeTool({ id: 'c', group: 'utility' }),
    ]),
    null,
  );

  it('groups in display order and drops empty groups', () => {
    const g = groupRows(rows);
    expect(g.map((x) => x.id)).toEqual(['runtime', 'utility']);
    expect(g[1].label).toBe('Dev utilities');
    expect(g[1].rows.map((r) => r.tool.id)).toEqual(['a', 'c']);
  });

  it('no rows -> no groups', () => {
    expect(groupRows([])).toEqual([]);
  });
});

describe('mainList / filterCounts / browseList', () => {
  const report = makeReport([
    makeTool({ id: 'typescript' }),
    makeTool({ id: 'angular-cli', name: 'Angular CLI', package: '@angular/cli', bin: 'ng' }),
    makeMissing({ id: 'bun', name: 'Bun', package: null, bin: 'bun' }),
    makeMissing({ id: 'deno', name: 'Deno', package: null, bin: 'deno' }),
  ]);
  const rows = deriveRows(report, [upd('typescript', '5.9.3', '6.0.2')]);

  it('main list only has installed tools', () => {
    expect(mainList(rows, '', 'all').map((r) => r.tool.id)).toEqual(['typescript', 'angular-cli']);
    expect(mainList(rows, '', 'updates').map((r) => r.tool.id)).toEqual(['typescript']);
  });

  it('main list applies the query, and never reveals a not-installed match', () => {
    expect(mainList(rows, 'bun', 'all')).toEqual([]);
    expect(mainList(rows, 'ng', 'all').map((r) => r.tool.id)).toEqual(['angular-cli']);
  });

  it('counts only installed tools, per filter, after search', () => {
    expect(filterCounts(rows, '')).toEqual({ all: 2, updates: 1 });
    expect(filterCounts(rows, 'bun')).toEqual({ all: 0, updates: 0 });
    expect(filterCounts(rows, 'tsc')).toEqual({ all: 1, updates: 1 });
  });

  it('browse list is the not-installed tools, searchable', () => {
    expect(browseList(rows, '').map((r) => r.tool.id)).toEqual(['bun', 'deno']);
    expect(browseList(rows, 'den').map((r) => r.tool.id)).toEqual(['deno']);
    expect(browseList(rows, 'typescript')).toEqual([]);
  });
});

// Property-style: seeded random reports, so failures are reproducible without a new dependency.
describe('property: the main list never contains a not-installed tool', () => {
  function rng(seed: number) {
    let s = seed >>> 0;
    return () => {
      s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
      return s / 2 ** 32;
    };
  }
  const SOURCES: (ToolSource | null)[] = [null, 'rigg', 'node-installer', 'npm-global', 'chocolatey', 'scoop', 'other'];
  const pick = <T>(r: () => number, xs: readonly T[]): T => xs[Math.floor(r() * xs.length)];

  for (let seed = 1; seed <= 200; seed++) {
    it(`seed ${seed}`, () => {
      const r = rng(seed);
      const n = Math.floor(r() * 25);
      const tools: ToolReport[] = Array.from({ length: n }, (_, i) => {
        const installed = r() < 0.5;
        return makeTool({
          id: `t${i}`,
          name: `Tool ${i}`,
          package: r() < 0.2 ? null : `pkg${i % 7}`,
          bin: `bin${i}`,
          group: pick(r, ['runtime', 'framework', 'utility'] as const),
          inCatalog: r() < 0.8,
          installed,
          version: installed ? '1.0.0' : null,
          source: installed ? pick(r, SOURCES) : null,
        });
      });
      const updates =
        r() < 0.3 ? null : Array.from({ length: 5 }, (_, i) => upd(`pkg${i}`, '1.0.0', r() < 0.5 ? '1.0.0' : '2.0.0'));
      const rows = deriveRows(makeReport(tools), updates);
      const q = r() < 0.5 ? '' : `tool ${Math.floor(r() * 25)}`;

      for (const f of ['all', 'updates'] as const) {
        const main = mainList(rows, q, f);
        expect(main.every((x) => x.tool.installed && x.status !== 'none')).toBe(true);
        expect(
          groupRows(main)
            .flatMap((g) => g.rows)
            .every((x) => x.tool.installed),
        ).toBe(true);
      }
      expect(browseList(rows, q).every((x) => !x.tool.installed)).toBe(true);
      expect(filterCounts(rows, q).all).toBe(mainList(rows, q, 'all').length);
      // Partition: nothing is lost or listed in both places.
      const matching = rows.filter((x) => matchesQuery(x, q));
      expect(mainList(rows, q, 'all').length + browseList(rows, q).length).toBe(matching.length);
    });
  }
});

describe('ecosystems (Global tools v2)', () => {
  const eco = (id: ToolReport['ecosystem'], name: string, over: Partial<ToolReport> = {}) =>
    makeTool({
      id: `${id}:${name}`,
      name,
      package: null,
      bin: name,
      kind: 'standalone',
      inCatalog: false,
      ecosystem: id,
      ...over,
    });

  it('lists every ecosystem once, with the npm -g and cargo install labels', () => {
    expect(ECOSYSTEMS.map((e) => e.id)).toEqual([
      'npm',
      'dotnet-tool',
      'pipx',
      'uv-tool',
      'cargo',
      'go-install',
      'bun-global',
    ]);
    expect(ECOSYSTEM.cargo).toMatchObject({ label: 'Cargo', installWith: 'cargo install', logo: 'rust' });
    expect(ECOSYSTEM.npm.installWith).toBe('npm -g');
  });

  it('deriveRows drops tools of an unavailable ecosystem and treats unlisted ones as available', () => {
    const report = makeReport([makeTool(), eco('pipx', 'black'), eco('cargo', 'nextest')]);
    report.ecosystems = [{ id: 'pipx', available: false, count: 1 }];
    expect(deriveRows(report, null).map((r) => r.tool.id)).toEqual(['typescript', 'cargo:nextest']);
  });

  it('non-npm tools get no npm rules: no "outside", no update, no Node notes', () => {
    const r = rowOf(eco('cargo', 'nextest', { source: 'other', package: 'typescript' }), [upd('typescript', '1', '2')]);
    expect(r.status).toBe('installed');
    expect(r.latest).toBeNull();
    expect(r.notes).toEqual([]);
  });

  it('groupByEcosystem orders by installed count, drops empty sections, and flattens non-npm', () => {
    const all = deriveRows(
      makeReport([makeTool(), eco('cargo', 'a'), eco('cargo', 'b'), eco('pipx', 'x', { installed: false })]),
      null,
    );
    const s = groupByEcosystem(mainList(all, '', 'all'), all);
    expect(s.map((x) => [x.id, x.rows.length])).toEqual([
      ['cargo', 2],
      ['npm', 1],
    ]);
    expect(s[0].groups).toHaveLength(1);
    expect(s[1].groups.map((g) => g.id)).toEqual(['utility']);
  });

  it('ecosystemOrder falls back to canonical order on ties and ignores not-installed rows', () => {
    const rows = deriveRows(makeReport([eco('cargo', 'a'), eco('pipx', 'b'), makeMissing({ id: 'zz' })]), null);
    expect(ecosystemOrder(rows).slice(0, 3)).toEqual(['pipx', 'cargo', 'npm']);
  });

  it('installedWith joins labels naturally', () => {
    expect(installedWith([])).toBe('');
    expect(installedWith([{ id: 'npm' }])).toBe('npm -g');
    expect(installedWith([{ id: 'npm' }, { id: 'cargo' }])).toBe('npm -g and cargo install');
    expect(installedWith([{ id: 'cargo' }, { id: 'npm' }, { id: 'pipx' }])).toBe('cargo install, npm -g and pipx');
  });
});
