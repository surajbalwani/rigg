import { describe, expect, it } from 'vitest';
import type { GlobalPackage, NodeGlobals, SharedGlobals } from '../../api/globalTools';
import type { JobView } from '../../state/jobsReducer';
import {
  activeGlobalJob,
  compareVersions,
  copyCandidates,
  defaultNodeVersion,
  defaultInstallVersion,
  packagesOf,
  validatePackageName,
  validateSpec,
} from './npmGlobals';

const pkg = (name: string, version: string | null = '1.0.0', bins: string[] = [name]): GlobalPackage => ({
  name,
  version,
  bins,
});
const node = (nodeVersion: string, ...packages: GlobalPackage[]): NodeGlobals => ({ nodeVersion, packages });
const shared = (...packages: GlobalPackage[]): SharedGlobals => ({
  prefix: 'C:\\Users\\dev\\AppData\\Roaming\\npm\\node_modules',
  packages,
});

describe('defaultNodeVersion', () => {
  const versions = ['24.22.3', '22.23.5', '20.19.5'];

  it('prefers the active rigg version', () => {
    expect(defaultNodeVersion(versions, '22.23.5', '24.22.3')).toBe('22.23.5');
  });
  it('then rigg default', () => {
    expect(defaultNodeVersion(versions, null, '20.19.5')).toBe('20.19.5');
  });
  it('then the newest, whatever the input order', () => {
    expect(defaultNodeVersion(['20.19.5', '24.22.3', '22.23.5'], null, null)).toBe('24.22.3');
    expect(defaultNodeVersion(['9.0.0', '10.0.0'], null, null)).toBe('10.0.0');
  });
  it('ignores an active or default version that is not a rigg version', () => {
    expect(defaultNodeVersion(versions, '26.13.1', '18.0.0')).toBe('24.22.3');
    expect(defaultNodeVersion(versions, '26.13.1', '20.19.5')).toBe('20.19.5');
  });
  it('is null when there are no rigg versions', () => {
    expect(defaultNodeVersion([], '1.0.0', '1.0.0')).toBeNull();
  });
});

describe('defaultInstallVersion (the one choice shared by the npm section, drawer and note)', () => {
  const globals = [node('20.19.5'), node('24.22.3'), node('22.23.5')];

  it('is the active rigg Node when it is one of the globals', () => {
    expect(defaultInstallVersion(globals, '22.23.5', null)).toBe('22.23.5');
  });
  it('falls back to rigg default, then the newest', () => {
    expect(defaultInstallVersion(globals, '26.13.1', '20.19.5')).toBe('20.19.5');
    expect(defaultInstallVersion(globals, null, null)).toBe('24.22.3');
  });
  it('is null without any rigg Node version', () => {
    expect(defaultInstallVersion([], '22.23.5', '22.23.5')).toBeNull();
  });
  it('always agrees with defaultNodeVersion', () => {
    const versions = globals.map((g) => g.nodeVersion);
    for (const [a, d] of [
      [null, null],
      ['20.19.5', null],
      [null, '22.23.5'],
      ['9.9.9', '8.8.8'],
    ] as const) {
      expect(defaultInstallVersion(globals, a, d)).toBe(defaultNodeVersion(versions, a, d));
    }
  });
});

describe('compareVersions', () => {
  it('compares numerically per part', () => {
    expect(compareVersions('10.0.0', '9.9.9')).toBeGreaterThan(0);
    expect(compareVersions('1.2.3', '1.2.3')).toBe(0);
    expect(compareVersions('1.2.3', '1.10.0')).toBeLessThan(0);
  });
  it('treats a prerelease suffix as lower than the release and tolerates junk', () => {
    expect(compareVersions('2.0.0-beta.1', '2.0.0')).toBeLessThan(0);
    expect(compareVersions('x', '1.0.0')).toBeLessThan(0);
  });
});

describe('packagesOf', () => {
  it('returns the packages of the picked version sorted by name', () => {
    const g = [node('24.22.3', pkg('typescript'), pkg('@angular/cli'), pkg('nodemon')), node('22.23.5', pkg('pm2'))];
    expect(packagesOf(g, '24.22.3').map((p) => p.name)).toEqual(['@angular/cli', 'nodemon', 'typescript']);
    expect(packagesOf(g, '22.23.5').map((p) => p.name)).toEqual(['pm2']);
  });
  it('is empty for an unknown version', () => {
    expect(packagesOf([node('24.22.3', pkg('a'))], '1.0.0')).toEqual([]);
  });
});

