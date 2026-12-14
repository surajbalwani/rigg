import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { applyFakeGlobals } from '../api/fakeJobs';
import type { GlobalToolsReport, NodeGlobals } from '../api/globalTools';
import { makeReport, makeTool } from '../test/builders';
import { freshRunner, renderWithJobs } from '../test/jobs';
import GlobalTools from './GlobalTools';

const scan = vi.hoisted(() => vi.fn());
const check = vi.hoisted(() => vi.fn());
vi.mock('../api/globalTools', () => ({ scanGlobalTools: scan, checkGlobalUpdates: check }));

const TS = makeTool({ id: 'typescript', name: 'TypeScript', package: 'typescript', bin: 'tsc' });
const GLOBALS: NodeGlobals[] = [
  { nodeVersion: '24.22.3', packages: [{ name: 'typescript', version: '5.9.3', bins: ['tsc'] }] },
  { nodeVersion: '22.23.5', packages: [{ name: 'nodemon', version: '3.1.10', bins: ['nodemon'] }] },
];
const BASE: GlobalToolsReport = makeReport([TS], { nodeGlobals: GLOBALS, sharedGlobals: null });

beforeEach(() => {
  freshRunner(0);
  scan.mockReset();
  check.mockReset();
  scan.mockImplementation(() => Promise.resolve(applyFakeGlobals(BASE)));
  check.mockResolvedValue({ updates: [], checkedMs: 1 });
});

const npm = () => screen.findByRole('region', { name: 'npm global packages' });

describe('the npm section on Global tools', () => {
  it('appears when rigg has Node versions, defaulting to the newest', async () => {
    renderWithJobs(<GlobalTools />);
    const r = await npm();
    expect(within(r).getByRole('combobox', { name: 'Node version' })).toHaveValue('24.22.3');
  });

  it('defaults to the active Node when it is a rigg one', async () => {
    scan.mockResolvedValue({
      ...BASE,
      node: { version: '22.23.5', path: 'C:\\rigg\\versions\\node\\22.23.5\\node.exe', source: 'rigg' },
    });
    renderWithJobs(<GlobalTools />);
    expect(within(await npm()).getByRole('combobox', { name: 'Node version' })).toHaveValue('22.23.5');
  });

  it('does not appear when there are no rigg Node versions (nothing the user lacks is listed)', async () => {
    scan.mockResolvedValue({ ...BASE, nodeGlobals: [] });
    renderWithJobs(<GlobalTools />);
    await screen.findByText('TypeScript');
    expect(screen.queryByRole('region', { name: 'npm global packages' })).not.toBeInTheDocument();
  });

  it('refreshes the packages after a finished global job, without dropping to the skeleton', async () => {
    const user = userEvent.setup();
    renderWithJobs(<GlobalTools />);
    const r = await npm();
    const typed = within(r).getByRole('textbox', { name: 'Package' });
    await user.type(typed, 'half-typed');
    await user.click(within(r).getByRole('button', { name: 'Remove typescript' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Remove' }));
    await within(screen.getByRole('status', { name: 'Notifications' })).findByText(
      'Removed typescript from Node v24.22.3',
    );
    await waitFor(() => expect(scan).toHaveBeenCalledTimes(2));
    expect(
      await within(await npm()).findByText('No npm packages are installed for Node v24.22.3.'),
    ).toBeInTheDocument();
    expect(screen.queryByRole('status', { name: 'Scanning your tools' })).not.toBeInTheDocument();
    expect(within(await npm()).getByRole('textbox', { name: 'Package' })).toHaveValue('half-typed'); // same form, not remounted
  });

  it('shows an installed package in the new data after Install', async () => {
    const user = userEvent.setup();
    renderWithJobs(<GlobalTools />);
    const r = await npm();
    await user.type(within(r).getByRole('textbox', { name: 'Package' }), 'serve');
    await user.click(within(r).getByRole('button', { name: 'Install' }));
    const list = await within(await npm()).findByRole('list', { name: 'Packages for Node v24.22.3' });
    await waitFor(() => expect(list.querySelector('[data-package="serve"]')).not.toBeNull());
    expect(scan).toHaveBeenCalledTimes(2);
  });
});
