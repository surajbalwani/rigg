import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ToolchainId } from '../api/toolchains';
import { fixtureToolchains } from '../api/fixtures/toolchains';
import {
  TODAY,
  ctx,
  makeLine,
  makePin,
  makeReport,
  makeVersion,
  ready,
  renderWithToolchains,
} from '../test/toolchains';
import Toolchains from './Toolchains';

afterEach(() => vi.restoreAllMocks());

function Host({ initial = null }: { initial?: ToolchainId | null }) {
  const [id, setId] = useState<ToolchainId | null>(initial);
  return <Toolchains selectedId={id} onSelect={setId} now={TODAY} />;
}

const page = (initial: ToolchainId | null = null, value = ready(fixtureToolchains)) =>
  renderWithToolchains(<Host initial={initial} />, value);

const rail = () => screen.getByRole('navigation', { name: 'Your toolchains' });
const railButtons = () =>
  within(rail())
    .getAllByRole('button')
    .filter((b) => !/Add toolchain/.test(b.textContent ?? ''));
const detail = (name: string) => screen.getByRole('region', { name });

describe('rail', () => {
  it('lists the present toolchains in report order, with management state and active version', () => {
    page();
    const rows = railButtons().map((b) => b.textContent);
    expect(rows).toEqual([
      'Node.jsManaged by rigg24.22.3',
      '.NET SDKDetected · read-only10.0.401',
      'PythonDetected · read-only3.12.10',
      'RustManaged by rustup1.100.0',
    ]);
  });

  it('never lists absent toolchains', () => {
    page();
    for (const n of ['Java', 'Go', 'Bun', 'Deno']) expect(screen.queryByText(n)).not.toBeInTheDocument();
  });

  it('selects the first present toolchain by default and marks it aria-current', () => {
    page();
    const current = railButtons().filter((b) => b.getAttribute('aria-current') === 'true');
    expect(current).toHaveLength(1);
    expect(current[0]).toHaveTextContent('Node.js');
    expect(screen.getByRole('heading', { level: 1, name: 'Node.js' })).toBeInTheDocument();
  });

  it('honours the requested selection', () => {
    page('python');
    expect(screen.getByRole('heading', { level: 1, name: 'Python' })).toBeInTheDocument();
    expect(railButtons()[2]).toHaveAttribute('aria-current', 'true');
  });

  it('falls back to the first present toolchain when the requested one is absent', () => {
    page('java');
    expect(screen.getByRole('heading', { level: 1, name: 'Node.js' })).toBeInTheDocument();
  });

  it('clicking an item shows its details', async () => {
    page();
    await userEvent.setup().click(railButtons()[1]);
    expect(screen.getByRole('heading', { level: 1, name: '.NET SDK' })).toBeInTheDocument();
    expect(railButtons()[1]).toHaveAttribute('aria-current', 'true');
    expect(railButtons()[0]).not.toHaveAttribute('aria-current');
  });

  it('every rail control has an accessible name', () => {
    page();
    for (const b of within(rail()).getAllByRole('button')) expect(b).toHaveAccessibleName();
  });

  describe('keyboard', () => {
    const heading = () => screen.getByRole('heading', { level: 1 }).textContent;

    it('only the selected item is in the tab order (roving tabindex)', () => {
      page();
      expect(railButtons().map((b) => b.tabIndex)).toEqual([0, -1, -1, -1]);
    });

    it('ArrowDown and ArrowUp move focus and selection', async () => {
      const user = userEvent.setup();
      page();
      railButtons()[0].focus();
      await user.keyboard('{ArrowDown}');
      expect(railButtons()[1]).toHaveFocus();
      expect(heading()).toBe('.NET SDK');
      await user.keyboard('{ArrowDown}{ArrowUp}');
      expect(railButtons()[1]).toHaveFocus();
      expect(heading()).toBe('.NET SDK');
    });

    it('wraps around at both ends', async () => {
      const user = userEvent.setup();
      page();
      railButtons()[0].focus();
      await user.keyboard('{ArrowUp}');
      expect(railButtons()[3]).toHaveFocus();
      expect(heading()).toBe('Rust');
      await user.keyboard('{ArrowDown}');
      expect(railButtons()[0]).toHaveFocus();
      expect(heading()).toBe('Node.js');
    });

    it('Home and End jump to the ends; Left and Right also move', async () => {
      const user = userEvent.setup();
      page();
      railButtons()[0].focus();
      await user.keyboard('{End}');
      expect(heading()).toBe('Rust');
      await user.keyboard('{Home}');
      expect(heading()).toBe('Node.js');
      await user.keyboard('{ArrowRight}');
      expect(heading()).toBe('.NET SDK');
      await user.keyboard('{ArrowLeft}');
      expect(heading()).toBe('Node.js');
    });

    it('other keys do nothing', async () => {
      const user = userEvent.setup();
      page();
      railButtons()[0].focus();
      await user.keyboard('a');
      expect(heading()).toBe('Node.js');
      expect(railButtons()[0]).toHaveFocus();
    });

    it('Tab leaves the rail for the Add toolchain button', async () => {
      const user = userEvent.setup();
      page();
      railButtons()[0].focus();
      await user.tab();
      expect(within(rail()).getByRole('button', { name: 'Add toolchain' })).toHaveFocus();
    });
  });
});

