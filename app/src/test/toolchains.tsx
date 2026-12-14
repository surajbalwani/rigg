import { render } from '@testing-library/react';
import type { ReactElement } from 'react';
import type {
  InstalledVersion,
  Issue,
  ProjectPin,
  ReleaseLine,
  Toolchain,
  ToolchainId,
  ToolchainsReport,
} from '../api/toolchains';
import { ToolchainsContext, type ToolchainsState, type ToolchainsValue } from '../state/toolchains';

/** 2026-11-21, the date the mockups and the browser fixture are drawn for. */
export const TODAY = Date.UTC(2026, 10, 21);

export const ALL_IDS: ToolchainId[] = ['node', 'dotnet', 'python', 'java', 'go', 'rust', 'bun', 'deno'];

const NAMES: Record<ToolchainId, string> = {
  node: 'Node.js',
  dotnet: '.NET SDK',
  python: 'Python',
  java: 'Java',
  go: 'Go',
  rust: 'Rust',
  bun: 'Bun',
  deno: 'Deno',
};

export function makeVersion(over: Partial<InstalledVersion> = {}): InstalledVersion {
  return {
    version: '1.0.0',
    kind: 'runtime',
    path: 'C:\\tools\\x',
    source: 'rigg',
    isDefault: false,
    phase: 'unknown',
    eolDate: null,
    sizeBytes: null,
    ...over,
  };
}

export function makeLine(over: Partial<ReleaseLine> = {}): ReleaseLine {
  return { id: '1', label: 'Line 1', codename: null, phases: [], latest: null, ...over };
}

export const makePin = (over: Partial<ProjectPin> = {}): ProjectPin => ({
  projectPath: '~\\code\\app',
  file: '.nvmrc',
  spec: '1',
  resolved: '1.0.0',
  ...over,
});

export const makeIssue = (over: Partial<Issue> = {}): Issue => ({
  id: 'x.issue',
  severity: 'info',
  toolchain: 'node',
  title: 'An issue',
  detail: 'Some detail',
  fix: null,
  ...over,
});

/** A present toolchain: one active, default version. */
export function makeToolchain(id: ToolchainId, over: Partial<Toolchain> = {}): Toolchain {
  const active = makeVersion({ version: '1.0.0', isDefault: true });
  return {
    id,
    name: NAMES[id],
    management: 'detected',
    manager: null,
    active,
    configuredDefault: null,
    installed: [active],
    lines: [],
    pins: [],
    issues: [],
    ...over,
  };
}

export const makeAbsent = (id: ToolchainId): Toolchain => ({
  id,
  name: NAMES[id],
  management: 'absent',
  manager: null,
  active: null,
  configuredDefault: null,
  installed: [],
  lines: [],
  pins: [],
  issues: [],
});

/** A report with all eight ids in the fixed order; ids not in `present` are absent. */
export function makeReport(
  present: Partial<Record<ToolchainId, Partial<Toolchain>>> = {},
  scanDir = '~\\code\\api',
): ToolchainsReport {
  return {
    scanDir,
    toolchains: ALL_IDS.map((id) => (id in present ? makeToolchain(id, present[id]) : makeAbsent(id))),
    scannedMs: 5,
  };
}

export function ctx(state: ToolchainsState, over: Partial<ToolchainsValue> = {}): ToolchainsValue {
  return { state, scanning: false, rescan: () => {}, ...over };
}

export const ready = (report: ToolchainsReport, over: Partial<ToolchainsValue> = {}) =>
  ctx({ status: 'ready', report }, over);

/** Renders UI under a fixed toolchains context. */
export function renderWithToolchains(ui: ReactElement, value: ToolchainsValue) {
  return render(<ToolchainsContext.Provider value={value}>{ui}</ToolchainsContext.Provider>);
}
