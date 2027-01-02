import { useEffect, useId, useState } from 'react';
import { BUTTON, PRIMARY } from '../components/Modal';
import { PageHeader } from '../components/Page';
import { useMove } from '../state/move';
import { useAddToPath, useSetup } from '../state/setup';
import { Command } from './move/Command';
import { summary } from './move/model';
import Updates from './settings/Updates';
import UndoDialog from './setup/UndoDialog';
import { STATE_LABEL, stateSummary } from './setup/model';
import { APP_NAME } from '../brand';

/** Settings: the Setup row (PATH and the app's own files, undo, and what is still outside the app). */
export default function Settings({ onMove }: { onMove: () => void }) {
  const { state, refresh } = useSetup();
  const { add, busy, error, missing } = useAddToPath();
  const move = useMove().state;
  const scan = move.status === 'ready' ? move.scan : null;
  const [undoing, setUndoing] = useState(false);
  const [undone, setUndone] = useState(false);
  const [added, setAdded] = useState(false);
  const [byHand, setByHand] = useState(false);
  const stepsId = useId();
  const showSteps = byHand && state.status === 'ready' && state.setup.state === 'not-set-up';

  // The last step is coming back here, so that is when to look again.
  useEffect(() => {
    if (!showSteps) return;
    window.addEventListener('focus', refresh);
    return () => window.removeEventListener('focus', refresh);
  }, [showSteps, refresh]);

  return (
    <>
      <PageHeader eyebrow="Preferences" title="Settings" description={`Configure how ${APP_NAME} behaves.`} />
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
                  <p className="mt-1 text-[13px] text-muted">{stateSummary(state.setup)}</p>{' '}
                </div>
                <div className="flex gap-2">
                  {state.setup.state === 'not-set-up' && (
                    <button
                      type="button"
                      aria-expanded={showSteps}
                      aria-controls={showSteps ? stepsId : undefined}
                      onClick={() => setByHand(!byHand)}
                      className={BUTTON}
                    >
                      Do it yourself
                    </button>
                  )}
                  {state.setup.state !== 'ready' && (
                    <button
                      type="button"
                      onClick={() => {
                        setUndone(false);
                        void add().then(setAdded);
                      }}
                      disabled={busy || missing}
                      className={PRIMARY}
                    >
                      {state.setup.state === 'needs-repair' ? 'Repair' : 'Add to PATH'}
                    </button>
                  )}
                  {state.setup.userPath.onUserPath && (
                    <button type="button" onClick={() => setUndoing(true)} className={BUTTON}>
                      Undo setup
                    </button>
                  )}
                </div>
              </div>
              {showSteps && <PathSteps id={stepsId} folder={state.setup.shimsDir} />}
              {state.setup.state !== 'ready' && missing && (
                <p role="alert" className="text-[13px] text-danger">
                  One of {APP_NAME}&apos;s own files is missing. Reinstall {APP_NAME} and try again.
                </p>
              )}
              {error && (
                <div role="alert" className="text-[13px] text-danger">
                  <p>{error.message}</p>
                  {error.hint && <p className="text-muted">{error.hint}</p>}
                </div>
              )}
              {(added || byHand) && state.setup.state === 'ready' && (
                <p role="status" className="text-[13px] text-accent">
                  {APP_NAME} is on your PATH now. Open a new terminal to use it.
                </p>
              )}
              {undone && (
                <p role="status" className="text-[13px] text-accent">
                  {APP_NAME} was removed from your PATH. Open a new terminal for the change to take effect.
                </p>
              )}
            </>
          )}
          {scan && scan.groups.length > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-4 border-t border-line-2 pt-4">
              <div className="min-w-0">
                <p className="text-[14px] font-medium">Node outside {APP_NAME}</p>
                <p className="mt-1 text-[13px] text-muted">{summary(scan)}</p>
              </div>
              <button type="button" onClick={onMove} className={BUTTON}>
                Move into {APP_NAME}
              </button>
            </div>
          )}
        </div>
      </section>
      <Updates />
      {undoing && (
        <UndoDialog
          onClose={() => setUndoing(false)}
          onDone={() => {
            setUndoing(false);
            setUndone(true);
            setAdded(false);
            setByHand(false);
          }}
        />
      )}
    </>
  );
}

/** How to put the app's folder on PATH without the button. */
function PathSteps({ id, folder }: { id: string; folder: string }) {
  return (
    <ol
      id={id}
      aria-label="Steps"
      className="m-0 flex list-decimal flex-col gap-2.5 border-t border-line-2 pl-5 pt-4 text-[13px] leading-relaxed marker:text-muted"
    >
      <li>
        Search the Start menu for <b>environment variables</b> and open{' '}
        <b>Edit environment variables for your account</b>.
      </li>
      <li>
        In the top list, select <b>Path</b> and press <b>Edit</b>.
      </li>
      <li>
        Press <b>New</b> and paste this folder:
        <Command command={folder} />
      </li>
      <li>
        Press <b>Move Up</b> until it is first, then <b>OK</b> in both windows.
      </li>
      <li>Come back here. {APP_NAME} checks it for you.</li>
    </ol>
  );
}
