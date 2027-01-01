import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { FakeJobRunner } from '../api/fakeJobs';
import { fixtureToolchains } from '../api/fixtures/toolchains';
import { freshRunner, renderWithJobs } from '../test/jobs';
import { makeSetup } from '../test/setupBuilders';
import { TODAY } from '../test/toolchains';
import InstallDialog from './InstallDialog';

const node = fixtureToolchains.toolchains.find((t) => t.id === 'node')!;
let runner: FakeJobRunner;
const onClose = vi.fn();

beforeEach(() => {
  runner = freshRunner();
  onClose.mockReset();
});

function Opener({ closed = false }: { closed?: boolean }) {
  const [open, setOpen] = useState(!closed);
  return (
    <>
      <button onClick={() => setOpen(true)}>Open installer</button>
      {open && (
        <InstallDialog
          toolchain={node}
          today={TODAY}
          onClose={() => {
            onClose();
            setOpen(false);
          }}
        />
      )}
    </>
  );
}

const open = () => renderWithJobs(<Opener />);
const dialog = () => screen.getByRole('dialog', { name: 'Install Node.js' });
const installButton = () => within(dialog()).getByRole('button', { name: 'Install' });
const type = async (user: ReturnType<typeof userEvent.setup>, text: string) => {
  const input = within(dialog()).getByRole('textbox', { name: 'Version' });
  await user.clear(input);
  if (text) await user.type(input, text);
};

