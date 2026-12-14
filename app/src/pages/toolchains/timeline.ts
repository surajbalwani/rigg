import type { InstalledVersion, Phase, ReleaseLine } from '../../api/toolchains';

/** Pure lifecycle math for the timeline and the Home lifecycle bars. All times are UTC milliseconds. */

type PhaseEntry = ReleaseLine['phases'][number];

/** Parses an ISO date (`2026-11-21` or a full timestamp) to UTC ms. NaN when it is not a date. */
export function parseDate(iso: string): number {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  if (m) {
    const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
    const t = Date.UTC(y, mo - 1, d);
    const back = new Date(t);
    // Reject rollovers such as 2026-02-31.
    return back.getUTCFullYear() === y && back.getUTCMonth() === mo - 1 && back.getUTCDate() === d ? t : NaN;
  }
  return Date.parse(iso);
}

interface Span {
  phase: Phase;
  from: number;
  to: number | null; // null = open-ended
}

/** Phases with a valid start, sorted by start. A missing or invalid end becomes open-ended. */
function spans(line: ReleaseLine): Span[] {
  return line.phases
    .map((p: PhaseEntry): Span => {
      const to = p.to === null ? NaN : parseDate(p.to);
      return { phase: p.phase, from: parseDate(p.from), to: Number.isNaN(to) ? null : to };
    })
    .filter((s) => !Number.isNaN(s.from))
    .sort((a, b) => a.from - b.from);
}

/**
 * The phase a release line is in at `today`.
 * Before the first phase it is a preview; in a gap it keeps the previous phase; once every phase has
 * ended it is end of life. A line with no usable phases is `unknown`.
 */
export function phaseAt(line: ReleaseLine, today: number): Phase {
  const all = spans(line);
  if (all.length === 0) return 'unknown';
  const inside = all.filter((s) => s.from <= today && (s.to === null || today < s.to));
  if (inside.length > 0) return inside[inside.length - 1].phase;
  if (today < all[0].from) return 'preview';
  const started = all.filter((s) => s.from <= today);
  const last = started[started.length - 1];
  // Everything started has ended. If something is still to come, we are in a gap: hold the last phase.
  return all.some((s) => s.from > today) ? last.phase : 'eol';
}

/** The phase entry covering `today`, if any (used for "until <date>"). */
export function currentSpan(
  line: ReleaseLine,
  today: number,
): { phase: Phase; from: number; to: number | null } | null {
  const inside = spans(line).filter((s) => s.from <= today && (s.to === null || today < s.to));
  return inside.length > 0 ? inside[inside.length - 1] : null;
}

/** End of the last phase, or null when the line is open-ended or has no phases. */
export function lineEnd(line: ReleaseLine): number | null {
  const all = spans(line);
  if (all.length === 0) return null;
  if (all.some((s) => s.to === null)) return null;
  return Math.max(...all.map((s) => s.to as number));
}

/** How far through its whole life a line is, 0 to 1. Open-ended or empty lines report 0. */
export function lifeFraction(line: ReleaseLine, today: number): number {
  const all = spans(line);
  const end = lineEnd(line);
  if (all.length === 0 || end === null) return 0;
  const start = all[0].from;
  if (end <= start) return today >= end ? 1 : 0;
  return Math.min(1, Math.max(0, (today - start) / (end - start)));
}

export interface Axis {
  start: number; // Jan 1 of the first year shown
  end: number; // Jan 1 of the year after the last one shown
  ticks: { year: number; frac: number }[];
}

const yearOf = (t: number) => new Date(t).getUTCFullYear();

/**
 * The time axis for a set of lines: whole years, from the year of the earliest phase (or today, if
 * earlier) to the year after the latest phase end (or today). null when there is nothing to draw.
 * Ticks are every year, or every second year when the axis spans more than 12 years.
 */
export function axisFor(lines: ReleaseLine[], today: number): Axis | null {
  const all = lines.flatMap(spans);
  if (all.length === 0) return null;
  const points = all.flatMap((s) => (s.to === null ? [s.from] : [s.from, s.to]));
  const lo = Math.min(today, ...points);
  const hi = Math.max(today, ...points);
  const firstYear = yearOf(lo);
  const lastYear = yearOf(hi) + 1;
  const start = Date.UTC(firstYear, 0, 1);
  const end = Date.UTC(lastYear, 0, 1);
  const step = lastYear - firstYear > 12 ? 2 : 1;
  const ticks: Axis['ticks'] = [];
  for (let y = firstYear; y <= lastYear; y += step)
    ticks.push({ year: y, frac: (Date.UTC(y, 0, 1) - start) / (end - start) });
  return { start, end, ticks };
}

/** Position of a time on the axis, clamped to 0..1. */
export function frac(axis: Axis, t: number): number {
  return Math.min(1, Math.max(0, (t - axis.start) / (axis.end - axis.start)));
}

export interface Segment {
  phase: Phase;
  from: number;
  to: number | null;
  left: number; // 0..1
  width: number; // 0..1
}

/** The bars for one line, positioned on the axis. Open-ended phases run to the axis end. */
export function segmentsOf(line: ReleaseLine, axis: Axis): Segment[] {
  return spans(line).map((s) => {
    const left = frac(axis, s.from);
    const right = s.to === null ? 1 : frac(axis, s.to);
    return { phase: s.phase, from: s.from, to: s.to, left, width: Math.max(0, right - left) };
  });
}

/** Phases that appear in any line, in lifecycle order, without end of life: the legend entries. */
export function legendPhases(lines: ReleaseLine[]): Phase[] {
  const order: Phase[] = ['preview', 'current', 'active', 'maintenance'];
  const seen = new Set(lines.flatMap((l) => l.phases.map((p) => p.phase)));
  return order.filter((p) => seen.has(p));
}

/**
 * The release line a version belongs to: the line whose id is the version or a dotted prefix of it
 * ("24" for 24.22.3, "10.0" for 10.0.401). The longest id wins; null when none matches.
 */
export function lineForVersion(lines: ReleaseLine[], version: string): ReleaseLine | null {
  let best: ReleaseLine | null = null;
  for (const l of lines) {
    if (version === l.id || version.startsWith(`${l.id}.`)) {
      if (best === null || l.id.length > best.id.length) best = l;
    }
  }
  return best;
}

/** Installed versions that belong to a line (they get the "installed" marker on its row). */
export function installedInLine(line: ReleaseLine, installed: InstalledVersion[]): InstalledVersion[] {
  return installed.filter((i) => lineForVersion([line], i.version) !== null);
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** "Apr 2028" */
export function formatMonthYear(t: number): string {
  const d = new Date(t);
  return `${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}

/** "10 Nov 2026" */
export function formatDate(t: number): string {
  const d = new Date(t);
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}
