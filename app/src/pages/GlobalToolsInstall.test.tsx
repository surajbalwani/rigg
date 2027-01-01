import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactElement } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { GlobalToolsReport, NodeGlobals } from '../api/globalTools';
import type { JobRequest } from '../api/jobs';
import { JobsContext, type JobsValue } from '../state/jobs';
import type { JobView } from '../state/jobsReducer';
import { makeMissing, makeReport, makeTool } from '../test/builders';
import GlobalTools from './GlobalTools';
import type { Suggestion } from './globalTools/suggestions';

const scan = vi.hoisted(() => vi.fn());
const check = vi.hoisted(() => vi.fn());
vi.mock('../api/globalTools', () => ({ scanGlobalTools: scan, checkGlobalUpdates: check }));

const TS = makeTool({ id: 'typescript', name: 'TypeScript', package: 'typescript', bin: 'tsc' });
const NX = makeMissing({ id: 'nx', name: 'Nx', package: 'nx', bin: 'nx', group: 'framework' });
const GLOBALS: NodeGlobals[] = [
  { nodeVersion: '24.22.3', packages: [{ name: 'typescript', version: '5.9.3', bins: ['tsc'] }] },
  { nodeVersion: '22.23.5', packages: [] },
];
const REPORT: GlobalToolsReport = makeReport([TS, NX], { nodeGlobals: GLOBALS });
const SUGGESTIONS: Suggestion[] = [
  { toolId: 'nx', toolName: 'Nx', projectPath: '~\\code\\web', reason: 'uses `nx` in package.json scripts' },
];
const NX_REQUEST: JobRequest = {
  kind: 'global-install',
  toolchain: 'node',
  nodeVersion: '24.22.3',
  package: 'nx',
  spec: null,
};

const start = vi.fn<JobsValue['start']>();

function job(over: Partial<JobView>): JobView {
  return {
    jobId: 'j1',
    request: NX_REQUEST,
    version: null,
    state: 'running',
    stage: null,
    seen: [],
    progress: null,
    step: null,
    logs: [],
    result: null,
    error: null,
    settled: false,
    watch: null,
    offerDefault: false,
    ...over,
  };
}

function renderPage(ui: ReactElement, jobs: JobView[] = []) {
  const value: JobsValue = { jobs, notices: [], nodeEpoch: 0, start, cancel: () => {}, dismissNotice: () => {} };
  return render(<JobsContext.Provider value={value}>{ui}</JobsContext.Provider>);
}

beforeEach(() => {
  start.mockReset();
  start.mockResolvedValue('j1');
  scan.mockReset();
  check.mockReset();
  scan.mockResolvedValue(REPORT);
  check.mockResolvedValue({ updates: [], checkedMs: 1 });
});

const openDrawer = async (user: ReturnType<typeof userEvent.setup>) => {
  await screen.findByText('TypeScript');
  await user.click(screen.getByRole('button', { name: 'Add a tool' }));
  return screen.getByRole('dialog', { name: 'Add a tool' });
};

describe('"Add a tool" drawer, npm tool with rigg Node versions', () => {
  it('offers an enabled "Install into Node v{X}" that starts the exact global-install request', async () => {
    const user = userEvent.setup();
    renderPage(<GlobalTools />);
    const d = await openDrawer(user);
    const btn = within(d).getByRole('button', { name: 'Install Nx into Node v24.22.3' });
    expect(btn).toBeEnabled();
    expect(btn).toHaveTextContent('Install into Node v24.22.3');
    expect(btn).not.toHaveAttribute('title');
    await user.click(btn);
    expect(start).toHaveBeenCalledTimes(1);
    expect(start.mock.calls[0][0]).toEqual(NX_REQUEST);
  });

  it('uses the same version the npm section starts on (the active rigg Node)', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue({ ...REPORT, node: { version: '22.23.5', path: 'C:\\rigg\\node.exe', source: 'rigg' } });
    renderPage(<GlobalTools />);
    const section = await screen.findByRole('region', { name: 'npm global packages' });
    expect(within(section).getByRole('combobox', { name: 'Node version' })).toHaveValue('22.23.5');
    const d = await openDrawer(user);
    await user.click(within(d).getByRole('button', { name: 'Install Nx into Node v22.23.5' }));
    expect(start.mock.calls[0][0]).toEqual({ ...NX_REQUEST, nodeVersion: '22.23.5' });
  });

  it('shows "Installing…" and disables the button while that job runs', async () => {
    const user = userEvent.setup();
    renderPage(<GlobalTools />, [job({ state: 'running' })]);
    const d = await openDrawer(user);
    const btn = within(d).getByRole('button', { name: /Installing Nx/ });
    expect(btn).toBeDisabled();
    expect(btn).toHaveTextContent('Installing…');
  });

  it('is enabled again once that job is finished', async () => {
    const user = userEvent.setup();
    renderPage(<GlobalTools />, [job({ state: 'succeeded' })]);
    const d = await openDrawer(user);
    expect(within(d).getByRole('button', { name: 'Install Nx into Node v24.22.3' })).toBeEnabled();
  });
});

