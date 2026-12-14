import { LOGOS } from './logos';

// Catalog id -> key in LOGOS. Ids not listed here (deno, netlify, tsx, ncu, serve,
// http-server) get the terminal-prompt fallback, as do extra globals.
const LOGO_OF: Record<string, string> = {
  node: 'nodedotjs',
  npm: 'npm',
  npx: 'npm',
  corepack: 'npm',
  pnpm: 'pnpm',
  yarn: 'yarn',
  bun: 'bun',
  'angular-cli': 'angular',
  'nest-cli': 'nestjs',
  vercel: 'vercel',
  firebase: 'firebase',
  nx: 'nx',
  typescript: 'typescript',
  nodemon: 'nodemon',
  pm2: 'pm2',
};

function rgb(hex: string): string {
  const n = parseInt(hex.replace('#', ''), 16);
  return `${(n >> 16) & 255},${(n >> 8) & 255},${n & 255}`;
}

export default function ToolLogo({
  id,
  inCatalog = true,
  size = 40,
}: {
  id: string;
  inCatalog?: boolean;
  size?: number;
}) {
  const logo = inCatalog && LOGO_OF[id] ? LOGOS[LOGO_OF[id]] : undefined;
  let background = '#161C1A';
  let border = '#262F2C';
  if (logo && !logo.neutral) {
    const c = rgb(logo.color);
    background = `radial-gradient(120% 120% at 30% 20%, rgba(${c},.20), rgba(${c},.06))`;
    border = `rgba(${c},.28)`;
  }
  const inner = Math.round(size * 0.55);
  return (
    <div
      aria-hidden="true"
      className="grid shrink-0 place-items-center"
      style={{
        width: size,
        height: size,
        borderRadius: Math.round(size * 0.275),
        background,
        border: `1px solid ${border}`,
      }}
    >
      {logo ? (
        <svg width={inner} height={inner} viewBox="0 0 24 24">
          <path d={logo.d} fill={logo.color} />
        </svg>
      ) : (
        <svg width={Math.round(size * 0.5)} height={Math.round(size * 0.5)} viewBox="0 0 24 24">
          <path
            d="m5 8 4 4-4 4M12 16h7"
            fill="none"
            stroke="#A9B5B0"
            strokeWidth="1.8"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      )}
    </div>
  );
}
