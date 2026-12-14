import { afterEach, describe, expect, it, vi } from 'vitest';
import type { InstallSource, Phase } from '../../api/toolchains';
import { fixtureToolchains } from '../../api/fixtures/toolchains';
import {
  TODAY,
  makeAbsent,
  makeIssue,
  makeLine,
  makePin,
  makeReport,
  makeToolchain,
  makeVersion,
} from '../../test/toolchains';
import {
  DISMISSED_KEY,
  SOURCE_LABEL,
  absentToolchains,
  activeVersionText,
  DISMISSED_NEEDED_KEY,
  attentionIssues,
  loadDismissedNeeded,
  neededNotes,
  neededText,
  saveDismissedNeeded,
  homeOrder,
  installedCount,
  lifecycleSummary,
  loadDismissedIssues,
  managementLabel,
  managementTone,
  phaseLabel,
  pinStatus,
  pinTitle,
  presentToolchains,
  projectRows,
  saveDismissedIssues,
  showKind,
  sourceLine,
} from './model';

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

describe('present and absent', () => {
  it('splits a report by management, keeping order', () => {
    const r = makeReport({ node: { management: 'managed' }, rust: { management: 'delegated' } });
    expect(presentToolchains(r.toolchains).map((t) => t.id)).toEqual(['node', 'rust']);
    expect(absentToolchains(r.toolchains).map((t) => t.id)).toEqual(['dotnet', 'python', 'java', 'go', 'bun', 'deno']);
  });
});

describe('phaseLabel', () => {
  it.each([
    ['node', 'current', 'Current'],
    ['node', 'active', 'Active LTS'],
    ['node', 'maintenance', 'Maintenance'],
    ['dotnet', 'active', 'Active support'],
    ['dotnet', 'maintenance', 'Maintenance'],
    ['python', 'active', 'Bugfix'],
    ['python', 'maintenance', 'Security fixes only'],
    ['go', 'active', 'Active'],
    ['rust', 'maintenance', 'Maintenance'],
  ] as const)('%s %s -> %s', (id, phase, label) => {
    expect(phaseLabel(id, phase)).toBe(label);
  });

  it.each([
    ['preview', 'Preview'],
    ['eol', 'End of life'],
    ['unknown', 'Unknown'],
  ] as [Phase, string][])('uses the generic label for %s on every toolchain', (phase, label) => {
    for (const id of ['node', 'dotnet', 'python', 'java'] as const) expect(phaseLabel(id, phase)).toBe(label);
  });
});

describe('labels', () => {
  it('has a source label for every install source', () => {
    const sources: InstallSource[] = [
      'rigg',
      'node-installer',
      'nvm-windows',
      'fnm',
      'volta',
      'dotnet-installer',
      'visual-studio',
      'python-org',
      'py-launcher',
      'uv',
      'pyenv-win',
      'conda',
      'microsoft-store',
      'rustup',
      'chocolatey',
      'scoop',
      'winget',
      'other',
    ];
    for (const s of sources) expect(SOURCE_LABEL[s]).toBeTruthy();
  });

  it('management labels', () => {
    expect(managementLabel(makeToolchain('node', { management: 'managed' }))).toBe('Managed by rigg');
    expect(managementLabel(makeToolchain('python', { management: 'detected' }))).toBe('Detected · read-only');
    expect(managementLabel(makeToolchain('rust', { management: 'delegated', manager: 'rustup' }))).toBe(
      'Managed by rustup',
    );
    expect(managementLabel(makeToolchain('rust', { management: 'delegated', manager: null }))).toBe(
      'Managed by another tool',
    );
    expect(managementLabel(makeAbsent('go'))).toBe('');
  });

  it('management tones', () => {
    expect(managementTone('managed')).toBe('accent');
    expect(managementTone('detected')).toBe('outside');
    expect(managementTone('delegated')).toBe('info');
    expect(managementTone('absent')).toBe('muted');
  });
});

