import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import type { FakeJobRunner } from '../api/fakeJobs';
import { fixtureToolchains } from '../api/fixtures/toolchains';
import { freshRunner, rescanSpy, renderWithJobs } from '../test/jobs';
import { makeSetup, makeShadow } from '../test/setupBuilders';
import { TODAY, makeToolchain, makeVersion } from '../test/toolchains';
import Detail from './toolchains/Detail';
import { notYet } from './toolchains/model';

const node = fixtureToolchains.toolchains.find((t) => t.id === 'node')!;
let runner: FakeJobRunner;

beforeEach(() => {
  runner = freshRunner();
});

const page = (t = node) => renderWithJobs(<Detail toolchain={t} today={TODAY} />);
const row = (version: string) =>
  within(screen.getByRole('region', { name: 'Installed' }))
    .getAllByRole('listitem')
    .find((li) => li.querySelector('span')?.textContent === version)!;
const tray = () => screen.getByRole('status', { name: 'Notifications' });
const idle = async () => {
  while (runner.list().some((j) => !j.finishedAt)) await new Promise((resolve) => setTimeout(resolve, 5));
};

describe('Install latest LTS', () => {
  it('one click shows progress inline, then a toast, then a rescan', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    page();
    await user.click(screen.getByRole('button', { name: 'Install latest LTS' }));
    const inline = await screen.findByRole('region', { name: 'Installing' });
    expect(inline).toHaveTextContent('Installing Node.js lts/*');
    expect(within(inline).getByRole('list', { name: 'Install steps' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Installing…' })).toBeDisabled();
    expect(within(tray()).queryByText(/installed/i)).not.toBeInTheDocument();

    expect(
      await within(tray()).findByText('Node.js 24.22.3 was already installed', undefined, { timeout: 5000 }),
    ).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Installing' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Install latest LTS' })).toBeEnabled();
    expect(rescanSpy).toHaveBeenCalled();
  }, 15000);

  it('the inline Cancel stops it and says nothing changed', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    page();
    await user.click(screen.getByRole('button', { name: 'Install latest LTS' }));
    const inline = await screen.findByRole('region', { name: 'Installing' });
    await user.click(within(inline).getByRole('button', { name: 'Cancel' }));
    expect(await within(tray()).findByText(/Cancelled: install/)).toBeInTheDocument();
    expect(within(tray()).getByText('Nothing was changed.')).toBeInTheDocument();
  }, 15000);

  it('a failure becomes an error toast that stays, with the root cause', async () => {
    runner.failAt('signature');
    const user = userEvent.setup();
    page();
    await user.click(screen.getByRole('button', { name: 'Install latest LTS' }));
    expect(
      await within(tray()).findByText("Couldn't install Node.js lts/*", undefined, { timeout: 5000 }),
    ).toBeInTheDocument();
    expect(within(tray()).getByText(/signature didn.t verify/)).toBeInTheDocument();
  }, 15000);

  it('busy (the same install is already running elsewhere) is a calm "Already in progress" toast', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    page();
    runner.start({ kind: 'install', toolchain: 'node', spec: 'lts/*' }); // started outside this window
    await user.click(screen.getByRole('button', { name: 'Install latest LTS' }));
    expect(await within(tray()).findByText('Already in progress')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Install latest LTS' })).toBeEnabled();
  }, 15000);
});

describe('Set default', () => {
  it('shows "Setting default..." on the row while it runs, then a toast', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    page();
    await user.click(within(row('22.23.5')).getByRole('button', { name: 'Set default' }));
    expect(within(row('22.23.5')).getByRole('button', { name: 'Setting default…' })).toBeDisabled();
    expect(within(row('22.23.5')).queryByRole('button', { name: 'Uninstall' })).not.toBeInTheDocument();
    expect(await within(tray()).findByText("rigg's default is now v22.23.5")).toBeInTheDocument();
    expect(rescanSpy).toHaveBeenCalled();
    await waitFor(() => expect(within(row('22.23.5')).getByRole('button', { name: 'Set default' })).toBeEnabled());
  });
});

