import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { subscribeJobs } from '../api/jobs';
import {
  addProjectFolder,
  removeProjectFolder,
  scanProjects,
  type Project,
  type ProjectsReport,
} from '../api/projects';
import { BUTTON, PRIMARY } from '../components/Modal';
import { PageHeader } from '../components/Page';
import { Bone, ErrorPanel } from '../components/ScanStates';
import FoldersDialog from './projects/FoldersDialog';
import InstallCard from './projects/InstallCard';
import { matches, unsaidLine } from './projects/model';
import ProjectRows, { type OpenRow } from './projects/ProjectRows';

const sentence = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const QUIET = 'rounded text-[13px] text-muted underline-offset-2 hover:text-fg hover:underline';
const SEARCH_FROM = 8;
const FIRST_READY = 10;

type Scan = { status: 'loading' } | { status: 'error'; message: string } | { status: 'ready'; report: ProjectsReport };

/** Scans when it opens, on `rigg://changed`, and when asked. A rescan keeps showing the last answer. */
function useProjects() {
  const [scan, setScan] = useState<Scan>({ status: 'loading' });
  const runId = useRef(0);

  const rescan = useCallback(() => {
    const id = ++runId.current;
    void (async () => {
      let next: Scan;
      try {
        const report = await scanProjects();
        if (!Array.isArray(report?.projects)) throw new Error('The scan returned something unexpected.');
        next = { status: 'ready', report };
      } catch (e) {
        next = { status: 'error', message: sentence(e) };
      }
      if (id === runId.current) setScan(next);
    })();
  }, []);

  const retry = useCallback(() => {
    setScan({ status: 'loading' });
    rescan();
  }, [rescan]);

  useEffect(() => {
    rescan();
    let off: (() => void) | null = null;
    let disposed = false;
    void subscribeJobs({ onJob: () => {}, onChanged: rescan }).then(
      (unsubscribe) => {
        if (disposed) unsubscribe();
        else off = unsubscribe;
      },
      () => {}, // no event bus: Rescan still works
    );
    return () => {
      disposed = true;
      // eslint-disable-next-line react-hooks/exhaustive-deps -- runId is a run counter, not a DOM ref: bumping it at cleanup drops results that arrive late
      runId.current++;
      off?.();
    };
  }, [rescan]);

  return { scan, rescan, retry };
}

export default function Projects() {
  const { scan, rescan, retry } = useProjects();
  const [dialog, setDialog] = useState(false);
  const [busy, setBusy] = useState(false);
  const [folderError, setFolderError] = useState<string | null>(null);

  const change = async (command: () => Promise<unknown>) => {
    setBusy(true);
    setFolderError(null);
    try {
      // A cancelled picker answers null and changes nothing.
      if (await command()) rescan();
    } catch (e) {
      setFolderError(sentence(e));
    }
    setBusy(false);
  };
  const add = () => void change(addProjectFolder);

  const report = scan.status === 'ready' ? scan.report : null;
  const hasFolders = report !== null && report.folders.length > 0;

  return (
    <>
      <div className="flex items-start justify-between gap-4">
        <PageHeader eyebrow="Workspaces" title="Projects" description="Which Node.js each project needs." />
        {hasFolders && (
          <div className="flex items-center gap-4 pt-6">
            <button type="button" onClick={rescan} className={QUIET}>
              Rescan
            </button>
            <button
              type="button"
              onClick={() => {
                setFolderError(null);
                setDialog(true);
              }}
              className={BUTTON}
            >
              Folders
            </button>
          </div>
        )}
      </div>

      {scan.status === 'loading' && (
        <div role="status" aria-label="Looking at your folders" className="space-y-3">
          <Bone className="h-28" />
          <Bone className="h-10" />
          <Bone className="h-10" />
        </div>
      )}
      {scan.status === 'error' && (
        <ErrorPanel title="Couldn't look at your projects" message={scan.message} onRetry={retry} />
      )}
      {report && !hasFolders && (
        <section className="flex flex-col items-center gap-4 px-6 py-16 text-center">
          <p className="max-w-md text-[14px] leading-relaxed text-muted">
            Pick the folder your code is in to see which Node.js each project needs.
          </p>
          <button type="button" disabled={busy} onClick={add} className={PRIMARY}>
            Choose a folder
          </button>
          {folderError && (
            <p role="alert" className="text-[13px] text-danger">
              {folderError}
            </p>
          )}
        </section>
      )}
      {report && hasFolders && <List report={report} />}

      {dialog && report && (
        <FoldersDialog
          folders={report.folders}
          busy={busy}
          error={folderError}
          onAdd={add}
          onRemove={(path) => void change(() => removeProjectFolder(path))}
          onClose={() => setDialog(false)}
        />
      )}
    </>
  );
}

