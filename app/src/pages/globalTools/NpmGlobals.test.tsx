import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import type { FakeJobRunner } from '../../api/fakeJobs';
import type { NodeGlobals, SharedGlobals } from '../../api/globalTools';
import { freshRunner, renderWithJobs } from '../../test/jobs';
import NpmGlobals from './NpmSection';

const GLOBALS: NodeGlobals[] = [
  {
    nodeVersion: '24.22.3',
    packages: [
      { name: 'typescript', version: '5.9.3', bins: ['tsc', 'tsserver'] },
      { name: '@angular/cli', version: '22.1.0', bins: ['ng'] },
    ],
  },
  {
    nodeVersion: '22.23.5',
    packages: [
      { name: 'typescript', version: '5.6.3', bins: ['tsc', 'tsserver'] },
      { name: 'nodemon', version: '3.1.10', bins: ['nodemon'] },
    ],
  },
  { nodeVersion: '20.19.5', packages: [] },
];
const SHARED: SharedGlobals = {
  prefix: 'C:\\Users\\dev\\AppData\\Roaming\\npm\\node_modules',
  packages: [
    { name: 'serve', version: '14.2.4', bins: ['serve'] },
    { name: 'typescript', version: '5.9.3', bins: ['tsc'] },
  ],
};

let runner: FakeJobRunner;
beforeEach(() => {
  runner = freshRunner(0);
});

const open = (props: Partial<Parameters<typeof NpmGlobals>[0]> = {}) =>
  renderWithJobs(
    <NpmGlobals nodeGlobals={GLOBALS} sharedGlobals={SHARED} activeVersion={null} riggDefault={null} {...props} />,
  );
const region = () => screen.getByRole('region', { name: 'npm global packages' });
const picker = () => within(region()).getByRole('combobox', { name: 'Node version' });
const tray = () => screen.getByRole('status', { name: 'Notifications' });
const list = (v: string) => within(region()).getByRole('list', { name: `Packages for Node v${v}` });
const requests = () => runner.list().map((j) => j.request);

describe('Node version picker', () => {
  it('defaults to the newest version when nothing is active or default', () => {
    open();
    expect(picker()).toHaveValue('24.22.3');
    expect(
      within(picker())
        .getAllByRole('option')
        .map((o) => o.textContent),
    ).toEqual(['Node v24.22.3', 'Node v22.23.5', 'Node v20.19.5']);
  });

  it('defaults to the active rigg version', () => {
    open({ activeVersion: '22.23.5', riggDefault: '20.19.5' });
    expect(picker()).toHaveValue('22.23.5');
    expect(list('22.23.5')).toBeInTheDocument();
  });

  it("then to rigg's default", () => {
    open({ riggDefault: '20.19.5' });
    expect(picker()).toHaveValue('20.19.5');
  });

  it('shows the packages of the picked version, and switches', async () => {
    const user = userEvent.setup();
    open();
    expect(
      within(list('24.22.3'))
        .getAllByRole('listitem')
        .map((li) => li.getAttribute('data-package')),
    ).toEqual(['@angular/cli', 'typescript']);
    await user.selectOptions(picker(), '22.23.5');
    expect(
      within(list('22.23.5'))
        .getAllByRole('listitem')
        .map((li) => li.getAttribute('data-package')),
    ).toEqual(['nodemon', 'typescript']);
    expect(screen.queryByRole('list', { name: 'Packages for Node v24.22.3' })).not.toBeInTheDocument();
  });

  it('keeps the pick when the data refreshes, and falls back when that version is gone', () => {
    const { rerender } = open();
    expect(picker()).toHaveValue('24.22.3');
    rerender(
      <NpmGlobals nodeGlobals={GLOBALS.slice(1)} sharedGlobals={SHARED} activeVersion={null} riggDefault={null} />,
    );
    expect(picker()).toHaveValue('22.23.5');
  });

  it('renders nothing without rigg Node versions', () => {
    open({ nodeGlobals: [] });
    expect(screen.queryByRole('region', { name: 'npm global packages' })).not.toBeInTheDocument();
  });
});

