import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Ecosystem, ToolReport } from '../api/globalTools';
import { ecosystemsOf, makeMissing, makeReport, makeTool, upd } from '../test/builders';
import GlobalTools from './GlobalTools';

// Global tools v2: the page is grouped by ecosystem (npm, cargo, pipx, ...) and shows only what is installed.

const scan = vi.hoisted(() => vi.fn());
const check = vi.hoisted(() => vi.fn());

vi.mock('../api/globalTools', () => ({ scanGlobalTools: scan, checkGlobalUpdates: check }));

beforeEach(() => {
  scan.mockReset();
  check.mockReset();
  check.mockResolvedValue({ updates: [], checkedMs: 1 });
});

const TS = makeTool();
const NG = makeTool({ id: 'angular-cli', name: 'Angular CLI', package: '@angular/cli', bin: 'ng', group: 'framework' });
const NODE = makeTool({
  id: 'node',
  name: 'Node.js',
  package: null,
  bin: 'node',
  group: 'runtime',
  kind: 'runtime',
  source: 'node-installer',
});
const BUN = makeMissing({ id: 'bun', name: 'Bun', package: null, bin: 'bun', group: 'runtime', kind: 'runtime' });

const nonNpm = (eco: Ecosystem, toolchain: ToolReport['toolchain'], name: string, over: Partial<ToolReport> = {}) =>
  makeTool({
    id: `${eco}:${name}`,
    name,
    package: null,
    bin: name,
    kind: 'standalone',
    inCatalog: false,
    source: 'other',
    version: '0.9.2',
    ecosystem: eco,
    toolchain,
    ...over,
  });
const cargoTool = (name: string, over: Partial<ToolReport> = {}) => nonNpm('cargo', 'rust', name, over);
const pipxTool = (name: string, over: Partial<ToolReport> = {}) => nonNpm('pipx', 'python', name, over);

const table = () => screen.getByRole('table', { name: 'Global tools' });
const sectionEls = (c: HTMLElement) => [...c.querySelectorAll<HTMLElement>('[data-ecosystem]')];
const sectionNames = (c: HTMLElement) => sectionEls(c).map((s) => s.querySelector('h2')?.textContent ?? '');
const rowNamed = (name: string) => {
  const r = screen.getAllByRole('row').find((x) => within(x).queryByText(name, { exact: true }));
  if (!r) throw new Error(`no row named ${name}`);
  return r;
};
const openDrawer = async () => {
  await userEvent.setup().click(screen.getByRole('button', { name: /Add a tool/ }));
  return screen.getByRole('dialog');
};