describe('homeOrder', () => {
  const pins = (n: number) => Array.from({ length: n }, (_, i) => makePin({ projectPath: `p${i}` }));

  it('orders by number of project pins, descending', () => {
    const r = makeReport({ node: { pins: pins(1) }, python: { pins: pins(3) }, rust: { pins: pins(2) } });
    expect(homeOrder(r.toolchains).map((t) => t.id)).toEqual(['python', 'rust', 'node']);
  });

  it('breaks ties by name', () => {
    const r = makeReport({
      rust: { pins: pins(1) },
      dotnet: { pins: pins(1) },
      python: { pins: pins(1) },
      node: { pins: pins(1) },
    });
    expect(homeOrder(r.toolchains).map((t) => t.name)).toEqual(['.NET SDK', 'Node.js', 'Python', 'Rust']);
  });

  it('never includes absent toolchains, and does not mutate its input', () => {
    const r = makeReport({ node: {}, bun: { management: 'absent' } });
    const before = r.toolchains.map((t) => t.id);
    expect(homeOrder(r.toolchains).map((t) => t.id)).toEqual(['node']);
    expect(r.toolchains.map((t) => t.id)).toEqual(before);
  });

  it('puts the fixture in the mockup order: Node, .NET, Python, Rust', () => {
    expect(homeOrder(fixtureToolchains.toolchains).map((t) => t.name)).toEqual([
      'Node.js',
      '.NET SDK',
      'Python',
      'Rust',
    ]);
  });
});

describe('sourceLine, installedCount, activeVersionText', () => {
  it('names the source of the active version', () => {
    expect(sourceLine(makeToolchain('node'))).toBe('rigg');
  });

  it('adds another source when installs come from more than one', () => {
    const a = makeVersion({ version: '3.12.10', source: 'python-org', isDefault: true });
    const b = makeVersion({ version: '3.14.7', source: 'uv' });
    expect(sourceLine(makeToolchain('python', { active: a, installed: [a, b] }))).toBe(
      'python.org · also 3.14.7 from uv',
    );
  });

  it('says so when nothing is active', () => {
    expect(sourceLine(makeToolchain('go', { active: null, installed: [] }))).toBe(
      'Nothing active in the scanned folder',
    );
  });

  it('counts installs', () => {
    expect(installedCount(makeToolchain('node', { installed: [makeVersion(), makeVersion()] }))).toBe('2 installed');
    expect(installedCount(makeToolchain('node', { installed: [] }))).toBe('0 installed');
  });

  it('prefixes SDK versions and handles none', () => {
    const sdk = makeVersion({ version: '10.0.401', kind: 'sdk' });
    expect(activeVersionText(makeToolchain('dotnet', { active: sdk }))).toBe('SDK 10.0.401');
    expect(activeVersionText(makeToolchain('node', { active: makeVersion({ version: '24.1.0' }) }))).toBe('24.1.0');
    expect(activeVersionText(makeToolchain('node', { active: null }))).toBe('None');
  });

  it('shows the kind pill only where it tells versions apart', () => {
    const sdk = makeVersion({ kind: 'sdk' });
    const rt = makeVersion({ kind: 'runtime' });
    expect(showKind(makeToolchain('dotnet', { installed: [sdk, rt] }), sdk)).toBe(true);
    expect(showKind(makeToolchain('node', { installed: [rt, makeVersion({ kind: 'runtime' })] }), rt)).toBe(false);
    const tc = makeVersion({ kind: 'toolchain' });
    expect(showKind(makeToolchain('rust', { installed: [tc] }), tc)).toBe(true);
  });
});

describe('lifecycleSummary', () => {
  const lines = [
    makeLine({
      id: '24',
      phases: [
        { phase: 'active', from: '2025-10-28', to: '2026-10-20' },
        { phase: 'maintenance', from: '2026-10-20', to: '2028-04-30' },
      ],
    }),
  ];
  const v24 = makeVersion({ version: '24.22.3', isDefault: true });

  it('names the phase and when it ends, using the per-toolchain wording', () => {
    const s = lifecycleSummary(makeToolchain('node', { active: v24, installed: [v24], lines }), TODAY);
    expect(s.label).toBe('Maintenance until Apr 2028');
    expect(s.tone).toBe('warn');
    expect(s.fraction).toBeGreaterThan(0);
    expect(s.fraction).toBeLessThan(1);
  });

  it('uses the python wording for maintenance', () => {
    const py = makeVersion({ version: '3.12.10' });
    const l = [makeLine({ id: '3.12', phases: [{ phase: 'maintenance', from: '2025-04-08', to: '2028-10-31' }] })];
    expect(lifecycleSummary(makeToolchain('python', { active: py, lines: l }), TODAY).label).toBe(
      'Security fixes only until Oct 2028',
    );
  });

  it('an active phase is green', () => {
    expect(lifecycleSummary(makeToolchain('node', { active: v24, lines }), Date.UTC(2026, 0, 1))).toMatchObject({
      label: 'Active LTS until Oct 2026',
      tone: 'accent',
    });
  });

  it('end of life is red and has no "until"', () => {
    const s = lifecycleSummary(makeToolchain('node', { active: v24, lines }), Date.UTC(2030, 0, 1));
    expect(s).toMatchObject({ label: 'End of life', tone: 'danger', fraction: 1 });
  });

  it('an open-ended phase has no "until"', () => {
    const l = [makeLine({ id: '24', phases: [{ phase: 'active', from: '2025-01-01', to: null }] })];
    expect(lifecycleSummary(makeToolchain('node', { active: v24, lines: l }), TODAY).label).toBe('Active LTS');
  });

  it('falls back to the version phase when no line matches', () => {
    const a = makeVersion({ version: '9.9.9', phase: 'maintenance' });
    expect(lifecycleSummary(makeToolchain('node', { active: a, lines }), TODAY)).toMatchObject({
      label: 'Maintenance',
      tone: 'warn',
    });
  });

  it('falls back to the version phase when the matching line has no usable phases', () => {
    const a = makeVersion({ version: '24.1.0', phase: 'eol' });
    expect(lifecycleSummary(makeToolchain('node', { active: a, lines: [makeLine({ id: '24' })] }), TODAY).tone).toBe(
      'danger',
    );
  });

  it('has no lifecycle data when nothing says anything', () => {
    expect(lifecycleSummary(makeToolchain('rust'), TODAY)).toEqual({
      label: 'No lifecycle data',
      fraction: 0,
      tone: 'muted',
    });
    expect(lifecycleSummary(makeToolchain('rust', { active: null }), TODAY).label).toBe('No lifecycle data');
  });
});

