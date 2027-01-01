import { useId, type ReactNode } from 'react';
import { APP_NAME } from '../brand';
import { useSandbox } from './devOptions/context';
import {
  NODE_VERSIONS,
  NVM_VERSIONS,
  OWN,
  PRESETS,
  describeStart,
  type Choices,
  type NvmVersions,
} from './devOptions/model';

/** Developer mode only: pick a pretend PC and open the app as that person would see it. */
export default function DevOptions() {
  const { choices, setChoices, step, error, start } = useSandbox();
  const { node, nvm, failures } = choices;

  /** Anything changed by hand is your own situation. */
  const edit = (change: Partial<Choices>) => setChoices({ ...choices, ...change, preset: OWN });
  const fail = (key: keyof Choices['failures']) => (on: boolean) => edit({ failures: { ...failures, [key]: on } });

  return (
    <>
      <header className="mb-6">
        <h1 className="text-[30px] font-semibold leading-tight tracking-tight">Try a situation</h1>
        <p className="mt-1.5 text-[14px] text-muted">
          Pick one, or build your own. You can change anything before you start.
        </p>
      </header>
      <fieldset disabled={step !== null} className="m-0 min-w-0 border-0 p-0 disabled:opacity-60">
        <div role="group" aria-label="Situations" className="flex flex-wrap gap-2">
          {PRESETS.map((p) => (
            <button
              key={p.label}
              type="button"
              aria-pressed={p.label === choices.preset}
              onClick={() => setChoices(p.choices)}
              className={`h-10 whitespace-nowrap rounded-control border px-3 text-[13px] font-medium transition-colors enabled:hover:text-fg aria-pressed:border-accent aria-pressed:text-fg ${
                p.label === OWN ? 'border-dashed' : ''
              } border-line-3 text-muted`}
            >
              {p.label}
            </button>
          ))}
        </div>

        <div className="mt-4 divide-y divide-line-2 rounded-card border border-line-2 bg-surface px-5">
          <Row label="Already on the PC">
            <div className="flex items-center gap-2.5">
              <Check label="Official Node.js" checked={node.on} onChange={(on) => edit({ node: { ...node, on } })} />
              <Select
                label="Official Node.js version"
                value={node.version}
                options={NODE_VERSIONS}
                onChange={(version) => edit({ node: { ...node, version } })}
              />
            </div>
            <div className="flex items-center gap-2.5">
              <Check label="nvm with Node" checked={nvm.on} onChange={(on) => edit({ nvm: { ...nvm, on } })} />
              <Select
                label="nvm versions"
                value={nvm.versions}
                options={NVM_VERSIONS}
                onChange={(versions) => edit({ nvm: { ...nvm, versions: versions as NvmVersions } })}
              />
            </div>
            <Check label="Global tools too" checked={choices.globals} onChange={(globals) => edit({ globals })} />
          </Row>
          <Row label="Installer box">
            <Check
              label={`Add ${APP_NAME} to PATH`}
              checked={choices.addToPath}
              onChange={(addToPath) => edit({ addToPath })}
            />
          </Row>
          <Row label="Goes wrong">
            <Check label="Copying fails halfway" checked={failures.copy} onChange={fail('copy')} />
            <Check label="Windows permission is declined" checked={failures.permission} onChange={fail('permission')} />
            <Check label="No internet" checked={failures.offline} onChange={fail('offline')} />
          </Row>
        </div>

        <div className="mt-4 flex items-center justify-between gap-4">
          {step !== null ? (
            <p role="status" className="text-[14px] text-muted">
              {step}
            </p>
          ) : error ? (
            <div role="alert" className="min-w-0 text-[14px]">
              <p className="text-danger">{error.message}</p>
              {error.hint && <p className="text-muted">{error.hint}</p>}
            </div>
          ) : (
            <p className="text-[14px] text-muted">{describeStart(choices)}</p>
          )}
          <button
            type="button"
            onClick={() => void start()}
            className="h-10 shrink-0 rounded-control bg-accent px-6 text-[14px] font-semibold text-on-accent transition enabled:hover:brightness-110"
          >
            Start
          </button>
        </div>
      </fieldset>
    </>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  const id = useId();
  return (
    <div role="group" aria-labelledby={id} className="flex gap-4 py-3">
      <p id={id} className="w-36 shrink-0 text-[13px] font-semibold leading-8">
        {label}
      </p>
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-7 gap-y-1">{children}</div>
    </div>
  );
}

function Check({ label, checked, onChange }: { label: string; checked: boolean; onChange: (on: boolean) => void }) {
  return (
    <label className="flex min-h-8 cursor-pointer items-center gap-2 whitespace-nowrap text-[13px]">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="accent-accent" />
      {label}
    </label>
  );
}

function Select({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string;
  options: readonly string[];
  onChange: (next: string) => void;
}) {
  return (
    <select
      aria-label={label}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      className="h-8 cursor-pointer rounded-control border border-line-3 bg-raised px-2 text-[13px]"
    >
      {options.map((o) => (
        <option key={o}>{o}</option>
      ))}
    </select>
  );
}