describe('ecosystem sections', () => {
  it('groups by ecosystem first, with logo, label and count; npm keeps its groups inside', async () => {
    scan.mockResolvedValue(makeReport([NODE, NG, TS, cargoTool('cargo-llvm-cov')]));
    render(<GlobalTools />);
    await screen.findByText('cargo-llvm-cov');
    expect(sectionNames(table())).toEqual(['npm', 'Cargo']);

    const [npm, cargo] = sectionEls(table());
    expect(npm.querySelector('h2 + span')).toHaveTextContent('3');
    expect(npm.querySelector('svg')).not.toBeNull();
    expect(
      within(npm)
        .getAllByRole('rowgroup')
        .map((g) => g.getAttribute('aria-label')),
    ).toEqual(['Runtime & package managers', 'Framework CLIs', 'Dev utilities']);
    expect(cargo.querySelector('h2 + span')).toHaveTextContent('1');
    expect(cargo.querySelector('svg')).not.toBeNull();
    expect(within(cargo).getAllByRole('rowgroup')).toHaveLength(1);
    expect(within(cargo).queryByRole('heading', { level: 3 })).not.toBeInTheDocument();
  });

  it('orders sections by installed count, descending (a Rust-heavy user sees cargo first)', async () => {
    scan.mockResolvedValue(
      makeReport([TS, cargoTool('a'), cargoTool('b'), cargoTool('c'), pipxTool('black'), pipxTool('ruff')]),
    );
    render(<GlobalTools />);
    await screen.findByText('black');
    expect(sectionNames(table())).toEqual(['Cargo', 'pipx', 'npm']);
  });

  it('breaks ties in canonical order', async () => {
    scan.mockResolvedValue(makeReport([pipxTool('black'), cargoTool('a'), TS]));
    render(<GlobalTools />);
    await screen.findByText('black');
    expect(sectionNames(table())).toEqual(['npm', 'pipx', 'Cargo']);
  });

  it('keeps the section order while a search narrows the list', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue(makeReport([TS, cargoTool('a'), cargoTool('b'), cargoTool('c')]));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(sectionNames(table())).toEqual(['Cargo', 'npm']);
    await user.type(screen.getByRole('searchbox', { name: 'Search tools' }), 'type');
    expect(sectionNames(table())).toEqual(['npm']);
  });

  it('shows no section for an ecosystem with no installed tool', async () => {
    const report = makeReport([TS, cargoTool('cargo-nextest', { installed: false, version: null, source: null })]);
    report.ecosystems = [
      { id: 'npm', available: true, count: 1 },
      { id: 'cargo', available: true, count: 0 },
      { id: 'dotnet-tool', available: true, count: 0 },
    ];
    scan.mockResolvedValue(report);
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(sectionNames(table())).toEqual(['npm']);
    expect(screen.queryByText('Cargo')).not.toBeInTheDocument();
    expect(screen.queryByText('.NET tools')).not.toBeInTheDocument();
  });

  it('hides an unavailable ecosystem on the page, in the header text and in the drawer', async () => {
    const report = makeReport([TS, pipxTool('black'), pipxTool('ruff', { installed: false, version: null })]);
    report.ecosystems = [
      { id: 'npm', available: true, count: 1 },
      { id: 'pipx', available: false, count: 0 },
    ];
    scan.mockResolvedValue(report);
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(sectionNames(table())).toEqual(['npm']);
    expect(screen.queryByText('black')).not.toBeInTheDocument();
    expect(screen.getByText(/installed with npm -g\./)).toBeInTheDocument();
    const d = await openDrawer();
    expect(within(d).queryByText('ruff')).not.toBeInTheDocument();
    expect(within(d).queryByText('pipx')).not.toBeInTheDocument();
  });

  it('drawer groups not-installed entries by ecosystem and only offers available managers', async () => {
    const gone = { installed: false, version: null, source: null } as const;
    const report = makeReport([TS, BUN, cargoTool('cargo-nextest', gone), pipxTool('ruff', gone)]);
    report.ecosystems = [
      { id: 'npm', available: true, count: 1 },
      { id: 'cargo', available: true, count: 0 },
      { id: 'pipx', available: false, count: 0 },
    ];
    scan.mockResolvedValue(report);
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    const d = await openDrawer();
    expect(
      within(d)
        .getAllByRole('heading', { level: 3 })
        .map((h) => h.textContent),
    ).toEqual(['npm', 'Cargo']);
    expect(within(d).getByRole('region', { name: 'Cargo' })).toHaveTextContent('cargo-nextest');
    expect(within(d).getByRole('region', { name: 'Runtime & package managers' })).toHaveTextContent('Bun');
    expect(within(d).queryByText('ruff')).not.toBeInTheDocument();
  });
});