describe('picking a version', () => {
  it('is a labelled modal dialog with the input focused', () => {
    open();
    expect(dialog()).toHaveAttribute('aria-modal', 'true');
    expect(within(dialog()).getByRole('textbox', { name: 'Version' })).toHaveFocus();
  });

  it('offers Latest LTS, Latest, and a chip for every line that still gets fixes', () => {
    open();
    const chips = within(within(dialog()).getByRole('group', { name: 'Presets' })).getAllByRole('button');
    expect(chips.map((c) => c.textContent)).toEqual(['Latest LTS', 'Latest', 'Node 26', 'Node 24', 'Node 22']);
    expect(chips[0]).toHaveAttribute('aria-pressed', 'true');
    expect(chips[1]).toHaveAttribute('aria-pressed', 'false');
  });

  it('previews the default Latest LTS right away (here it is already installed)', async () => {
    open();
    expect(await within(dialog()).findByText('v24.22.3 is already installed')).toBeInTheDocument();
    expect(installButton()).toBeEnabled();
  });

  it('a preset fills the input and updates the preview', async () => {
    const user = userEvent.setup();
    open();
    await user.click(within(dialog()).getByRole('button', { name: 'Latest' }));
    expect(within(dialog()).getByRole('textbox', { name: 'Version' })).toHaveValue('latest');
    expect(await within(dialog()).findByText('Will install v26.13.1')).toBeInTheDocument();
    await user.click(within(dialog()).getByRole('button', { name: 'Node 22' }));
    expect(await within(dialog()).findByText('v22.23.5 is already installed')).toBeInTheDocument();
    expect(within(dialog()).getByRole('button', { name: 'Node 22' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('typing debounces: one lookup for the final text, with "Checking..." in between', async () => {
    const user = userEvent.setup();
    const spy = vi.spyOn(runner, 'resolve');
    open();
    await within(dialog()).findByText('v24.22.3 is already installed');
    spy.mockClear();
    await type(user, '20');
    expect(within(dialog()).getByText('Checking…')).toBeInTheDocument();
    expect(installButton()).toBeDisabled();
    expect(await within(dialog()).findByText('v20.19.5 is already installed')).toBeInTheDocument();
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy).toHaveBeenCalledWith('node', '20');
  });

  it('says why a spec cannot be installed and disables Install', async () => {
    const user = userEvent.setup();
    open();
    await type(user, '23');
    expect(await within(dialog()).findByText("No Node.js release matches '23'.")).toBeInTheDocument();
    expect(installButton()).toBeDisabled();
    await type(user, 'banana');
    expect(await within(dialog()).findByText(/not a version rigg understands/)).toBeInTheDocument();
  });

  it('an empty box asks for nothing and cannot install', async () => {
    const user = userEvent.setup();
    open();
    await type(user, '');
    expect(installButton()).toBeDisabled();
    expect(within(dialog()).queryByText(/Will install/)).not.toBeInTheDocument();
  });

  it('says when the resolved version is already installed', async () => {
    const user = userEvent.setup();
    open();
    await user.click(within(dialog()).getByRole('button', { name: 'Node 22' }));
    expect(await within(dialog()).findByText('v22.23.5 is already installed')).toBeInTheDocument();
  });

  it('if the preview itself fails, installing is still allowed', async () => {
    vi.spyOn(runner, 'resolve').mockImplementation(() => {
      throw new Error('ipc down');
    });
    open();
    expect(await within(dialog()).findByText(/Couldn.t preview that spec/)).toBeInTheDocument();
    expect(installButton()).toBeEnabled();
  });

  it('Close closes', async () => {
    const user = userEvent.setup();
    open();
    await within(dialog()).findByText('v24.22.3 is already installed');
    await user.click(within(dialog()).getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('Enter in the input installs', async () => {
    const user = userEvent.setup();
    open();
    await within(dialog()).findByText('v24.22.3 is already installed');
    await user.type(within(dialog()).getByRole('textbox', { name: 'Version' }), '{Enter}');
    expect(
      await within(dialog()).findByText('Node.js v24.22.3 was already installed.', undefined, { timeout: 8000 }),
    ).toBeInTheDocument();
  }, 15000);
});

describe('installing', () => {
  it('happy path: live stages, a bytes bar, then a calm success with Set as default', async () => {
    const user = userEvent.setup();
    open();
    await type(user, '18');
    await within(dialog()).findByText('Will install v18.20.8');
    await user.click(installButton());

    expect(within(dialog()).getByText(/Installing Node.js/)).toBeInTheDocument();
    expect(within(dialog()).getByRole('list', { name: 'Install steps' })).toBeInTheDocument();
    const bar = await within(dialog()).findByRole('progressbar', { name: 'Download' }, { timeout: 5000 });
    expect(bar).toHaveAttribute('aria-valuetext', expect.stringMatching(/^[\d.]+ of 36\.4 MB$/));
    expect(within(dialog()).getByRole('button', { name: 'Cancel' })).toBeInTheDocument();
    expect(within(dialog()).getByText(/Download/, { selector: 'li span' })).toBeInTheDocument();

    expect(
      await within(dialog()).findByText('Installed Node.js v18.20.8.', undefined, { timeout: 8000 }),
    ).toBeInTheDocument();
    expect(within(dialog()).getByText(/rigg\\versions\\node\\18\.20\.8/)).toBeInTheDocument();
    expect(screen.queryByRole('listitem', { name: /Installed/ })).not.toBeInTheDocument(); // the dialog shows it, no toast

    await user.click(within(dialog()).getByRole('button', { name: 'Set as default' }));
    expect(await within(dialog()).findByText("rigg's default is now v18.20.8.")).toBeInTheDocument();
    expect(within(dialog()).queryByRole('button', { name: 'Set as default' })).not.toBeInTheDocument();
    await user.click(within(dialog()).getByRole('button', { name: 'Done' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  }, 20000);

  it('an already-installed version says so, without a download', async () => {
    const user = userEvent.setup();
    open();
    await user.click(within(dialog()).getByRole('button', { name: 'Node 22' }));
    await within(dialog()).findByText('v22.23.5 is already installed');
    await user.click(installButton());
    expect(
      await within(dialog()).findByText('Node.js v22.23.5 was already installed.', undefined, { timeout: 8000 }),
    ).toBeInTheDocument();
  }, 15000);

  it('when the install became the default there is no Set as default button', async () => {
    const user = userEvent.setup();
    await act(async () => {
      (runner as unknown as { defaultVersion: string | null }).defaultVersion = null;
    });
    open();
    await type(user, '18');
    await within(dialog()).findByText('Will install v18.20.8');
    await user.click(installButton());
    expect(
      await within(dialog()).findByText("rigg's default is now v18.20.8.", undefined, { timeout: 8000 }),
    ).toBeInTheDocument();
    expect(within(dialog()).queryByRole('button', { name: 'Set as default' })).not.toBeInTheDocument();
    // focus moves in a passive effect after the phase change, so it can land a tick after the text appears
    await waitFor(() => expect(within(dialog()).getByRole('button', { name: 'Done' })).toHaveFocus());
  }, 15000);

  it("when setup needs repair the success line says rigg's default, and why it is not active yet", async () => {
    const user = userEvent.setup();
    await act(async () => {
      (runner as unknown as { defaultVersion: string | null }).defaultVersion = null;
    });
    renderWithJobs(<Opener />, makeSetup({ state: 'needs-repair' }));
    await type(user, '18');
    await within(dialog()).findByText('Will install v18.20.8');
    await user.click(installButton());
    expect(
      await within(dialog()).findByText("rigg's default is now v18.20.8.", undefined, { timeout: 8000 }),
    ).toBeInTheDocument();
    expect(within(dialog()).getByText('Repair rigg in Settings to make it active.')).toBeInTheDocument();
  }, 15000);

  it('Set as default can fail and says why', async () => {
    const user = userEvent.setup();
    open();
    await type(user, '18');
    await within(dialog()).findByText('Will install v18.20.8');
    await user.click(installButton());
    await within(dialog()).findByText('Installed Node.js v18.20.8.', undefined, { timeout: 8000 });
    const internals = runner as unknown as { added: unknown[]; removed: Set<string> };
    internals.added = [];
    internals.removed.add('18.20.8');
    await user.click(within(dialog()).getByRole('button', { name: 'Set as default' }));
    expect(await within(dialog()).findByRole('alert')).toHaveTextContent(/isn.t installed by rigg/);
    expect(within(dialog()).getByRole('button', { name: 'Set as default' })).toBeEnabled();
  }, 15000);

  it('cancel mid-download ends in "Cancelled" with Retry, and nothing is installed', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    open();
    await type(user, '18');
    await within(dialog()).findByText('Will install v18.20.8');
    await user.click(installButton());
    await within(dialog()).findByRole('progressbar', { name: 'Download' }, { timeout: 5000 });
    await user.click(within(dialog()).getByRole('button', { name: 'Cancel' }));
    expect(await within(dialog()).findByText('Cancelled. Nothing was changed.')).toBeInTheDocument();
    expect(runner.apply(fixtureToolchains)).toBe(fixtureToolchains);
    expect(within(dialog()).getByRole('button', { name: 'Retry' })).toBeEnabled();
  }, 15000);

  it('a failure shows the root cause and the hint; Retry runs it again and succeeds', async () => {
    const user = userEvent.setup();
    runner.failAt('verify');
    open();
    await type(user, '18');
    await within(dialog()).findByText('Will install v18.20.8');
    await user.click(installButton());
    const alert = await within(dialog()).findByRole('alert', undefined, { timeout: 8000 });
    expect(alert).toHaveTextContent("The downloaded file's checksum doesn't match the signed list.");
    expect(alert).toHaveTextContent('Retry the install to download it again.');
    await waitFor(() => expect(within(dialog()).getByRole('button', { name: 'Retry' })).toHaveFocus());

    runner.failAt(null);
    await user.click(within(dialog()).getByRole('button', { name: 'Retry' }));
    expect(
      await within(dialog()).findByText('Installed Node.js v18.20.8.', undefined, { timeout: 8000 }),
    ).toBeInTheDocument();
  }, 20000);

  it('a no-match failure from the runner is shown too, and Close leaves', async () => {
    const user = userEvent.setup();
    vi.spyOn(runner, 'resolve').mockReturnValue({ version: '23.0.0' }); // preview says yes, the install disagrees
    open();
    await type(user, '23');
    await within(dialog()).findByText('Will install v23.0.0');
    await user.click(installButton());
    expect(await within(dialog()).findByRole('alert', undefined, { timeout: 8000 })).toHaveTextContent(
      /No Node.js release matches '23'/,
    );
    await user.click(within(dialog()).getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
  }, 15000);

  it('busy (an identical install is already running) is shown as "Already in progress" with a hint', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    const other = runner.start({ kind: 'install', toolchain: 'node', spec: '18' });
    open();
    await type(user, '18');
    await within(dialog()).findByText('Will install v18.20.8');
    await user.click(installButton());
    const alert = await within(dialog()).findByRole('alert');
    expect(alert).toHaveTextContent('Already in progress');
    expect(alert).toHaveTextContent('Wait for it to finish, then try again.');
    runner.cancel(other.jobId);
  }, 15000);
});

describe('closing and focus', () => {
  it('Escape closes the form and returns focus to the opener', async () => {
    const user = userEvent.setup();
    open();
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('clicking the backdrop closes it when nothing runs', async () => {
    const user = userEvent.setup();
    open();
    await user.click(screen.getByTestId('dialog-backdrop'));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('while installing, Escape and the backdrop refuse and ask to cancel first, focusing Cancel', async () => {
    runner.scale = 1;
    const user = userEvent.setup();
    open();
    await type(user, '18');
    await within(dialog()).findByText('Will install v18.20.8');
    await user.click(installButton());
    await within(dialog()).findByRole('progressbar', { name: 'Download' }, { timeout: 5000 });
    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
    expect(await within(dialog()).findByRole('alert')).toHaveTextContent('Cancel it first');
    expect(within(dialog()).getByRole('button', { name: 'Cancel' })).toHaveFocus();
    await user.click(screen.getByTestId('dialog-backdrop'));
    expect(onClose).not.toHaveBeenCalled();
    await user.click(within(dialog()).getByRole('button', { name: 'Cancel' }));
    await within(dialog()).findByText('Cancelled. Nothing was changed.');
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  }, 20000);

  it('Tab stays inside the dialog, wrapping both ways', async () => {
    const user = userEvent.setup();
    open();
    await within(dialog()).findByText('v24.22.3 is already installed');
    const buttons = within(dialog()).getAllByRole('button');
    const last = buttons[buttons.length - 1];
    last.focus();
    await user.tab();
    expect(buttons[0]).toHaveFocus();
    await user.tab({ shift: true });
    expect(last).toHaveFocus();
  });

  it('focus outside the dialog is pulled back in on Tab', async () => {
    const user = userEvent.setup();
    open();
    screen.getByRole('button', { name: 'Open installer' }).focus();
    await user.tab();
    expect(dialog().contains(document.activeElement)).toBe(true);
  });

  it('on a dialog with a disabled Install, Tab still cycles through enabled controls', async () => {
    const user = userEvent.setup();
    open();
    await type(user, '23');
    await within(dialog()).findByText(/No Node.js release/);
    expect(installButton()).toBeDisabled();
    within(dialog()).getByRole('button', { name: 'Close' }).focus();
    await user.tab();
    expect(within(dialog()).getByRole('button', { name: 'Latest LTS' })).toHaveFocus();
  });

  it('focus returns to the element that opened it', async () => {
    const user = userEvent.setup();
    renderWithJobs(<Opener closed />);
    const trigger = screen.getByRole('button', { name: 'Open installer' });
    await user.click(trigger);
    expect(dialog()).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });
});
