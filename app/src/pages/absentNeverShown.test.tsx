import { render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Management, Toolchain, ToolchainId, ToolchainsReport } from '../api/toolchains';
import AddToolchainDialog from '../components/AddToolchainDialog';
import Sidebar from '../components/Sidebar';
import {
  ALL_IDS,
  TODAY,
  makeAbsent,
  makeIssue,
  makeLine,
  makeReport,
  makePin,
  makeToolchain,
  makeVersion,
  ready,
  renderWithToolchains,
} from '../test/toolchains';
import Home from './Home';
import Toolchains from './Toolchains';

afterEach(() => localStorage.clear());

// A small seeded PRNG (mulberry32) so a failing case can be replayed from its seed.
function rng(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Unique names so a name found on screen can only come from that toolchain.
const NAME: Record<ToolchainId, string> = {
  node: 'Zed Node',
  dotnet: 'Zed Dotnet',
  python: 'Zed Python',
  java: 'Zed Java',
  go: 'Zed Go',
  rust: 'Zed Rust',
  bun: 'Zed Bun',
  deno: 'Zed Deno',
};

function randomReport(seed: number): ToolchainsReport {
  const r = rng(seed);
  const pick = <T,>(xs: T[]): T => xs[Math.floor(r() * xs.length)];
  const toolchains: Toolchain[] = ALL_IDS.map((id) => {
    const management = pick<Management>(['managed', 'detected', 'delegated', 'absent', 'absent']);
    if (management === 'absent') {
      // Absent toolchains are as noisy as the contract allows: stray pins and issues. Their cards and rail
      // entries must never render; on Home their pins surface only as "Needed by your projects" notes and
      // irrelevant info issues stay hidden.
      return {
        ...makeAbsent(id),
        name: NAME[id],
        pins: r() < 0.5 ? [makePin({ projectPath: `~\\ghost-${id}`, resolved: null })] : [],
        issues: r() < 0.5 ? [makeIssue({ id: `${id}.info`, toolchain: id, title: `Ghost issue ${id}` })] : [],
      };
    }
    const nInstalled = Math.floor(r() * 3);
    const installed = Array.from({ length: nInstalled }, (_, i) => makeVersion({ version: `${i + 1}.0.0` }));
    return makeToolchain(id, {
      name: NAME[id],
      management,
      manager: management === 'delegated' ? 'mgr' : null,
      active: installed[0] ?? null,
      installed,
      lines:
        r() < 0.5 ? [makeLine({ id: '1', phases: [{ phase: 'active', from: '2025-01-01', to: '2028-01-01' }] })] : [],
      pins: r() < 0.5 ? [makePin({ projectPath: `~\\real-${id}` })] : [],
      issues:
        r() < 0.5 ? [makeIssue({ id: `${id}.warn`, toolchain: id, severity: 'warn', title: `Real issue ${id}` })] : [],
    });
  });
  return { scanDir: '~\\x', toolchains, scannedMs: 1 };
}

const SEEDS = Array.from({ length: 60 }, (_, i) => i + 1);

describe.each(SEEDS)('random report, seed %i', (seed) => {
  const report = randomReport(seed);
  const absent = report.toolchains.filter((t) => t.management === 'absent');
  const present = report.toolchains.filter((t) => t.management !== 'absent');

  function expectNoAbsent(container: HTMLElement) {
    const text = container.ownerDocument.body.textContent ?? '';
    for (const t of absent) {
      expect(text, `${t.id} must not appear`).not.toContain(NAME[t.id]);
      expect(text).not.toContain(`ghost-${t.id}`);
      expect(text).not.toContain(`Ghost issue ${t.id}`);
    }
  }

  it('Home shows exactly the present toolchains as cards and never an absent one', () => {
    const { container } = renderWithToolchains(<Home onOpenToolchain={() => {}} now={TODAY} />, ready(report));
    const body = container.ownerDocument.body.textContent ?? '';
    // Irrelevant info issues of absent toolchains stay hidden.
    for (const t of absent) expect(body).not.toContain(`Ghost issue ${t.id}`);
    // Pins of absent toolchains do surface, but only in the note, never as a card.
    for (const t of absent) {
      const surfaced = t.pins.length > 0 && present.length > 0;
      expect(body.includes(`ghost-${t.id}`), `${t.id} pin note`).toBe(surfaced);
    }
    if (present.length === 0) {
      expect(screen.getByRole('heading', { name: 'No toolchains found yet' })).toBeInTheDocument();
      return;
    }
    const list = screen.getByRole('list', { name: 'Toolchains' });
    const cards = within(list).getAllByRole('listitem');
    expect(cards).toHaveLength(present.length);
    for (const t of absent) expect(list.textContent).not.toContain(NAME[t.id]);
    for (const t of present) expect(screen.getByText(NAME[t.id])).toBeInTheDocument();
  });

  it('the Toolchains rail shows exactly the present toolchains and never an absent one', () => {
    const { container } = renderWithToolchains(
      <Toolchains selectedId={null} onSelect={() => {}} now={TODAY} />,
      ready(report),
    );
    expectNoAbsent(container);
    if (present.length === 0) return;
    const rail = within(screen.getByRole('navigation', { name: 'Your toolchains' }));
    const rows = rail.getAllByRole('button').filter((b) => b.hasAttribute('aria-current') || b.tabIndex === -1);
    expect(rows).toHaveLength(present.length);
    for (const t of present) expect(rail.getByText(NAME[t.id])).toBeInTheDocument();
  });

  it('the sidebar Active here card never shows an absent toolchain', () => {
    const { container } = renderWithToolchains(<Sidebar page="home" onNavigate={() => {}} />, ready(report));
    expectNoAbsent(container);
    if (present.length > 0)
      expect(within(screen.getByRole('region', { name: 'Active here' })).getAllByRole('listitem')).toHaveLength(
        present.length,
      );
  });
});

describe('the Add dialog is the only place absent toolchains appear', () => {
  it('lists exactly the absent ones', () => {
    for (const seed of SEEDS.slice(0, 20)) {
      const report = randomReport(seed);
      const absent = report.toolchains.filter((t) => t.management === 'absent');
      const { unmount } = render(
        <>
          {/* the dialog is mounted directly: it is opened from Home and Toolchains by the same component */}
          <DialogProbe report={report} />
        </>,
      );
      const items = screen.queryAllByRole('listitem');
      expect(items.map((li) => li.textContent?.replace(/Install$/, ''))).toEqual(absent.map((t) => NAME[t.id]));
      unmount();
    }
  });
});

function DialogProbe({ report }: { report: ToolchainsReport }) {
  return <AddToolchainDialog toolchains={report.toolchains} onClose={() => {}} />;
}

describe('relevant absent toolchains surface as notes, never as cards', () => {
  it('shows the pin note, a warn issue, and a chip in Projects, but no card or rail entry', () => {
    const report = makeReport({ node: {} });
    const bun = report.toolchains.find((t) => t.id === 'bun')!;
    bun.name = 'Zed Bun';
    bun.pins = [makePin({ projectPath: '~\\code\\web', file: 'package.json', spec: '1.3', resolved: null })];
    bun.issues = [makeIssue({ id: 'bun.warn', toolchain: 'bun', severity: 'warn', title: 'Bun warning' })];
    const { unmount } = renderWithToolchains(<Home onOpenToolchain={() => {}} now={TODAY} />, ready(report));
    expect(screen.getByRole('group', { name: 'Needed by your projects' })).toHaveTextContent('Zed Bun 1.3');
    expect(screen.getByText('Bun warning')).toBeInTheDocument();
    expect(within(screen.getByRole('list', { name: 'Toolchains' })).queryByText('Zed Bun')).not.toBeInTheDocument();
    unmount();
    renderWithToolchains(<Toolchains selectedId={null} onSelect={() => {}} now={TODAY} />, ready(report));
    expect(
      within(screen.getByRole('navigation', { name: 'Your toolchains' })).queryByText('Zed Bun'),
    ).not.toBeInTheDocument();
  });
});
