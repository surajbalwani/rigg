import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { ToolchainId } from '../api/toolchains';
import ToolchainLogo, { TOOLCHAIN_LOGO, ToolchainGlyph } from './ToolchainLogo';
import { LOGOS } from './logos';

const IDS: ToolchainId[] = ['node', 'dotnet', 'python', 'java', 'go', 'rust', 'bun', 'deno'];
const tile = (c: HTMLElement) => c.firstElementChild as HTMLElement;
const glyph = (c: HTMLElement) => c.querySelector('path') as SVGPathElement;

describe('toolchain logos', () => {
  it('has a Simple Icons logo for every toolchain id', () => {
    for (const id of IDS) {
      const logo = LOGOS[TOOLCHAIN_LOGO[id]];
      expect(logo, id).toBeDefined();
      expect(logo.d.length).toBeGreaterThan(20);
      expect(logo.color).toMatch(/^#[0-9A-Fa-f]{6}$/);
    }
  });

  it.each(IDS)('%s tile draws its own glyph, decorative', (id) => {
    const { container } = render(<ToolchainLogo id={id} />);
    expect(tile(container)).toHaveAttribute('aria-hidden', 'true');
    expect(glyph(container)).toHaveAttribute('d', LOGOS[TOOLCHAIN_LOGO[id]].d);
    expect(glyph(container)).toHaveAttribute('fill', LOGOS[TOOLCHAIN_LOGO[id]].color);
  });

  it('a coloured brand gets a tinted gradient tile', () => {
    const { container } = render(<ToolchainLogo id="go" />);
    expect(tile(container).style.background).toContain('radial-gradient');
    expect(tile(container).style.border).toContain('rgba(0, 173, 216');
  });

  it('a neutral brand gets the plain tile', () => {
    const { container } = render(<ToolchainLogo id="rust" />);
    expect(tile(container).style.background).not.toContain('gradient');
  });

  it('sizes the tile and the glyph', () => {
    const { container } = render(<ToolchainLogo id="node" size={52} />);
    expect(tile(container).style.width).toBe('52px');
    expect(container.querySelector('svg')).toHaveAttribute('width', String(Math.round(52 * 0.55)));
  });

  it('the glyph alone is decorative and sizeable', () => {
    const { container } = render(<ToolchainGlyph id="python" size={12} />);
    const svg = container.querySelector('svg')!;
    expect(svg).toHaveAttribute('aria-hidden', 'true');
    expect(svg).toHaveAttribute('width', '12');
    expect(glyph(container)).toHaveAttribute('d', LOGOS.python.d);
  });
});
