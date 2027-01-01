import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { ReactNode } from 'react';
import { CloseIcon, LogoMark, MaximizeIcon, MinimizeIcon } from './Icons';
import { APP_NAME } from '../brand';

function WinButton({
  label,
  onClick,
  danger,
  children,
}: {
  label: string;
  onClick: () => void;
  danger?: boolean;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      onClick={onClick}
      className={`grid h-10 w-[46px] place-items-center text-muted transition-colors focus-visible:-outline-offset-2 ${
        danger ? 'hover:bg-[#E81123] hover:text-white' : 'hover:bg-white/[0.06] hover:text-fg'
      }`}
    >
      {children}
    </button>
  );
}

type Win = ReturnType<typeof getCurrentWindow>;
const run = (fn: (w: Win) => Promise<void>) => () => {
  if (isTauri()) void fn(getCurrentWindow());
};

export default function TitleBar() {
  return (
    <header
      data-tauri-drag-region
      className="flex h-10 shrink-0 select-none items-center justify-between border-b border-line bg-chrome"
    >
      <div data-tauri-drag-region className="flex items-center gap-2 pl-3.5">
        <LogoMark />
        <span data-tauri-drag-region className="text-[13px] font-semibold tracking-tight">
          {APP_NAME}
        </span>
      </div>
      <div className="flex">
        <WinButton label="Minimize" onClick={run((w) => w.minimize())}>
          <MinimizeIcon />
        </WinButton>
        <WinButton label="Maximize" onClick={run((w) => w.toggleMaximize())}>
          <MaximizeIcon />
        </WinButton>
        <WinButton label="Close" danger onClick={run((w) => w.close())}>
          <CloseIcon />
        </WinButton>
      </div>
    </header>
  );
}
