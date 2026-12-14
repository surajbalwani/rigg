import { describe, expect, it } from 'vitest';
import { makeSetup, makeShadow } from '../../test/setupBuilders';
import { makeToolchain, makeVersion } from '../../test/toolchains';
import { adoptSizeText, adoptSourceDir, copiedIntoRigg, shadowAdopted, shadowFix, shadowFor } from './adopt';

const outside = makeVersion({ version: '26.13.1', source: 'node-installer', path: 'C:\\Program Files\\nodejs' });
const copy = makeVersion({ version: '26.13.1', source: 'rigg', path: '~\\rigg\\versions\\node\\26.13.1' });

describe('copiedIntoRigg', () => {
  it('is true for an outside row whose version rigg also has', () => {
    const t = makeToolchain('node', { installed: [outside, copy] });
    expect(copiedIntoRigg(t, outside)).toBe(true);
  });
  it('is false when rigg has another version only, or no copy at all', () => {
    expect(copiedIntoRigg(makeToolchain('node', { installed: [outside] }), outside)).toBe(false);
    const other = makeVersion({ version: '24.22.3', source: 'rigg' });
    expect(copiedIntoRigg(makeToolchain('node', { installed: [outside, other] }), outside)).toBe(false);
  });
  it('is never true for rigg rows themselves', () => {
    const t = makeToolchain('node', { installed: [outside, copy] });
    expect(copiedIntoRigg(t, copy)).toBe(false);
  });
});

describe('adoptSourceDir', () => {
  it('is the dir of the node.exe path, or the path itself when it is a folder', () => {
    expect(adoptSourceDir(makeVersion({ path: 'C:\\Program Files\\nodejs\\node.exe' }))).toBe(
      'C:\\Program Files\\nodejs',
    );
    expect(adoptSourceDir(makeVersion({ path: 'C:\\Program Files\\nodejs' }))).toBe('C:\\Program Files\\nodejs');
    expect(adoptSourceDir(makeVersion({ path: 'C:\\Program Files\\nodejs\\' }))).toBe('C:\\Program Files\\nodejs');
  });
});

describe('shadowFor', () => {
  const shadow = makeShadow({ dir: 'C:\\Program Files\\nodejs', fix: 'Remove it.' });
  it('finds the shadow that lists that dir, ignoring case and a trailing slash', () => {
    const s = makeSetup({ shadowedBy: [shadow] });
    expect(shadowFor(s, 'node', 'c:\\program files\\nodejs\\')).toEqual(shadow);
  });
  it('is null for another dir, another toolchain, or no setup status', () => {
    const s = makeSetup({ shadowedBy: [shadow] });
    expect(shadowFor(s, 'node', 'C:\\other')).toBeNull();
    expect(shadowFor(s, 'dotnet', 'C:\\Program Files\\nodejs')).toBeNull();
    expect(shadowFor(null, 'node', 'C:\\Program Files\\nodejs')).toBeNull();
    expect(shadowFor(makeSetup(), 'node', 'C:\\Program Files\\nodejs')).toBeNull();
  });
});

describe('shadowFix / shadowAdopted (A2)', () => {
  const shadow = makeShadow({
    dir: 'C:\\Program Files\\nodejs',
    fix: 'Uninstall it (after adopting it).',
    fixAdopted: 'Uninstall it.',
  });
  const outsideExe = makeVersion({
    version: '26.13.1',
    source: 'node-installer',
    path: 'C:\\Program Files\\nodejs\\node.exe',
  });
  it('shadowFix picks fixAdopted only for an adopted install', () => {
    expect(shadowFix(shadow, true)).toBe('Uninstall it.');
    expect(shadowFix(shadow, false)).toBe('Uninstall it (after adopting it).');
  });
  it('shadowAdopted: an outside row under shadow.dir whose version rigg also has', () => {
    expect(shadowAdopted(makeToolchain('node', { installed: [outsideExe, copy] }), shadow)).toBe(true);
    expect(shadowAdopted(makeToolchain('node', { installed: [outside, copy] }), shadow)).toBe(true);
  });
  it('shadowAdopted is false without a rigg copy, for another dir, or without rows', () => {
    expect(shadowAdopted(makeToolchain('node', { installed: [outsideExe] }), shadow)).toBe(false);
    expect(
      shadowAdopted(makeToolchain('node', { installed: [outsideExe, copy] }), { ...shadow, dir: 'D:\\other' }),
    ).toBe(false);
    expect(shadowAdopted(undefined, shadow)).toBe(false);
  });
});

describe('adoptSizeText', () => {
  it('shows files and human MB', () => {
    expect(adoptSizeText({ files: 1234, bytes: 98_000_000 })).toBe('1,234 files · 98.0 MB');
    expect(adoptSizeText({ files: 1, bytes: 400_000 })).toBe('1 file · 400 KB');
  });
});
