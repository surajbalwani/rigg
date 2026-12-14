import type { Phase, Toolchain } from '../../api/toolchains';
import { TONE_BG } from '../../components/tone';
import { phaseLabel, PHASE_TONE, type Tone } from './model';
import { axisFor, formatDate, frac, installedInLine, legendPhases, phaseAt, segmentsOf } from './timeline';

/** Grey for end of life on the timeline and pills (the Home bar uses red for it). */
export const phaseDisplayTone = (p: Phase): Tone => (p === 'eol' ? 'muted' : PHASE_TONE[p]);

const LABEL_COL = 170; // px, the line-name column
const GAP = 16; // px, between it and the bars

const TEXT: Record<Tone, string> = {
  accent: 'text-accent',
  info: 'text-info',
  warn: 'text-update',
  danger: 'text-danger',
  muted: 'text-[#9aa6a1]',
};

const BAR: Record<Phase, string> = {
  preview: 'bg-[#9aa6a1]',
  current: TONE_BG.info,
  active: TONE_BG.accent,
  maintenance: 'bg-[#b98a2e]',
  eol: 'bg-[#9aa6a1]',
  unknown: 'bg-[#9aa6a1]',
};

export const pct = (f: number) => `${(f * 100).toFixed(3)}%`;

/** Lifecycle of every release line, one row each, on a shared yearly axis with a Today marker. */
export default function Timeline({ toolchain: t, today }: { toolchain: Toolchain; today: number }) {
  const axis = axisFor(t.lines, today);
  if (!axis) return null;
  const todayLeft = `calc(${LABEL_COL + GAP}px + (100% - ${LABEL_COL + GAP}px) * ${frac(axis, today).toFixed(4)})`;
  const legend = legendPhases(t.lines);

  return (
    <section aria-label="Lifecycle" className="overflow-x-auto rounded-card border border-line-2 bg-[#0d1110]">
      <div className="min-w-[720px] px-5 pb-3.5 pt-[18px]">
        <p className="sr-only">Today is {formatDate(today)}.</p>
        <div className="mb-[30px] flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-[15px] font-semibold">Lifecycle</h2>
          <ul className="m-0 flex list-none flex-wrap gap-3.5 p-0 text-[12px] text-[#9eaba6]">
            {legend.map((p) => (
              <li key={p} className="inline-flex items-center gap-1.5">
                <span aria-hidden="true" className={`h-2 w-3.5 rounded ${BAR[p]}`} />
                {phaseLabel(t.id, p)}
              </li>
            ))}
            <li className="inline-flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-full border-2 border-fg bg-bg" />
              Installed
            </li>
          </ul>
        </div>

        <div className="grid gap-x-4" style={{ gridTemplateColumns: `${LABEL_COL}px minmax(0, 1fr)` }}>
          <div />
          <div aria-hidden="true" className="relative h-5 border-b border-line-2">
            {axis.ticks.map((tick) => (
              <span
                key={tick.year}
                className="absolute top-0 -translate-x-1/2 font-mono text-[11px] text-muted"
                style={{ left: pct(tick.frac) }}
              >
                {tick.year}
              </span>
            ))}
          </div>
        </div>

        <ol className="relative m-0 list-none p-0">
          {t.lines.map((line) => {
            const phase = phaseAt(line, today);
            const tone = phaseDisplayTone(phase);
            const here = installedInLine(line, t.installed);
            return (
              <li
                key={line.id}
                className="grid h-12 items-center gap-x-4"
                style={{ gridTemplateColumns: `${LABEL_COL}px minmax(0, 1fr)` }}
              >
                <div className="pl-1">
                  <p className="flex items-baseline gap-2">
                    <span className="font-semibold">{line.label}</span>
                    {line.codename && <span className="text-[12px] text-[#9eaba6]">{line.codename}</span>}
                  </p>
                  <p className={`mt-0.5 text-[12px] font-medium ${TEXT[tone]}`}>{phaseLabel(t.id, phase)}</p>
                </div>
                <div className="relative h-12">
                  {segmentsOf(line, axis).map((s, i) => (
                    <span
                      key={i}
                      aria-hidden="true"
                      title={`${phaseLabel(t.id, s.phase)}: ${formatDate(s.from)}${s.to === null ? ' onwards' : ` to ${formatDate(s.to)}`}`}
                      className={`absolute top-[17px] h-3.5 rounded-[7px] ${BAR[s.phase]} ${phase === 'eol' ? 'opacity-40' : ''}`}
                      style={{ left: pct(s.left), width: pct(s.width) }}
                    />
                  ))}
                  {here.length > 0 && (
                    <span
                      role="img"
                      aria-label={`Installed: ${here.map((h) => h.version).join(', ')}`}
                      title={`Installed: ${here.map((h) => h.version).join(', ')}`}
                      className="absolute top-3.5 -ml-2 box-border size-4 rounded-full border-2 border-fg bg-bg"
                      style={{ left: pct(frac(axis, today)) }}
                    />
                  )}
                </div>
              </li>
            );
          })}
          <li aria-hidden="true" className="contents">
            <span
              data-testid="today-line"
              className="pointer-events-none absolute -top-[22px] bottom-0 w-0 border-l border-dashed border-fg opacity-55"
              style={{ left: todayLeft }}
            />
            <span
              data-testid="today-label"
              className="pointer-events-none absolute -top-10 -translate-x-1/2 bg-[#0d1110] px-1.5 font-mono text-[11px] text-fg"
              style={{ left: todayLeft }}
            >
              Today
            </span>
          </li>
        </ol>
      </div>
    </section>
  );
}
