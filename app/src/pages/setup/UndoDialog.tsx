import { useState } from 'react';
import { SetupCallError, asSetupError, type SetupError } from '../../api/setup';
import Modal, { BUTTON, DANGER } from '../../components/Modal';
import { useSetup } from '../../state/setup';
import PathChange from './PathChange';
import { APP_NAME } from '../../brand';

/** Previews the user PATH without the shims folder and removes it on confirm. Reloads the preview when it went stale. */
export default function UndoDialog({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const { state, undo } = useSetup();
  const [busy, setBusy] = useState(false);
  const [stale, setStale] = useState(false);
  const [error, setError] = useState<SetupError | null>(null);
  if (state.status !== 'ready') return null;
  const { userPath } = state.setup;

  const confirm = async () => {
    setBusy(true);
    setStale(false);
    setError(null);
    try {
      await undo(userPath.current);
      onDone();
    } catch (e) {
      const err = e instanceof SetupCallError ? e.error : asSetupError(e);
      if (err.code === 'stale-preview') setStale(true);
      else setError(err);
      setBusy(false);
    }
  };

  return (
    <Modal title="Undo setup?" onRequestClose={() => !busy && onClose()} width={640}>
      <div className="flex flex-col gap-4">
        <p className="text-[13px] leading-relaxed text-[#a9b5b0]">
          This removes {APP_NAME} from your PATH. Its files and your installed versions stay, but {APP_NAME} can&apos;t
          install or change anything until you add it again.
        </p>
        {stale && (
          <div role="alert" className="rounded-xl border border-update/30 bg-update/[0.06] px-4 py-3 text-[13px]">
            Your user PATH changed since it was shown. The change below is up to date; review it and confirm again.
          </div>
        )}
        {error && (
          <div role="alert" className="rounded-xl border border-danger/30 bg-danger/5 px-4 py-3">
            <p className="text-[14px] font-medium text-[#ffb4b4]">Couldn't undo setup</p>
            <p className="mt-1 break-words text-[13px]">{error.message}</p>
            {error.hint && <p className="mt-2 break-words font-mono text-[12px] text-muted">{error.hint}</p>}
          </div>
        )}
        <PathChange from={userPath.current} to={userPath.afterUndo} fromLabel="Now" toLabel="After" />
        <div className="flex justify-end gap-2">
          <button type="button" onClick={onClose} disabled={busy} data-autofocus className={BUTTON}>
            Cancel
          </button>
          <button type="button" onClick={() => void confirm()} disabled={busy} className={DANGER}>
            {busy ? 'Undoing…' : 'Undo setup'}
          </button>
        </div>
      </div>
    </Modal>
  );
}
