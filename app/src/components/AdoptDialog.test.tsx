import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AdoptPlan } from '../api/adopt';
import type { FakeJobRunner } from '../api/fakeJobs';
import { JobStartError } from '../api/jobs';
import { freshRunner, renderWithJobs } from '../test/jobs';
import { makeSetup, makeShadow } from '../test/setupBuilders';
import { makeToolchain, makeVersion } from '../test/toolchains';
import AdoptDialog from './AdoptDialog';

vi.mock('../api/adopt', async (orig) => {
  const actual = await orig<typeof import('../api/adopt')>();
  return { ...actual, adoptPreview: vi.fn(actual.adoptPreview) };
});
import { adoptPreview } from '../api/adopt';
const preview = vi.mocked(adoptPreview);

const PLAN: AdoptPlan = {
  version: '26.13.1',
  from: 'C:\\Program Files\\nodejs',
  to: 'C:\\Users\\you\\AppData\\Local\\rigg\\versions\\node\\26.13.1',
  bytes: 98_400_000,
  files: 1234,
  alreadyInstalled: false,
  willSetDefault: false,
  warnings: [],
};
const row = makeVersion({ version: '26.13.1', source: 'node-installer', path: 'C:\\Program Files\\nodejs\\node.exe' });
const node = makeToolchain('node', { installed: [row] });
const onClose = vi.fn();
let runner: FakeJobRunner;

beforeEach(() => {
  runner = freshRunner();
  onClose.mockReset();
  preview.mockReset();
  preview.mockResolvedValue(PLAN);
});

const open = (setup = null as ReturnType<typeof makeSetup> | null) =>
  renderWithJobs(<AdoptDialog toolchain={node} version={row} onClose={onClose} />, setup);
const dialog = () => screen.getByRole('dialog', { name: 'Adopt Node.js 26.13.1' });
const tray = () => screen.getByRole('status', { name: 'Notifications' });
const planShown = () => within(dialog()).findByText('The original stays where it is; nothing is deleted.');

