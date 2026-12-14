import { useEffect, useRef, useState } from 'react';
import { SetupCallError, asSetupError, type SetupError, type SetupResult, type SetupStatus } from '../../api/setup';
import { BUTTON, PRIMARY } from '../../components/Modal';
import { PageHeader } from '../../components/Page';
import { useSetup } from '../../state/setup';
import DoctorChecks from './DoctorChecks';
import PathChange from './PathChange';
import ShadowWarnings from './ShadowWarnings';
import { SHIM_ACTION_LABEL } from './model';
import { useDoctor } from './useDoctor';

const CARD = 'rounded-card border border-line-2 bg-[#0d1110]';

function Card({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <section aria-label={label} className={CARD}>
      <h2 className="border-b border-line-2 px-5 py-3.5 text-[15px] font-semibold">{label}</h2>
      <div className="px-5 py-4">{children}</div>
    </section>
  );
}

function ErrorBox({ error }: { error: SetupError }) {
  return (
    <div role="alert" className="rounded-xl border border-danger/30 bg-danger/5 px-4 py-3">
      <p className="text-[14px] font-medium text-[#ffb4b4]">Setup didn't finish</p>
      <p className="mt-1 break-words text-[13px]">{error.message}</p>
      {error.hint && <p className="mt-2 break-words font-mono text-[12px] text-muted">{error.hint}</p>}
    </div>
  );
}

function DoctorResults() {
  const { state, rerun } = useDoctor();
  return (
    <section aria-label="Doctor results" className="flex flex-col gap-3">
      <h2 className="text-[16px] font-semibold">Doctor results</h2>
      <DoctorChecks state={state} onRetry={rerun} />
    </section>
  );
}

/**
 * First-run screen in the main area: previews exactly what setup writes and changes, warns about anything
 * that will still win over rigg's shims, and only touches the PATH after "Set up".
 */
