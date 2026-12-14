import type { GlobalToolsReport, ToolReport, UpdatesReport } from '../globalTools';
import type { Suggestion } from '../../pages/globalTools/suggestions';

const NODE_DIR = 'C:\\Program Files\\nodejs\\';
const NPM_PREFIX = 'C:\\Users\\dev\\AppData\\Roaming\\npm';

type Base = Pick<ToolReport, 'id' | 'name' | 'package' | 'bin' | 'group' | 'kind'>;

const NPM = { ecosystem: 'npm', toolchain: 'node' } as const;

const missing = (b: Base): ToolReport => ({
  ...b,
  inCatalog: true,
  installed: false,
  version: null,
  path: null,
  source: null,
  managed: false,
  shadowed: [],
  ...NPM,
});

const present = (
  b: Base,
  version: string,
  path: string,
  source: ToolReport['source'],
  shadowed: string[] = [],
): ToolReport => ({
  ...b,
  inCatalog: true,
  installed: true,
  version,
  path,
  source,
  managed: source === 'rigg',
  shadowed,
  ...NPM,
});

const npmGlobal = (b: Omit<Base, 'kind'>, version: string): ToolReport =>
  present({ ...b, kind: 'npm-global' }, version, `${NPM_PREFIX}\\${b.bin}.cmd`, 'npm-global');

const absent = (b: Omit<Base, 'kind'>): ToolReport => missing({ ...b, kind: 'npm-global' });

