import { describe, expect, it } from 'vitest';
import type { Left } from '../../api/jobs';
import { installerGroup, makeGroup, makeScan } from '../../test/move';
import {
  allTools,
  buildSteps,
  doneNotice,
  freshLine,
  join,
  leftLine,
  mergeScans,
  moveLine,
  stepText,
  summary,
  versionsLabel,
} from './model';

const twelve = Array.from({ length: 12 }, (_, i) => ({ name: `t${i}`, version: null }));
const version = (v: string) => ({ version: v, dir: `C:\\${v}`, active: false });

describe('join', () => {
  it.each([
    [['a'], 'a'],
    [['a', 'b'], 'a and b'],
    [['a', 'b', 'c'], 'a, b and c'],
    [['a', 'b', 'c', 'd', 'e'], 'a, b, c and 2 more'],
  ])('%j', (items, text) => expect(join(items)).toBe(text));
});

describe('versionsLabel', () => {
  it('says majors, oldest first, each once', () => {
    expect(versionsLabel(['22.24.0', '20.19.5', '22.24.0'])).toBe('20 and 22');
  });
  it('says the full version where two share a major', () => {
    expect(versionsLabel(['22.24.0', '22.1.0', '20.19.5'])).toBe('20, 22.1.0 and 22.24.0');
  });
  it('names three at most', () => {
    expect(versionsLabel(['26.0.0', '24.0.0', '22.0.0', '20.0.0'])).toBe('20, 22, 24 and 1 more');
  });
});

describe('what was found', () => {
  it('counts every tool once, shared ones included', () => {
    const scan = makeScan({ sharedTools: [{ name: 'cowsay', version: null }, ...twelve] });
    expect(allTools(scan)).toHaveLength(14);
  });

  it('names versions, managers and tools', () => {
    expect(summary(makeScan({ groups: [makeGroup({ tools: twelve })] }))).toBe(
      'Node 20 and 22 from nvm, with 12 global tools.',
    );
    expect(summary(makeScan({ groups: [installerGroup()] }))).toBe('Node 24 from the Node.js installer.');
    expect(summary(makeScan({ groups: [makeGroup({ tools: [twelve[0]] }), installerGroup()] }))).toBe(
      'Node 20, 22 and 24 from nvm and the Node.js installer, with 1 global tool.',
    );
  });
});

describe('the Move everything line', () => {
  it('says both and all, and what is removed', () => {
    expect(moveLine(makeScan({ groups: [makeGroup({ tools: twelve })] }))).toBe(
      'Both versions and all 12 tools come along. Then nvm is removed.',
    );
  });
  it('is singular for one version and no tools', () => {
    expect(moveLine(makeScan({ groups: [installerGroup()] }))).toBe(
      'The version comes along. Then the old Node.js is removed.',
    );
  });
  it('counts three or more, and removes only Node from a package manager', () => {
    const scoop = makeGroup({
      name: 'Scoop',
      source: 'scoop',
      wholeManager: false,
      tools: [twelve[0]],
      versions: ['20.0.0', '22.0.0', '24.0.0'].map(version),
    });
    expect(moveLine(makeScan({ groups: [scoop] }))).toBe(
      "All 3 versions and 1 tool come along. Then Scoop's Node is removed.",
    );
  });
  it('never claims to remove what only the user can', () => {
    const manual = makeGroup({ name: 'Chocolatey', wholeManager: false, removal: 'manual', tools: [] });
    expect(moveLine(makeScan({ groups: [manual] }))).toBe(
      "Both versions come along. You remove Chocolatey's Node yourself.",
    );
    expect(moveLine(makeScan({ groups: [installerGroup(), manual] }))).toBe(
      "All 3 versions come along. Then the old Node.js is removed. You remove Chocolatey's Node yourself.",
    );
  });
});