describe('generic header and npm-only bits', () => {
  it('names the ecosystems present: npm and cargo', async () => {
    scan.mockResolvedValue(makeReport([TS, cargoTool('a')]));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(
      screen.getByText('Every command-line tool you have globally, installed with npm -g and cargo install.'),
    ).toBeInTheDocument();
  });

  it('lists three ecosystems with commas and "and", most tools first', async () => {
    scan.mockResolvedValue(makeReport([TS, cargoTool('a'), cargoTool('b'), pipxTool('black')]));
    render(<GlobalTools />);
    await screen.findByText('black');
    expect(screen.getByText(/installed with cargo install, npm -g and pipx\./)).toBeInTheDocument();
  });

  it('never mentions npm or Node for an npm-less report, and treats non-npm rows as plainly installed', async () => {
    scan.mockResolvedValue(
      makeReport([cargoTool('cargo-llvm-cov'), pipxTool('black')], { node: null, npmPrefix: null }),
    );
    render(<GlobalTools />);
    await screen.findByText('cargo-llvm-cov');
    expect(
      screen.getByText('Every command-line tool you have globally, installed with pipx and cargo install.'),
    ).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Environment' })).not.toBeInTheDocument();
    expect(screen.queryByText('Shared by every Node version')).not.toBeInTheDocument();
    expect(screen.queryByText(/Dev utilities/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Active Node/)).not.toBeInTheDocument();
    const row = rowNamed('cargo-llvm-cov');
    expect(within(row).getByText('cargo install')).toBeInTheDocument();
    expect(within(row).queryByText('Found on PATH')).not.toBeInTheDocument();
    expect(within(row).getByText('Installed')).toBeInTheDocument();
    expect(within(row).queryByText('Outside rigg')).not.toBeInTheDocument();
  });

  it('shows the Active Node strip and the per-version note while npm tools exist', async () => {
    scan.mockResolvedValue(makeReport([TS, cargoTool('a')]));
    render(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(screen.getByText('Active Node')).toBeInTheDocument();
    expect(screen.getByText(/switching versions changes which ones you have/)).toBeInTheDocument();
    expect(screen.getByText(/Extra npm globals/)).toBeInTheDocument();
  });

  it('is generic while loading', () => {
    scan.mockReturnValue(new Promise(() => {}));
    render(<GlobalTools />);
    expect(screen.getByText('Every command-line tool you have globally.')).toBeInTheDocument();
  });
});

describe('the updates check is npm only', () => {
  it('is not run, and shows no message, when there are no npm tools', async () => {
    scan.mockResolvedValue(makeReport([cargoTool('cargo-llvm-cov')]));
    render(<GlobalTools />);
    await screen.findByText('cargo-llvm-cov');
    expect(check).not.toHaveBeenCalled();
    expect(screen.queryByText(/Checking for updates/)).not.toBeInTheDocument();
  });

  it('never touches non-npm rows, even with a matching name', async () => {
    scan.mockResolvedValue(makeReport([TS, cargoTool('typescript', { package: 'typescript' })]));
    check.mockResolvedValue({ updates: [upd('typescript', '5.9.3', '6.0.2')], checkedMs: 1 });
    render(<GlobalTools />);
    await waitFor(() => expect(screen.getAllByText('Update available')).toHaveLength(1));
    const cargo = sectionEls(table()).find((s) => s.dataset.ecosystem === 'cargo')!;
    expect(within(cargo).queryByText('Update available')).not.toBeInTheDocument();
    expect(within(cargo).getByText('Installed')).toBeInTheDocument();
  });
});

describe('property: no section ever renders without installed rows', () => {
  const ALL: Ecosystem[] = ['npm', 'dotnet-tool', 'pipx', 'uv-tool', 'cargo', 'go-install', 'bun-global'];
  const TC: Record<Ecosystem, ToolReport['toolchain']> = {
    npm: 'node',
    'dotnet-tool': 'dotnet',
    pipx: 'python',
    'uv-tool': 'python',
    cargo: 'rust',
    'go-install': 'go',
    'bun-global': 'bun',
  };
  const GROUPS = ['runtime', 'framework', 'utility'] as const;
  function rng(seed: number) {
    let s = seed >>> 0;
    return () => {
      s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
      return s / 2 ** 32;
    };
  }

  for (let seed = 1; seed <= 40; seed++) {
    it(`seed ${seed}`, async () => {
      const r = rng(seed);
      const tools: ToolReport[] = [];
      const n = Math.floor(r() * 14);
      for (let i = 0; i < n; i++) {
        const eco = ALL[Math.floor(r() * ALL.length)];
        tools.push(
          makeTool({
            id: eco === 'npm' ? `t${i}` : `${eco}:t${i}`,
            name: `tool-${i}`,
            package: eco === 'npm' ? `t${i}` : null,
            bin: `t${i}`,
            group: GROUPS[Math.floor(r() * 3)],
            kind: eco === 'npm' ? 'npm-global' : 'standalone',
            ecosystem: eco,
            toolchain: TC[eco],
            installed: r() < 0.6,
            inCatalog: r() < 0.5,
          }),
        );
      }
      const report = makeReport(tools);
      report.ecosystems = ecosystemsOf(tools).map((e) => ({ ...e, available: r() < 0.7 }));
      const unavailable = new Set(report.ecosystems.filter((e) => !e.available).map((e) => e.id));
      scan.mockResolvedValue(report);

      const { container, unmount } = render(<GlobalTools />);
      await waitFor(() =>
        expect(screen.queryByRole('status', { name: 'Scanning your tools' })).not.toBeInTheDocument(),
      );
      const sections = sectionEls(container);
      let last = Infinity;
      for (const sec of sections) {
        expect(unavailable.has(sec.dataset.ecosystem as Ecosystem)).toBe(false);
        const rows = sec.querySelectorAll('[role="row"]').length;
        expect(rows).toBeGreaterThan(0);
        expect(rows).toBeLessThanOrEqual(last); // descending by count
        last = rows;
        expect(sec).not.toHaveTextContent('Not installed');
      }
      const shown = sections.reduce((a, sec) => a + sec.querySelectorAll('[role="row"]').length, 0);
      expect(shown).toBe(tools.filter((t) => t.installed && !unavailable.has(t.ecosystem)).length);
      unmount();
    });
  }
});
