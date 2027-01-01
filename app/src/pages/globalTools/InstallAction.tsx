import { useState } from 'react';
import type { ToolReport } from '../../api/globalTools';
import { useJobs } from '../../state/jobs';
import ActionButton from '../../components/ActionButton';
import { ECOSYSTEM } from './model';
import { activeGlobalJob } from './npmGlobals';
import { APP_NAME } from '../../brand';

type Target = Pick<ToolReport, 'name' | 'package' | 'ecosystem'>;

const BUTTON =
  'h-8 min-w-20 whitespace-nowrap rounded-[9px] border border-[#3a4642] bg-[#141a18] px-3 text-[13px] font-semibold transition hover:brightness-125 disabled:cursor-default disabled:opacity-60 disabled:hover:brightness-100';

/**
 * What can be done about a tool the user does not have, said honestly:
 * - an npm tool, with a rigg Node version: a real "Install into Node vX" button;
 * - an npm tool, no rigg Node version: a muted hint (npm installs need one);
 * - any other ecosystem: a muted hint naming the tool that installs it (rigg does not).
 * `nodeVersion` is `defaultInstallVersion(...)`, the same version the npm section starts on.
 */
export default function InstallAction({ tool, nodeVersion }: { tool: Target; nodeVersion: string | null }) {
  const { jobs, start } = useJobs();
  const [starting, setStarting] = useState(false);

  // A runtime that is not an npm package (Bun, Deno): rigg cannot install it and no manager of ours does.
  if (tool.ecosystem === 'npm' && tool.package === null) return null;
  if (tool.ecosystem !== 'npm') {
    return (
      <span className="text-right text-[12px] text-muted">Install with {ECOSYSTEM[tool.ecosystem].installWith}</span>
    );
  }
  if (nodeVersion === null) {
    return <span className="text-right text-[12px] text-muted">Needs a Node version installed by {APP_NAME}</span>;
  }

  const pkg: string = tool.package ?? '';
  const busy = starting || activeGlobalJob(jobs, nodeVersion, pkg) !== undefined;
  const install = async () => {
    setStarting(true);
    try {
      await start(
        { kind: 'global-install', toolchain: 'node', nodeVersion, package: pkg, spec: null },
        { watch: 'errors' },
      );
    } finally {
      setStarting(false);
    }
  };

  return (
    <ActionButton
      disabled={busy}
      aria-label={
        busy ? `Installing ${tool.name} into Node v${nodeVersion}` : `Install ${tool.name} into Node v${nodeVersion}`
      }
      onClick={() => void install()}
      className={BUTTON}
    >
      {busy ? 'Installing…' : `Install into Node v${nodeVersion}`}
    </ActionButton>
  );
}
