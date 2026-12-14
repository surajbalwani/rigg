import { describe, expect, it } from 'vitest';
import { makeLine, makeVersion } from '../../test/toolchains';
import {
  axisFor,
  currentSpan,
  formatDate,
  formatMonthYear,
  frac,
  installedInLine,
  legendPhases,
  lifeFraction,
  lineEnd,
  lineForVersion,
  parseDate,
  phaseAt,
  segmentsOf,
} from './timeline';

const d = (iso: string) => parseDate(iso);
const DAY = 86_400_000;

const NODE_24 = makeLine({
  id: '24',
  label: 'Node 24',
  phases: [
    { phase: 'current', from: '2025-05-06', to: '2025-10-28' },
    { phase: 'active', from: '2025-10-28', to: '2026-10-20' },
    { phase: 'maintenance', from: '2026-10-20', to: '2028-04-30' },
  ],
});

describe('parseDate', () => {
  it('parses an ISO date as UTC midnight', () => {
    expect(parseDate('2026-11-21')).toBe(Date.UTC(2026, 10, 21));
  });

  it('parses a full timestamp', () => {
    expect(parseDate('2026-11-21T10:00:00Z')).toBe(Date.UTC(2026, 10, 21, 10));
  });

  it.each(['', 'soon', '2026-13-01', '2026-02-31', '2026-00-10'])('returns NaN for %j', (s) => {
    expect(parseDate(s)).toBeNaN();
  });

  it('accepts a leap day only in leap years', () => {
    expect(parseDate('2028-02-29')).toBe(Date.UTC(2028, 1, 29));
    expect(parseDate('2027-02-29')).toBeNaN();
  });
});

describe('phaseAt', () => {
  it.each([
    ['2025-05-05', 'preview'],
    ['2025-05-06', 'current'],
    ['2025-10-27', 'current'],
    ['2025-10-28', 'active'], // a boundary belongs to the phase that starts there
    ['2026-10-19', 'active'],
    ['2026-10-20', 'maintenance'],
    ['2026-11-21', 'maintenance'],
    ['2028-04-29', 'maintenance'],
    ['2028-04-30', 'eol'],
    ['2035-01-01', 'eol'],
  ] as const)('Node 24 on %s is %s', (date, phase) => {
    expect(phaseAt(NODE_24, d(date))).toBe(phase);
  });

  it('is unknown for a line with no phases', () => {
    expect(phaseAt(makeLine(), d('2026-01-01'))).toBe('unknown');
  });

  it('ignores phases whose start date is invalid', () => {
    const line = makeLine({ phases: [{ phase: 'active', from: 'nope', to: '2030-01-01' }] });
    expect(phaseAt(line, d('2026-01-01'))).toBe('unknown');
  });

  it('treats an open-ended phase as running forever', () => {
    const line = makeLine({ phases: [{ phase: 'active', from: '2024-01-01', to: null }] });
    expect(phaseAt(line, d('2024-01-01'))).toBe('active');
    expect(phaseAt(line, d('2099-01-01'))).toBe('active');
    expect(phaseAt(line, d('2023-12-31'))).toBe('preview');
  });

  it('treats an invalid end date as open-ended', () => {
    const line = makeLine({ phases: [{ phase: 'active', from: '2024-01-01', to: 'later' }] });
    expect(phaseAt(line, d('2090-01-01'))).toBe('active');
  });

  it('holds the previous phase across a gap, then moves on', () => {
    const line = makeLine({
      phases: [
        { phase: 'current', from: '2024-01-01', to: '2024-06-01' },
        { phase: 'active', from: '2024-09-01', to: '2025-01-01' },
      ],
    });
    expect(phaseAt(line, d('2024-07-15'))).toBe('current');
    expect(phaseAt(line, d('2024-09-01'))).toBe('active');
    expect(phaseAt(line, d('2025-01-01'))).toBe('eol');
  });

  it('does not depend on the order phases are listed in', () => {
    const shuffled = makeLine({ phases: [...NODE_24.phases].reverse() });
    for (const date of ['2025-01-01', '2025-11-01', '2027-01-01', '2029-01-01']) {
      expect(phaseAt(shuffled, d(date))).toBe(phaseAt(NODE_24, d(date)));
    }
  });

  it('keeps an explicit eol phase as eol', () => {
    const line = makeLine({ phases: [{ phase: 'eol', from: '2020-01-01', to: null }] });
    expect(phaseAt(line, d('2026-01-01'))).toBe('eol');
  });
});

