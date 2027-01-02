import { useId } from 'react';
import type { Project } from '../../api/projects';
import ChangeVersion from './ChangeVersion';
import { statusText } from './model';

export interface OpenRow {
  /** Which row is open: the list it is in and the project's path. */
  open: string | null;
  onToggle: (key: string) => void;
}

/** A list of projects; clicking one opens its details under it. */
export default function ProjectRows({
  list,
  projects,
  open,
  onToggle,
}: OpenRow & { list: string; projects: Project[] }) {
  return (
    <ul className="m-0 list-none divide-y divide-line-2 p-0">
      {projects.map((p) => {
        const key = `${list}:${p.path}`;
        return <Row key={p.path} project={p} open={open === key} onToggle={() => onToggle(key)} />;
      })}
    </ul>
  );
}

function Row({ project: p, open, onToggle }: { project: Project; open: boolean; onToggle: () => void }) {
  const detailsId = useId();
  return (
    <li>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={open ? detailsId : undefined}
        onClick={onToggle}
        className={`flex w-full items-center gap-4 rounded-control px-3 py-2.5 text-left ${open ? 'bg-selected' : ''}`}
      >
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[14px] font-medium">{p.name}</span>
          <span className="block truncate font-mono text-[12px] text-muted">{p.path}</span>
        </span>
        <span className={`shrink-0 font-mono text-[12px] ${p.status === 'missing' ? 'text-update' : 'text-muted'}`}>
          {statusText(p)}
        </span>
      </button>
      {open && (
        <div id={detailsId} className="flex flex-col gap-3 px-3 pb-4 pt-3 text-[13px]">
          <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
            <dt className="text-muted">Folder</dt>
            <dd className="m-0 break-all font-mono text-[12px]">{p.path}</dd>
            <dt className="text-muted">Needs</dt>
            <dd className="m-0 font-mono text-[12px]">{p.spec ?? 'Nothing is set'}</dd>
            {p.file && (
              <>
                <dt className="text-muted">Set in</dt>
                <dd className="m-0 break-all font-mono text-[12px]">{p.file}</dd>
              </>
            )}
            {p.version && (
              <>
                <dt className="text-muted">Runs</dt>
                <dd className="m-0 font-mono text-[12px]">Node.js {p.version}</dd>
              </>
            )}
          </dl>
          <ChangeVersion project={p} />
        </div>
      )}
    </li>
  );
}