function List({ report }: { report: ProjectsReport }) {
  const { projects, installs, truncated } = report;
  const [open, setOpen] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const rows: OpenRow = { open, onToggle: (key) => setOpen((o) => (o === key ? null : key)) };
  const missing = projects.filter((p) => p.status === 'missing');
  const ready = projects.filter((p) => p.status === 'ready');
  const unsaid = projects.filter((p) => p.status === 'unset' || p.status === 'unclear');
  const searching = projects.length >= SEARCH_FROM && query.trim() !== '';
  const found = searching ? projects.filter((p) => matches(p, query)) : [];
  const listId = useId();

  return (
    <div className="flex flex-col gap-6">
      {truncated && (
        <p className="text-[13px] text-update">
          The search stopped early, so some projects may be missing. Pick a smaller folder.
        </p>
      )}
      {projects.length === 0 && <p className="text-[14px] text-muted">No projects in these folders.</p>}
      {missing.length > 0 && <InstallCard installs={installs} projects={missing} {...rows} />}
      {(ready.length > 0 || projects.length >= SEARCH_FROM) && (
        <section aria-labelledby={listId}>
          {/* One row for both lists, so the search box stays put (and focused) while typing. */}
          <div className="mb-2 flex min-h-9 items-center justify-between gap-4">
            <h2 id={listId} className="px-3 text-[14px] font-semibold">
              {searching ? (
                found.length > 0 ? (
                  `${found.length} found`
                ) : (
                  'Nothing matches'
                )
              ) : (
                <>
                  Ready <span className="font-normal text-muted">{ready.length}</span>
                </>
              )}
            </h2>
            {projects.length >= SEARCH_FROM && (
              <input
                type="search"
                aria-label="Search projects"
                placeholder="Search projects"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                className="h-9 w-56 rounded-[9px] border border-line-3 bg-bg px-3 text-[13px]"
              />
            )}
          </div>
          {searching ? <ProjectRows list="found" projects={found} {...rows} /> : <Ready projects={ready} {...rows} />}
        </section>
      )}
      {!searching && unsaid.length > 0 && <Unsaid projects={unsaid} {...rows} />}
    </div>
  );
}

function Ready({ projects, ...rows }: OpenRow & { projects: Project[] }) {
  const [all, setAll] = useState(false);
  return (
    <>
      <ProjectRows list="ready" projects={all ? projects : projects.slice(0, FIRST_READY)} {...rows} />
      {!all && projects.length > FIRST_READY && (
        <button type="button" onClick={() => setAll(true)} className={`${QUIET} px-3 py-2`}>
          Show {projects.length - FIRST_READY} more
        </button>
      )}
    </>
  );
}

/** The projects that name no version, or one that can't be understood: one quiet line until asked. */
function Unsaid({ projects, ...rows }: OpenRow & { projects: Project[] }) {
  const [shown, setShown] = useState(false);
  const them = projects.length === 1 ? 'it' : 'them';
  return (
    <div>
      <p className="px-3 text-[13px] text-muted">
        {unsaidLine(projects.length)}{' '}
        <button
          type="button"
          aria-expanded={shown}
          onClick={() => setShown(!shown)}
          className="rounded text-fg underline underline-offset-2"
        >
          {shown ? 'Hide' : 'Show'} {them}
        </button>
      </p>
      {shown && (
        <div className="mt-2">
          <ProjectRows list="unsaid" projects={projects} {...rows} />
        </div>
      )}
    </div>
  );
}