describe('copyCandidates', () => {
  const g = [
    node('24.22.3', pkg('typescript', '5.9.3', ['tsc', 'tsserver'])),
    node('22.23.5', pkg('typescript', '5.6.3'), pkg('nodemon', '3.1.10'), pkg('pm2', '6.0.8')),
    node('20.19.5', pkg('nodemon', '3.0.1')),
  ];

  it('lists packages other versions have and the picked one lacks, with where from and the exact version', () => {
    const c = copyCandidates(g, null, '24.22.3');
    expect(c.otherVersions.map((x) => [x.name, x.version, x.from])).toEqual([
      ['nodemon', '3.1.10', 'Node v22.23.5'],
      ['pm2', '6.0.8', 'Node v22.23.5'],
    ]);
  });

  it('dedupes by package name, taking the highest package version', () => {
    const c = copyCandidates(g, null, '24.22.3');
    expect(c.otherVersions.filter((x) => x.name === 'nodemon')).toHaveLength(1);
    expect(c.otherVersions.find((x) => x.name === 'nodemon')?.version).toBe('3.1.10');
  });

  it('on equal package versions the newest Node version is the source', () => {
    const c = copyCandidates(
      [node('24.0.0'), node('22.0.0', pkg('a', '1.0.0')), node('20.0.0', pkg('a', '1.0.0'))],
      null,
      '24.0.0',
    );
    expect(c.otherVersions[0].from).toBe('Node v22.0.0');
  });

  it('never offers what the picked version already has, whatever its version', () => {
    const c = copyCandidates(g, null, '22.23.5');
    expect(c.otherVersions.map((x) => x.name)).toEqual([]);
  });

  it('lists the shared folder separately, minus what the picked version has or other versions already offer', () => {
    const s = shared(
      pkg('typescript', '5.9.3'),
      pkg('serve', '14.2.4'),
      pkg('nodemon', '3.1.1'),
      pkg('@angular/cli', '22.1.0'),
    );
    const c = copyCandidates(g, s, '24.22.3');
    expect(c.otherVersions.map((x) => x.name)).toEqual(['nodemon', 'pm2']);
    expect(c.shared.map((x) => [x.name, x.version])).toEqual([
      ['@angular/cli', '22.1.0'],
      ['serve', '14.2.4'],
    ]);
    expect(c.shared[0].from).toBe('Shared npm folder');
  });

  it('is empty without a shared folder or other versions', () => {
    expect(copyCandidates([node('24.22.3', pkg('a'))], null, '24.22.3')).toEqual({ otherVersions: [], shared: [] });
  });

  it('keeps a null version (unknown) and its bins', () => {
    const c = copyCandidates([node('24.0.0'), node('22.0.0', pkg('weird', null, ['w']))], null, '24.0.0');
    expect(c.otherVersions[0]).toMatchObject({ name: 'weird', version: null, bins: ['w'] });
  });
});

describe('validatePackageName', () => {
  it.each(['typescript', '@angular/cli', 'npm-check-updates', 'a', 'a.b_c~d', '@scope/pkg-1'])('accepts %s', (n) => {
    expect(validatePackageName(n)).toBeNull();
  });
  it.each([
    ['', 'Enter a package name'],
    ['   ', 'Enter a package name'],
    ['Upper', 'lowercase'],
    ['has space', 'lowercase'],
    ['-lead', 'lowercase'],
    ['@scope', 'lowercase'],
    ['@/x', 'lowercase'],
    ['a/b', 'lowercase'],
    ['a;b', 'lowercase'],
    ['a&b', 'lowercase'],
  ])('rejects %j', (n, text) => {
    expect(validatePackageName(n)).toContain(text);
  });
  it('rejects names longer than 214 characters', () => {
    expect(validatePackageName('a'.repeat(214))).toBeNull();
    expect(validatePackageName('a'.repeat(215))).toContain('214');
  });
  it('trims before checking', () => {
    expect(validatePackageName('  typescript ')).toBeNull();
  });
});

describe('validateSpec', () => {
  it.each([
    '',
    '  ',
    '1.2.3',
    'latest',
    'next',
    '5.0.0-beta.1',
    '~1.2',
    '1.x',
    '^5',
    '>=1',
    '<2',
    '>=1.2.0||^2',
    '*',
    '=1.0.0',
  ])('accepts %j (semver ranges are fine: npm never runs through a shell)', (s) => {
    expect(validateSpec(s)).toBeNull();
  });
  it.each(['1 2', 'a\tb', '>= 1', 'a&b', 'a"b', 'a%b', 'a;b', 'a`b'])('rejects %j', (s) => {
    expect(validateSpec(s)).not.toBeNull();
  });
  it('names only the characters it refuses', () => {
    expect(validateSpec('a&b')).toBe('A version cannot contain spaces or any of & " % ; `. Try 5.9.3, ^5 or latest.');
  });
  it('rejects more than 100 characters', () => {
    expect(validateSpec('1'.repeat(100))).toBeNull();
    expect(validateSpec('1'.repeat(101))).toContain('100');
  });
  it('trims the outside before checking', () => {
    expect(validateSpec(' 1.2.3 ')).toBeNull();
  });
});

describe('activeGlobalJob', () => {
  const job = (over: Partial<JobView>): JobView => ({
    jobId: 'j',
    request: { kind: 'global-update', toolchain: 'node', nodeVersion: '24.22.3', package: 'typescript' },
    version: null,
    state: 'running',
    stage: null,
    seen: [],
    progress: null,
    step: null,
    logs: [],
    result: null,
    error: null,
    settled: false,
    watch: null,
    offerDefault: false,
    ...over,
  });

  it('finds the running job for that version and package', () => {
    const j = job({});
    expect(activeGlobalJob([j], '24.22.3', 'typescript')).toBe(j);
    expect(activeGlobalJob([j], '22.23.5', 'typescript')).toBeUndefined();
    expect(activeGlobalJob([j], '24.22.3', 'nodemon')).toBeUndefined();
  });
  it('ignores finished jobs and other kinds', () => {
    expect(activeGlobalJob([job({ state: 'succeeded' })], '24.22.3', 'typescript')).toBeUndefined();
    expect(
      activeGlobalJob([job({ request: { kind: 'install', toolchain: 'node', spec: '22' } })], '24.22.3', 'typescript'),
    ).toBeUndefined();
    expect(activeGlobalJob([job({ request: null })], '24.22.3', 'typescript')).toBeUndefined();
  });
});
