import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { fixtureToolchains } from '../api/fixtures/toolchains';
import { makeReport } from '../test/toolchains';
import AddToolchainDialog from './AddToolchainDialog';

const report = makeReport({ node: { management: 'managed' }, rust: { management: 'delegated' } });

describe('AddToolchainDialog', () => {
  it('is a modal dialog with an accessible name', () => {
    render(<AddToolchainDialog toolchains={report.toolchains} onClose={() => {}} />);
    const dialog = screen.getByRole('dialog', { name: 'Add a toolchain' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
  });

  it('lists only the absent toolchains', () => {
    render(<AddToolchainDialog toolchains={report.toolchains} onClose={() => {}} />);
    const items = within(screen.getByRole('dialog')).getAllByRole('listitem');
    expect(items.map((li) => li.textContent?.replace(/Install$/, ''))).toEqual([
      '.NET SDK',
      'Python',
      'Java',
      'Go',
      'Bun',
      'Deno',
    ]);
    expect(screen.queryByText('Node.js')).not.toBeInTheDocument();
    expect(screen.queryByText('Rust')).not.toBeInTheDocument();
  });

  it('for the fixture lists Java, Go, Bun and Deno', () => {
    render(<AddToolchainDialog toolchains={fixtureToolchains.toolchains} onClose={() => {}} />);
    expect(within(screen.getByRole('dialog')).getAllByRole('listitem')).toHaveLength(4);
    for (const n of ['Java', 'Go', 'Bun', 'Deno']) expect(screen.getByText(n)).toBeInTheDocument();
  });

  it('Install buttons are disabled with an honest, milestone-free tooltip, and do nothing', async () => {
    const onClose = vi.fn();
    render(<AddToolchainDialog toolchains={report.toolchains} onClose={onClose} />);
    const buttons = screen.getAllByRole('button', { name: /^Install / });
    expect(buttons).toHaveLength(6);
    for (const b of buttons) {
      expect(b).toHaveAttribute('aria-disabled', 'true');
      expect(b).toHaveAttribute(
        'title',
        expect.stringMatching(/^rigg can.t install .+ yet\. Node\.js is the first toolchain it manages\.$/),
      );
      expect(b).toHaveAccessibleName(expect.stringContaining("rigg can't install"));
      expect(b.getAttribute('title')).not.toMatch(/milestone|\bM[0-9]\b/i);
    }
    await userEvent.setup().click(buttons[0]);
    expect(onClose).not.toHaveBeenCalled();
  });

  it('says so when there is nothing to add', () => {
    const all = makeReport({
      node: {},
      dotnet: {},
      python: {},
      java: {},
      go: {},
      rust: {},
      bun: {},
      deno: {},
    });
    render(<AddToolchainDialog toolchains={all.toolchains} onClose={() => {}} />);
    expect(screen.getByText(/already shows every toolchain/)).toBeInTheDocument();
    expect(screen.queryByRole('listitem')).not.toBeInTheDocument();
  });

  describe('focus and closing', () => {
    it('moves focus into the dialog, onto Close', () => {
      render(<AddToolchainDialog toolchains={report.toolchains} onClose={() => {}} />);
      expect(screen.getByRole('button', { name: 'Close' })).toHaveFocus();
    });

    it('Escape closes', async () => {
      const onClose = vi.fn();
      render(<AddToolchainDialog toolchains={report.toolchains} onClose={onClose} />);
      await userEvent.setup().keyboard('{Escape}');
      expect(onClose).toHaveBeenCalledTimes(1);
    });

    it('the Close button closes', async () => {
      const onClose = vi.fn();
      render(<AddToolchainDialog toolchains={report.toolchains} onClose={onClose} />);
      await userEvent.setup().click(screen.getByRole('button', { name: 'Close' }));
      expect(onClose).toHaveBeenCalledTimes(1);
    });

    it('clicking the backdrop closes', async () => {
      const onClose = vi.fn();
      render(<AddToolchainDialog toolchains={report.toolchains} onClose={onClose} />);
      await userEvent.setup().click(screen.getByTestId('dialog-backdrop'));
      expect(onClose).toHaveBeenCalledTimes(1);
    });

    it('Tab wraps from the last control to the first, Shift+Tab the other way', async () => {
      const user = userEvent.setup();
      render(<AddToolchainDialog toolchains={report.toolchains} onClose={() => {}} />);
      const close = screen.getByRole('button', { name: 'Close' });
      const installs = screen.getAllByRole('button', { name: /^Install / });
      installs[installs.length - 1].focus();
      await user.tab();
      expect(close).toHaveFocus();
      await user.tab({ shift: true });
      expect(installs[installs.length - 1]).toHaveFocus();
    });

    it('Tab moves forward normally in the middle', async () => {
      const user = userEvent.setup();
      render(<AddToolchainDialog toolchains={report.toolchains} onClose={() => {}} />);
      await user.tab();
      expect(screen.getAllByRole('button', { name: /^Install / })[0]).toHaveFocus();
    });

    it('pulls focus back in if it escaped the dialog', async () => {
      const user = userEvent.setup();
      render(
        <>
          <button>outside</button>
          <AddToolchainDialog toolchains={report.toolchains} onClose={() => {}} />
        </>,
      );
      screen.getByRole('button', { name: 'outside' }).focus();
      await user.tab();
      expect(screen.getByRole('button', { name: 'Close' })).toHaveFocus();
    });

    it('returns focus to the opener when it closes', async () => {
      function Host() {
        const [open, setOpen] = useState(false);
        return (
          <>
            <button onClick={() => setOpen(true)}>open</button>
            {open && <AddToolchainDialog toolchains={report.toolchains} onClose={() => setOpen(false)} />}
          </>
        );
      }
      const user = userEvent.setup();
      render(<Host />);
      const opener = screen.getByRole('button', { name: 'open' });
      await user.click(opener);
      expect(screen.getByRole('dialog')).toBeInTheDocument();
      await user.keyboard('{Escape}');
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(opener).toHaveFocus();
    });

    it('ignores other keys', async () => {
      const onClose = vi.fn();
      render(<AddToolchainDialog toolchains={report.toolchains} onClose={onClose} />);
      await userEvent.setup().keyboard('a');
      expect(onClose).not.toHaveBeenCalled();
    });
  });
});
