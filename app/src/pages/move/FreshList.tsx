import { useId } from 'react';
import type { MoveScan } from '../../api/move';
import Card from './Card';
import { allTools, allVersions, goes } from './model';

/** Everything that goes, by name, before anything does. */
export default function FreshList({
  scan,
  onBack,
  onRemove,
}: {
  scan: MoveScan;
  onBack: () => void;
  onRemove: () => void;
}) {
  const auto = scan.groups.filter((g) => g.removal === 'auto');
  const manual = scan.groups.filter((g) => g.removal === 'manual');
  return (
    <Card title="This will be removed" onBack={onBack} main={{ label: 'Remove and start fresh', onClick: onRemove }}>
      <div className="mt-3 max-h-[46vh] overflow-y-auto">
        <Names label="Versions" items={allVersions(auto).map((v) => `Node ${v}`)} />
        <Names label="Global tools" items={allTools({ ...scan, groups: auto })} />
        <Names label="Programs" items={auto.map((g) => (g.source === 'node-installer' ? 'Node.js' : goes(g)))} />
        <Names label="You remove these yourself" items={manual.map(goes)} />
      </div>
    </Card>
  );
}

function Names({ label, items }: { label: string; items: string[] }) {
  const id = useId();
  if (items.length === 0) return null;
  return (
    <div className="mb-3 last:mb-0">
      <p id={id} className="text-[13px] font-semibold">
        {label}
      </p>
      <ul aria-labelledby={id} className="m-0 mt-1 flex list-none flex-wrap gap-1.5 p-0">
        {items.map((item) => (
          <li key={item} className="rounded-control border border-line-3 bg-raised px-2.5 py-1 text-[13px]">
            {item}
          </li>
        ))}
      </ul>
    </div>
  );
}
