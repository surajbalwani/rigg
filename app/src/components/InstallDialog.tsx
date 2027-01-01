import { useEffect, useRef, useState } from 'react';
import { resolveSpec } from '../api/jobs';
import type { Toolchain } from '../api/toolchains';
import { inactiveReason } from '../pages/setup/model';
import { errorText, presetsFor } from '../pages/toolchains/actions';
import { shadowAdopted } from '../pages/toolchains/adopt';
import { useJob, useJobs } from '../state/jobs';
import { isActive } from '../state/jobsReducer';
import { useSetup } from '../state/setup';
import JobProgress from './JobProgress';
import Modal, { BUTTON, PRIMARY } from './Modal';
import { APP_NAME } from '../brand';

export const PREVIEW_DEBOUNCE_MS = 300;

type Preview =
  | { status: 'empty' }
  | { status: 'checking' }
  | { status: 'ok'; version: string }
  | { status: 'none'; reason: string }
  | { status: 'unknown' }; // the preview itself failed: let the install try anyway

function usePreview(toolchain: Toolchain, spec: string, immediate: boolean): Preview {
  const trimmed = spec.trim();
  const [shown, setShown] = useState<{ spec: string; preview: Preview } | null>(null);

  useEffect(() => {
    if (trimmed === '') return;
    let current = true;
    const run = () => {
      resolveSpec(toolchain.id, trimmed).then(
        (r) => {
          if (!current) return;
          const preview: Preview = r.version
            ? { status: 'ok', version: r.version }
            : { status: 'none', reason: r.reason ?? `No ${toolchain.name} version matches '${trimmed}'.` };
          setShown({ spec: trimmed, preview });
        },
        () => current && setShown({ spec: trimmed, preview: { status: 'unknown' } }),
      );
    };
    const t = setTimeout(run, immediate ? 0 : PREVIEW_DEBOUNCE_MS);
    return () => {
      current = false;
      clearTimeout(t);
    };
  }, [toolchain.id, toolchain.name, trimmed, immediate]);

  if (trimmed === '') return { status: 'empty' };
  return shown && shown.spec === trimmed ? shown.preview : { status: 'checking' };
}

/**
 * Installs a version of a managed toolchain. Three phases in one dialog: pick a spec (presets, a
 * free-form box and a live preview of what it resolves to), watch it install, then a result with
 * "Set as default". It cannot be closed while a job runs: cancel first.
 */
