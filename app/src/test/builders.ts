import type { GlobalToolsReport, PackageUpdate, ToolReport } from '../api/globalTools';

export function makeTool(over: Partial<ToolReport> = {}): ToolReport {
  return {
    id: 'typescript',
    name: 'TypeScript',
    package: 'typescript',
    bin: 'tsc',
    group: 'utility',
    kind: 'npm-global',
    inCatalog: true,
    installed: true,
    version: '5.9.3',
    path: 'C:\\npm\\tsc.cmd',
    source: 'npm-global',
    managed: false,
    shadowed: [],
    ecosystem: 'npm',
    toolchain: 'node',
    ...over,
  };
}

export function makeMissing(over: Partial<ToolReport> = {}): ToolReport {
  return makeTool({ installed: false, version: null, path: null, source: null, ...over });
}

/** Ecosystems implied by the tools, all available, in first-seen order. */
export function ecosystemsOf(tools: ToolReport[]): GlobalToolsReport['ecosystems'] {
  const out: GlobalToolsReport['ecosystems'] = [];
  for (const t of tools) {
    let e = out.find((x) => x.id === t.ecosystem);
    if (!e) out.push((e = { id: t.ecosystem, available: true, count: 0 }));
    if (t.installed) e.count++;
  }
  return out;
}

export function makeReport(tools: ToolReport[], over: Partial<GlobalToolsReport> = {}): GlobalToolsReport {
  return {
    node: { version: '26.13.1', path: 'C:\\Program Files\\nodejs\\node.exe', source: 'node-installer' },
    npmPrefix: 'C:\\npm',
    tools,
    ecosystems: ecosystemsOf(tools),
    scannedMs: 10,
    nodeGlobals: [],
    sharedGlobals: null,
    ...over,
  };
}

export const upd = (pkg: string, current: string, latest: string): PackageUpdate => ({ package: pkg, current, latest });