describe('attentionIssues', () => {
  it('sorts errors, then warnings, then info', () => {
    const r = makeReport({
      node: { issues: [makeIssue({ id: 'a', severity: 'info' }), makeIssue({ id: 'b', severity: 'error' })] },
      python: { issues: [makeIssue({ id: 'c', severity: 'warn' }), makeIssue({ id: 'd', severity: 'error' })] },
    });
    expect(attentionIssues(r.toolchains).map((i) => i.id)).toEqual(['b', 'd', 'c', 'a']);
  });

  it('ties keep the toolchain order, then the issue id', () => {
    const r = makeReport({
      node: { issues: [makeIssue({ id: 'z', severity: 'warn' }), makeIssue({ id: 'm', severity: 'warn' })] },
      python: { issues: [makeIssue({ id: 'a', severity: 'warn' })] },
    });
    expect(attentionIssues(r.toolchains).map((i) => i.id)).toEqual(['m', 'z', 'a']);
  });

  it('drops info issues of absent toolchains that no project pin references', () => {
    const r = makeReport({ node: { issues: [makeIssue({ id: 'keep' })] } });
    r.toolchains.find((t) => t.id === 'go')!.issues = [makeIssue({ id: 'drop', toolchain: 'go' })];
    expect(attentionIssues(r.toolchains).map((i) => i.id)).toEqual(['keep']);
  });

  it('keeps warn and error issues of absent toolchains', () => {
    const r = makeReport({ node: {} });
    r.toolchains.find((t) => t.id === 'python')!.issues = [
      makeIssue({ id: 'w', toolchain: 'python', severity: 'warn' }),
      makeIssue({ id: 'e', toolchain: 'python', severity: 'error' }),
      makeIssue({ id: 'i', toolchain: 'python', severity: 'info' }),
    ];
    expect(attentionIssues(r.toolchains).map((i) => i.id)).toEqual(['e', 'w']);
  });

  it('keeps an info issue of an absent toolchain when it names a project that pins it', () => {
    const r = makeReport({ node: {} });
    const bun = r.toolchains.find((t) => t.id === 'bun')!;
    bun.pins = [makePin({ projectPath: '~\\code\\web', resolved: null })];
    bun.issues = [
      makeIssue({ id: 'bun.hit', toolchain: 'bun', detail: '~\\code\\web needs bun' }),
      makeIssue({ id: 'bun.miss', toolchain: 'bun', detail: 'unrelated' }),
    ];
    expect(attentionIssues(r.toolchains).map((i) => i.id)).toEqual(['bun.hit']);
  });

  it('is empty when there are no issues', () => {
    expect(attentionIssues(makeReport({ node: {} }).toolchains)).toEqual([]);
  });
});

describe('dismissed issues storage', () => {
  it('round-trips ids', () => {
    saveDismissedIssues(new Set(['a', 'b']));
    expect(loadDismissedIssues()).toEqual(new Set(['a', 'b']));
  });

  it('is empty when nothing is stored', () => {
    expect(loadDismissedIssues()).toEqual(new Set());
  });

  it.each(['not json', '{"a":1}', '42', 'null'])('is empty for corrupt data %j', (raw) => {
    localStorage.setItem(DISMISSED_KEY, raw);
    expect(loadDismissedIssues()).toEqual(new Set());
  });

  it('drops non-string entries', () => {
    localStorage.setItem(DISMISSED_KEY, JSON.stringify(['a', 1, null, 'b']));
    expect(loadDismissedIssues()).toEqual(new Set(['a', 'b']));
  });

  it('loading does not throw when localStorage throws', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(loadDismissedIssues()).toEqual(new Set());
  });

  it('saving does not throw when localStorage throws', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('full');
    });
    expect(() => saveDismissedIssues(new Set(['a']))).not.toThrow();
  });
});

