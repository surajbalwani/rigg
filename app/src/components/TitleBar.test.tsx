import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { resetTauriMocks, setTauri, windowHandle } from '../test/tauri';
import TitleBar from './TitleBar';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);
vi.mock('@tauri-apps/api/window', async () => (await import('../test/tauri')).windowMock);

beforeEach(resetTauriMocks);

describe('TitleBar', () => {
  it('shows the app name and three window buttons with accessible names', () => {
    render(<TitleBar />);
    expect(screen.getByText('rigg')).toBeInTheDocument();
    const buttons = screen.getAllByRole('button');
    expect(buttons.map((b) => b.getAttribute('aria-label'))).toEqual(['Minimize', 'Maximize', 'Close']);
    for (const b of buttons) expect(b).toHaveAccessibleName();
  });

  it('is a drag region', () => {
    render(<TitleBar />);
    expect(screen.getByRole('banner')).toHaveAttribute('data-tauri-drag-region');
  });

  describe('inside Tauri', () => {
    beforeEach(() => setTauri(true));

    it('Minimize calls window.minimize only', async () => {
      render(<TitleBar />);
      await userEvent.click(screen.getByRole('button', { name: 'Minimize' }));
      expect(windowHandle.minimize).toHaveBeenCalledTimes(1);
      expect(windowHandle.toggleMaximize).not.toHaveBeenCalled();
      expect(windowHandle.close).not.toHaveBeenCalled();
    });

    it('Maximize calls window.toggleMaximize only', async () => {
      render(<TitleBar />);
      await userEvent.click(screen.getByRole('button', { name: 'Maximize' }));
      expect(windowHandle.toggleMaximize).toHaveBeenCalledTimes(1);
      expect(windowHandle.minimize).not.toHaveBeenCalled();
      expect(windowHandle.close).not.toHaveBeenCalled();
    });

    it('Close calls window.close only', async () => {
      render(<TitleBar />);
      await userEvent.click(screen.getByRole('button', { name: 'Close' }));
      expect(windowHandle.close).toHaveBeenCalledTimes(1);
      expect(windowHandle.minimize).not.toHaveBeenCalled();
      expect(windowHandle.toggleMaximize).not.toHaveBeenCalled();
    });
  });

  describe('in a browser', () => {
    it.each(['Minimize', 'Maximize', 'Close'])('%s does nothing and does not throw', async (name) => {
      render(<TitleBar />);
      await userEvent.click(screen.getByRole('button', { name }));
      expect(windowHandle.minimize).not.toHaveBeenCalled();
      expect(windowHandle.toggleMaximize).not.toHaveBeenCalled();
      expect(windowHandle.close).not.toHaveBeenCalled();
    });
  });
});