describe('"Needed by your projects" note', () => {
  it('offers the same real Install button', async () => {
    const user = userEvent.setup();
    renderPage(<GlobalTools suggestions={SUGGESTIONS} />);
    await screen.findByText('TypeScript');
    await user.click(screen.getByRole('button', { name: /1 tool is needed/ }));
    const item = within(screen.getByRole('list', { name: 'Tools your projects need' })).getByRole('listitem');
    await user.click(within(item).getByRole('button', { name: 'Install Nx into Node v24.22.3' }));
    expect(start.mock.calls[0][0]).toEqual(NX_REQUEST);
  });

  it('shows "Installing…" while the job runs', async () => {
    const user = userEvent.setup();
    renderPage(<GlobalTools suggestions={SUGGESTIONS} />, [job({ state: 'queued' })]);
    await screen.findByText('TypeScript');
    await user.click(screen.getByRole('button', { name: /1 tool is needed/ }));
    const item = within(screen.getByRole('list', { name: 'Tools your projects need' })).getByRole('listitem');
    expect(within(item).getByRole('button', { name: /Installing Nx/ })).toBeDisabled();
  });

  it('names the installer for a non-npm tool and has no button for it', async () => {
    const user = userEvent.setup();
    const rg = makeMissing({
      id: 'ripgrep',
      name: 'ripgrep',
      package: null,
      bin: 'rg',
      ecosystem: 'cargo',
      toolchain: 'rust',
    });
    scan.mockResolvedValue({
      ...REPORT,
      tools: [TS, rg],
      ecosystems: [...REPORT.ecosystems, { id: 'cargo', available: true, count: 0 }],
    });
    renderPage(
      <GlobalTools
        suggestions={[
          { toolId: 'ripgrep', toolName: 'ripgrep', projectPath: '~\\code\\cli', reason: 'has a Cargo.toml' },
        ]}
      />,
    );
    await screen.findByText('TypeScript');
    await user.click(screen.getByRole('button', { name: /1 tool is needed/ }));
    const item = within(screen.getByRole('list', { name: 'Tools your projects need' })).getByRole('listitem');
    expect(within(item).queryByRole('button', { name: /Install/ })).not.toBeInTheDocument();
    expect(item).toHaveTextContent('Install with cargo install');
  });

  it('without a rigg Node version there is no button, only the hint', async () => {
    const user = userEvent.setup();
    scan.mockResolvedValue({ ...REPORT, nodeGlobals: [] });
    renderPage(<GlobalTools suggestions={SUGGESTIONS} />);
    await screen.findByText('TypeScript');
    await user.click(screen.getByRole('button', { name: /1 tool is needed/ }));
    const item = within(screen.getByRole('list', { name: 'Tools your projects need' })).getByRole('listitem');
    expect(within(item).queryByRole('button', { name: /Install/ })).not.toBeInTheDocument();
    expect(item).toHaveTextContent('Needs a Node version installed by rigg');
    await waitFor(() => expect(start).not.toHaveBeenCalled());
  });
});