describe('rows', () => {
  it('shows name, version and commands of each package', () => {
    open();
    const row = within(list('24.22.3')).getByText('typescript').closest('li')!;
    expect(row).toHaveTextContent('5.9.3');
    expect(row).toHaveTextContent('tsc, tsserver');
    expect(within(row).getByRole('button', { name: 'Update typescript' })).toBeEnabled();
    expect(within(row).getByRole('button', { name: 'Remove typescript' })).toBeEnabled();
  });

  it('says so when the picked version has no packages', async () => {
    const user = userEvent.setup();
    open();
    await user.selectOptions(picker(), '20.19.5');
    expect(within(region()).getByText('No npm packages are installed for Node v20.19.5.')).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Packages for Node v20.19.5' })).not.toBeInTheDocument();
  });
});

describe('Update', () => {
  it('runs global-update for that version and package, and toasts', async () => {
    const user = userEvent.setup();
    open();
    await user.click(within(list('24.22.3')).getByRole('button', { name: 'Update typescript' }));
    expect(await within(tray()).findByText('Updated typescript to 6.0.2 for Node v24.22.3')).toBeInTheDocument();
    expect(requests()).toEqual([
      { kind: 'global-update', toolchain: 'node', nodeVersion: '24.22.3', package: 'typescript' },
    ]);
  });

  it('marks the row busy and disables its buttons while it runs', async () => {
    const user = userEvent.setup();
    runner = freshRunner(1);
    open();
    await user.click(within(list('24.22.3')).getByRole('button', { name: 'Update typescript' }));
    const row = within(list('24.22.3')).getByText('typescript').closest('li')!;
    expect(await within(row).findByText('Updating…')).toBeInTheDocument();
    expect(within(row).getByRole('button', { name: 'Update typescript' })).toBeDisabled();
    expect(within(row).getByRole('button', { name: 'Remove typescript' })).toBeDisabled();
    expect(within(list('24.22.3')).getByRole('button', { name: 'Update @angular/cli' })).toBeEnabled();
    runner.cancel(runner.list()[0].jobId);
  });

  it('shows the failure message in a toast', async () => {
    const user = userEvent.setup();
    runner.failAt('npm', { code: 'network', message: 'getaddrinfo ENOTFOUND registry.npmjs.org', hint: null });
    open();
    await user.click(within(list('24.22.3')).getByRole('button', { name: 'Update typescript' }));
    const t = await within(tray()).findByText("Couldn't update typescript for Node v24.22.3");
    expect(t).toBeInTheDocument();
    expect(within(tray()).getByText('getaddrinfo ENOTFOUND registry.npmjs.org')).toBeInTheDocument();
  });
});