describe('Uninstall', () => {
  it('asks first, naming the version and its folder; Cancel changes nothing', async () => {
    const user = userEvent.setup();
    page();
    await user.click(within(row('22.23.5')).getByRole('button', { name: 'Uninstall' }));
    const dialog = screen.getByRole('dialog', { name: 'Uninstall Node.js 22.23.5?' });
    expect(dialog).toHaveTextContent('rigg\\versions\\node\\22.23.5');
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveFocus();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(runner.list()).toEqual([]);
  });

  it('confirming removes it: the dialog closes and a toast says so', async () => {
    const user = userEvent.setup();
    page();
    await user.click(within(row('22.23.5')).getByRole('button', { name: 'Uninstall' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Uninstall' }));
    expect(await within(tray()).findByText('Removed Node.js 22.23.5')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(rescanSpy).toHaveBeenCalled();
  });

  it('Escape closes the confirmation', async () => {
    const user = userEvent.setup();
    page();
    await user.click(within(row('22.23.5')).getByRole('button', { name: 'Uninstall' }));
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  describe("rigg's configured default (S4)", () => {
    const configured = () => {
      const t = {
        ...node,
        configuredDefault: '22.23.5',
        installed: node.installed.map((v) => ({ ...v, isDefault: v.version === '26.13.1' })),
      };
      return t;
    };

    it("says it is rigg's default up front and the confirm button removes it with force, no detour", async () => {
      const user = userEvent.setup();
      page(configured());
      await user.click(within(row('22.23.5')).getByRole('button', { name: 'Uninstall' }));
      const dialog = screen.getByRole('dialog', { name: 'Uninstall Node.js 22.23.5?' });
      expect(dialog).toHaveTextContent(
        "v22.23.5 is rigg's default. After uninstalling, no default is set until you choose another.",
      );
      await user.click(within(dialog).getByRole('button', { name: 'Uninstall' }));
      expect(runner.list()).toHaveLength(1);
      expect(runner.list()[0].request).toMatchObject({ kind: 'uninstall', version: '22.23.5', force: true });
      expect(await within(tray()).findByText('Removed Node.js 22.23.5')).toBeInTheDocument();
      expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    });

    it('a non-default version keeps the plain flow: no default note, no force', async () => {
      const user = userEvent.setup();
      page(configured());
      await user.click(within(row('20.19.5')).getByRole('button', { name: 'Uninstall' }));
      const dialog = screen.getByRole('dialog');
      expect(dialog).not.toHaveTextContent("rigg's default");
      await user.click(within(dialog).getByRole('button', { name: 'Uninstall' }));
      expect(runner.list()[0].request).not.toHaveProperty('force');
    });

    it('if an is-default refusal still comes back, the dialog uses its own sentence and never says "force"', async () => {
      const user = userEvent.setup();
      const t = configured();
      page(t);
      runner.start({ kind: 'set-default', toolchain: 'node', version: '22.23.5' });
      await idle();
      // Make the forced request fail like a race would: the core refuses even with force.
      const real = runner.start.bind(runner);
      runner.start = (req) => {
        if (req.kind === 'uninstall') {
          const r = real({ ...req, force: false });
          return r;
        }
        return real(req);
      };
      await user.click(within(row('22.23.5')).getByRole('button', { name: 'Uninstall' }));
      await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Uninstall' }));
      const alert = await screen.findByRole('alert');
      expect(alert).toHaveTextContent("Node.js 22.23.5 is rigg's default version.");
      expect(alert.textContent).not.toMatch(/force/i);
    });
  });

  it('the default version is refused with its hint, and can be removed anyway', async () => {
    const user = userEvent.setup();
    page();
    // The page still shows 22 as removable, but another window made it the default.
    runner.start({ kind: 'set-default', toolchain: 'node', version: '22.23.5' });
    await idle();
    await user.click(within(row('22.23.5')).getByRole('button', { name: 'Uninstall' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Uninstall' }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent("Node.js 22.23.5 is rigg's default version.");
    expect(alert).toHaveTextContent('Uninstalling it leaves no default set.');
    expect(alert.textContent).not.toMatch(/force/i); // the core's hint says "force"; the UI doesn't
    expect(within(screen.getByRole('dialog')).queryByRole('button', { name: 'Uninstall' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Uninstall anyway' }));
    expect(await within(tray()).findByText('Removed Node.js 22.23.5')).toBeInTheDocument();
    expect(within(tray()).getByText('It was the default, so no default is set now.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('another failure shows Close and Retry in the dialog, no toast', async () => {
    const user = userEvent.setup();
    page();
    runner.start({ kind: 'uninstall', toolchain: 'node', version: '22.23.5' });
    await idle();
    await user.click(within(row('22.23.5')).getByRole('button', { name: 'Uninstall' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Uninstall' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/isn.t installed by rigg/);
    expect(within(tray()).queryByText(/Couldn.t remove/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeEnabled();
    await user.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('while removing, the dialog cannot be dismissed', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    page();
    // Occupy the queue so the removal stays pending for a moment.
    runner.start({ kind: 'install', toolchain: 'node', spec: '18' });
    await user.click(within(row('22.23.5')).getByRole('button', { name: 'Uninstall' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Uninstall' }));
    expect(within(screen.getByRole('dialog')).getByRole('button', { name: 'Removing…' })).toBeDisabled();
    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    runner.cancel(runner.list()[0].jobId);
    expect(
      await within(tray()).findByText('Removed Node.js 22.23.5', undefined, { timeout: 5000 }),
    ).toBeInTheDocument();
  }, 15000);
});

describe('end-of-life suggestions', () => {
  it('"Move to 26" installs that line, then the toast offers Set as default', async () => {
    const user = userEvent.setup();
    page();
    await user.click(within(row('20.19.5')).getByRole('button', { name: 'Move to 26' }));
    const inline = await screen.findByRole('region', { name: 'Installing' });
    expect(inline).toHaveTextContent('Installing Node.js v26.13.1');
    expect(
      await within(tray()).findByText('Installed Node.js 26.13.1', undefined, { timeout: 8000 }),
    ).toBeInTheDocument();
    await user.click(within(tray()).getByRole('button', { name: 'Set as default' }));
    expect(await within(tray()).findByText("rigg's default is now v26.13.1")).toBeInTheDocument();
  }, 20000);

  it('only end-of-life rows have one', () => {
    page();
    expect(within(row('22.23.5')).queryByRole('button', { name: /Move to/ })).not.toBeInTheDocument();
    expect(within(row('24.22.3')).queryByRole('button', { name: /Move to/ })).not.toBeInTheDocument();
  });

  it('when rigg already has a version of that line, it offers to make it the default instead', async () => {
    const user = userEvent.setup();
    const eol = makeVersion({ version: '20.19.5', phase: 'eol', source: 'rigg', isDefault: false });
    const t = {
      ...node,
      installed: [
        ...node.installed.filter((v) => v.version !== '20.19.5'),
        eol,
        makeVersion({ version: '26.13.1', source: 'rigg', phase: 'active' }),
      ],
    };
    page(t);
    runner.start({ kind: 'uninstall', toolchain: 'node', version: '1.2.3' }); // keeps the queue warm; harmless
    await user.click(within(row('20.19.5')).getByRole('button', { name: 'Move to 26' }));
    expect(await within(tray()).findByText(/Couldn.t set the default|rigg's default is now/)).toBeInTheDocument();
  });
});

describe('everything else stays disabled', () => {
  it('a managed non-Node toolchain keeps disabled actions with an honest, milestone-free tooltip', async () => {
    const user = userEvent.setup();
    const py = makeToolchain('python', {
      management: 'managed',
      installed: [
        makeVersion({ version: '3.12.10', isDefault: true }),
        makeVersion({ version: '3.11.9', source: 'rigg' }),
      ],
    });
    page(py);
    expect(screen.queryByRole('button', { name: 'Install latest LTS' })).not.toBeInTheDocument();
    const install = screen.getByRole('button', { name: 'Install version' });
    expect(install).toHaveAttribute('aria-disabled', 'true');
    expect(install).toHaveAttribute('title', notYet(py.name));
    expect(install).toHaveAttribute(
      'title',
      expect.stringMatching(/^rigg can.t install .* yet\. Node\.js is the first toolchain it manages\.$/),
    );
    await user.click(install);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    const action = within(row('3.11.9')).getByRole('button', { name: 'Uninstall' });
    expect(action).toHaveAttribute('aria-disabled', 'true');
    expect(action).toHaveAttribute('title', notYet(py.name));
    expect(action.getAttribute('title')).not.toMatch(/milestone|\bM[0-9]\b/i);
    await user.click(action);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(runner.list()).toEqual([]);
  });

  it('a detected (read-only) Node has no install actions at all', () => {
    page(makeToolchain('node', { management: 'detected' }));
    expect(screen.queryByRole('button', { name: /Install/ })).not.toBeInTheDocument();
  });
});

describe('Adopt on outside rows', () => {
  const copied = makeToolchain('node', {
    management: 'managed',
    installed: [
      makeVersion({ version: '26.13.1', source: 'node-installer', path: 'C:\\Program Files\\nodejs' }),
      makeVersion({ version: '26.13.1', source: 'rigg', path: '~\\rigg\\versions\\node\\26.13.1' }),
      makeVersion({ version: '24.22.3', source: 'rigg', isDefault: true, path: '~\\rigg\\versions\\node\\24.22.3' }),
    ],
    active: makeVersion({ version: '24.22.3', source: 'rigg', isDefault: true }),
  });
  const outsideRow = () => within(screen.getByRole('region', { name: 'Installed' })).getAllByRole('listitem')[0];
  const shadow = makeShadow({
    dir: 'C:\\Program Files\\nodejs',
    fix: 'Uninstall Node.js from Windows Settings > Apps (after adopting it into rigg).',
    fixAdopted: 'Uninstall Node.js from Windows Settings > Apps.',
  });

  it('the rigg copy\'s "Not active" reason uses fixAdopted because its original is copied into rigg (A2)', () => {
    const t = makeToolchain('node', {
      management: 'managed',
      configuredDefault: '26.13.1',
      installed: [
        makeVersion({
          version: '26.13.1',
          source: 'node-installer',
          isDefault: true,
          path: 'C:\\Program Files\\nodejs\\node.exe',
        }),
        makeVersion({ version: '26.13.1', source: 'rigg', path: '~\\rigg\\versions\\node\\26.13.1' }),
      ],
    });
    renderWithJobs(<Detail toolchain={t} today={TODAY} />, makeSetup({ state: 'ready', shadowedBy: [shadow] }));
    const reason = screen.getByText(/^Not active: /);
    expect(reason).toHaveTextContent('Uninstall Node.js from Windows Settings > Apps.');
    expect(reason).not.toHaveTextContent('after adopting');
  });

  it('...but a not-adopted original keeps the plain fix in the reason', () => {
    const t = makeToolchain('node', {
      management: 'managed',
      configuredDefault: '24.22.3',
      installed: [
        makeVersion({
          version: '26.13.1',
          source: 'node-installer',
          isDefault: true,
          path: 'C:\\Program Files\\nodejs\\node.exe',
        }),
        makeVersion({ version: '24.22.3', source: 'rigg', path: '~\\rigg\\versions\\node\\24.22.3' }),
      ],
    });
    renderWithJobs(<Detail toolchain={t} today={TODAY} />, makeSetup({ state: 'ready', shadowedBy: [shadow] }));
    expect(screen.getByText(/^Not active: /)).toHaveTextContent('(after adopting it into rigg)');
  });

  it('Adopt opens the adopt dialog for that row and starts nothing yet', async () => {
    const user = userEvent.setup();
    page();
    await user.click(within(row('26.13.1')).getByRole('button', { name: 'Adopt' }));
    const d = screen.getByRole('dialog', { name: 'Adopt Node.js 26.13.1' });
    expect(await within(d).findByText('The original stays where it is; nothing is deleted.')).toBeInTheDocument();
    expect(runner.list()).toEqual([]);
  });

  it('closing the dialog leaves everything as it was', async () => {
    const user = userEvent.setup();
    page();
    await user.click(within(row('26.13.1')).getByRole('button', { name: 'Adopt' }));
    const d = screen.getByRole('dialog', { name: 'Adopt Node.js 26.13.1' });
    await within(d).findByText('The original stays where it is; nothing is deleted.');
    await user.click(within(d).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(runner.list()).toEqual([]);
  });

  it('an outside row whose version rigg also has says "copied into rigg" instead of offering Adopt', () => {
    page(copied);
    expect(within(outsideRow()).getByText('copied into rigg')).toBeInTheDocument();
    expect(within(outsideRow()).queryByRole('button')).not.toBeInTheDocument();
  });

  it('...and shows the Shadow fix while the original still shadows rigg', () => {
    renderWithJobs(<Detail toolchain={copied} today={TODAY} />, makeSetup({ state: 'ready', shadowedBy: [shadow] }));
    expect(within(outsideRow()).getByText('Uninstall Node.js from Windows Settings > Apps.')).toBeInTheDocument();
    expect(within(outsideRow()).queryByText(/after adopting/)).not.toBeInTheDocument();
  });

  it('...but no fix when nothing shadows it any more', () => {
    renderWithJobs(<Detail toolchain={copied} today={TODAY} />, makeSetup({ state: 'ready' }));
    expect(within(outsideRow()).getByText('copied into rigg')).toBeInTheDocument();
    expect(within(outsideRow()).queryByText(/Windows Settings/)).not.toBeInTheDocument();
  });

  it('the rigg copy is a normal rigg row and the outside row never offers Uninstall', () => {
    page(copied);
    const rows = within(screen.getByRole('region', { name: 'Installed' })).getAllByRole('listitem');
    expect(within(rows[1]).getByRole('button', { name: 'Uninstall' })).toBeInTheDocument();
    expect(within(rows[0]).queryByRole('button', { name: 'Uninstall' })).not.toBeInTheDocument();
  });

  it('a detected (read-only) toolchain gets no Adopt', () => {
    page(
      makeToolchain('dotnet', {
        management: 'detected',
        installed: [makeVersion({ source: 'dotnet-installer', version: '10.0.401' })],
      }),
    );
    expect(screen.queryByRole('button', { name: 'Adopt' })).not.toBeInTheDocument();
  });

  it('after adopting, the toast carries the next step and the page rescans', async () => {
    const user = userEvent.setup();
    const setup = makeSetup({ state: 'ready', shadowedBy: [shadow] });
    renderWithJobs(<Detail toolchain={node} today={TODAY} />, setup);
    await user.click(within(row('26.13.1')).getByRole('button', { name: 'Adopt' }));
    const d = screen.getByRole('dialog', { name: 'Adopt Node.js 26.13.1' });
    await within(d).findByText('The original stays where it is; nothing is deleted.');
    await user.click(within(d).getByRole('button', { name: 'Adopt' }));
    expect(await within(tray()).findByText('Adopted Node.js v26.13.1 into rigg')).toBeInTheDocument();
    expect(within(tray()).getByText(/^Next: Uninstall Node\.js from Windows Settings/)).toBeInTheDocument();
    expect(rescanSpy).toHaveBeenCalled();
  });
});
