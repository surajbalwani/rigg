import type { InstalledVersion, ReleaseLine, Toolchain, ToolchainsReport } from '../toolchains';

// Mirrors the author's PC as of 2026-11-21 (the date the mockups use), for `npm run dev` in a browser.

type VersionInit = Pick<InstalledVersion, 'version' | 'kind' | 'path' | 'source'> & Partial<InstalledVersion>;

const v = (init: VersionInit): InstalledVersion => ({
  isDefault: false,
  phase: 'unknown',
  eolDate: null,
  sizeBytes: null,
  ...init,
});

const absent = (id: Toolchain['id'], name: string): Toolchain => ({
  id,
  name,
  management: 'absent',
  manager: null,
  active: null,
  configuredDefault: null,
  installed: [],
  lines: [],
  pins: [],
  issues: [],
});

const NODE_24 = v({
  version: '24.22.3',
  kind: 'runtime',
  path: '~\\AppData\\Local\\rigg\\versions\\node\\24.22.3',
  source: 'rigg',
  isDefault: true,
  phase: 'maintenance',
  eolDate: '2028-04-30',
});

const nodeLines: ReleaseLine[] = [
  ['26', 'Lithium', '2026-04-22', '2026-10-28', '2027-10-20', '2029-04-30', '26.13.1'],
  ['24', 'Krypton', '2025-05-06', '2025-10-28', '2026-10-20', '2028-04-30', '24.22.3'],
  ['22', 'Jod', '2024-04-24', '2024-10-29', '2025-10-21', '2027-04-30', '22.23.5'],
  ['20', 'Iron', '2023-04-18', '2023-10-24', '2024-10-22', '2026-04-30', '20.19.5'],
].map(([id, codename, cur, act, maint, end, latest]) => ({
  id,
  label: `Node ${id}`,
  codename,
  phases: [
    { phase: 'current' as const, from: cur, to: act },
    { phase: 'active' as const, from: act, to: maint },
    { phase: 'maintenance' as const, from: maint, to: end },
  ],
  latest,
}));

const node: Toolchain = {
  id: 'node',
  name: 'Node.js',
  management: 'managed',
  manager: null,
  active: NODE_24,
  configuredDefault: '24.22.3',
  installed: [
    NODE_24,
    v({
      version: '22.23.5',
      kind: 'runtime',
      path: '~\\AppData\\Local\\rigg\\versions\\node\\22.23.5',
      source: 'rigg',
      phase: 'maintenance',
      eolDate: '2027-04-30',
    }),
    v({
      version: '20.19.5',
      kind: 'runtime',
      path: '~\\AppData\\Local\\rigg\\versions\\node\\20.19.5',
      source: 'rigg',
      phase: 'eol',
      eolDate: '2026-04-30',
    }),
    v({
      version: '26.13.1',
      kind: 'runtime',
      path: 'C:\\Program Files\\nodejs',
      source: 'node-installer',
      phase: 'active',
      eolDate: '2029-04-30',
    }),
  ],
  lines: nodeLines,
  pins: [
    { projectPath: '~\\code\\api', file: '.nvmrc', spec: '24', resolved: '24.22.3' },
    { projectPath: '~\\code\\web', file: '.node-version', spec: 'lts/*', resolved: '24.22.3' },
    { projectPath: '~\\legacy\\shop', file: '.nvmrc', spec: '20.19.5', resolved: '20.19.5' },
  ],
  issues: [
    {
      id: 'node.eol-pinned',
      severity: 'error',
      toolchain: 'node',
      title: 'Node 20 reached end of life',
      detail: '~\\legacy\\shop still pins 20.19.5 in .nvmrc. It no longer gets security fixes.',
      fix: 'Move the project to Node 24.',
    },
    {
      id: 'node.outside-rigg',
      severity: 'info',
      toolchain: 'node',
      title: 'Node 26.13.1 is installed outside rigg',
      detail: 'From the Node.js installer in C:\\Program Files\\nodejs. It comes first on PATH, ahead of rigg.',
      fix: "Adopt it into rigg, or uninstall it so rigg's Node comes first.",
    },
  ],
};

const dotnetLines: ReleaseLine[] = [
  ['10.0', 'LTS', '2025-11-11', '2028-05-10', '2028-11-14'],
  ['9.0', 'STS', '2024-11-12', '2026-05-12', '2026-11-10'],
  ['8.0', 'LTS', '2023-11-14', '2026-05-12', '2026-11-10'],
].map(([id, codename, start, maint, end]) => ({
  id,
  label: `.NET ${id.split('.')[0]}`,
  codename,
  phases: [
    { phase: 'active' as const, from: start, to: maint },
    { phase: 'maintenance' as const, from: maint, to: end },
  ],
  latest: null,
}));

