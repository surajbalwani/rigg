import { useUpdates } from '../state/updatesContext';
import { BUTTON } from './Modal';

/** At the bottom of the sidebar, only when a new version is downloaded and waiting for a restart. */
export default function UpdateLine() {
  const { status, error, restart } = useUpdates();
  if (status?.state.kind !== 'ready') return null;
  return (
    <section aria-label="Update" className="mt-3 border-t border-line-2 px-1 pt-3">
      <p className="text-[13px] font-medium">{status.state.version} is ready</p>
      <p className="mb-2.5 mt-0.5 text-[12px] text-muted">Takes a few seconds</p>
      <button type="button" onClick={restart} className={BUTTON}>
        Restart
      </button>
      {error?.from === 'restart' && (
        <p role="alert" className="mt-2 text-[12px] text-danger">
          {error.message}
        </p>
      )}
    </section>
  );
}