describe('AdoptDialog: preview', () => {
  it('asks adopt_preview for the folder of the row (the dir of node.exe)', async () => {
    open();
    await planShown();
    expect(preview).toHaveBeenCalledWith('node', 'C:\\Program Files\\nodejs');
  });

  it('shows a loading state with no way to confirm until the plan arrives', async () => {
    let resolve!: (p: AdoptPlan) => void;
    preview.mockReturnValue(new Promise((r) => (resolve = r)));
    open();
    expect(within(dialog()).getByRole('status')).toHaveTextContent('Checking the folder');
    expect(within(dialog()).queryByRole('button', { name: 'Adopt' })).not.toBeInTheDocument();
    expect(within(dialog()).getByRole('button', { name: 'Close' })).toBeEnabled();
    resolve(PLAN);
    await planShown();
    expect(within(dialog()).queryByText(/Checking the folder/)).not.toBeInTheDocument();
  });

  it('shows version, from, to, size and the original-stays promise', async () => {
    open();
    await planShown();
    const d = within(dialog());
    expect(d.getByText('v26.13.1')).toBeInTheDocument();
    expect(d.getByText('C:\\Program Files\\nodejs')).toBeInTheDocument();
    expect(d.getByText(PLAN.to)).toBeInTheDocument();
    expect(d.getByText('1,234 files · 98.4 MB')).toBeInTheDocument();
    expect(d.getByRole('button', { name: 'Adopt' })).toBeEnabled();
    expect(d.queryByText(/becomes rigg's default/)).not.toBeInTheDocument();
  });

  it('lists the warnings', async () => {
    preview.mockResolvedValue({
      ...PLAN,
      warnings: ['skipped 1 link inside the folder: C:\\Program Files\\nodejs\\x'],
    });
    open();
    await planShown();
    expect(within(dialog()).getByRole('list', { name: 'Warnings' })).toHaveTextContent(
      'skipped 1 link inside the folder',
    );
  });

  it("says it becomes rigg's default when it will", async () => {
    preview.mockResolvedValue({ ...PLAN, willSetDefault: true });
    open();
    expect(await within(dialog()).findByText("It becomes rigg's default.")).toBeInTheDocument();
  });

  it('already in rigg: says so and offers only Close', async () => {
    preview.mockResolvedValue({ ...PLAN, alreadyInstalled: true });
    open();
    expect(
      await within(dialog()).findByText('Node.js v26.13.1 is already in rigg. Nothing needs to be copied.'),
    ).toBeInTheDocument();
    expect(within(dialog()).queryByRole('button', { name: 'Adopt' })).not.toBeInTheDocument();
    await userEvent.setup().click(within(dialog()).getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
    expect(runner.list()).toEqual([]);
  });

  it('a refusal shows its message and hint, and cannot be confirmed', async () => {
    preview.mockRejectedValue(
      new JobStartError({
        code: 'invalid-path',
        message: 'no node.exe in C:\\Program Files\\nodejs',
        hint: 'Pick the folder that holds node.exe.',
      }),
    );
    open();
    const alert = await within(dialog()).findByRole('alert');
    expect(alert).toHaveTextContent('no node.exe in C:\\Program Files\\nodejs');
    expect(alert).toHaveTextContent('Pick the folder that holds node.exe.');
    expect(within(dialog()).queryByRole('button', { name: 'Adopt' })).not.toBeInTheDocument();
  });

  it('a preview that fails without structure still shows a message', async () => {
    preview.mockRejectedValue('boom');
    open();
    expect(await within(dialog()).findByRole('alert')).toHaveTextContent('boom');
  });
});

describe('AdoptDialog: running', () => {
  it('confirm starts the adopt job for the row folder, then shows the adopt steps and copy bytes', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    open();
    await planShown();
    await user.click(within(dialog()).getByRole('button', { name: 'Adopt' }));
    expect(runner.list()[0].request).toEqual({ kind: 'adopt', toolchain: 'node', path: 'C:\\Program Files\\nodejs' });
    const bar = await within(dialog()).findByRole('progressbar', { name: 'Copy' }, { timeout: 4000 });
    expect(bar).toHaveAttribute('aria-valuetext', expect.stringMatching(/ of 98\.4 MB$/));
    expect(within(dialog()).getByRole('list', { name: 'Adopt steps' })).toBeInTheDocument();
    expect(within(dialog()).getByRole('button', { name: 'Cancel' })).toBeEnabled();
  }, 15000);

  it('Cancel stops the job and says nothing was changed', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    open();
    await planShown();
    await user.click(within(dialog()).getByRole('button', { name: 'Adopt' }));
    await within(dialog()).findByRole('progressbar', { name: 'Copy' }, { timeout: 4000 });
    await user.click(within(dialog()).getByRole('button', { name: 'Cancel' }));
    expect(await within(dialog()).findByText('Cancelled. Nothing was changed.')).toBeInTheDocument();
    expect(within(dialog()).getByRole('button', { name: 'Retry' })).toBeInTheDocument();
  }, 15000);

  it('Escape while it runs is refused with a note to cancel first', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    open();
    await planShown();
    await user.click(within(dialog()).getByRole('button', { name: 'Adopt' }));
    await within(dialog()).findByRole('list', { name: 'Adopt steps' });
    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
    expect(await within(dialog()).findByRole('alert')).toHaveTextContent('Cancel it first');
    await user.click(within(dialog()).getByRole('button', { name: 'Cancel' }));
    await within(dialog()).findByText('Cancelled. Nothing was changed.');
  }, 15000);

  it('a failure shows the root cause and a Retry that starts again', async () => {
    runner.failAt('copy', {
      code: 'io',
      message: 'not enough disk space: needs 108 MB, 40 MB free on C:',
      hint: 'Free some space.',
    });
    const user = userEvent.setup();
    open();
    await planShown();
    await user.click(within(dialog()).getByRole('button', { name: 'Adopt' }));
    const alert = await within(dialog()).findByRole('alert');
    expect(alert).toHaveTextContent('not enough disk space: needs 108 MB, 40 MB free on C:');
    expect(alert).toHaveTextContent('Free some space.');
    runner.failAt(null);
    await user.click(within(dialog()).getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(runner.list()).toHaveLength(2);
  });
});

describe('AdoptDialog: success', () => {
  it('closes itself and the toast says Adopted Node.js vX into rigg, with no next step when nothing shadows', async () => {
    const user = userEvent.setup();
    open(makeSetup({ state: 'ready' }));
    await planShown();
    await user.click(within(dialog()).getByRole('button', { name: 'Adopt' }));
    expect(await within(tray()).findByText('Adopted Node.js v26.13.1 into rigg')).toBeInTheDocument();
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(within(tray()).getByText('The original stays where it is; nothing was deleted.')).toBeInTheDocument();
    expect(within(tray()).queryByText(/Windows Settings/)).not.toBeInTheDocument();
  });

  it("adds the Shadow's fix as the next step while the original still shadows rigg", async () => {
    const shadow = makeShadow({
      dir: 'C:\\Program Files\\nodejs',
      fix: 'Uninstall Node.js from Windows Settings > Apps (after adopting it into rigg).',
      fixAdopted: 'Uninstall Node.js from Windows Settings > Apps.',
    });
    const user = userEvent.setup();
    open(makeSetup({ state: 'ready', shadowedBy: [shadow] }));
    await planShown();
    await user.click(within(dialog()).getByRole('button', { name: 'Adopt' }));
    expect(await within(tray()).findByText('Adopted Node.js v26.13.1 into rigg')).toBeInTheDocument();
    expect(within(tray()).getByText('Next: Uninstall Node.js from Windows Settings > Apps.')).toBeInTheDocument();
    expect(within(tray()).queryByText(/after adopting/)).not.toBeInTheDocument();
  });

  it('a shadow for another folder adds nothing', async () => {
    const shadow = makeShadow({ dir: 'D:\\other', fix: 'Remove D:\\other.' });
    const user = userEvent.setup();
    open(makeSetup({ state: 'ready', shadowedBy: [shadow] }));
    await planShown();
    await user.click(within(dialog()).getByRole('button', { name: 'Adopt' }));
    await within(tray()).findByText('Adopted Node.js v26.13.1 into rigg');
    expect(within(tray()).queryByText(/Remove D:/)).not.toBeInTheDocument();
  });
});