const SDK_10 = v({
  version: '10.0.401',
  kind: 'sdk',
  path: 'C:\\Program Files\\dotnet\\sdk\\10.0.401',
  source: 'dotnet-installer',
  isDefault: true,
  phase: 'active',
  eolDate: '2028-11-14',
});

const dotnet: Toolchain = {
  id: 'dotnet',
  name: '.NET SDK',
  management: 'detected',
  manager: null,
  active: SDK_10,
  configuredDefault: null,
  installed: [
    SDK_10,
    v({
      version: '10.0.12',
      kind: 'runtime',
      path: 'C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App\\10.0.12',
      source: 'dotnet-installer',
      phase: 'active',
      eolDate: '2028-11-14',
    }),
    v({
      version: '8.0.21',
      kind: 'runtime',
      path: 'C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App\\8.0.21',
      source: 'dotnet-installer',
      phase: 'eol',
      eolDate: '2026-11-10',
    }),
  ],
  lines: dotnetLines,
  pins: [{ projectPath: '~\\code\\api', file: 'global.json', spec: '10.0.100', resolved: '10.0.401' }],
  issues: [
    {
      id: 'dotnet.eol-installed',
      severity: 'error',
      toolchain: 'dotnet',
      title: '.NET 8 reached end of life on 10 November',
      detail:
        'The .NET 8 runtime 8.0.21 is still installed and gets no more security fixes. No scanned project targets net8.0.',
      fix: 'Uninstall the .NET 8 runtime from Apps & features.',
    },
  ],
};

const pythonLines: ReleaseLine[] = [
  ['3.15', '2026-10-01', '2028-10-01', '2031-10-31'],
  ['3.14', '2025-10-07', '2027-10-01', '2030-10-31'],
  ['3.13', '2024-10-07', '2026-10-01', '2029-10-31'],
  ['3.12', '2023-10-02', '2025-04-08', '2028-10-31'],
].map(([id, start, maint, end]) => ({
  id,
  label: `Python ${id}`,
  codename: null,
  phases: [
    { phase: 'active' as const, from: start, to: maint },
    { phase: 'maintenance' as const, from: maint, to: end },
  ],
  latest: null,
}));

const PY_312 = v({
  version: '3.12.10',
  kind: 'interpreter',
  path: '~\\AppData\\Local\\Programs\\Python\\Python312',
  source: 'python-org',
  isDefault: true,
  phase: 'maintenance',
  eolDate: '2028-10-31',
});

const python: Toolchain = {
  id: 'python',
  name: 'Python',
  management: 'detected',
  manager: null,
  active: PY_312,
  configuredDefault: null,
  installed: [
    PY_312,
    v({
      version: '3.14.7',
      kind: 'interpreter',
      path: '~\\AppData\\Roaming\\uv\\python\\cpython-3.14.7',
      source: 'uv',
      phase: 'active',
      eolDate: '2030-10-31',
    }),
  ],
  lines: pythonLines,
  pins: [{ projectPath: '~\\code\\ml', file: '.python-version', spec: '3.14', resolved: '3.14.7' }],
  issues: [
    {
      id: 'python.multiple-sources',
      severity: 'warn',
      toolchain: 'python',
      title: 'Python is installed from two sources',
      detail: 'python.org 3.12.10 and uv 3.14.7. The py launcher picks 3.12; ~\\code\\ml asks for 3.14.',
      fix: 'Pick one source, or run the project with `uv run`.',
    },
  ],
};

const RUST_STABLE = v({
  version: '1.100.0',
  kind: 'toolchain',
  path: '~\\.rustup\\toolchains\\stable-x86_64-pc-windows-msvc',
  source: 'rustup',
  isDefault: true,
});

const rust: Toolchain = {
  id: 'rust',
  name: 'Rust',
  management: 'delegated',
  manager: 'rustup',
  active: RUST_STABLE,
  configuredDefault: null,
  installed: [RUST_STABLE],
  lines: [],
  pins: [],
  issues: [],
};

export const fixtureToolchains: ToolchainsReport = {
  scanDir: '~\\code\\api',
  toolchains: [
    node,
    dotnet,
    python,
    absent('java', 'Java'),
    absent('go', 'Go'),
    rust,
    {
      ...absent('bun', 'Bun'),
      // Not installed, but ~\code\web pins it: surfaces as a "Needed by your projects" note.
      pins: [{ projectPath: '~\\code\\web', file: 'package.json', spec: '1.3', resolved: null }],
    },
    absent('deno', 'Deno'),
  ],
  scannedMs: 842,
};
