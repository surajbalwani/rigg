import { BUTTON } from '../../components/Modal';
import type { UpdateStatus } from '../../api/updates';
import { useUpdates } from '../../state/updatesContext';

function stateLine(state: UpdateStatus['state']): string {
  switch (state.kind) {
    case 'off':
      return "This copy doesn't update itself.";
    case 'idle':
      return state.checked ? "You're up to date." : 'Not checked yet.';
    case 'checking':
      return 'Checking for updates…';
    case 'available':
      return `${state.version} is available.`;
    case 'downloading':
      return `Downloading ${state.version}${state.percent === null ? '…' : ` (${state.percent}%)`}`;
    case 'ready':
      return `${state.version} is ready. Restarting takes a few seconds.`;
    case 'failed':
      return state.message;
  }
}

/** The Updates section of Settings: the version, what is happening, and the one button that fits it. */
export default function Updates() {
  const { status, loadError, error, reload, check, download, restart, setAuto, openNotes } = useUpdates();
  if (!status && !loadError) return null;
  const kind = status?.state.kind;
  const hasVersion = kind === 'available' || kind === 'downloading' || kind === 'ready';

  return (
    <section aria-label="Updates" className="mt-5 rounded-card border border-line-2 bg-surface">
      <h2 className="border-b border-line-2 px-5 py-3.5 text-[15px] font-semibold">Updates</h2>
      <div className="flex flex-col gap-4 px-5 py-4">
        {!status ? (
          <div role="alert" className="flex flex-col items-start gap-3 text-[13px]">
            <p className="break-words">{loadError}</p>
            <button type="button" onClick={reload} className={BUTTON}>
              Try again
            </button>
          </div>
        ) : (
          <>
            <div className="flex flex-wrap items-center justify-between gap-4">
              <div className="min-w-0">
                <p className="text-[14px] font-medium">Version {status.current}</p>
                <p role="status" className="mt-1 break-words text-[13px] text-muted">
                  {stateLine(status.state)}
                </p>
              </div>
              <div className="flex gap-2">
                {kind === 'idle' && (
                  <button type="button" onClick={check} className={BUTTON}>
                    Check for updates
                  </button>
                )}
                {kind === 'available' && (
                  <button type="button" onClick={download} className={BUTTON}>
                    Download
                  </button>
                )}
                {kind === 'ready' && (
                  <button type="button" onClick={restart} className={BUTTON}>
                    Restart
                  </button>
                )}
                {kind === 'failed' && (
                  <button type="button" onClick={check} className={BUTTON}>
                    Try again
                  </button>
                )}
              </div>
            </div>
            {error && error.from !== 'auto' && (
              <p role="alert" className="text-[13px] text-danger">
                {error.message}
              </p>
            )}
            {hasVersion && (
              <button
                type="button"
                onClick={openNotes}
                className="self-start rounded text-[13px] text-muted underline-offset-2 hover:text-fg hover:underline"
              >
                What&apos;s new
              </button>
            )}
            {kind !== 'off' && (
              <div className="flex items-center justify-between gap-4 border-t border-line-2 pt-4">
                <span id="auto-update" className="text-[13px]">
                  Download updates by itself
                </span>
                <button
                  type="button"
                  role="switch"
                  aria-checked={status.auto}
                  aria-labelledby="auto-update"
                  onClick={() => setAuto(!status.auto)}
                  className={`relative h-6 w-10 shrink-0 rounded-full border border-line-3 ${status.auto ? 'bg-accent' : 'bg-raised'}`}
                >
                  <span
                    aria-hidden="true"
                    className={`absolute top-0.5 size-[18px] rounded-full transition-[left] ${status.auto ? 'left-[18px] bg-on-accent' : 'left-0.5 bg-muted'}`}
                  />
                </button>
              </div>
            )}
            {error?.from === 'auto' && (
              <p role="alert" className="text-[13px] text-danger">
                {error.message}
              </p>
            )}
          </>
        )}
      </div>
    </section>
  );
}