describe('Add toolchain', () => {
  it('opens a dialog listing only the absent toolchains', async () => {
    const user = userEvent.setup();
    page();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await user.click(within(rail()).getByRole('button', { name: 'Add toolchain' }));
    const dialog = screen.getByRole('dialog', { name: 'Add a toolchain' });
    expect(
      within(dialog)
        .getAllByRole('listitem')
        .map((li) => li.textContent?.replace(/Install$/, '')),
    ).toEqual(['Java', 'Go', 'Bun', 'Deno']);
  });

  it('closes with Escape and returns focus to the button', async () => {
    const user = userEvent.setup();
    page();
    const add = within(rail()).getByRole('button', { name: 'Add toolchain' });
    await user.click(add);
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(add).toHaveFocus();
  });
});

describe('Node (managed)', () => {
  it('has no read-only banner', () => {
    page('node');
    expect(screen.queryByRole('note')).not.toBeInTheDocument();
  });

  it('header shows the active version and source, with enabled install actions', () => {
    page('node');
    expect(detail('Node.js')).toHaveTextContent(/Active: 24\.22\.3/);
    expect(screen.getByRole('button', { name: 'Install version' })).not.toHaveAttribute('aria-disabled');
    expect(screen.getByRole('button', { name: 'Install latest LTS' })).toBeEnabled();
  });

  it('lists installed versions with default marker, phase pills and source details', () => {
    page('node');
    const rows = within(screen.getByRole('region', { name: 'Installed' })).getAllByRole('listitem');
    expect(rows.map((r) => r.querySelector('span')!.textContent)).toEqual(['24.22.3', '22.23.5', '20.19.5', '26.13.1']);
    expect(within(rows[0]).getByText('active')).toBeInTheDocument();
    expect(within(rows[0]).getByText('Maintenance')).toBeInTheDocument();
    expect(within(rows[2]).getByText('End of life')).toBeInTheDocument();
    expect(within(rows[2]).getByText(/end of life since 30 Apr 2026/)).toBeInTheDocument();
    expect(within(rows[3]).getByText('Active LTS')).toBeInTheDocument();
    expect(
      within(rows[3]).getByText(/Node\.js installer · C:\\Program Files\\nodejs · outside rigg/),
    ).toBeInTheDocument();
    expect(within(rows[1]).queryByText('active')).not.toBeInTheDocument();
  });

  it('row actions: nothing for the default, Set default and Uninstall for rigg installs, an enabled Adopt for outside ones', () => {
    page('node');
    const rows = within(screen.getByRole('region', { name: 'Installed' })).getAllByRole('listitem');
    expect(within(rows[0]).queryByRole('button')).not.toBeInTheDocument();
    expect(within(rows[1]).getByRole('button', { name: 'Uninstall' })).toBeEnabled();
    expect(within(rows[1]).getByRole('button', { name: 'Set default' })).toBeEnabled();
    expect(within(rows[2]).getByRole('button', { name: 'Uninstall' })).toBeInTheDocument();
    const adopt = within(rows[3]).getByRole('button', { name: 'Adopt' });
    expect(adopt).toBeEnabled();
    expect(adopt).not.toHaveAttribute('aria-disabled');
    expect(adopt).not.toHaveAttribute('title');
    expect(within(rows[3]).queryByRole('button', { name: 'Uninstall' })).not.toBeInTheDocument();
  });

  it('Install version opens the install dialog', async () => {
    const user = userEvent.setup();
    page('node');
    await user.click(screen.getByRole('button', { name: 'Install version' }));
    expect(screen.getByRole('dialog', { name: 'Install Node.js' })).toBeInTheDocument();
  });

  it('does not show the kind pill when every version is a runtime', () => {
    page('node');
    expect(within(screen.getByRole('region', { name: 'Installed' })).queryByText('runtime')).not.toBeInTheDocument();
  });

  it('Used by projects lists each pin, flagging the end-of-life one', () => {
    page('node');
    const used = screen.getByRole('region', { name: 'Used by projects' });
    expect(within(used).getByText('.nvmrc → 24 · uses 24.22.3')).toBeInTheDocument();
    expect(within(used).getByText('.node-version → lts/* · uses 24.22.3')).toBeInTheDocument();
    expect(within(used).getByText('.nvmrc → 20.19.5 · uses 20.19.5 · end of life')).toHaveClass('text-update');
  });
});