describe('currentSpan, lineEnd, lifeFraction', () => {
  it('currentSpan returns the phase covering a date, or null', () => {
    expect(currentSpan(NODE_24, d('2026-11-21'))).toMatchObject({ phase: 'maintenance', to: d('2028-04-30') });
    expect(currentSpan(NODE_24, d('2030-01-01'))).toBeNull();
    expect(currentSpan(NODE_24, d('2020-01-01'))).toBeNull();
    expect(currentSpan(makeLine(), d('2020-01-01'))).toBeNull();
  });

  it('lineEnd is the last phase end; null when open-ended or empty', () => {
    expect(lineEnd(NODE_24)).toBe(d('2028-04-30'));
    expect(lineEnd(makeLine())).toBeNull();
    expect(lineEnd(makeLine({ phases: [{ phase: 'active', from: '2024-01-01', to: null }] }))).toBeNull();
  });

  it('lifeFraction runs 0 at the start to 1 at the end and is clamped', () => {
    const start = d('2025-05-06');
    const end = d('2028-04-30');
    expect(lifeFraction(NODE_24, start - DAY)).toBe(0);
    expect(lifeFraction(NODE_24, start)).toBe(0);
    expect(lifeFraction(NODE_24, (start + end) / 2)).toBeCloseTo(0.5, 5);
    expect(lifeFraction(NODE_24, end)).toBe(1);
    expect(lifeFraction(NODE_24, end + DAY * 900)).toBe(1);
  });

  it('lifeFraction is 0 for empty or open-ended lines', () => {
    expect(lifeFraction(makeLine(), d('2026-01-01'))).toBe(0);
    expect(
      lifeFraction(makeLine({ phases: [{ phase: 'active', from: '2024-01-01', to: null }] }), d('2026-01-01')),
    ).toBe(0);
  });

  it('lifeFraction handles a zero-length line', () => {
    const line = makeLine({ phases: [{ phase: 'active', from: '2025-01-01', to: '2025-01-01' }] });
    expect(lifeFraction(line, d('2024-12-31'))).toBe(0);
    expect(lifeFraction(line, d('2025-01-01'))).toBe(1);
  });
});

describe('axisFor', () => {
  const NODE_26 = makeLine({
    id: '26',
    phases: [
      { phase: 'current', from: '2026-04-22', to: '2026-10-28' },
      { phase: 'maintenance', from: '2027-10-20', to: '2029-04-30' },
    ],
  });
  const NODE_20 = makeLine({ id: '20', phases: [{ phase: 'current', from: '2023-04-18', to: '2023-10-24' }] });

  it('is null when no line has a usable phase', () => {
    expect(axisFor([], d('2026-11-21'))).toBeNull();
    expect(axisFor([makeLine()], d('2026-11-21'))).toBeNull();
    expect(axisFor([makeLine({ phases: [{ phase: 'active', from: 'x', to: null }] })], d('2026-11-21'))).toBeNull();
  });

  it('spans whole years: Jan 1 of the earliest year to Jan 1 after the latest end', () => {
    const axis = axisFor([NODE_26, NODE_20], d('2026-11-21'))!;
    expect(axis.start).toBe(Date.UTC(2023, 0, 1));
    expect(axis.end).toBe(Date.UTC(2030, 0, 1));
  });

  it('has a tick for every year, from start to end, positioned in order', () => {
    const axis = axisFor([NODE_26, NODE_20], d('2026-11-21'))!;
    expect(axis.ticks.map((t) => t.year)).toEqual([2023, 2024, 2025, 2026, 2027, 2028, 2029, 2030]);
    expect(axis.ticks[0].frac).toBe(0);
    expect(axis.ticks[axis.ticks.length - 1].frac).toBe(1);
    const fr = axis.ticks.map((t) => t.frac);
    expect([...fr].sort((a, b) => a - b)).toEqual(fr);
  });

  it('covers today when today is outside every phase', () => {
    const early = axisFor([NODE_20], d('2020-06-01'))!;
    expect(early.start).toBe(Date.UTC(2020, 0, 1));
    const late = axisFor([NODE_20], d('2031-06-01'))!;
    expect(late.end).toBe(Date.UTC(2032, 0, 1));
  });

  it('skips every second year when the axis is wider than 12 years', () => {
    const wide = makeLine({ phases: [{ phase: 'active', from: '2010-01-01', to: '2030-01-01' }] });
    const axis = axisFor([wide], d('2026-01-01'))!;
    expect(axis.ticks.map((t) => t.year)).toEqual([2010, 2012, 2014, 2016, 2018, 2020, 2022, 2024, 2026, 2028, 2030]);
  });

  it('uses only the start of an open-ended phase', () => {
    const open = makeLine({ phases: [{ phase: 'active', from: '2025-03-01', to: null }] });
    const axis = axisFor([open], d('2026-01-01'))!;
    expect([new Date(axis.start).getUTCFullYear(), new Date(axis.end).getUTCFullYear()]).toEqual([2025, 2027]);
  });
});

