import { useEffect, useId, useState, type ReactNode } from 'react';
import type { NodeGlobals, SharedGlobals } from '../../api/globalTools';
import type { JobError } from '../../api/jobs';
import JobProgress from '../../components/JobProgress';
import Modal, { BUTTON, DANGER, PRIMARY } from '../../components/Modal';
import { useJob, useJobs } from '../../state/jobs';
import ActionButton from '../../components/ActionButton';
import { useReadOnly } from '../../state/setup';
import { isActive } from '../../state/jobsReducer';
import { errorText } from '../toolchains/actions';
import {
  activeGlobalJob,
  copyCandidates,
  defaultInstallVersion,
  packagesOf,
  validatePackageName,
  validateSpec,
  type CopyCandidate,
} from './npmGlobals';
import { APP_NAME } from '../../brand';

const INPUT =
  'h-10 min-w-0 rounded-control border border-line-3 bg-surface px-3 text-[14px] text-fg placeholder:text-muted disabled:opacity-60 aria-[invalid=true]:border-danger/60';

const BUSY_LABEL = {
  'global-install': 'Installing…',
  'global-update': 'Updating…',
  'global-uninstall': 'Removing…',
} as const;

/**
 * npm globals per rigg Node version (docs/api/global-tools.md, "v3 (M2.6)"): a Node version picker, the
 * packages of that version with Update and Remove, an "Install a tool" form with live progress, and the
 * packages other versions or npm's shared folder have that this version lacks ("Install into Node vX").
 * Shown only when rigg has Node versions; the Global tools page rescans after every finished job.
 */
