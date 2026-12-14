import { useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { ToolchainId } from '../api/toolchains';
import AddToolchainDialog from '../components/AddToolchainDialog';
import { ADD_BUTTON_CLASS, Bone, ErrorPanel, NoToolchains } from '../components/ScanStates';
import ToolchainLogo from '../components/ToolchainLogo';
import { TONE_TEXT } from '../components/tone';
import { useToolchains } from '../state/toolchains';
import { RescanButton } from './Home';
import Detail from './toolchains/Detail';
import { managementLabel, managementTone, presentToolchains } from './toolchains/model';

export default function Toolchains({
  selectedId,
  onSelect,
  now,
}: {
  /** Which toolchain to show. Falls back to the first one present when it is null or not present. */
  selectedId: ToolchainId | null;
  onSelect: (id: ToolchainId) => void;
  /** "Today" in UTC ms; defaults to the current time. Tests pin it. */
  now?: number;
}) {
  const { state, scanning, rescan } = useToolchains();
  const [adding, setAdding] = useState(false);
  const rail = useRef(new Map<ToolchainId, HTMLButtonElement>());

  if (state.status === 'loading') {
    return (
      <div role="status" aria-label="Scanning your toolchains" className="flex flex-wrap gap-6">
        <div aria-hidden="true" className="flex min-w-[220px] flex-1 flex-col gap-1.5">
          {[0, 1, 2, 3].map((i) => (
            <Bone key={i} className="h-[62px] rounded-xl" />
          ))}
        </div>
        <div aria-hidden="true" className="flex min-w-[320px] flex-[999_1_640px] flex-col gap-5">
          <Bone className="h-14 w-72" />
          <Bone className="h-52 rounded-card" />
          <Bone className="h-48 rounded-card" />
        </div>
      </div>
    );
  }

  if (state.status === 'error') {
    return (
      <div className="flex flex-col gap-6">
        <PageTitle />
        <ErrorPanel title="Couldn't scan your toolchains" message={state.message} onRetry={rescan} />
      </div>
    );
  }

  const all = state.report.toolchains;
  const present = presentToolchains(all);
  const addDialog = adding ? <AddToolchainDialog toolchains={all} onClose={() => setAdding(false)} /> : null;

  if (present.length === 0) {
    return (
      <div className="flex flex-col gap-6">
        <PageTitle action={<RescanButton scanning={scanning} onClick={rescan} />} />
        <NoToolchains
          action={
            <button type="button" onClick={() => setAdding(true)} className={ADD_BUTTON_CLASS}>
              + Add toolchain
            </button>
          }
        />
        {addDialog}
      </div>
    );
  }

  const selected = present.find((t) => t.id === selectedId) ?? present[0];

  const move = (e: KeyboardEvent, index: number) => {
    const last = present.length - 1;
    let next: number;
    if (e.key === 'ArrowDown' || e.key === 'ArrowRight') next = index === last ? 0 : index + 1;
    else if (e.key === 'ArrowUp' || e.key === 'ArrowLeft') next = index === 0 ? last : index - 1;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = last;
    else return;
    e.preventDefault();
    const id = present[next].id;
    onSelect(id);
    rail.current.get(id)?.focus();
  };

  return (
    <div className="flex flex-wrap items-start gap-6">
      <nav aria-label="Your toolchains" className="flex min-w-[220px] flex-1 flex-col gap-1.5">
        <p className="px-1 pb-2 font-mono text-[12px] uppercase tracking-[0.08em] text-muted">Toolchains</p>
        {present.map((t, i) => {
          const current = t.id === selected.id;
          return (
            <button
              key={t.id}
              ref={(el) => {
                if (el) rail.current.set(t.id, el);
                else rail.current.delete(t.id);
              }}
              type="button"
              aria-current={current ? 'true' : undefined}
              tabIndex={current ? 0 : -1}
              onClick={() => onSelect(t.id)}
              onKeyDown={(e) => move(e, i)}
              className={`flex items-center gap-3 rounded-xl border p-3 text-left transition-colors ${
                current ? 'border-accent/40 bg-raised' : 'border-line-2 hover:bg-raised'
              }`}
            >
              <ToolchainLogo id={t.id} size={34} />
              <span className="min-w-0 flex-1">
                <span className="block font-semibold">{t.name}</span>
                <span className={`mt-0.5 block text-[12px] ${TONE_TEXT[managementTone(t.management)]}`}>
                  {managementLabel(t)}
                </span>
              </span>
              <span className="font-mono text-[12px] text-[#a9b5b0]">{t.active?.version ?? ''}</span>
            </button>
          );
        })}
        <button
          type="button"
          onClick={() => setAdding(true)}
          className="mt-1.5 inline-flex h-10 items-center justify-center gap-2 rounded-control border border-dashed border-[#2a3430] text-[13px] font-medium text-[#a9b5b0] transition hover:text-fg"
        >
          <span aria-hidden="true">+</span> Add toolchain
        </button>
      </nav>
      {/* eslint-disable-next-line react-hooks/purity -- `now` is injected by tests; the app reads the clock at render on purpose */}
      <Detail key={selected.id} toolchain={selected} today={now ?? Date.now()} />
      {addDialog}
    </div>
  );
}

function PageTitle({ action }: { action?: ReactNode }) {
  return (
    <div className="flex flex-wrap items-end justify-between gap-4">
      <div>
        <p className="font-mono text-[12px] uppercase tracking-[0.08em] text-muted">Toolchains</p>
        <h1 className="mt-2 text-[30px] font-semibold leading-tight tracking-tight">Toolchains</h1>
      </div>
      {action}
    </div>
  );
}
