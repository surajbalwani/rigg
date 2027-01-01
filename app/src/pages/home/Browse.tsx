import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { asSetupError, openInstallPage, SetupCallError } from '../../api/setup';
import type { Toolchain, ToolchainId } from '../../api/toolchains';
import { APP_NAME } from '../../brand';
import ActionButton from '../../components/ActionButton';
import InstallDialog from '../../components/InstallDialog';
import { BUTTON, PRIMARY } from '../../components/Modal';
import ToolchainLogo from '../../components/ToolchainLogo';
import { Command } from '../move/Command';
import { canInstall, isPresent } from '../toolchains/model';

/** One line on what it is, for the ones the app can install. */
const ABOUT: Partial<Record<ToolchainId, string>> = { node: 'JavaScript runtime, with npm' };

/** Package names in winget, which comes with Windows. */
const WINGET: Partial<Record<ToolchainId, string>> = {
  dotnet: 'Microsoft.DotNet.SDK.10',
  python: 'Python.Python.3.14',
  java: 'EclipseAdoptium.Temurin.25.JDK',
  go: 'GoLang.Go',
  rust: 'Rustlang.Rustup',
  bun: 'Oven-sh.Bun',
  deno: 'DenoLand.Deno',
};

/** Every toolchain the app knows: the ones it installs first, then the rest with how to get them. */
export default function Browse({
  toolchains,
  initial,
  now,
}: {
  toolchains: Toolchain[];
  /** The row whose steps are open at first. */
  initial: ToolchainId | null;
  now: number;
}) {
  const [opened, setOpened] = useState(initial);
  const [installing, setInstalling] = useState<Toolchain | null>(null);
  return (
    <div className="flex flex-col gap-8">
      <Group title={`Install with ${APP_NAME}`}>
        {toolchains
          .filter((t) => canInstall(t.id))
          .map((t) => (
            <li key={t.id} className={ROW}>
              <div className="flex items-center gap-3.5">
                <ToolchainLogo id={t.id} size={34} />
                <div className="min-w-0 flex-1">
                  <p className="text-[14px] font-medium">{t.name}</p>
                  <span className="text-[13px] text-muted">{ABOUT[t.id]}</span>
                </div>
                {isPresent(t) && <Installed />}
                <ActionButton
                  aria-label={isPresent(t) ? `Add version: ${t.name}` : `Install ${t.name}`}
                  onClick={() => setInstalling(t)}
                  className={isPresent(t) ? BUTTON : PRIMARY}
                >
                  {isPresent(t) ? 'Add version' : 'Install'}
                </ActionButton>
              </div>
            </li>
          ))}
      </Group>
      <Group title="Install it yourself for now">
        {toolchains
          .filter((t) => !canInstall(t.id))
          .map((t) => (
            <ByHand
              key={t.id}
              toolchain={t}
              open={opened === t.id}
              onToggle={() => setOpened(opened === t.id ? null : t.id)}
            />
          ))}
      </Group>
      {installing && <InstallDialog toolchain={installing} today={now} onClose={() => setInstalling(null)} />}
    </div>
  );
}

const ROW = 'border-b border-line-2 px-5 py-3 last:border-b-0';
const Installed = () => <span className="text-[13px] text-muted">Installed</span>;

function Group({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <section aria-labelledby={id}>
      <h2 id={id} className="mb-3 text-[14px] text-muted">
        {title}
      </h2>
      <ul className="m-0 list-none rounded-card border border-line-2 bg-[#0d1110] p-0">{children}</ul>
    </section>
  );
}

function ByHand({ toolchain: t, open, onToggle }: { toolchain: Toolchain; open: boolean; onToggle: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const steps = useId();
  const row = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (open) row.current?.scrollIntoView?.({ block: 'nearest' }); // the row can be below what fits
  }, [open]);
  const visit = async () => {
    setError(null);
    try {
      await openInstallPage(t.id);
    } catch (e) {
      setError((e instanceof SetupCallError ? e.error : asSetupError(e)).message);
    }
  };
  return (
    <li ref={row} className={ROW}>
      <div className="flex min-h-9 items-center gap-3.5">
        <ToolchainLogo id={t.id} size={34} />
        <p className="min-w-0 flex-1 text-[14px] font-medium">{t.name}</p>
        {isPresent(t) ? (
          <Installed />
        ) : (
          <button
            type="button"
            aria-label={`How to install ${t.name}`}
            aria-expanded={open}
            aria-controls={open ? steps : undefined}
            onClick={onToggle}
            className={BUTTON}
          >
            How to install
          </button>
        )}
      </div>
      {open && !isPresent(t) && (
        <div id={steps} className="pb-2 pl-12 pt-2">
          <span className="text-[13px] text-muted">Run this in a terminal:</span>
          <Command command={`winget install --id ${WINGET[t.id]} -e`} />
          <div className="mt-3 flex flex-wrap items-center gap-3">
            <span className="text-[13px] text-muted">Or get the installer:</span>
            <button type="button" onClick={() => void visit()} className={BUTTON}>
              Open the download page
            </button>
          </div>
          {error && (
            <span role="alert" className="mt-2 block text-[13px] text-danger">
              {error}
            </span>
          )}
        </div>
      )}
    </li>
  );
}