export default function SetupScreen({ onClose, onNotNow }: { onClose: () => void; onNotNow: () => void }) {
  const { state, refresh, apply, dismiss } = useSetup();
  const [busy, setBusy] = useState(false);
  const [stale, setStale] = useState(false);
  const [error, setError] = useState<SetupError | null>(null);
  const [done, setDone] = useState<SetupResult | null>(null);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!done) return;
    const h = root.current?.querySelector('h1');
    h?.setAttribute('tabindex', '-1');
    h?.focus();
  }, [done]);

  const confirm = async (s: SetupStatus) => {
    setBusy(true);
    setStale(false);
    setError(null);
    try {
      setDone(await apply(s.userPath.current));
    } catch (e) {
      const err = e instanceof SetupCallError ? e.error : asSetupError(e);
      if (err.code === 'stale-preview') setStale(true);
      else setError(err);
    } finally {
      setBusy(false);
    }
  };

  const notNow = () => {
    dismiss();
    onNotNow();
  };

  if (state.status !== 'ready') {
    return (
      <div ref={root}>
        <PageHeader
          eyebrow="First run"
          title="Set up rigg"
          description="rigg puts its shims first on your PATH so the right version runs in every terminal."
        />
        {state.status === 'loading' ? (
          <p role="status" className="text-[13px] text-muted">
            Checking your setup…
          </p>
        ) : (
          <div
            role="alert"
            className="flex flex-col items-start gap-3 rounded-xl border border-danger/30 bg-danger/5 px-4 py-3"
          >
            <p className="text-[14px] font-medium text-[#ffb4b4]">Couldn't read your setup</p>
            <p className="break-words text-[13px]">{state.message}</p>
            <button type="button" onClick={refresh} className={BUTTON}>
              Try again
            </button>
          </div>
        )}
      </div>
    );
  }

  const s = done ? done.status : state.setup;

  if (done) {
    return (
      <div ref={root} className="flex flex-col gap-6">
        <PageHeader
          eyebrow="Done"
          title="rigg is set up"
          description="The shims are written and your user PATH is updated."
        />
        <p role="status" className="text-[14px]">
          Open a new terminal for the change to take effect. Terminals that are already open keep their old PATH.
        </p>
        <div className="flex flex-col gap-1 text-[13px] text-muted">
          <p>
            {done.shimsWritten.length > 0
              ? `Wrote ${done.shimsWritten.join(', ')} to ${s.shimsDir}.`
              : `The shims in ${s.shimsDir} were already up to date.`}
          </p>
          <p>
            {done.pathChanged
              ? 'Added the shims folder to your user PATH.'
              : 'Your user PATH was already right, so it was left alone.'}
          </p>
          {!done.broadcast && <p>Running programs weren't told about the change, so restart them to pick it up.</p>}
        </div>
        <ShadowWarnings shadows={s.shadowedBy} />
        <DoctorResults />
        <div>
          <button type="button" onClick={onClose} className={PRIMARY}>
            Done
          </button>
        </div>
      </div>
    );
  }

  if (s.state === 'ready') {
    return (
      <div ref={root} className="flex flex-col gap-6">
        <PageHeader
          eyebrow="Setup"
          title="Set up rigg"
          description="rigg puts its shims first on your PATH so the right version runs in every terminal."
        />
        <p role="status" className="text-[14px]">
          rigg is already set up: the shims in {s.shimsDir} are first on your user PATH.
        </p>
        <ShadowWarnings shadows={s.shadowedBy} />
        <div>
          <button type="button" onClick={onClose} className={BUTTON}>
            Close
          </button>
        </div>
      </div>
    );
  }

  const noSource = s.shimSource === null;
  const samePath = s.userPath.proposed === s.userPath.current;
  return (
    <div ref={root} className="flex flex-col gap-6">
      <PageHeader
        eyebrow="First run"
        title="Set up rigg"
        description="rigg puts its shims first on your PATH so the right version runs in every terminal. Nothing changes until you confirm."
      />
      {stale && (
        <div role="alert" className="rounded-xl border border-update/30 bg-update/[0.06] px-4 py-3 text-[13px]">
          Your user PATH changed since it was shown. The change below is up to date; review it and confirm again.
        </div>
      )}
      {noSource && (
        <div role="alert" className="rounded-xl border border-danger/30 bg-danger/5 px-4 py-3 text-[13px]">
          rigg-shim.exe was not found next to rigg, so the shims can't be written. Reinstall rigg and try again.
        </div>
      )}
      <Card label="What rigg will write">
        <p className="text-[13px] text-muted">
          Shims folder: <span className="break-all font-mono text-fg">{s.shimsDir}</span>
        </p>
        <ul className="m-0 mt-3 flex list-none flex-col gap-1.5 p-0">
          {s.shims.map((sh) => (
            <li key={sh.name} className="flex items-center justify-between gap-3 text-[13px]">
              <span className="font-mono">{sh.name}</span>
              <span className="text-muted">{SHIM_ACTION_LABEL[sh.action]}</span>
            </li>
          ))}
        </ul>
      </Card>
      <Card label="Your user PATH">
        {samePath ? (
          <p className="mb-3 text-[13px] text-muted">
            The shims folder is already on your user PATH, so only the shims are written.
          </p>
        ) : (
          <p className="mb-3 text-[13px] text-muted">
            rigg adds one entry at the front. Nothing else is removed or reordered.
          </p>
        )}
        <PathChange from={s.userPath.current} to={s.userPath.proposed} fromLabel="Now" toLabel="After" />
      </Card>
      <ShadowWarnings shadows={s.shadowedBy} />
      {error && <ErrorBox error={error} />}
      <div className="flex gap-2">
        <button type="button" onClick={() => void confirm(s)} disabled={busy || noSource} className={PRIMARY}>
          {busy ? 'Setting up…' : 'Set up'}
        </button>
        <button type="button" onClick={notNow} disabled={busy} className={BUTTON}>
          Not now
        </button>
      </div>
    </div>
  );
}
