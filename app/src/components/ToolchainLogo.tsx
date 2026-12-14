import type { ToolchainId } from '../api/toolchains';
import { LOGOS } from './logos';

// Toolchain id -> key in LOGOS (Simple Icons).
export const TOOLCHAIN_LOGO: Record<ToolchainId, string> = {
  node: 'nodedotjs',
  dotnet: 'dotnet',
  python: 'python',
  java: 'openjdk',
  go: 'go',
  rust: 'rust',
  bun: 'bun',
  deno: 'deno',
};

function rgb(hex: string): string {
  const n = parseInt(hex.replace('#', ''), 16);
  return `${(n >> 16) & 255},${(n >> 8) & 255},${n & 255}`;
}

/** The bare brand glyph, for small inline uses (sidebar, project chips). Decorative. */
export function ToolchainGlyph({ id, size = 14 }: { id: ToolchainId; size?: number }) {
  const logo = LOGOS[TOOLCHAIN_LOGO[id]];
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true" className="shrink-0">
      <path d={logo.d} fill={logo.color} />
    </svg>
  );
}

/** The brand glyph on a tinted tile. Decorative: the toolchain's name always sits next to it. */
export default function ToolchainLogo({ id, size = 40 }: { id: ToolchainId; size?: number }) {
  const logo = LOGOS[TOOLCHAIN_LOGO[id]];
  let background = '#161C1A';
  let border = '#262F2C';
  if (!logo.neutral) {
    const c = rgb(logo.color);
    background = `radial-gradient(120% 120% at 30% 20%, rgba(${c},.22), rgba(${c},.06))`;
    border = `rgba(${c},.3)`;
  }
  return (
    <div
      aria-hidden="true"
      className="grid shrink-0 place-items-center"
      style={{
        width: size,
        height: size,
        borderRadius: Math.round(size * 0.28),
        background,
        border: `1px solid ${border}`,
      }}
    >
      <svg width={Math.round(size * 0.55)} height={Math.round(size * 0.55)} viewBox="0 0 24 24">
        <path d={logo.d} fill={logo.color} />
      </svg>
    </div>
  );
}
