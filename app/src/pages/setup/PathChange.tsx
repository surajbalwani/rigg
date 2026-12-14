import { diffPaths, type PathEntry } from './model';

const MARK: Record<PathEntry['change'], string | null> = { same: null, added: 'added', removed: 'removed' };
const TONE: Record<PathEntry['change'], string> = {
  same: 'text-[#a9b5b0]',
  added: 'bg-accent/10 text-accent',
  removed: 'bg-danger/10 text-[#ffb4b4] line-through decoration-[#ffb4b4]/50',
};

function Side({ label, entries }: { label: string; entries: PathEntry[] }) {
  return (
    <section aria-label={label} className="min-w-0 flex-[1_1_300px]">
      <h3 className="mb-2 text-[12px] font-semibold uppercase tracking-[0.1em] text-muted">{label}</h3>
      {entries.length === 0 ? (
        <p className="font-mono text-[12px] text-muted">(empty)</p>
      ) : (
        <ul className="m-0 flex list-none flex-col gap-1 p-0">
          {entries.map((e, i) => (
            <li
              key={`${i}:${e.text}`}
              className={`flex flex-col items-start gap-0.5 rounded-md px-2 py-1 font-mono text-[12px] ${TONE[e.change]}`}
            >
              {MARK[e.change] && (
                <div>
                  <span className="text-[11px] font-semibold uppercase tracking-wide">{MARK[e.change]}</span>
                </div>
              )}
              <span className="min-w-0 max-w-full break-all">{e.text}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** The user PATH before and after a change, with the added (or removed) entry highlighted and labelled. */
export default function PathChange({
  from,
  to,
  fromLabel,
  toLabel,
}: {
  from: string;
  to: string;
  fromLabel: string;
  toLabel: string;
}) {
  const d = diffPaths(from, to);
  return (
    <div className="flex flex-wrap items-start gap-x-6 gap-y-4">
      <Side label={fromLabel} entries={d.before} />
      <Side label={toLabel} entries={d.after} />
    </div>
  );
}
