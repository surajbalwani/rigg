import { describe, expect, it } from 'vitest';
import { PRESETS, describeStart, installsFor, type Choices } from './model';

const preset = (label: string): Choices => PRESETS.find((p) => p.label === label)!.choices;
const NONE = { copy: false, permission: false, offline: false };

describe('presets', () => {
  it('are the five situations, in order', () => {
    expect(PRESETS.map((p) => p.label)).toEqual([
      'Brand new PC',
      'Official Node.js',
      'nvm, two versions',
      'Not on PATH',
      '+ Build your own',
    ]);
  });

  it.each([
    ['Brand new PC', [], true],
    ['Official Node.js', [['node-installer', '22', true]], true],
    [
      'nvm, two versions',
      [
        ['nvm-windows', '20', true],
        ['nvm-windows', '22', true],
      ],
      true,
    ],
    ['Not on PATH', [], false],
    ['+ Build your own', [], true],
  ] as const)('%s installs what it says, with every failure off', (label, installs, addToPath) => {
    const c = preset(label);
    expect(installsFor(c).map((i) => [i.kind, i.version, i.globals])).toEqual(installs);
    expect(c.addToPath).toBe(addToPath);
    expect(c.failures).toEqual(NONE);
  });
});

describe('installsFor', () => {
  it('adds the official installer before nvm, and only the chosen nvm version', () => {
    const c: Choices = {
      ...preset('+ Build your own'),
      node: { on: true, version: '24' },
      nvm: { on: true, versions: '22' },
    };
    expect(installsFor(c).map((i) => [i.kind, i.version])).toEqual([
      ['node-installer', '24'],
      ['nvm-windows', '22'],
    ]);
  });
});

describe('describeStart', () => {
  const base = preset('+ Build your own');
  const node = { on: true, version: '22' };
  const nvm = { on: true, versions: '20 and 22' as const };

  const ASKS = 'Opens the question about the Node on this PC.';

  it.each([
    ['nothing installed, PATH on', base, 'Opens Home.'],
    ['nothing installed, PATH off', { ...base, addToPath: false }, 'Opens Home, with the Add to PATH alert.'],
    ['the official installer, PATH off', { ...base, node, addToPath: false }, ASKS],
    ['the official installer, PATH on', { ...base, node }, ASKS],
    ['both, PATH on', { ...base, node, nvm }, ASKS],
    ['only nvm, PATH on', { ...base, nvm }, ASKS],
  ] as const)('%s', (_name, choices, line) => {
    expect(describeStart(choices)).toBe(line);
  });
});