describe('pins', () => {
  const eol = makeVersion({ version: '20.19.5', phase: 'eol' });
  const ok = makeVersion({ version: '24.22.3' });
  const t = makeToolchain('node', { installed: [eol, ok] });

  it('pinStatus: missing, eol, ok', () => {
    expect(pinStatus(t, makePin({ resolved: null }))).toBe('missing');
    expect(pinStatus(t, makePin({ resolved: '20.19.5' }))).toBe('eol');
    expect(pinStatus(t, makePin({ resolved: '24.22.3' }))).toBe('ok');
    expect(pinStatus(t, makePin({ resolved: '99.0.0' }))).toBe('ok'); // resolved to something we do not list: trust the scan
  });

  it('pinTitle describes the pin and its problem', () => {
    const pin = makePin({ spec: '20', file: '.nvmrc' });
    expect(pinTitle(t, pin, 'ok')).toBe('Node.js 20 from .nvmrc');
    expect(pinTitle(t, pin, 'missing')).toBe('Node.js 20 from .nvmrc: not installed');
    expect(pinTitle(t, pin, 'eol')).toBe('Node.js 20 from .nvmrc: end of life');
  });

  it('projectRows groups by project, sorts by path, and marks pins to absent toolchains missing', () => {
    const r = makeReport({
      node: {
        installed: [ok],
        pins: [
          makePin({ projectPath: '~\\b', resolved: '24.22.3' }),
          makePin({ projectPath: '~\\a', resolved: '24.22.3' }),
        ],
      },
      python: { pins: [makePin({ projectPath: '~\\b', file: '.python-version', resolved: null })] },
    });
    r.toolchains.find((x) => x.id === 'bun')!.pins = [makePin({ projectPath: '~\\c', resolved: '1.3.0' })];
    const rows = projectRows(r.toolchains);
    expect(rows.map((p) => p.path)).toEqual(['~\\a', '~\\b', '~\\c']);
    expect(rows[2].pins.map((p) => [p.toolchain.id, p.status])).toEqual([['bun', 'missing']]);
    expect(rows[1].pins.map((p) => [p.toolchain.id, p.status])).toEqual([
      ['node', 'ok'],
      ['python', 'missing'],
    ]);
  });
});

describe('needed by your projects', () => {
  const withBun = () => {
    const r = makeReport({ node: {} });
    r.toolchains.find((t) => t.id === 'bun')!.pins = [
      makePin({ projectPath: '~\\code\\web', file: 'package.json', spec: '1.3', resolved: null }),
      makePin({ projectPath: '~\\code\\web', file: '.bun-version', spec: '1.3.2', resolved: null }),
      makePin({ projectPath: '~\\code\\api', file: 'package.json', spec: '1.2', resolved: null }),
    ];
    return r;
  };

  it('has one note per absent toolchain and project, sorted by project path', () => {
    const notes = neededNotes(withBun().toolchains);
    expect(notes.map((n) => [n.key, n.pins.length])).toEqual([
      ['bun:~\\code\\api', 1],
      ['bun:~\\code\\web', 2],
    ]);
  });

  it('is empty when absent toolchains have no pins, and ignores present toolchains', () => {
    expect(neededNotes(makeReport({ node: { pins: [makePin({ resolved: null })] } }).toolchains)).toEqual([]);
  });

  it('words the note with project, toolchain, spec and file', () => {
    const [api, web] = neededNotes(withBun().toolchains);
    expect(neededText(api)).toBe('~\\code\\api uses Bun 1.2 (package.json), not installed');
    expect(neededText(web)).toBe('~\\code\\web uses Bun 1.3 (package.json), 1.3.2 (.bun-version), not installed');
  });

  it('round-trips dismissed keys and never throws on bad storage', () => {
    saveDismissedNeeded(new Set(['bun:x']));
    expect(loadDismissedNeeded()).toEqual(new Set(['bun:x']));
    localStorage.setItem(DISMISSED_NEEDED_KEY, 'not json');
    expect(loadDismissedNeeded()).toEqual(new Set());
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(loadDismissedNeeded()).toEqual(new Set());
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('full');
    });
    expect(() => saveDismissedNeeded(new Set(['a']))).not.toThrow();
  });
});
