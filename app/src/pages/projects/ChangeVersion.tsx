import { useState } from 'react';
import type { Project } from '../../api/projects';
import ActionButton from '../../components/ActionButton';
import { BUTTON } from '../../components/Modal';
import { isActive, useJob, useJobs } from '../../state/jobs';

/** "Change version" for one project: a small form that runs the `pin-project` job in its folder. */
export default function ChangeVersion({ project }: { project: Project }) {
  const [open, setOpen] = useState(false);
  const [spec, setSpec] = useState('');
  const [jobId, setJobId] = useState<string | null>(null);
  const { start } = useJobs();
  const job = useJob(jobId);
  const running = job !== undefined && isActive(job);

  if (!open || job?.state === 'succeeded') {
    return (
      <ActionButton
        onClick={() => {
          setSpec(project.spec ?? '');
          setJobId(null);
          setOpen(true);
        }}
        className={`${BUTTON} self-start`}
      >
        Change version
      </ActionButton>
    );
  }

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (running || spec.trim() === '') return;
        void start(
          { kind: 'pin-project', toolchain: 'node', dir: project.path, spec: spec.trim() },
          { watch: 'errors' },
        ).then(setJobId);
      }}
      className="flex flex-col gap-2"
    >
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-2 text-[13px]">
          Node.js version
          <input
            // eslint-disable-next-line jsx-a11y/no-autofocus -- the field appears because the user asked to type in it
            autoFocus
            value={spec}
            onChange={(e) => setSpec(e.target.value)}
            placeholder="24, 22.11 or lts/*"
            className="h-9 w-40 rounded-[9px] border border-line-3 bg-bg px-3 font-mono text-[13px]"
          />
        </label>
        <ActionButton type="submit" disabled={running || spec.trim() === ''} className={BUTTON}>
          {running ? 'Saving…' : 'Save'}
        </ActionButton>
        <button type="button" onClick={() => setOpen(false)} className={BUTTON}>
          Cancel
        </button>
      </div>
      {job?.state === 'failed' && job.error && (
        <p role="alert" className="text-[13px] text-danger">
          {job.error.message} {job.error.hint}
        </p>
      )}
    </form>
  );
}
