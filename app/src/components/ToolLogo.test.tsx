import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import ToolLogo from './ToolLogo';
import { LOGOS } from './logos';

// The logo is decorative (aria-hidden), so it is inspected through the DOM rather than roles.
const tile = (c: HTMLElement) => c.firstElementChild as HTMLElement;
const glyph = (c: HTMLElement) => c.querySelector('path') as SVGPathElement;

const BRANDED: [string, string][] = [
  ['node', 'nodedotjs'],
  ['npm', 'npm'],
  ['npx', 'npm'],
  ['corepack', 'npm'],
  ['pnpm', 'pnpm'],
  ['yarn', 'yarn'],
  ['angular-cli', 'angular'],
  ['nest-cli', 'nestjs'],
  ['firebase', 'firebase'],
  ['typescript', 'typescript'],
  ['nodemon', 'nodemon'],
  ['pm2', 'pm2'],
];

const NEUTRAL: [string, string][] = [
  ['vercel', 'vercel'],
  ['nx', 'nx'],
  ['bun', 'bun'],
];

const FALLBACK = ['deno', 'netlify', 'tsx', 'ncu', 'serve', 'http-server', 'something-unknown'];

describe('ToolLogo', () => {
  it('is hidden from assistive tech (decorative)', () => {
    const { container } = render(<ToolLogo id="node" />);
    expect(tile(container)).toHaveAttribute('aria-hidden', 'true');
  });

  it.each(BRANDED)('%s renders the %s path in its brand color with a tinted tile', (id, key) => {
    const { container } = render(<ToolLogo id={id} />);
    expect(LOGOS[key]).toBeDefined();
    expect(LOGOS[key].neutral).toBe(false);
    expect(glyph(container)).toHaveAttribute('d', LOGOS[key].d);
    expect(glyph(container)).toHaveAttribute('fill', LOGOS[key].color);
    expect(tile(container).style.background).toContain('radial-gradient');
    expect(tile(container).style.border).toContain('rgba(');
  });

  it.each(NEUTRAL)('%s renders its path on a neutral tile (no brand tint)', (id, key) => {
    const { container } = render(<ToolLogo id={id} />);
    expect(LOGOS[key].neutral).toBe(true);
    expect(glyph(container)).toHaveAttribute('d', LOGOS[key].d);
    expect(tile(container).style.background).not.toContain('radial-gradient');
    expect(tile(container).style.background).toBe('rgb(22, 28, 26)');
  });

  it.each(FALLBACK)('%s falls back to the terminal prompt icon', (id) => {
    const { container } = render(<ToolLogo id={id} />);
    const d = glyph(container).getAttribute('d');
    expect(d).toBe('m5 8 4 4-4 4M12 16h7');
    expect(glyph(container)).toHaveAttribute('fill', 'none');
    expect(tile(container).style.background).toBe('rgb(22, 28, 26)');
  });

  it('extra globals (inCatalog false) use the fallback even if the id matches a catalog logo', () => {
    const { container } = render(<ToolLogo id="node" inCatalog={false} />);
    expect(glyph(container)).toHaveAttribute('d', 'm5 8 4 4-4 4M12 16h7');
  });

  it('scales with size', () => {
    const { container } = render(<ToolLogo id="node" size={80} />);
    expect(tile(container).style.width).toBe('80px');
    expect(tile(container).style.height).toBe('80px');
    expect(container.querySelector('svg')).toHaveAttribute('width', '44');
  });

  it('defaults to 40px', () => {
    const { container } = render(<ToolLogo id="node" />);
    expect(tile(container).style.width).toBe('40px');
  });

  it('every mapped logo key exists in LOGOS', () => {
    for (const [, key] of [...BRANDED, ...NEUTRAL]) expect(LOGOS[key]).toBeDefined();
  });
});