describe('Remove', () => {
  const ask = async (user: ReturnType<typeof userEvent.setup>) => {
    await user.click(within(list('24.22.3')).getByRole('button', { name: 'Remove typescript' }));
    return screen.getByRole('dialog', { name: 'Remove typescript' });
  };

  it('asks first, naming the package and the Node version, and starts nothing yet', async () => {
    const user = userEvent.setup();
    open();
    const d = await ask(user);
    expect(d).toHaveTextContent('typescript');
    expect(d).toHaveTextContent('Node v24.22.3');
    expect(d).toHaveTextContent(/other Node versions .* are not touched/i);
    expect(requests()).toEqual([]);
  });

  it('Cancel closes the dialog and runs nothing', async () => {
    const user = userEvent.setup();
    open();
    const d = await ask(user);
    await user.click(within(d).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(requests()).toEqual([]);
  });

  it('Escape closes it too', async () => {
    const user = userEvent.setup();
    open();
    await ask(user);
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(requests()).toEqual([]);
  });

  it('confirming runs global-uninstall and toasts', async () => {
    const user = userEvent.setup();
    open();
    const d = await ask(user);
    await user.click(within(d).getByRole('button', { name: 'Remove' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(await within(tray()).findByText('Removed typescript from Node v24.22.3')).toBeInTheDocument();
    expect(requests()).toEqual([
      { kind: 'global-uninstall', toolchain: 'node', nodeVersion: '24.22.3', package: 'typescript' },
    ]);
  });
});

describe('Install a tool', () => {
  const pkgBox = () => within(region()).getByRole('textbox', { name: 'Package' });
  const verBox = () => within(region()).getByRole('textbox', { name: 'Version (optional)' });
  const install = () => within(region()).getByRole('button', { name: 'Install' });

  it('needs a package name before it can be installed', () => {
    open();
    expect(pkgBox()).toHaveValue('');
    expect(install()).toBeDisabled();
  });

  it('names the picked Node version', () => {
    open();
    expect(within(region()).getByText('Installs into Node v24.22.3')).toBeInTheDocument();
  });

  it('refuses an invalid package name early, with the reason', async () => {
    const user = userEvent.setup();
    open();
    await user.type(pkgBox(), 'Bad Name');
    expect(within(region()).getByRole('alert')).toHaveTextContent(/lowercase/);
    expect(pkgBox()).toBeInvalid();
    expect(install()).toBeDisabled();
    await user.clear(pkgBox());
    await user.type(pkgBox(), 'serve');
    expect(within(region()).queryByRole('alert')).not.toBeInTheDocument();
    expect(install()).toBeEnabled();
  });

  it('refuses an invalid version', async () => {
    const user = userEvent.setup();
    open();
    await user.type(pkgBox(), 'serve');
    await user.type(verBox(), '1.0&calc');
    expect(within(region()).getByRole('alert')).toHaveTextContent(/version/i);
    expect(verBox()).toBeInvalid();
    expect(install()).toBeDisabled();
    expect(requests()).toEqual([]);
  });

  it('installs the latest into the picked version, and clears the form', async () => {
    const user = userEvent.setup();
    open();
    await user.type(pkgBox(), '  serve ');
    await user.click(install());
    expect(await within(tray()).findByText('Installed serve 14.2.4 for Node v24.22.3')).toBeInTheDocument();
    expect(requests()).toEqual([
      { kind: 'global-install', toolchain: 'node', nodeVersion: '24.22.3', package: 'serve', spec: null },
    ]);
    await waitFor(() => expect(pkgBox()).toHaveValue(''));
  });

  it('passes the version as the spec', async () => {
    const user = userEvent.setup();
    open();
    await user.type(pkgBox(), 'serve');
    await user.type(verBox(), '13.0.0');
    await user.click(install());
    expect(await within(tray()).findByText('Installed serve 13.0.0 for Node v24.22.3')).toBeInTheDocument();
    expect(requests()[0]).toMatchObject({ package: 'serve', spec: '13.0.0' });
  });

  it('shows live progress: the npm and finish steps, the npm log lines, and Cancel', async () => {
    const user = userEvent.setup();
    runner = freshRunner(1);
    open();
    await user.type(pkgBox(), 'serve');
    await user.click(install());
    const steps = await within(region()).findByRole('list', { name: 'Install steps' });
    expect(
      within(steps)
        .getAllByRole('listitem')
        .map((li) => li.textContent?.replace(/\(.*\)|[✓!\d]/g, '').trim()),
    ).toEqual(['npm', 'Finish']);
    const log = await within(region()).findByRole('log', { name: 'npm output' });
    await waitFor(() => expect(within(log).getAllByText(/\S/).length).toBeGreaterThan(0));
    expect(within(region()).getByRole('button', { name: 'Cancel' })).toBeEnabled();
    expect(install()).toBeDisabled();
    expect(pkgBox()).toBeDisabled();
    runner.cancel(runner.list()[0].jobId);
  });

  it('Cancel stops it, says nothing was changed, and frees the form', async () => {
    const user = userEvent.setup();
    runner = freshRunner(1);
    open();
    await user.type(pkgBox(), 'serve');
    await user.click(install());
    await user.click(await within(region()).findByRole('button', { name: 'Cancel' }));
    expect(await within(region()).findByText('Cancelled. Nothing was changed.')).toBeInTheDocument();
    expect(runner.list()[0].state).toBe('cancelled');
    expect(pkgBox()).toBeEnabled();
    expect(pkgBox()).toHaveValue('serve');
    expect(install()).toBeEnabled();
  });

  it('shows the job error message when it fails, keeps the input, and clears the error on edit', async () => {
    const user = userEvent.setup();
    open();
    await user.type(pkgBox(), 'does-not-exist');
    await user.click(install());
    const alert = await within(region()).findByRole('alert');
    expect(alert).toHaveTextContent('does-not-exist');
    expect(alert).toHaveTextContent(/404/);
    expect(pkgBox()).toHaveValue('does-not-exist');
    await user.type(pkgBox(), 'x');
    expect(within(region()).queryByRole('alert')).not.toBeInTheDocument();
  });

  it('a failure shows the error inline, not as a toast', async () => {
    const user = userEvent.setup();
    open();
    await user.type(pkgBox(), 'does-not-exist');
    await user.click(install());
    await within(region()).findByRole('alert');
    expect(within(tray()).queryByText(/Couldn't install/)).not.toBeInTheDocument();
  });

  it('busy (the same request is already running) is shown calmly', async () => {
    const user = userEvent.setup();
    runner = freshRunner(1);
    runner.start({ kind: 'global-install', toolchain: 'node', nodeVersion: '24.22.3', package: 'serve', spec: null });
    open();
    await user.type(pkgBox(), 'serve');
    await user.click(install());
    expect(await within(region()).findByRole('alert')).toHaveTextContent('already queued or running');
    runner.cancel(runner.list()[0].jobId);
  });
});

describe('copy to this version', () => {
  it('lists packages other rigg versions have and the picked one lacks, with where from and the exact version', () => {
    open();
    const g = within(region()).getByRole('region', { name: 'In other Node versions' });
    const items = within(g).getAllByRole('listitem');
    expect(items).toHaveLength(1);
    expect(items[0]).toHaveTextContent('nodemon');
    expect(items[0]).toHaveTextContent('3.1.10');
    expect(items[0]).toHaveTextContent('Node v22.23.5');
  });

  it('lists the shared npm folder as outside rigg, minus what is already there, and says it is never changed', () => {
    open();
    const g = within(region()).getByRole('region', { name: 'Shared npm folder (outside rigg)' });
    expect(
      within(g)
        .getAllByRole('listitem')
        .map((li) => li.getAttribute('data-package')),
    ).toEqual(['serve']);
    expect(g).toHaveTextContent('14.2.4');
    expect(g).toHaveTextContent(SHARED.prefix);
    expect(g).toHaveTextContent(/never (changed|modified)/i);
  });

  it('omits a group with nothing to offer', () => {
    open({ sharedGlobals: null });
    expect(screen.queryByRole('region', { name: 'Shared npm folder (outside rigg)' })).not.toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'In other Node versions' })).toBeInTheDocument();
  });

  it('with a single rigg version there is no "other versions" group', () => {
    open({ nodeGlobals: [GLOBALS[0]] });
    expect(screen.queryByRole('region', { name: 'In other Node versions' })).not.toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Shared npm folder (outside rigg)' })).toBeInTheDocument();
  });

  it('Install into Node vX runs global-install with the exact version, and toasts', async () => {
    const user = userEvent.setup();
    open();
    const g = within(region()).getByRole('region', { name: 'In other Node versions' });
    await user.click(within(g).getByRole('button', { name: 'Install nodemon into Node v24.22.3' }));
    expect(await within(tray()).findByText('Installed nodemon 3.1.10 for Node v24.22.3')).toBeInTheDocument();
    expect(requests()).toEqual([
      { kind: 'global-install', toolchain: 'node', nodeVersion: '24.22.3', package: 'nodemon', spec: '3.1.10' },
    ]);
  });

  it('copies from the shared folder into the picked version', async () => {
    const user = userEvent.setup();
    open({ activeVersion: '20.19.5' });
    const g = within(region()).getByRole('region', { name: 'Shared npm folder (outside rigg)' });
    await user.click(within(g).getByRole('button', { name: 'Install serve into Node v20.19.5' }));
    await within(tray()).findByText('Installed serve 14.2.4 for Node v20.19.5');
    expect(requests()[0]).toMatchObject({ nodeVersion: '20.19.5', package: 'serve', spec: '14.2.4' });
  });

  it('an unknown source version installs the latest (spec null)', async () => {
    const user = userEvent.setup();
    open({
      nodeGlobals: [GLOBALS[0], { nodeVersion: '22.23.5', packages: [{ name: 'pm2', version: null, bins: ['pm2'] }] }],
    });
    const g = within(region()).getByRole('region', { name: 'In other Node versions' });
    expect(g).toHaveTextContent(/version unknown/i);
    await user.click(within(g).getByRole('button', { name: 'Install pm2 into Node v24.22.3' }));
    await waitFor(() => expect(requests()).toHaveLength(1));
    expect(requests()[0]).toMatchObject({ package: 'pm2', spec: null });
  });

  it('a failed copy shows the error message in a toast', async () => {
    const user = userEvent.setup();
    runner.failAt('npm', { code: 'io', message: 'EPERM: operation not permitted', hint: null });
    open();
    const g = within(region()).getByRole('region', { name: 'In other Node versions' });
    await user.click(within(g).getByRole('button', { name: 'Install nodemon into Node v24.22.3' }));
    expect(await within(tray()).findByText("Couldn't install nodemon for Node v24.22.3")).toBeInTheDocument();
    expect(within(tray()).getByText('EPERM: operation not permitted')).toBeInTheDocument();
  });
});