export default function InstallDialog({
  toolchain,
  today,
  onClose,
}: {
  toolchain: Toolchain;
  today: number;
  onClose: () => void;
}) {
  const { start, cancel } = useJobs();
  const setup = useSetup().state;
  const why = inactiveReason(setup.status === 'ready' ? setup.setup : null, toolchain.id, (s) =>
    shadowAdopted(toolchain, s),
  );
  const presets = presetsFor(toolchain, today);
  const [spec, setSpec] = useState('lts/*');
  const [typed, setTyped] = useState(false);
  const [jobId, setJobId] = useState<string | null>(null);
  const [defaultJobId, setDefaultJobId] = useState<string | null>(null);
  const [refused, setRefused] = useState(false);
  const job = useJob(jobId);
  const defaultJob = useJob(defaultJobId);
  const preview = usePreview(toolchain, spec, !typed);
  const cancelRef = useRef<HTMLButtonElement>(null);

  const running = jobId !== null && (job === undefined || isActive(job));
  const request = { kind: 'install', toolchain: 'node', spec: spec.trim() } as const;

  const begin = async (retrySpec: string) => {
    setRefused(false);
    setJobId(null);
    setDefaultJobId(null);
    const version = preview.status === 'ok' ? preview.version : null;
    setJobId(await start({ ...request, spec: retrySpec }, { version, watch: 'all' }));
  };

  const requestClose = () => {
    if (running || (defaultJob !== undefined && isActive(defaultJob))) {
      setRefused(true);
      cancelRef.current?.focus();
      return;
    }
    onClose();
  };

  const phase = jobId === null ? 'form' : running ? 'running' : job?.state === 'succeeded' ? 'done' : 'stopped';
  useEffect(() => {
    // The control that had focus disappears when the phase changes; move focus to the new primary one.
    if (phase !== 'form') document.querySelector<HTMLElement>('[role="dialog"] [data-autofocus]')?.focus();
  }, [phase]);

  const canInstall = preview.status === 'ok' || preview.status === 'unknown';
  const have =
    preview.status === 'ok' && toolchain.installed.some((v) => v.version === preview.version && v.source === 'rigg');
  const result = job?.state === 'succeeded' && job.result?.kind === 'install' ? job.result : null;
  const setDefaultDone = defaultJob?.state === 'succeeded';

  return (
    <Modal title={`Install ${toolchain.name}`} onRequestClose={requestClose} width={520}>
      {jobId === null ? (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (canInstall) void begin(spec.trim());
          }}
          className="flex flex-col gap-4"
        >
          <div className="flex flex-wrap gap-2" role="group" aria-label="Presets">
            {presets.map((p) => (
              <button
                key={p.id}
                type="button"
                aria-pressed={spec.trim() === p.spec}
                onClick={() => {
                  setTyped(false);
                  setSpec(p.spec);
                }}
                className={`h-8 rounded-full border px-3 text-[12px] font-medium transition ${
                  spec.trim() === p.spec
                    ? 'border-transparent bg-selected text-fg'
                    : 'border-line-3 text-muted hover:text-fg'
                }`}
              >
                {p.label}
              </button>
            ))}
          </div>
          <label className="flex flex-col gap-1.5 text-[13px] font-medium">
            Version
            <input
              data-autofocus
              value={spec}
              onChange={(e) => {
                setTyped(true);
                setSpec(e.target.value);
              }}
              spellCheck={false}
              autoComplete="off"
              placeholder="24, 22.11, lts/*, >=20"
              className="h-10 rounded-control border border-[#2a3430] bg-bg px-3 font-mono text-[14px] font-normal"
            />
          </label>
          <p aria-live="polite" className="min-h-5 text-[13px]">
            {preview.status === 'checking' && <span className="text-muted">Checking…</span>}
            {preview.status === 'ok' && (
              <span className="text-accent">
                {have ? `v${preview.version} is already installed` : `Will install v${preview.version}`}
              </span>
            )}
            {preview.status === 'none' && <span className="text-update">{preview.reason}</span>}
            {preview.status === 'unknown' && (
              <span className="text-muted">Couldn&apos;t preview that spec; installing will try it.</span>
            )}
          </p>
          <div className="flex justify-end gap-2">
            <button type="button" onClick={onClose} className={BUTTON}>
              Close
            </button>
            <button type="submit" disabled={!canInstall} className={PRIMARY}>
              Install
            </button>
          </div>
        </form>
      ) : running ? (
        <div className="flex flex-col gap-4">
          <p className="text-[13px] text-[#a9b5b0]">
            Installing {toolchain.name}{' '}
            <span className="font-mono text-fg">{job?.version ? `v${job.version}` : spec.trim()}</span>
          </p>
          {job ? <JobProgress job={job} /> : <p className="text-[13px] text-muted">Starting…</p>}
          {refused && (
            <p role="alert" className="text-[13px] text-update">
              An install is running. Cancel it first, then close this window.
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
      ) : result ? (
        <div className="flex flex-col gap-4">
          <p role="status" className="text-[14px]">
            {result.alreadyInstalled
              ? `${toolchain.name} v${result.version} was already installed.`
              : `Installed ${toolchain.name} v${result.version}.`}
          </p>
          <p className="break-words font-mono text-[12px] text-muted">{result.path}</p>
          {defaultJob?.state === 'failed' && (
            <p role="alert" className="text-[13px] text-[#ffb4b4]">
              {errorText(defaultJob.error).message}
            </p>
          )}
          {(result.setAsDefault || setDefaultDone) && (
            <div role="status" className="flex flex-col gap-1">
              <p className="text-[13px] text-accent">
                {APP_NAME}'s default is now v{result.version}.
              </p>
              {why && <p className="text-[12px] text-update">{why}</p>}
            </div>
          )}
          <div className="flex justify-end gap-2">
            {!result.setAsDefault && !setDefaultDone && (
              <button
                type="button"
                data-autofocus
                disabled={defaultJob !== undefined && isActive(defaultJob)}
                onClick={async () =>
                  setDefaultJobId(
                    await start(
                      { kind: 'set-default', toolchain: 'node', version: result.version },
                      { version: result.version, watch: 'all' },
                    ),
                  )
                }
                className={BUTTON}
              >
                {defaultJob !== undefined && isActive(defaultJob) ? 'Setting default…' : 'Set as default'}
              </button>
            )}
            <button
              type="button"
              onClick={onClose}
              className={PRIMARY}
              data-autofocus={result.setAsDefault || setDefaultDone ? true : undefined}
            >
              Done
            </button>
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-4">
          {job?.state === 'cancelled' ? (
            <p role="status" className="text-[14px]">
              Cancelled. Nothing was changed.
            </p>
          ) : (
            <FailureBlock error={job?.error ?? null} />
          )}
          <div className="flex justify-end gap-2">
            <button type="button" onClick={onClose} className={BUTTON}>
              Close
            </button>
            <button
              type="button"
              data-autofocus
              onClick={() => void begin(job?.request?.kind === 'install' ? job.request.spec : spec.trim())}
              className={PRIMARY}
            >
              Retry
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}

function FailureBlock({ error }: { error: Parameters<typeof errorText>[0] }) {
  const t = errorText(error);
  return (
    <div role="alert" className="rounded-xl border border-danger/30 bg-danger/5 px-4 py-3">
      <p className="text-[14px] font-medium text-[#ffb4b4]">{t.title}</p>
      <p className="mt-1 break-words text-[13px]">{t.message}</p>
      {t.hint && <p className="mt-2 break-words font-mono text-[12px] text-muted">{t.hint}</p>}
    </div>
  );
}