describe('banners per management state', () => {
  it('detected: a read-only note that rigg does not manage it yet', () => {
    page('dotnet');
    const note = screen.getByRole('note');
    expect(note).toHaveTextContent(/doesn.t manage \.NET SDK yet\. For now/);
    expect(note.textContent).not.toMatch(/\bM[0-9]\b|milestone/i);
    expect(note).toHaveAttribute('data-tone', 'outside');
    expect(screen.queryByRole('button', { name: 'Install version' })).not.toBeInTheDocument();
  });

  it('delegated: names the manager and links updates to it', () => {
    page('rust');
    const note = screen.getByRole('note');
    expect(note).toHaveTextContent('rustup manages Rust');
    expect(note).toHaveTextContent('updates still go through rustup');
    expect(note).toHaveAttribute('data-tone', 'info');
  });

  it('delegated: a disabled "Run rustup update" action', () => {
    page('rust');
    const b = screen.getByRole('button', { name: 'Run rustup update' });
    expect(b).toHaveAttribute('aria-disabled', 'true');
    expect(b).toHaveAttribute('title', expect.stringContaining('rustup update'));
  });

  it('delegated without a named manager still reads sensibly and offers no update action', () => {
    const r = makeReport({ rust: { management: 'delegated', manager: null } });
    page('rust', ready(r));
    expect(screen.getByRole('note')).toHaveTextContent('another tool manages Rust');
    expect(screen.queryByRole('button', { name: /update/ })).not.toBeInTheDocument();
  });
});