describe('frac and segmentsOf', () => {
  const line = makeLine({
    phases: [
      { phase: 'active', from: '2025-01-01', to: '2026-01-01' },
      { phase: 'maintenance', from: '2026-01-01', to: null },
    ],
  });
  const axis = axisFor([line], d('2025-06-01'))!; // 2025-01-01 .. 2027-01-01

  it('maps the axis ends to 0 and 1 and clamps outside', () => {
    expect(frac(axis, axis.start)).toBe(0);
    expect(frac(axis, axis.end)).toBe(1);
    expect(frac(axis, axis.start - 1e12)).toBe(0);
    expect(frac(axis, axis.end + 1e12)).toBe(1);
  });

  it('is monotonic and linear in time', () => {
    const mid = (axis.start + axis.end) / 2;
    expect(frac(axis, mid)).toBeCloseTo(0.5, 10);
    expect(frac(axis, mid + 1000)).toBeGreaterThan(frac(axis, mid));
  });

  it('positions the Today marker at today', () => {
    expect(frac(axis, d('2026-01-01'))).toBeCloseTo(0.5, 2);
  });

  it('segments cover their phase and run an open end to the axis end', () => {
    const segs = segmentsOf(line, axis);
    expect(segs.map((s) => s.phase)).toEqual(['active', 'maintenance']);
    expect(segs[0].left).toBe(0);
    expect(segs[0].width).toBeCloseTo(0.5, 2);
    expect(segs[1].left + segs[1].width).toBe(1);
    expect(segs[1].to).toBeNull();
  });

  it('segments never have a negative width, even for backwards dates', () => {
    const odd = makeLine({ phases: [{ phase: 'active', from: '2026-01-01', to: '2025-01-01' }] });
    expect(segmentsOf(odd, axis)[0].width).toBe(0);
  });
});

describe('legendPhases', () => {
  it('lists the phases that appear, in lifecycle order, without end of life', () => {
    const lines = [
      makeLine({
        phases: [
          { phase: 'maintenance', from: '2024-01-01', to: '2025-01-01' },
          { phase: 'eol', from: '2025-01-01', to: null },
        ],
      }),
      makeLine({
        phases: [
          { phase: 'current', from: '2024-01-01', to: '2025-01-01' },
          { phase: 'active', from: '2025-01-01', to: null },
        ],
      }),
    ];
    expect(legendPhases(lines)).toEqual(['current', 'active', 'maintenance']);
    expect(legendPhases([])).toEqual([]);
  });
});

describe('lineForVersion and installedInLine', () => {
  const lines = [
    makeLine({ id: '24' }),
    makeLine({ id: '2' }),
    makeLine({ id: '10.0' }),
    makeLine({ id: '3.12' }),
    makeLine({ id: '3.1' }),
  ];

  it.each([
    ['24.22.3', '24'],
    ['24', '24'],
    ['2.1.0', '2'],
    ['10.0.401', '10.0'],
    ['3.12.10', '3.12'],
    ['3.1.9', '3.1'],
  ])('%s belongs to line %s', (version, id) => {
    expect(lineForVersion(lines, version)?.id).toBe(id);
  });

  it('does not match on a bare string prefix', () => {
    expect(lineForVersion(lines, '240.1.0')).toBeNull();
    expect(lineForVersion(lines, '3.120.1')).toBeNull();
    expect(lineForVersion(lines, '26.1.0')).toBeNull();
  });

  it('finds the installed versions of a line', () => {
    const line = makeLine({ id: '24' });
    const inst = [
      makeVersion({ version: '24.22.3' }),
      makeVersion({ version: '22.1.0' }),
      makeVersion({ version: '24.1.0' }),
    ];
    expect(installedInLine(line, inst).map((i) => i.version)).toEqual(['24.22.3', '24.1.0']);
  });
});

describe('formatting', () => {
  it('formats month and year', () => {
    expect(formatMonthYear(d('2028-04-30'))).toBe('Apr 2028');
    expect(formatMonthYear(d('2026-12-01'))).toBe('Dec 2026');
  });

  it('formats a day without a leading zero', () => {
    expect(formatDate(d('2026-11-10'))).toBe('10 Nov 2026');
    expect(formatDate(d('2026-01-05'))).toBe('5 Jan 2026');
  });
});