describe('the Start fresh line', () => {
  it('names the manager that goes with its versions and tools', () => {
    expect(freshLine(makeScan())).toBe(
      'Nothing comes along. nvm, its versions and tools are removed, and you get the latest Node.',
    );
    expect(freshLine(makeScan({ groups: [makeGroup({ tools: [], versions: [version('22.0.0')] })] }))).toBe(
      'Nothing comes along. nvm and its version are removed, and you get the latest Node.',
    );
  });
  it('speaks of the old versions when no single manager covers it', () => {
    expect(freshLine(makeScan({ groups: [makeGroup(), installerGroup()] }))).toBe(
      'Nothing comes along. The old versions and tools are removed, and you get the latest Node.',
    );
    expect(freshLine(makeScan({ groups: [installerGroup()] }))).toBe(
      'Nothing comes along. The old version is removed, and you get the latest Node.',
    );
  });
  it('leaves manual ones to the user', () => {
    const manual = makeGroup({ name: 'Chocolatey', wholeManager: false, removal: 'manual' });
    expect(freshLine(makeScan({ groups: [manual] }))).toBe(
      "Nothing comes along. You get the latest Node. You remove Chocolatey's Node yourself.",
    );
  });
});

describe('doneNotice', () => {
  it('counts what is in rigg now', () => {
    expect(
      doneNotice(
        ['22.24.0', '20.19.5'],
        twelve.map((t) => t.name),
      ),
    ).toEqual({
      title: 'Node 20 and 22 and 12 tools are in rigg now.',
      detail: 'Open a new terminal to use them.',
    });
    expect(doneNotice(['26.13.1'], [])).toEqual({
      title: 'Node 26 is in rigg now.',
      detail: 'Open a new terminal to use it.',
    });
  });
});

describe('stepText', () => {
  it.each([
    ['install', 'Node 26', 'Installing Node 26'],
    ['copy', 'Node 22.24.0', 'Copying Node 22.24.0'],
    ['tools', 'nvm', 'Copying your global tools'],
    ['path', 'rigg', 'Adding rigg to PATH'],
    ['remove', 'nvm', 'Removing nvm'],
  ] as const)('%s', (step, name, text) => expect(stepText(step, name)).toBe(text));
});

describe('the steps to do by hand', () => {
  const start = makeScan({ needsPath: true, sharedTools: [{ name: 'serve', version: null }] });

  it('lists the versions, the tools, PATH and each group, none done yet', () => {
    const steps = buildSteps(start, start);
    expect(steps.map((s) => [s.title, s.command, s.done])).toEqual([
      ['Add rigg to PATH', null, false], // or `rigg` is not a command yet
      ['Get Node 22.24.0', 'rigg install 22.24.0', false],
      ['Get Node 20.19.5', 'rigg install 20.19.5', false],
      ['Uninstall NVM for Windows in Windows Settings > Apps.', null, false],
      ['Get your global tools', 'npm install -g cowsay semver serve', false], // or the old npm gets them
    ]);
    expect(steps[0].path).toBe(true);
    expect(steps[3].openApps).toBe(true);
  });

  it('ticks them off from a new scan', () => {
    const now = makeScan({
      groups: [],
      needsPath: false,
      rigg: { versions: ['22.24.0'], tools: ['cowsay', 'semver', 'serve'], default: null },
    });
    expect(buildSteps(start, now).map((s) => s.done)).toEqual([true, true, false, true, true]);
  });

  it('has no PATH or tools step when there is nothing to do there', () => {
    const scan = makeScan({ groups: [installerGroup()] });
    expect(buildSteps(scan, scan).map((s) => s.title)).toEqual([
      'Get Node 24.1.0',
      'Uninstall Node.js in Windows Settings > Apps.',
    ]);
  });

  it('keeps what was found before and adds what is new', () => {
    const merged = mergeScans(start, makeScan({ groups: [installerGroup()] }));
    expect(merged.groups.map((g) => g.name)).toEqual(['nvm', 'the Node.js installer']);
    expect(merged.needsPath).toBe(true);
  });
});

describe('leftLine', () => {
  const left = (over: Partial<Left>): Left => ({
    group: 'node-installer|c:\\program files\\nodejs',
    name: 'Node.js',
    reason: 'declined',
    message: 'You said no to Windows.',
    step: null,
    retry: true,
    ...over,
  });
  it('says what a declined Node.js means', () => {
    expect(leftLine(left({}))).toBe('Node.js is still installed, so Windows will keep using it.');
  });
  it('shows the message for anything else', () => {
    expect(leftLine(left({ group: 'nvm-windows|c:\\nvm' }))).toBe('You said no to Windows.');
    expect(leftLine(left({ reason: 'in-use', message: 'Close it.' }))).toBe('Close it.');
  });
});