describe('.NET and Python details', () => {
  it('.NET shows kind pills, SDK in the header, and "Active support" wording', () => {
    page('dotnet');
    expect(detail('.NET SDK')).toHaveTextContent('Active: SDK 10.0.401 · .NET installer');
    const rows = within(screen.getByRole('region', { name: 'Installed' })).getAllByRole('listitem');
    expect(within(rows[0]).getByText('sdk')).toBeInTheDocument();
    expect(within(rows[1]).getByText('runtime')).toBeInTheDocument();
    expect(within(rows[0]).getByText('Active support')).toBeInTheDocument();
    expect(within(rows[2]).getByText('End of life')).toBeInTheDocument();
    expect(within(rows[2]).getByText(/end of life since 10 Nov 2026/)).toBeInTheDocument();
    expect(within(rows[2]).getByRole('button', { name: 'How to remove' })).toHaveAttribute('aria-disabled', 'true');
    expect(within(rows[0]).queryByRole('button')).not.toBeInTheDocument();
  });

  it('Python uses Bugfix and Security fixes only, and both sources show', () => {
    page('python');
    const rows = within(screen.getByRole('region', { name: 'Installed' })).getAllByRole('listitem');
    expect(within(rows[0]).getByText('Security fixes only')).toBeInTheDocument();
    expect(within(rows[1]).getByText('Bugfix')).toBeInTheDocument();
    expect(within(rows[0]).getByText(/python\.org/)).toBeInTheDocument();
    expect(within(rows[1]).getByText(/^uv · /)).toBeInTheDocument();
  });

  it('Rust shows its toolchain kind and no lifecycle', () => {
    page('rust');
    expect(screen.queryByRole('region', { name: 'Lifecycle' })).not.toBeInTheDocument();
    const row = within(screen.getByRole('region', { name: 'Installed' })).getByRole('listitem');
    expect(within(row).getByText('toolchain')).toBeInTheDocument();
    expect(within(row).queryByText('Unknown')).not.toBeInTheDocument(); // an unknown phase gets no pill
    expect(screen.getByText('No scanned project pins a Rust version.')).toBeInTheDocument();
  });

  it('an empty installed list has a note', () => {
    const r = makeReport({ go: { management: 'detected', active: null, installed: [] } });
    page('go', ready(r));
    expect(screen.getByText('No installed versions were found.')).toBeInTheDocument();
    expect(detail('Go')).toHaveTextContent('No active version in the scanned folder');
  });

  it('a pin that resolves to nothing is flagged as not installed', () => {
    const r = makeReport({ go: { pins: [makePin({ spec: '1.30', file: 'go.mod', resolved: null })] } });
    page('go', ready(r));
    expect(screen.getByText('go.mod → 1.30 · not installed')).toHaveClass('text-update');
  });
});

