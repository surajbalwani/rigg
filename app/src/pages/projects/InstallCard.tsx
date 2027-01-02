import { useId, useState } from 'react';
import type { NeededInstall, Project } from '../../api/projects';
import ActionButton from '../../components/ActionButton';
import JobProgress from '../../components/JobProgress';
import { PRIMARY } from '../../components/Modal';
import { isActive, useJobs } from '../../state/jobs';
import { installJobs, installLabel, installLine, missingHeading } from './model';
import ProjectRows, { type OpenRow } from './ProjectRows';

const FIRST = 5;

/** What is missing, the one button that installs it all, and the projects waiting for it. */
export default function InstallCard({
  installs,
  projects,
  open,
  onToggle,
}: OpenRow & { installs: NeededInstall[]; projects: Project[] }) {
  const { jobs, start } = useJobs();
  const [all, setAll] = useState(false);
  const headingId = useId();
  const mine = installJobs(installs, jobs);
  const active = mine.filter((m) => isActive(m.job));
  const current = active.find((m) => m.job.state === 'running') ?? active[0];
  const failed = active.length === 0 ? mine.find((m) => m.job.state === 'failed') : undefined;

  const install = () => {
    for (const { spec } of installs) void start({ kind: 'install', toolchain: 'node', spec }, { watch: 'errors' });
  };

  return (
    <section aria-labelledby={headingId} className="rounded-card border border-line-2 bg-surface px-5 py-4">
      <div className="flex items-center justify-between gap-4">
        <div className="min-w-0">
          <h2 id={headingId} className="text-[16px] font-semibold">
            {missingHeading(projects.length)}
          </h2>
          <p className="mt-1 text-[13px] text-muted">{installLine(installs)}</p>
        </div>
        {!current && (
          <div className="shrink-0">
            <ActionButton onClick={install} className={PRIMARY}>
              {failed ? 'Try again' : installLabel(installs.length)}
            </ActionButton>
          </div>
        )}
      </div>
      {current && (
        <div className="mt-3 flex flex-col gap-2">
          <p className="text-[13px] font-medium">
            Installing Node.js {current.spec}
            {active.length > 1 && ` (${active.length - 1} more waiting)`}
          </p>
          <JobProgress job={current.job} />
        </div>
      )}
      {failed && (
        <p role="alert" className="mt-3 text-[13px] text-danger">
          {failed.job.error?.message} {failed.job.error?.hint}
        </p>
      )}
      <div className="mt-3 border-t border-line-2 pt-1">
        <ProjectRows
          list="missing"
          projects={all ? projects : projects.slice(0, FIRST)}
          open={open}
          onToggle={onToggle}
        />
        {!all && projects.length > FIRST && (
          <button
            type="button"
            onClick={() => setAll(true)}
            className="rounded px-3 py-2 text-[13px] text-muted underline-offset-2 hover:text-fg hover:underline"
          >
            Show {projects.length - FIRST} more
          </button>
        )}
      </div>
    </section>
  );
}
