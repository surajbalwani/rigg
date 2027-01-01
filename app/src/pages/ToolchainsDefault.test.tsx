import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { fixtureToolchains } from '../api/fixtures/toolchains';
import { freshRunner, renderWithJobs } from '../test/jobs';
import { makeSetup, makeShadow } from '../test/setupBuilders';
import { TODAY, makeToolchain, makeVersion } from '../test/toolchains';
import Detail from './toolchains/Detail';

beforeEach(() => {
  freshRunner();
});

/** What the installer's Node still running first looks like before setup: it is what runs, rigg's 24 is the configured default. */
const INSTALLER = makeVersion({
  version: '26.13.1',
  source: 'node-installer',
  path: 'C:\\Program Files\\nodejs\\node.exe',
  isDefault: true,
});
const R24 = makeVersion({ version: '24.22.3', source: 'rigg', path: '~\\rigg\\versions\\node\\24.22.3\\node.exe' });
const R22 = makeVersion({ version: '22.23.5', source: 'rigg', path: '~\\rigg\\versions\\node\\22.23.5\\node.exe' });
const node = (over = {}) =>
  makeToolchain('node', {
    management: 'managed',
    installed: [INSTALLER, R24, R22],
    active: INSTALLER,
    configuredDefault: '24.22.3',
    ...over,
  });

const row = (version: string) =>
  within(screen.getByRole('region', { name: 'Installed' }))
    .getAllByRole('listitem')
    .find((li) => li.querySelector('span')?.textContent === version)!;
const tray = () => screen.getByRole('status', { name: 'Notifications' });

describe('Installed list: rigg default vs what runs (E2)', () => {
  it('tags the configured default "rigg default" when it is not what runs, and does not offer Set default on it', () => {
    renderWithJobs(<Detail toolchain={node()} today={TODAY} />, makeSetup({ state: 'needs-repair' }));
    expect(within(row('24.22.3')).getByText('rigg default')).toBeInTheDocument();
    expect(within(row('24.22.3')).queryByRole('button', { name: 'Set default' })).not.toBeInTheDocument();
    expect(within(row('24.22.3')).getByRole('button', { name: 'Uninstall' })).toBeInTheDocument();
    // The installer's Node is what actually runs.
    expect(within(row('26.13.1')).getByText('active')).toBeInTheDocument();
    expect(within(row('26.13.1')).queryByText('rigg default')).not.toBeInTheDocument();
    // Other rigg versions can still become the default.
    expect(within(row('22.23.5')).getByRole('button', { name: 'Set default' })).toBeInTheDocument();
    expect(within(row('22.23.5')).queryByText('rigg default')).not.toBeInTheDocument();
  });

  it('explains why it is not active: not set up -> add rigg to PATH', () => {
    renderWithJobs(<Detail toolchain={node()} today={TODAY} />, makeSetup({ state: 'not-set-up' }));
    expect(within(row('24.22.3')).getByText('Add rigg to PATH in Settings to make it active.')).toBeInTheDocument();
  });

  it("explains why it is not active: shadowed -> the shadow's fix", () => {
    const fix = 'Remove C:\\Program Files\\nodejs from the system PATH.';
    renderWithJobs(
      <Detail toolchain={node()} today={TODAY} />,
      makeSetup({ state: 'ready', shadowedBy: [makeShadow({ fix })] }),
    );
    expect(
      within(row('24.22.3')).getByText(
        `Not active: C:\\Program Files\\nodejs\\node.exe runs first (system PATH). ${fix}`,
      ),
    ).toBeInTheDocument();
    expect(within(row('24.22.3')).queryByText(/in Settings/)).not.toBeInTheDocument();
  });

  it('shadowed and not set up: names the shadow and adds the Settings step', () => {
    const fix = 'Remove C:\\Program Files\\nodejs from the system PATH.';
    renderWithJobs(
      <Detail toolchain={node()} today={TODAY} />,
      makeSetup({ state: 'not-set-up', shadowedBy: [makeShadow({ fix })] }),
    );
    const why = within(row('24.22.3')).getByText(/runs first/);
    expect(why).toHaveTextContent(`${fix} Then add rigg to PATH in Settings.`);
    expect(why).not.toHaveTextContent('to make it active');
  });

  it('ready and nothing shadowing: open a new terminal', () => {
    renderWithJobs(<Detail toolchain={node()} today={TODAY} />, makeSetup({ state: 'ready' }));
    expect(within(row('24.22.3')).getByText('Open a new terminal to use it.')).toBeInTheDocument();
  });

  it('says nothing about why while the setup status is not known, but still tags it', () => {
    renderWithJobs(<Detail toolchain={node()} today={TODAY} />, null);
    expect(within(row('24.22.3')).getByText('rigg default')).toBeInTheDocument();
    expect(within(row('24.22.3')).queryByText(/in Settings/)).not.toBeInTheDocument();
  });

  it('when the configured default is what runs, it is a plain "default" with no extra tag or reason', () => {
    const t = node({ installed: [{ ...R24, isDefault: true }, R22], active: { ...R24, isDefault: true } });
    renderWithJobs(<Detail toolchain={t} today={TODAY} />, makeSetup({ state: 'not-set-up' }));
    expect(within(row('24.22.3')).getByText('active')).toBeInTheDocument();
    expect(screen.queryByText('rigg default')).not.toBeInTheDocument();
    expect(screen.queryByText('Add rigg to PATH in Settings to make it active.')).not.toBeInTheDocument();
  });

  it('shows no tag when there is no configured default', () => {
    renderWithJobs(
      <Detail toolchain={node({ configuredDefault: null })} today={TODAY} />,
      makeSetup({ state: 'ready' }),
    );
    expect(screen.queryByText('rigg default')).not.toBeInTheDocument();
    expect(within(row('24.22.3')).getByRole('button', { name: 'Set default' })).toBeInTheDocument();
  });
});

