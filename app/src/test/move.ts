import type { MoveGroup, MoveScan } from '../api/move';

export const makeGroup = (over: Partial<MoveGroup> = {}): MoveGroup => ({
  id: 'nvm-windows|c:\\nvm',
  toolchain: 'node',
  source: 'nvm-windows',
  name: 'nvm',
  root: 'C:\\nvm',
  versions: [
    { version: '22.24.0', dir: 'C:\\nvm\\v22.24.0', active: true },
    { version: '20.19.5', dir: 'C:\\nvm\\v20.19.5', active: false },
  ],
  tools: [
    { name: 'cowsay', version: '1.6.0' },
    { name: 'semver', version: '7.7.3' },
  ],
  wholeManager: true,
  removal: 'auto',
  step: { text: 'Uninstall NVM for Windows in Windows Settings > Apps.', command: null, openApps: true },
  ...over,
});

export const installerGroup = (over: Partial<MoveGroup> = {}): MoveGroup =>
  makeGroup({
    id: 'node-installer|c:\\program files\\nodejs',
    source: 'node-installer',
    name: 'the Node.js installer',
    root: 'C:\\Program Files\\nodejs',
    versions: [{ version: '24.1.0', dir: 'C:\\Program Files\\nodejs', active: false }],
    tools: [],
    step: { text: 'Uninstall Node.js in Windows Settings > Apps.', command: null, openApps: true },
    ...over,
  });

export const makeScan = (over: Partial<MoveScan> = {}): MoveScan => ({
  id: 'scan-1',
  groups: [makeGroup()],
  sharedTools: [],
  sharedDir: null,
  needsPath: false,
  asksPermission: false,
  rigg: { versions: [], tools: [], default: null },
  ...over,
});
