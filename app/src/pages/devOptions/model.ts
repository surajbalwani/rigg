import type { Failures, SandboxKind } from '../../api/sandbox';

/** What the Dev options form holds: one pretend PC. */
export interface Choices {
  /** The situation button that is chosen. */
  preset: string;
  node: { on: boolean; version: string };
  nvm: { on: boolean; versions: NvmVersions };
  globals: boolean;
  addToPath: boolean;
  failures: Failures;
}

export const NODE_VERSIONS = ['22', '24', '20'];
export const NVM_VERSIONS = ['20 and 22', '20', '22'] as const;
export type NvmVersions = (typeof NVM_VERSIONS)[number];

export const OWN = '+ Build your own';

const BLANK: Omit<Choices, 'preset'> = {
  node: { on: false, version: '22' },
  nvm: { on: false, versions: '20 and 22' },
  globals: false,
  addToPath: true,
  failures: { copy: false, permission: false, offline: false },
};

const situation = (label: string, change: Partial<Choices> = {}) => ({
  label,
  choices: { ...BLANK, ...change, preset: label },
});

export const PRESETS: { label: string; choices: Choices }[] = [
  situation('Brand new PC'),
  situation('Official Node.js', { node: { on: true, version: '22' }, globals: true }),
  situation('nvm, two versions', { nvm: { on: true, versions: '20 and 22' }, globals: true }),
  situation('Not on PATH', { addToPath: false }),
  situation(OWN),
];

export interface Install {
  kind: SandboxKind;
  version: string;
  globals: boolean;
}

/** In the order they are added: nvm's link ends up on the version added last. */
export function installsFor({ node, nvm, globals }: Choices): Install[] {
  const official: Install[] = node.on ? [{ kind: 'node-installer', version: node.version, globals }] : [];
  const managed: Install[] = nvm.on
    ? nvm.versions.split(' and ').map((version) => ({ kind: 'nvm-windows', version, globals }))
    : [];
  return [...official, ...managed];
}

/** What the app opens on after starting these choices: the move window for any Node from outside, else Home. */
export function describeStart({ addToPath, node, nvm }: Choices): string {
  if (node.on || nvm.on) return 'Opens the question about the Node on this PC.';
  return addToPath ? 'Opens Home.' : 'Opens Home, with the Add to PATH alert.';
}