export const fixtureReport: GlobalToolsReport = {
  node: { version: '26.13.1', path: `${NODE_DIR}node.exe`, source: 'node-installer' },
  npmPrefix: NPM_PREFIX,
  scannedMs: 842,
  tools: [
    present(
      { id: 'node', name: 'Node.js', package: null, bin: 'node', group: 'runtime', kind: 'runtime' },
      '26.13.1',
      `${NODE_DIR}node.exe`,
      'node-installer',
    ),
    present(
      { id: 'npm', name: 'npm', package: 'npm', bin: 'npm', group: 'runtime', kind: 'bundled' },
      '11.8.0',
      `${NODE_DIR}npm.cmd`,
      'node-installer',
    ),
    present(
      { id: 'npx', name: 'npx', package: 'npm', bin: 'npx', group: 'runtime', kind: 'bundled' },
      '11.8.0',
      `${NODE_DIR}npx.cmd`,
      'node-installer',
    ),
    missing({
      id: 'corepack',
      name: 'Corepack',
      package: 'corepack',
      bin: 'corepack',
      group: 'runtime',
      kind: 'bundled',
    }),
    missing({ id: 'pnpm', name: 'pnpm', package: 'pnpm', bin: 'pnpm', group: 'runtime', kind: 'standalone' }),
    missing({ id: 'yarn', name: 'Yarn', package: 'yarn', bin: 'yarn', group: 'runtime', kind: 'standalone' }),
    {
      ...missing({ id: 'bun', name: 'Bun', package: null, bin: 'bun', group: 'runtime', kind: 'runtime' }),
      toolchain: 'bun',
    },
    {
      ...missing({ id: 'deno', name: 'Deno', package: null, bin: 'deno', group: 'runtime', kind: 'runtime' }),
      toolchain: 'deno',
    },
    npmGlobal(
      { id: 'angular-cli', name: 'Angular CLI', package: '@angular/cli', bin: 'ng', group: 'framework' },
      '22.1.0',
    ),
    absent({ id: 'nest-cli', name: 'Nest CLI', package: '@nestjs/cli', bin: 'nest', group: 'framework' }),
    absent({ id: 'vercel', name: 'Vercel CLI', package: 'vercel', bin: 'vercel', group: 'framework' }),
    absent({ id: 'netlify', name: 'Netlify CLI', package: 'netlify-cli', bin: 'netlify', group: 'framework' }),
    absent({ id: 'firebase', name: 'Firebase CLI', package: 'firebase-tools', bin: 'firebase', group: 'framework' }),
    absent({ id: 'nx', name: 'Nx', package: 'nx', bin: 'nx', group: 'framework' }),
    absent({ id: 'typescript', name: 'TypeScript', package: 'typescript', bin: 'tsc', group: 'utility' }),
    absent({ id: 'tsx', name: 'tsx', package: 'tsx', bin: 'tsx', group: 'utility' }),
    absent({ id: 'nodemon', name: 'nodemon', package: 'nodemon', bin: 'nodemon', group: 'utility' }),
    absent({ id: 'pm2', name: 'PM2', package: 'pm2', bin: 'pm2', group: 'utility' }),
    absent({ id: 'ncu', name: 'npm-check-updates', package: 'npm-check-updates', bin: 'ncu', group: 'utility' }),
    absent({ id: 'serve', name: 'serve', package: 'serve', bin: 'serve', group: 'utility' }),
    absent({ id: 'http-server', name: 'http-server', package: 'http-server', bin: 'http-server', group: 'utility' }),
    {
      id: 'playwright',
      name: 'playwright',
      package: 'playwright',
      bin: 'playwright',
      group: 'utility',
      kind: 'npm-global',
      inCatalog: false,
      installed: true,
      version: '1.56.1',
      path: `${NPM_PREFIX}\\playwright.cmd`,
      source: 'npm-global',
      managed: false,
      shadowed: [],
      ...NPM,
    },
    {
      id: 'cargo:cargo-llvm-cov',
      name: 'cargo-llvm-cov',
      package: null,
      bin: 'cargo-llvm-cov',
      group: 'utility',
      kind: 'standalone',
      inCatalog: false,
      installed: true,
      version: '0.9.2',
      path: 'C:\\Users\\dev\\.cargo\\bin\\cargo-llvm-cov.exe',
      source: 'other',
      managed: false,
      shadowed: [],
      ecosystem: 'cargo',
      toolchain: 'rust',
    },
  ],
  ecosystems: [
    { id: 'npm', available: true, count: 5 },
    { id: 'dotnet-tool', available: true, count: 0 },
    { id: 'pipx', available: false, count: 0 },
    { id: 'uv-tool', available: true, count: 0 },
    { id: 'cargo', available: true, count: 1 },
  ],
  // npm globals per rigg Node version (M2.6): the three rigg versions of the toolchains fixture, newest first.
  nodeGlobals: [
    {
      nodeVersion: '24.22.3',
      packages: [
        { name: '@angular/cli', version: '22.1.0', bins: ['ng'] },
        { name: 'typescript', version: '5.9.3', bins: ['tsc', 'tsserver'] },
      ],
    },
    {
      nodeVersion: '22.23.5',
      packages: [
        { name: 'nodemon', version: '3.1.10', bins: ['nodemon'] },
        { name: 'typescript', version: '5.6.3', bins: ['tsc', 'tsserver'] },
      ],
    },
    { nodeVersion: '20.19.5', packages: [] },
  ],
  sharedGlobals: {
    prefix: `${NPM_PREFIX}\\node_modules`,
    packages: [
      { name: 'pm2', version: '6.0.8', bins: ['pm2', 'pm2-runtime'] },
      { name: 'serve', version: '14.2.4', bins: ['serve'] },
      { name: 'typescript', version: '5.9.3', bins: ['tsc', 'tsserver'] },
    ],
  },
};

export const fixtureUpdates: UpdatesReport = {
  checkedMs: 2310,
  updates: [{ package: '@angular/cli', current: '22.1.0', latest: '22.2.1' }],
};

// Demo data for browser dev only: what a Projects scan will report once it exists (M3).
export const fixtureSuggestions: Suggestion[] = [
  {
    toolId: 'nx',
    toolName: 'Nx',
    projectPath: String.raw`~\code\web`,
    reason: 'uses `nx` in package.json scripts',
  },
  {
    toolId: 'vercel',
    toolName: 'Vercel CLI',
    projectPath: String.raw`~\code\marketing-site`,
    reason: 'has a vercel.json and calls `vercel` in package.json scripts',
  },
];
