import { useEffect, useState } from 'react';
import type { InstalledVersion, Toolchain } from '../../api/toolchains';
import Modal, { BUTTON, DANGER } from '../../components/Modal';
import { useJob, useJobs } from '../../state/jobs';
import { isActive } from '../../state/jobsReducer';
import { parentDir } from '../setup/model';
import { errorText, type ErrorText } from './actions';
import { APP_NAME } from '../../brand';

/**
 * Confirms removing one version. When it is rigg's configured default, the dialog says so up front and the
 * confirm button removes it with `force`. A late `is-default` refusal shows the UI's own sentence (the core's
 * hint talks about "force") and offers "Uninstall anyway".
 */
export default function UninstallDialog({
  toolchain,
  version,
  onClose,
}: {
  toolchain: Toolchain;
  version: InstalledVersion;
  onClose: () => void;
}) {
  const { start } = useJobs();
  const [jobId, setJobId] = useState<string | null>(null);
  const job = useJob(jobId);
  const running = jobId !== null && (job === undefined || isActive(job));
  const failed = job?.state === 'failed' || job?.state === 'cancelled' ? job : null;
  const isDefaultRefusal = failed?.error?.code === 'is-default';
  const err = failed ? (isDefaultRefusal ? defaultRefusalText(toolchain, version) : errorText(failed.error)) : null;
  const isRiggDefault = toolchain.configuredDefault === version.version;

  useEffect(() => {
    if (job?.state === 'succeeded') onClose(); // the toast says what happened
  }, [job?.state, onClose]);

  const run = async (force: boolean) => {
    setJobId(null);
    setJobId(
      await start(
        { kind: 'uninstall', toolchain: 'node', version: version.version, ...(force ? { force: true } : {}) },
        { version: version.version, watch: 'errors' },
      ),
    );
  };

  return (
    <Modal title={`Uninstall ${toolchain.name} ${version.version}?`} onRequestClose={() => !running && onClose()}>
      <div className="flex flex-col gap-4">
        <p className="text-[13px] leading-relaxed text-[#a9b5b0]">
          This deletes the folder <span className="break-all font-mono text-fg">{parentDir(version.path)}</span>.
          Projects that pin {version.version} will need another version.
        </p>
        {isRiggDefault && (
          <p className="text-[13px] leading-relaxed text-update">
            v{version.version} is {APP_NAME}'s default. After uninstalling, no default is set until you choose another.
          </p>
        )}
        {err && failed && (
          <div role="alert" className="rounded-xl border border-danger/30 bg-danger/5 px-4 py-3">
            <p className="text-[14px] font-medium text-[#ffb4b4]">{err.title}</p>
            <p className="mt-1 break-words text-[13px]">{err.message}</p>
            {err.hint && <p className="mt-2 break-words font-mono text-[12px] text-muted">{err.hint}</p>}
          </div>
        )}
        <div className="flex justify-end gap-2">
          <button type="button" onClick={onClose} disabled={running} data-autofocus className={BUTTON}>
            {failed ? 'Close' : 'Cancel'}
          </button>
          {isDefaultRefusal ? (
            <button type="button" onClick={() => void run(true)} disabled={running} className={DANGER}>
              Uninstall anyway
            </button>
          ) : (
            <button type="button" onClick={() => void run(isRiggDefault)} disabled={running} className={DANGER}>
              {running ? 'Removing…' : failed ? 'Retry' : 'Uninstall'}
            </button>
          )}
        </div>
      </div>
    </Modal>
  );
}

/** The UI's own wording for a late `is-default` refusal; never the core's hint, which mentions "force". */
function defaultRefusalText(toolchain: Toolchain, version: InstalledVersion): ErrorText {
  return {
    title: "That didn't work",
    message: `${toolchain.name} ${version.version} is ${APP_NAME}'s default version.`,
    hint: 'Uninstalling it leaves no default set.',
  };
}
