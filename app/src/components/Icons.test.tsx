import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import {
  CloseIcon,
  DoctorIcon,
  HomeIcon,
  LogoMark,
  MaximizeIcon,
  MinimizeIcon,
  ProjectsIcon,
  SettingsIcon,
  ToolsIcon,
  VersionsIcon,
} from './Icons';

describe('Icons', () => {
  it.each([
    ['HomeIcon', HomeIcon],
    ['VersionsIcon', VersionsIcon],
    ['ToolsIcon', ToolsIcon],
    ['ProjectsIcon', ProjectsIcon],
    ['DoctorIcon', DoctorIcon],
    ['SettingsIcon', SettingsIcon],
    ['MinimizeIcon', MinimizeIcon],
    ['MaximizeIcon', MaximizeIcon],
    ['CloseIcon', CloseIcon],
  ])('%s renders a decorative svg', (_name, Icon) => {
    const { container } = render(<Icon />);
    const svg = container.querySelector('svg');
    expect(svg).not.toBeNull();
    expect(svg).toHaveAttribute('aria-hidden', 'true');
  });

  it('LogoMark renders at the requested size', () => {
    const { container } = render(<LogoMark size={32} />);
    expect(container.querySelector('svg')).toHaveAttribute('width', '32');
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
  });

  it('LogoMark defaults to 18px', () => {
    const { container } = render(<LogoMark />);
    expect(container.querySelector('svg')).toHaveAttribute('width', '18');
  });
});
