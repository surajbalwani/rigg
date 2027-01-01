import { useEffect, useRef, useState } from 'react';
import { adoptPreview, type AdoptPlan } from '../api/adopt';
import { asJobError, type JobError } from '../api/jobs';
import type { InstalledVersion, Toolchain } from '../api/toolchains';
import { adoptSizeText, adoptSourceDir } from '../pages/toolchains/adopt';
import { errorText } from '../pages/toolchains/actions';
import { useJob, useJobs } from '../state/jobs';
import { isActive } from '../state/jobsReducer';
import JobProgress from './JobProgress';
import Modal, { BUTTON, PRIMARY } from './Modal';
import { APP_NAME } from '../brand';

type Preview = { status: 'loading' } | { status: 'ready'; plan: AdoptPlan } | { status: 'refused'; error: JobError };

/** The preview for one folder; the refusal (or any failure) of `adopt_preview` is kept as a `JobError`. */
function usePlan(path: string): Preview {
  const [shown, setShown] = useState<{ path: string; preview: Preview } | null>(null);
  useEffect(() => {
    let current = true;
    adoptPreview('node', path).then(
      (plan) => current && setShown({ path, preview: { status: 'ready', plan } }),
      (e: unknown) => {
        if (!current) return;
        const error =
          typeof e === 'object' && e !== null && 'error' in e ? (e as { error: JobError }).error : asJobError(e);
        setShown({ path, preview: { status: 'refused', error } });
      },
    );
    return () => {
      current = false;
    };
  }, [path]);
  return shown && shown.path === path ? shown.preview : { status: 'loading' };
}

/**
 * Adopts a Node.js that rigg did not install by copying its folder into rigg's versions folder. The
 * original is never changed or deleted and PATH is untouched. Phases: preview (loading, plan, already in
 * rigg, or a refusal), then progress with Cancel. On success the dialog closes and the toast says what
 * happened (and the next step, when the original still shadows rigg). It cannot be closed while it runs.
 */
export default function AdoptDialog({
  toolchain,
  version,
  onClose,
}: {
  toolchain: Toolchain;
  version: InstalledVersion;
  onClose: () => void;
}) {
  const { start, cancel } = useJobs();
  const dir = adoptSourceDir(version);
  const preview = usePlan(dir);
  const [jobId, setJobId] = useState<string | null>(null);
  const [refused, setRefused] = useState(false);
  const job = useJob(jobId);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const running = jobId !== null && (job === undefined || isActive(job));
  const stopped = job?.state === 'failed' || job?.state === 'cancelled' ? job : null;

  useEffect(() => {
    if (job?.state === 'succeeded') onClose(); // the toast says what happened
  }, [job?.state, onClose]);

  const begin = async () => {
    setRefused(false);
    setJobId(null);
    setJobId(
      await start({ kind: 'adopt', toolchain: 'node', path: dir }, { version: version.version, watch: 'errors' }),
    );
  };

  const requestClose = () => {
    if (running) {
      setRefused(true);
      cancelRef.current?.focus();
      return;
    }
    onClose();
  };

  const phase = jobId === null ? 'preview' : running ? 'running' : stopped ? 'stopped' : 'done';
  useEffect(() => {
    // The control that had focus disappears when the phase changes; move focus to the new primary one.
    if (phase !== 'preview') document.querySelector<HTMLElement>('[role="dialog"] [data-autofocus]')?.focus();
  }, [phase]);

  const name = `${toolchain.name} v${version.version}`;
  const plan = preview.status === 'ready' ? preview.plan : null;

  return (
    <Modal title={`Adopt ${toolchain.name} ${version.version}`} onRequestClose={requestClose} width={560}>
      {phase === 'preview' && (
        <div className="flex flex-col gap-4">
          {preview.status === 'loading' && (
            <p role="status" className="text-[13px] text-muted">
              Checking the folder…
            </p>
          )}
          {preview.status === 'refused' && <ErrorBlock error={preview.error} />}
          {plan?.alreadyInstalled && (
            <p role="status" className="text-[13px] leading-relaxed text-[#a9b5b0]">
              {name} is already in {APP_NAME}. Nothing needs to be copied.
            </p>
          )}
          {plan && !plan.alreadyInstalled && (
            <>
              <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-[13px]">
                <dt className="text-muted">Version</dt>
                <dd className="m-0 font-mono">v{plan.version}</dd>
                <dt className="text-muted">From</dt>
                <dd className="m-0 break-all font-mono">{plan.from}</dd>
                <dt className="text-muted">Into {APP_NAME}</dt>
                <dd className="m-0 break-all font-mono">{plan.to}</dd>
                <dt className="text-muted">Size</dt>
                <dd className="m-0">{adoptSizeText(plan)}</dd>
              </dl>
              <p className="text-[13px] leading-relaxed text-[#a9b5b0]">
                The original stays where it is; nothing is deleted.
              </p>
              {plan.willSetDefault && <p className="text-[13px] text-accent">It becomes {APP_NAME}&apos;s default.</p>}
              {plan.warnings.length > 0 && (
                <ul aria-label="Warnings" className="m-0 list-disc pl-5 text-[12px] text-update">
                  {plan.warnings.map((w) => (
                    <li key={w} className="break-words">
                      {w}
                    </li>
                  ))}
                </ul>
              )}
            </>
          )}
          <div className="flex justify-end gap-2">
            <button
              type="button"
              data-autofocus={plan && !plan.alreadyInstalled ? undefined : true}
              onClick={onClose}
              className={BUTTON}
            >
              Close
            </button>
            {plan && !plan.alreadyInstalled && (
              <button type="button" data-autofocus onClick={() => void begin()} className={PRIMARY}>
                Adopt
              </button>
            )}
          </div>
        </div>
      )}
      {phase === 'running' && (
        <div className="flex flex-col gap-4">
          <p className="text-[13px] text-[#a9b5b0]">
            Copying {toolchain.name} <span className="font-mono text-fg">v{version.version}</span> into {APP_NAME}
          </p>
          {job ? <JobProgress job={job} /> : <p className="text-[13px] text-muted">Starting…</p>}
          {refused && (
            <p role="alert" className="text-[13px] text-update">
              The copy is running. Cancel it first, then close this window.
            </p>
          )}
          <div className="flex justify-end">
            <button
              ref={cancelRef}
              type="button"
              data-autofocus
              onClick={() => jobId && cancel(jobId)}
              className={BUTTON}
            >
              Cancel
            </button>
          </div>
        </div>
      )}
      {phase === 'stopped' && stopped && (
        <div className="flex flex-col gap-4">
          {stopped.state === 'cancelled' ? (
            <p role="status" className="text-[14px]">
              Cancelled. Nothing was changed.
            </p>
          ) : (
            <ErrorBlock error={stopped.error} />
          )}
          <div className="flex justify-end gap-2">
            <button type="button" onClick={onClose} className={BUTTON}>
              Close
            </button>
            <button type="button" data-autofocus onClick={() => void begin()} className={PRIMARY}>
              Retry
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}

function ErrorBlock({ error }: { error: JobError | null }) {
  const t = errorText(error);
  return (
    <div role="alert" className="rounded-xl border border-danger/30 bg-danger/5 px-4 py-3">
      <p className="text-[14px] font-medium text-[#ffb4b4]">{t.title}</p>
      <p className="mt-1 break-words text-[13px]">{t.message}</p>
      {t.hint && <p className="mt-2 break-words font-mono text-[12px] text-muted">{t.hint}</p>}
    </div>
  );
}
