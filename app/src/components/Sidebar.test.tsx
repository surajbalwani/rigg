import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { fixtureToolchains } from '../api/fixtures/toolchains';
import { ctx, makeReport, makeVersion, ready, renderWithToolchains } from '../test/toolchains';
import Sidebar from './Sidebar';
import { NAV } from './nav';

describe('Sidebar navigation', () => {
  it('renders every nav item as a button inside the Primary nav, in order', () => {
    render(<Sidebar page="home" onNavigate={() => {}} />);
    const nav = screen.getByRole('navigation', { name: 'Primary' });
    const labels = within(nav)
      .getAllByRole('button')
      .map((b) => b.textContent);
    expect(labels).toEqual(NAV.map((n) => n.label));
    expect(labels).toEqual(['Home', 'Toolchains', 'Global tools', 'Projects', 'Doctor', 'Settings']);
  });

  it.each(NAV.map((n) => n.id))('sets aria-current="page" only on the active item (%s)', (id) => {
    render(<Sidebar page={id} onNavigate={() => {}} />);
    const current = screen.getAllByRole('button').filter((b) => b.getAttribute('aria-current') === 'page');
    expect(current).toHaveLength(1);
    expect(current[0]).toHaveTextContent(NAV.find((n) => n.id === id)!.label);
  });

  it.each(NAV)('clicking "$label" calls onNavigate("$id")', async ({ id, label }) => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    render(<Sidebar page="home" onNavigate={onNavigate} />);
    await user.click(screen.getByRole('button', { name: label }));
    expect(onNavigate).toHaveBeenCalledTimes(1);
    expect(onNavigate).toHaveBeenCalledWith(id);
  });

  it('is operable by keyboard', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    render(<Sidebar page="home" onNavigate={onNavigate} />);
    await user.tab();
    await user.tab();
    await user.keyboard('{Enter}');
    expect(onNavigate).toHaveBeenCalledWith('toolchains');
  });

  it('every button has an accessible name', () => {
    render(<Sidebar page="home" onNavigate={() => {}} />);
    for (const b of screen.getAllByRole('button')) expect(b).toHaveAccessibleName();
  });

  it('no longer says "Versions"', () => {
    render(<Sidebar page="home" onNavigate={() => {}} />);
    expect(screen.queryByRole('button', { name: 'Versions' })).not.toBeInTheDocument();
  });
});

describe('Active here card', () => {
  const card = () => screen.getByRole('region', { name: 'Active here' });

  it('replaces the old Active runtime card', () => {
    renderWithToolchains(<Sidebar page="home" onNavigate={() => {}} />, ready(fixtureToolchains));
    expect(screen.getByRole('heading', { name: 'Active here' })).toBeInTheDocument();
    expect(screen.queryByText('Active runtime')).not.toBeInTheDocument();
  });

  it('lists the active version of every present toolchain, in report order', () => {
    renderWithToolchains(<Sidebar page="home" onNavigate={() => {}} />, ready(fixtureToolchains));
    const rows = within(card())
      .getAllByRole('listitem')
      .map((li) => li.textContent);
    expect(rows).toEqual(['Node.js24.22.3', '.NET SDK10.0.401', 'Python3.12.10', 'Rust1.100.0']);
  });

  it('never lists an absent toolchain', () => {
    renderWithToolchains(<Sidebar page="home" onNavigate={() => {}} />, ready(fixtureToolchains));
    for (const n of ['Java', 'Go', 'Bun', 'Deno']) expect(within(card()).queryByText(n)).not.toBeInTheDocument();
  });

  it('shows the scanned folder', () => {
    renderWithToolchains(<Sidebar page="home" onNavigate={() => {}} />, ready(fixtureToolchains));
    expect(within(card()).getByText('~\\code\\api')).toBeInTheDocument();
  });

  it('shows "none" for a present toolchain with no active version', () => {
    const r = makeReport({ go: { management: 'detected', active: null, installed: [makeVersion()] } });
    renderWithToolchains(<Sidebar page="home" onNavigate={() => {}} />, ready(r));
    expect(within(card()).getByText('none')).toBeInTheDocument();
  });

  it('says so when no toolchain is present', () => {
    renderWithToolchains(<Sidebar page="home" onNavigate={() => {}} />, ready(makeReport()));
    expect(within(card()).getByText('No toolchains found yet.')).toBeInTheDocument();
    expect(within(card()).queryByRole('list')).not.toBeInTheDocument();
  });

  it('shows placeholders while loading (no provider)', () => {
    render(<Sidebar page="home" onNavigate={() => {}} />);
    expect(within(card()).queryByRole('list')).not.toBeInTheDocument();
    expect(within(card()).queryByText(/found yet|Couldn/)).not.toBeInTheDocument();
  });

  it('says so when the scan failed', () => {
    renderWithToolchains(<Sidebar page="home" onNavigate={() => {}} />, ctx({ status: 'error', message: 'x' }));
    expect(within(card()).getByText(/Couldn.t scan/)).toBeInTheDocument();
  });
});

describe('Dev options item', () => {
  const item = () => screen.queryByRole('button', { name: 'Dev options' });

  it('is not there unless developer mode asks for it', () => {
    render(<Sidebar page="home" onNavigate={() => {}} />);
    expect(item()).not.toBeInTheDocument();
  });

  it('comes after the pages and opens Dev options', async () => {
    const user = userEvent.setup();
    const onOpen = vi.fn();
    render(<Sidebar page="dev" onNavigate={() => {}} devOptions={{ onOpen }} />);
    const buttons = within(screen.getByRole('navigation', { name: 'Primary' })).getAllByRole('button');
    expect(buttons.at(-1)).toHaveTextContent('Dev options');
    expect(item()).toHaveAttribute('aria-current', 'page');
    await user.click(item()!);
    expect(onOpen).toHaveBeenCalledTimes(1);
  });
});
