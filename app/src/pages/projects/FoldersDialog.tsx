import type { ProjectsReport } from '../../api/projects';
import Modal, { BUTTON } from '../../components/Modal';

/** The folders the app looks in. Removing one only takes it off this list. */
export default function FoldersDialog({
  folders,
  busy,
  error,
  onAdd,
  onRemove,
  onClose,
}: {
  folders: ProjectsReport['folders'];
  busy: boolean;
  error: string | null;
  onAdd: () => void;
  onRemove: (path: string) => void;
  onClose: () => void;
}) {
  return (
    <Modal title="Folders" onRequestClose={onClose} width={560}>
      <div className="flex flex-col gap-4">
        <p className="text-[13px] text-muted">Removing a folder here does not touch its files.</p>
        {folders.length === 0 ? (
          <p className="text-[13px]">No folders yet.</p>
        ) : (
          <ul className="m-0 list-none divide-y divide-line-2 p-0">
            {folders.map((f) => (
              <li key={f.path} className="flex items-center gap-3 py-2">
                <span className="min-w-0 flex-1">
                  <span className="block break-all font-mono text-[12px]">{f.path}</span>
                  {!f.found && <span className="block text-[12px] text-update">Not found</span>}
                </span>
                <button
                  type="button"
                  aria-label={`Remove ${f.path}`}
                  disabled={busy}
                  onClick={() => onRemove(f.path)}
                  className={BUTTON}
                >
                  Remove
                </button>
              </li>
            ))}
          </ul>
        )}
        {error && (
          <p role="alert" className="text-[13px] text-danger">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <button type="button" disabled={busy} onClick={onAdd} className={BUTTON}>
            Add folder
          </button>
          <button type="button" onClick={onClose} data-autofocus className={BUTTON}>
            Done
          </button>
        </div>
      </div>
    </Modal>
  );
}
