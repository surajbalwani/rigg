import { useState } from 'react';
import { BUTTON, PRIMARY } from '../components/Modal';
import { PageHeader } from '../components/Page';
import { useSetup } from '../state/setup';
import ShadowWarnings from './setup/ShadowWarnings';
import UndoDialog from './setup/UndoDialog';
import { STATE_LABEL, stateSummary } from './setup/model';

/** Settings: for now the Setup row (state of the shims and PATH, undo). */
export default function Settings({ onOpenSetup }: { onOpenSetup: () => void }) {
  const { state, refresh } = useSetup();
  const [undoing, setUndoing] = useState(false);
  const [undone, setUndone] = useState(false);
  return (
    <>
      <PageHeader eyebrow="Preferences" title="Settings" description="Configure how rigg behaves." />
      <section aria-label="Setup" className="rounded-card border border-line-2 bg-[#0d1110]">
        <h2 className="border-b border-line-2 px-5 py-3.5 text-[15px] font-semibold">Setup</h2>
        <div className="flex flex-col gap-4 px-5 py-4">
          {state.status === 'loading' && (
            <p role="status" className="text-[13px] text-muted">
              Checking your setup…
            </p>
          )}
          {state.status === 'error' && (
            <div
              role="alert"
              className="flex flex-col items-start gap-3 rounded-xl border border-danger/30 bg-danger/5 px-4 py-3"
            >
              <p className="break-words text-[13px]">{state.message}</p>
              <button type="button" onClick={refresh} className={BUTTON}>
                Try again
              </button>
            </div>
          )}
          {state.status === 'ready' && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-4">
                <div className="min-w-0">
                  <p className="text-[14px] font-medium">{STATE_LABEL[state.setup.state]}</p>
                  <p className="mt-1 text-[13px] text-muted">{stateSummary(state.setup)}</p>
                </div>
                <div className="flex gap-2">
                  {state.setup.state !== 'ready' && (
                    <button type="button" onClick={onOpenSetup} className={PRIMARY}>
                      {state.setup.state === 'needs-repair' ? 'Repair' : 'Set up rigg'}
                    </button>
                  )}
                  {state.setup.userPath.onUserPath && (
                    <button type="button" onClick={() => setUndoing(true)} className={BUTTON}>
                      Undo setup
                    </button>
                  )}
                </div>
              </div>
              {undone && (
                <p role="status" className="text-[13px] text-accent">
                  rigg's shims folder was removed from your user PATH. Open a new terminal for the change to take
                  effect.
                </p>
              )}
              {state.setup.state === 'ready' && <ShadowWarnings shadows={state.setup.shadowedBy} />}
            </>
          )}
        </div>
      </section>
      {undoing && (
        <UndoDialog
          onClose={() => setUndoing(false)}
          onDone={() => {
            setUndoing(false);
            setUndone(true);
          }}
        />
      )}
    </>
  );
}