describe('lifecycle timeline', () => {
  const timeline = () => screen.getByRole('region', { name: 'Lifecycle' });

  it('shows a row per line with its codename and phase wording (Node)', () => {
    page('node');
    const rows = within(timeline())
      .getAllByRole('listitem')
      .filter((li) => li.querySelector('.font-semibold'));
    expect(rows.map((r) => r.querySelector('.font-semibold')!.textContent)).toEqual([
      'Node 26',
      'Node 24',
      'Node 22',
      'Node 20',
    ]);
    const text = rows.map((r) => r.textContent);
    expect(text[0]).toContain('Lithium');
    expect(text[0]).toContain('Active LTS');
    expect(text[1]).toContain('Krypton');
    expect(text[1]).toContain('Maintenance');
    expect(text[3]).toContain('End of life');
  });

  it('uses .NET and Python wording', () => {
    const { unmount } = page('dotnet');
    expect(within(timeline()).getAllByText('Active support').length).toBeGreaterThan(1);
    expect(within(timeline()).getAllByText('Maintenance').length).toBeGreaterThan(0);
    unmount();
    page('python');
    expect(within(timeline()).getAllByText('Bugfix').length).toBeGreaterThan(0);
    expect(within(timeline()).getAllByText('Security fixes only').length).toBeGreaterThan(0);
  });

  it('draws a legend with the phases that appear, plus Installed', () => {
    page('node');
    const legend = within(timeline()).getAllByRole('list')[0];
    expect(
      within(legend)
        .getAllByRole('listitem')
        .map((li) => li.textContent),
    ).toEqual(['Current', 'Active LTS', 'Maintenance', 'Installed']);
  });

  it('draws the year axis for the lines', () => {
    page('node');
    for (const y of ['2023', '2026', '2030']) expect(within(timeline()).getByText(y)).toBeInTheDocument();
  });

  it('marks installed lines with a pin, and not lines with nothing installed', () => {
    page('dotnet');
    expect(within(timeline()).getByRole('img', { name: 'Installed: 10.0.401, 10.0.12' })).toBeInTheDocument();
    expect(within(timeline()).getByRole('img', { name: 'Installed: 8.0.21' })).toBeInTheDocument();
    expect(within(timeline()).getAllByRole('img')).toHaveLength(2); // .NET 9 has nothing installed
  });

  it('puts the Today marker at today on the axis', () => {
    page('node');
    // Axis 2023-01-01 .. 2030-01-01; 2026-11-21 is about 0.5 through it.
    const left = (screen.getByTestId('today-line') as HTMLElement).style.left;
    const m = /calc\(([\d.]+)%/.exec(left);
    const expected = (TODAY - Date.UTC(2023, 0, 1)) / (Date.UTC(2030, 0, 1) - Date.UTC(2023, 0, 1));
    expect(Number(m![1]) / 100).toBeCloseTo(expected, 3);
    expect(screen.getByTestId('today-label')).toHaveTextContent('Today');
    expect(timeline()).toHaveTextContent('Today is 21 Nov 2026.');
  });

  it('defaults "today" to the current time', () => {
    renderWithToolchains(<Toolchains selectedId="node" onSelect={() => {}} />, ready(fixtureToolchains));
    expect(screen.getByTestId('today-line')).toBeInTheDocument();
  });

  it('has no timeline for a toolchain without lines', () => {
    const r = makeReport({ go: { lines: [] } });
    page('go', ready(r));
    expect(screen.queryByRole('region', { name: 'Lifecycle' })).not.toBeInTheDocument();
  });

  it('renders open-ended phases and lines without a codename', () => {
    const r = makeReport({
      go: {
        lines: [
          makeLine({ id: '1.25', label: 'Go 1.25', phases: [{ phase: 'active', from: '2025-08-01', to: null }] }),
        ],
        installed: [makeVersion({ version: '1.25.3' })],
      },
    });
    page('go', ready(r));
    expect(within(timeline()).getByText('Go 1.25')).toBeInTheDocument();
    expect(within(timeline()).getAllByText('Active').length).toBeGreaterThan(0);
  });
});

describe('states', () => {
  it('shows a loading skeleton', () => {
    page(null, ctx({ status: 'loading' }));
    expect(screen.getByRole('status', { name: 'Scanning your toolchains' })).toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: 'Your toolchains' })).not.toBeInTheDocument();
  });

  it('shows the error with Retry', async () => {
    const rescan = vi.fn();
    page(null, ctx({ status: 'error', message: 'detector crashed' }, { rescan }));
    expect(screen.getByRole('alert')).toHaveTextContent('detector crashed');
    await userEvent.setup().click(screen.getByRole('button', { name: 'Retry' }));
    expect(rescan).toHaveBeenCalledTimes(1);
  });

  it('shows the empty state with an Add that opens the dialog, and a Rescan', async () => {
    const rescan = vi.fn();
    const user = userEvent.setup();
    page(null, ready(makeReport(), { rescan }));
    expect(screen.getByRole('heading', { name: 'No toolchains found yet' })).toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: 'Your toolchains' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Rescan' }));
    expect(rescan).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '+ Add toolchain' }));
    expect(within(screen.getByRole('dialog')).getAllByRole('listitem')).toHaveLength(8);
  });

  it('without the scan context at all it is the loading state', () => {
    render(<Toolchains selectedId={null} onSelect={() => {}} />);
    expect(screen.getByRole('status', { name: 'Scanning your toolchains' })).toBeInTheDocument();
  });
});