describe('Set default copy (E2)', () => {
  const run = async (setup: ReturnType<typeof makeSetup> | null) => {
    const user = userEvent.setup();
    renderWithJobs(<Detail toolchain={fixtureNode()} today={TODAY} />, setup);
    await user.click(within(row('22.23.5')).getByRole('button', { name: 'Set default' }));
  };
  const fixtureNode = () => fixtureToolchains.toolchains.find((t) => t.id === 'node')!;

  it('says "rigg\'s default is now v..." and, when setup needs repair, why it is not active', async () => {
    await run(makeSetup({ state: 'needs-repair' }));
    expect(await within(tray()).findByText("rigg's default is now v22.23.5")).toBeInTheDocument();
    expect(within(tray()).getByText('Repair rigg in Settings to make it active.')).toBeInTheDocument();
    expect(within(tray()).queryByText(/is now the default/)).not.toBeInTheDocument();
  });

  it("when shadowed, the toast carries the shadow's fix", async () => {
    await run(makeSetup({ state: 'ready', shadowedBy: [makeShadow({ fix: 'Remove it from the system PATH.' })] }));
    expect(await within(tray()).findByText("rigg's default is now v22.23.5")).toBeInTheDocument();
    expect(
      within(tray()).getByText(/runs first \(system PATH\)\. Remove it from the system PATH\./),
    ).toBeInTheDocument();
  });

  it('when rigg is set up and nothing shadows it, the toast says to open a new terminal', async () => {
    await run(makeSetup({ state: 'ready' }));
    expect(await within(tray()).findByText("rigg's default is now v22.23.5")).toBeInTheDocument();
    expect(within(tray()).getByText('Open a new terminal to use it.')).toBeInTheDocument();
  });
});

describe('Uninstall dialog names the folder that is deleted (E3)', () => {
  it('shows the version folder, not the executable', async () => {
    const user = userEvent.setup();
    const t = node({
      installed: [
        INSTALLER,
        { ...R22, path: 'C:\\Users\\me\\.rigg\\versions\\node\\22.24.0\\node.exe', version: '22.24.0' },
      ],
    });
    renderWithJobs(<Detail toolchain={t} today={TODAY} />, makeSetup({ state: 'ready' }));
    await user.click(within(row('22.24.0')).getByRole('button', { name: 'Uninstall' }));
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent('This deletes the folder C:\\Users\\me\\.rigg\\versions\\node\\22.24.0.');
    expect(dialog).not.toHaveTextContent('node.exe');
  });
});
