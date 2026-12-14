import type { Shadow } from '../../api/setup';
import { SOURCE_LABEL } from '../toolchains/model';
import { TOOLCHAIN_NAME } from './model';

const WHY: Record<Shadow['scope'], string> = {
  machine: "Windows puts the machine PATH before your user PATH, so this one is found before rigg's shims.",
  user: "It comes before the shims folder on your user PATH, so it is found before rigg's shims.",
};

/** What will still win over rigg's shims after setup, each with the way to fix it. Renders nothing when empty. */
export default function ShadowWarnings({ shadows }: { shadows: Shadow[] }) {
  if (shadows.length === 0) return null;
  return (
    <section
      aria-label="Warnings"
      role="note"
      className="rounded-card border border-update/30 bg-update/[0.06] px-5 py-4"
    >
      <h2 className="text-[15px] font-semibold text-update">Something else will still run first</h2>
      <ul className="m-0 mt-3 flex list-none flex-col gap-4 p-0">
        {shadows.map((s) => (
          <li key={`${s.toolchain}:${s.dir}`} className="flex flex-col gap-1">
            <p className="break-all font-mono text-[13px] font-medium">{s.dir}</p>
            <p className="text-[12px] text-muted">
              {TOOLCHAIN_NAME[s.toolchain]} · {SOURCE_LABEL[s.source]} · {s.scope === 'machine' ? 'machine' : 'user'}{' '}
              PATH
            </p>
            <p className="text-[13px] leading-relaxed text-[#d8c9a3]">{WHY[s.scope]}</p>
            <p className="text-[13px] leading-relaxed">
              <span className="font-semibold">Fix: </span>
              {s.fix}
            </p>
          </li>
        ))}
      </ul>
    </section>
  );
}
