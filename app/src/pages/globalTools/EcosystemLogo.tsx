import type { Ecosystem } from '../../api/globalTools';
import { LOGOS } from '../../components/logos';
import { ToolchainGlyph } from '../../components/ToolchainLogo';
import { ECOSYSTEM } from './model';

/** Brand glyph for an ecosystem section header. Decorative: the label always sits next to it. */
export default function EcosystemLogo({ id, size = 18 }: { id: Ecosystem; size?: number }) {
  const logo = ECOSYSTEM[id].logo;
  if (logo === 'npm') {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true" className="shrink-0">
        <path d={LOGOS.npm.d} fill={LOGOS.npm.color} />
      </svg>
    );
  }
  return <ToolchainGlyph id={logo} size={size} />;
}
