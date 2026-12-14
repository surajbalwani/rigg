import type { CheckStatus, DoctorReport } from '../../api/setup';
import { BUTTON } from '../../components/Modal';
import type { DoctorLoad } from './useDoctor';
import { CHECK_LABEL, capitalizeMessage, checkCounts, fixParts, groupChecks } from './model';

const BADGE: Record<CheckStatus, string> = {
  ok: 'border-accent/30 bg-accent/10 text-accent',
  warn: 'border-update/30 bg-update/10 text-update',
  fail: 'border-danger/30 bg-danger/10 text-danger',
};

function Summary({ report }: { report: DoctorReport }) {
  const n = checkCounts(report.checks);
  const parts = [`${n.ok} OK`, `${n.warn} ${n.warn === 1 ? 'warning' : 'warnings'}`, `${n.fail} failed`];
  return (
    <p role="status" className="text-[13px] text-muted">
      {report.checks.length === 0 ? 'No checks ran.' : parts.join(' · ')}
    </p>
  );
}

/** A `Run: cmd` fix is a "Run" label plus the command in monospace; a sentence sits under a "Fix" label. */
function Fix({ fix }: { fix: string }) {
  const f = fixParts(fix);
  return (
    <p className="mt-1 break-words text-[12px] text-muted">
      <span className="font-semibold">{f.kind === 'command' ? 'Run' : 'Fix'}</span>{' '}
      <span className={f.kind === 'command' ? 'font-mono' : undefined}>{f.text}</span>
    </p>
  );
}

/** The checks of a report grouped by toolchain (rigg-wide first), or its loading and error state. */
export default function DoctorChecks({ state, onRetry }: { state: DoctorLoad; onRetry: () => void }) {
  if (state.status === 'loading') {
    return (
      <p role="status" className="text-[13px] text-muted">
        Running checks…
      </p>
    );
  }
  if (state.status === 'error') {
    return (
      <div
        role="alert"
        className="flex flex-col items-start gap-3 rounded-xl border border-danger/30 bg-danger/5 px-4 py-3"
      >
        <p className="text-[14px] font-medium text-[#ffb4b4]">Doctor couldn't run</p>
        <p className="break-words text-[13px]">{state.message}</p>
        <button type="button" onClick={onRetry} className={BUTTON}>
          Try again
        </button>
      </div>
    );
  }
  const { report } = state;
  return (
    <div className="flex flex-col gap-5">
      <Summary report={report} />
      {groupChecks(report.checks).map((g) => (
        <section key={g.title} aria-label={g.title} className="rounded-card border border-line-2 bg-[#0d1110]">
          <h3 className="border-b border-line-2 px-5 py-3.5 text-[15px] font-semibold">{g.title}</h3>
          <ul className="m-0 list-none p-0">
            {g.checks.map((c) => (
              <li key={c.id} className="flex items-start gap-3 border-b border-[#121816] px-5 py-3 last:border-b-0">
                <span
                  className={`mt-0.5 shrink-0 rounded-[10px] border px-2 py-0.5 text-[11px] font-semibold ${BADGE[c.status]}`}
                >
                  {CHECK_LABEL[c.status]}
                </span>
                <div className="min-w-0 flex-1">
                  <p className="break-words text-[14px]">{capitalizeMessage(c.message)}</p>
                  {c.fix && <Fix fix={c.fix} />}
                </div>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}