export default function NpmSection({
  nodeGlobals,
  sharedGlobals,
  activeVersion,
  riggDefault,
}: {
  nodeGlobals: NodeGlobals[];
  sharedGlobals: SharedGlobals | null;
  /** The Node that wins on PATH, when it is a rigg one. */
  activeVersion: string | null;
  /** rigg's configured default Node. */
  riggDefault: string | null;
}) {
  const { jobs, start } = useJobs();
  const [pick, setPick] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const pickerId = useId();
  const versions = nodeGlobals.map((g) => g.nodeVersion);
  const version =
    pick !== null && versions.includes(pick) ? pick : defaultInstallVersion(nodeGlobals, activeVersion, riggDefault);
  if (version === null) return null;

  const packages = packagesOf(nodeGlobals, version);
  const copies = copyCandidates(nodeGlobals, sharedGlobals, version);

  return (
    <section
      aria-label="npm global packages"
      className="flex flex-col gap-5 rounded-card border border-line-2 bg-surface p-5"
    >
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-[15px] font-semibold tracking-tight">npm packages by Node version</h2>
          <p className="mt-1 max-w-[560px] text-[12px] leading-relaxed text-muted">
            Each Node version {APP_NAME} manages has its own npm global packages. Pick a version to see and change its
            packages.
          </p>
        </div>
        <div className="flex items-center gap-2 text-[13px]">
          <label htmlFor={pickerId} className="text-muted">
            Node version
          </label>
          <select
            id={pickerId}
            value={version}
            onChange={(e) => setPick(e.target.value)}
            className="h-10 rounded-control border border-line-3 bg-surface px-3 font-mono text-[13px] text-fg"
          >
            {versions.map((v) => (
              <option key={v} value={v}>
                Node v{v}
              </option>
            ))}
          </select>
        </div>
      </div>

      {packages.length === 0 ? (
        <p className="m-0 text-[13px] text-muted">No npm packages are installed for Node v{version}.</p>
      ) : (
        <ul
          aria-label={`Packages for Node v${version}`}
          className="m-0 flex list-none flex-col divide-y divide-line p-0"
        >
          {packages.map((p) => {
            const job = activeGlobalJob(jobs, version, p.name);
            const kind = job?.request?.kind;
            return (
              <li key={p.name} data-package={p.name} className="flex flex-wrap items-center gap-x-4 gap-y-2 py-2.5">
                <span className="min-w-0 flex-1 basis-48 break-all text-[14px] font-medium">{p.name}</span>
                <span className="font-mono text-[12px] text-[#a9b5b0]">{p.version ?? 'unknown'}</span>
                <span className="min-w-24 font-mono text-[12px] text-muted">
                  {p.bins.length > 0 ? p.bins.join(', ') : 'no commands'}
                </span>
                <div className="flex items-center gap-2">
                  {job && kind && kind in BUSY_LABEL && (
                    <span role="status" className="text-[12px] text-muted">
                      {BUSY_LABEL[kind as keyof typeof BUSY_LABEL]}
                    </span>
                  )}
                  <ActionButton
                    aria-label={`Update ${p.name}`}
                    disabled={job !== undefined}
                    onClick={() =>
                      void start({
                        kind: 'global-update',
                        toolchain: 'node',
                        nodeVersion: version,
                        package: p.name,
                      })
                    }
                    className={BUTTON}
                  >
                    Update
                  </ActionButton>
                  <ActionButton
                    aria-label={`Remove ${p.name}`}
                    disabled={job !== undefined}
                    onClick={() => setRemoving(p.name)}
                    className={BUTTON}
                  >
                    Remove
                  </ActionButton>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <InstallForm nodeVersion={version} />

      {copies.otherVersions.length > 0 && (
        <CopyGroup
          title="In other Node versions"
          note={`Not installed for Node v${version} yet. Installing adds the same version.`}
          items={copies.otherVersions}
          nodeVersion={version}
        />
      )}
      {sharedGlobals && copies.shared.length > 0 && (
        <CopyGroup
          title={`Shared npm folder (outside ${APP_NAME})`}
          note={
            <>
              This folder is never changed by {APP_NAME}:{' '}
              <span className="break-all font-mono">{sharedGlobals.prefix}</span>
            </>
          }
          items={copies.shared}
          nodeVersion={version}
        />
      )}

      {removing !== null && (
        <RemoveDialog
          name={removing}
          nodeVersion={version}
          bins={packages.find((p) => p.name === removing)?.bins ?? []}
          onClose={() => setRemoving(null)}
          onConfirm={() => {
            void start({ kind: 'global-uninstall', toolchain: 'node', nodeVersion: version, package: removing });
            setRemoving(null);
          }}
        />
      )}
    </section>
  );
}

function RemoveDialog({
  name,
  nodeVersion,
  bins,
  onClose,
  onConfirm,
}: {
  name: string;
  nodeVersion: string;
  bins: string[];
  onClose: () => void;
  onConfirm: () => void;
}) {
  return (
    <Modal title={`Remove ${name}`} onRequestClose={onClose}>
      <div className="flex flex-col gap-4">
        <p className="m-0 text-[14px] leading-relaxed">
          Remove <span className="font-mono">{name}</span> from Node <span className="font-mono">v{nodeVersion}</span>?
        </p>
        <p className="m-0 text-[13px] leading-relaxed text-[#a9b5b0]">
          {bins.length > 0 && <>Its commands ({bins.join(', ')}) stop working in that version. </>}
          Other Node versions and the shared npm folder are not touched.
        </p>
        <div className="flex justify-end gap-2">
          <button type="button" data-autofocus onClick={onClose} className={BUTTON}>
            Cancel
          </button>
          <button type="button" onClick={onConfirm} className={DANGER}>
            Remove
          </button>
        </div>
      </div>
    </Modal>
  );
}

function InstallForm({ nodeVersion }: { nodeVersion: string }) {
  const { start, cancel } = useJobs();
  const readOnly = useReadOnly();
  const [pkg, setPkg] = useState('');
  const [ver, setVer] = useState('');
  const [jobId, setJobId] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const job = useJob(jobId);
  const pkgId = useId();
  const verId = useId();
  const pkgErrId = useId();
  const verErrId = useId();

  const running = starting || (job !== undefined && isActive(job));
  const stopped = !running && (job?.state === 'failed' || job?.state === 'cancelled') ? job : null;
  const pkgError = pkg.trim() === '' ? null : validatePackageName(pkg);
  const verError = validateSpec(ver);
  const ok = pkg.trim() !== '' && pkgError === null && verError === null;

  useEffect(() => {
    if (job?.state === 'succeeded') {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- clears the form once the install job has succeeded
      setPkg('');
      setVer('');
      setJobId(null); // the toast says what happened
    }
  }, [job?.state]);

  const submit = async () => {
    if (!ok || running) return;
    setStarting(true);
    try {
      setJobId(
        await start(
          {
            kind: 'global-install',
            toolchain: 'node',
            nodeVersion,
            package: pkg.trim(),
            spec: ver.trim() === '' ? null : ver.trim(),
          },
          { watch: 'errors' },
        ),
      );
    } finally {
      setStarting(false);
    }
  };

  return (
    <form
      aria-label="Install a tool"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
      className="flex flex-col gap-3 border-t border-line pt-4"
    >
      <h3 className="text-[13px] font-semibold">Install a tool</h3>
      <div className="flex flex-wrap items-start gap-3">
        <div className="flex min-w-48 flex-[2_1_14rem] flex-col gap-1">
          <label htmlFor={pkgId} className="text-[12px] text-muted">
            Package
          </label>
          <input
            id={pkgId}
            type="text"
            value={pkg}
            disabled={running || readOnly}
            placeholder="typescript or @angular/cli"
            autoComplete="off"
            spellCheck={false}
            aria-invalid={pkgError !== null}
            aria-describedby={pkgError ? pkgErrId : undefined}
            onChange={(e) => {
              setPkg(e.target.value);
              setJobId(null);
            }}
            className={INPUT}
          />
        </div>
        <div className="flex min-w-32 flex-[1_1_8rem] flex-col gap-1">
          <label htmlFor={verId} className="text-[12px] text-muted">
            Version (optional)
          </label>
          <input
            id={verId}
            type="text"
            value={ver}
            disabled={running || readOnly}
            placeholder="latest"
            autoComplete="off"
            spellCheck={false}
            aria-invalid={verError !== null}
            aria-describedby={verError ? verErrId : undefined}
            onChange={(e) => {
              setVer(e.target.value);
              setJobId(null);
            }}
            className={INPUT}
          />
        </div>
        <ActionButton type="submit" disabled={!ok || running} className={`${PRIMARY} mt-[22px] !h-10`}>
          Install
        </ActionButton>
      </div>
      {pkgError && (
        <p id={pkgErrId} role="alert" className="m-0 text-[12px] text-[#ffb4b4]">
          {pkgError}
        </p>
      )}
      {verError && (
        <p id={verErrId} role="alert" className="m-0 text-[12px] text-[#ffb4b4]">
          {verError}
        </p>
      )}
      <p className="m-0 text-[12px] text-muted">Installs into Node v{nodeVersion}</p>

      {running && job && (
        <div className="flex flex-col gap-3">
          <JobProgress job={job} />
          <div>
            <button type="button" onClick={() => cancel(job.jobId)} className={BUTTON}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {stopped &&
        (stopped.state === 'cancelled' ? (
          <p role="status" className="m-0 text-[13px]">
            Cancelled. Nothing was changed.
          </p>
        ) : (
          <ErrorBlock error={stopped.error} />
        ))}
    </form>
  );
}

function ErrorBlock({ error }: { error: JobError | null }) {
  const t = errorText(error);
  return (
    <div role="alert" className="rounded-xl border border-danger/30 bg-danger/5 px-4 py-3">
      <p className="m-0 text-[14px] font-medium text-[#ffb4b4]">{t.title}</p>
      <p className="mt-1 break-words text-[13px]">{t.message}</p>
      {t.hint && <p className="mt-2 break-words font-mono text-[12px] text-muted">{t.hint}</p>}
    </div>
  );
}

function CopyGroup({
  title,
  note,
  items,
  nodeVersion,
}: {
  title: string;
  note: ReactNode;
  items: CopyCandidate[];
  nodeVersion: string;
}) {
  const { jobs, start } = useJobs();
  return (
    <section aria-label={title} className="flex flex-col gap-2 border-t border-line pt-4">
      <h3 className="text-[13px] font-semibold">{title}</h3>
      <p className="m-0 text-[12px] leading-relaxed text-muted">{note}</p>
      <ul className="m-0 flex list-none flex-col divide-y divide-line p-0">
        {items.map((c) => {
          const job = activeGlobalJob(jobs, nodeVersion, c.name);
          return (
            <li key={c.name} data-package={c.name} className="flex flex-wrap items-center gap-x-4 gap-y-2 py-2.5">
              <span className="min-w-0 flex-1 basis-48 break-all text-[14px] font-medium">{c.name}</span>
              <span className="font-mono text-[12px] text-[#a9b5b0]">{c.version ?? 'version unknown'}</span>
              <span className="text-[12px] text-muted">{c.from}</span>
              <div className="flex items-center gap-2">
                {job && (
                  <span role="status" className="text-[12px] text-muted">
                    Installing…
                  </span>
                )}
                <ActionButton
                  aria-label={`Install ${c.name} into Node v${nodeVersion}`}
                  disabled={job !== undefined}
                  onClick={() =>
                    void start({
                      kind: 'global-install',
                      toolchain: 'node',
                      nodeVersion,
                      package: c.name,
                      spec: c.version,
                    })
                  }
                  className={BUTTON}
                >
                  Install into Node v{nodeVersion}
                </ActionButton>
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
