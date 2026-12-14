import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSetup, OLD_USER_PATH, SHIMS_DIR, resetFakeSetup } from '../../api/fixtures/setup';
import { SetupCallError } from '../../api/setup';
import { SETUP_DISMISSED_KEY, SetupProvider } from '../../state/setup';
import SetupScreen from './SetupScreen';

let fake: FakeSetup;
const onClose = vi.fn();
const onNotNow = vi.fn();

beforeEach(() => {
  fake = new FakeSetup({ scale: 0 });
  resetFakeSetup(fake);
  localStorage.clear();
  onClose.mockReset();
  onNotNow.mockReset();
});

const mount = () =>
  render(
    <SetupProvider>
      <SetupScreen onClose={onClose} onNotNow={onNotNow} />
    </SetupProvider>,
  );
const setUpButton = () => screen.findByRole('button', { name: 'Set up' });

describe('preview', () => {
  it('shows a loading state, then what will be written', async () => {
    mount();
    expect(screen.getByRole('status')).toHaveTextContent('Checking');
    expect(screen.getByRole('heading', { level: 1, name: 'Set up rigg' })).toBeInTheDocument();
    // The heading is there while loading too, so wait for the loaded content itself.
    const writes = await screen.findByRole('region', { name: 'What rigg will write' });
    expect(writes).toHaveTextContent(SHIMS_DIR);
    for (const name of ['node.exe', 'npm.exe', 'npx.exe']) {
      const li = within(writes).getByText(name).closest('li')!;
      expect(li).toHaveTextContent('Create');
    }
  });

  it('is generic: the headline never names a runtime', async () => {
    mount();
    expect((await screen.findByRole('heading', { level: 1 })).textContent).toBe('Set up rigg');
  });

  it('shows the user PATH old -> new with the added entry highlighted and labelled', async () => {
    mount();
    await setUpButton();
    const after = screen.getByRole('region', { name: 'After' });
    const added = within(after).getByText(SHIMS_DIR).closest('li')!;
    expect(added).toHaveTextContent('added');
    expect(within(after).getAllByRole('listitem')).toHaveLength(4);
    const now = screen.getByRole('region', { name: 'Now' });
    expect(within(now).getAllByRole('listitem')).toHaveLength(3);
    expect(within(now).queryByText('added')).not.toBeInTheDocument();
  });

  it('keeps the added badge out of the wrapped path text (S3)', async () => {
    mount();
    await setUpButton();
    const after = screen.getByRole('region', { name: 'After' });
    const path = within(after).getByText(SHIMS_DIR); // exact match: the element holds the path and nothing else
    expect(path.textContent).toBe(SHIMS_DIR);
    const badge = within(after).getByText('added');
    expect(path).not.toContainElement(badge);
    expect(badge).not.toContainElement(path);
    // The badge has its own line: it does not share a flex row with the wrapping path.
    expect(badge.parentElement).not.toBe(path.parentElement);
    expect(path.closest('li')).toContainElement(badge);
  });

  it('shows shadow warnings with their fix BEFORE the Set up button', async () => {
    mount();
    const button = await setUpButton();
    const warn = screen.getByRole('note', { name: 'Warnings' });
    expect(warn).toHaveTextContent('C:\\Program Files\\nodejs');
    expect(warn).toHaveTextContent('Node.js');
    expect(warn).toHaveTextContent(/Uninstall Node\.js from Windows Settings/);
    expect(warn.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('has no warning section without shadows', async () => {
    resetFakeSetup(new FakeSetup({ scale: 0, shadows: [] }));
    mount();
    await setUpButton();
    expect(screen.queryByRole('note', { name: 'Warnings' })).not.toBeInTheDocument();
  });

  it('when the PATH already has the shims folder it says only the shims will be written', async () => {
    resetFakeSetup(new FakeSetup({ scale: 0, userPath: `${SHIMS_DIR};${OLD_USER_PATH}` }));
    mount();
    await setUpButton();
    expect(screen.getByText(/already on your user PATH/)).toBeInTheDocument();
  });

  it('cannot set up without rigg-shim.exe, and says so', async () => {
    const f = new FakeSetup({ scale: 0 });
    const real = f.status.bind(f);
    f.status = async () => ({ ...(await real()), shimSource: null });
    resetFakeSetup(f);
    mount();
    expect(await screen.findByRole('alert')).toHaveTextContent(/rigg-shim\.exe/);
    expect(screen.getByRole('button', { name: 'Set up' })).toBeDisabled();
  });

  it('shows the status error with a Retry that reloads', async () => {
    fake.failNext(new SetupCallError({ code: 'io', message: 'Registry unavailable', hint: null }));
    const user = userEvent.setup();
    mount();
    expect(await screen.findByRole('alert')).toHaveTextContent('Registry unavailable');
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await setUpButton()).toBeInTheDocument();
  });

  it('is already set up when opened on a ready PC: no Set up button, a Close button', async () => {
    const f = new FakeSetup({ scale: 0 });
    resetFakeSetup(f);
    await f.apply(OLD_USER_PATH);
    const user = userEvent.setup();
    mount();
    expect(await screen.findByText(/rigg is already set up/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Set up' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
  });
});

describe('Not now', () => {
  it('remembers the choice and leaves', async () => {
    const user = userEvent.setup();
    mount();
    await user.click(await screen.findByRole('button', { name: 'Not now' }));
    expect(localStorage.getItem(SETUP_DISMISSED_KEY)).toBe('1');
    expect(onNotNow).toHaveBeenCalled();
  });
});

describe('confirming', () => {
  it('applies with the PATH that was shown, then says to open a new terminal and runs Doctor', async () => {
    const apply = vi.spyOn(fake, 'apply');
    const user = userEvent.setup();
    mount();
    await user.click(await setUpButton());
    expect(await screen.findByRole('heading', { level: 1, name: 'rigg is set up' })).toBeInTheDocument();
    expect(apply).toHaveBeenCalledWith(OLD_USER_PATH);
    expect(screen.getByText(/Open a new terminal for the change to take effect/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Set up' })).not.toBeInTheDocument();
    // Doctor results follow, grouped with rigg first.
    const results = await screen.findByRole('region', { name: 'Doctor results' });
    expect(await within(results).findByRole('region', { name: 'rigg' })).toBeInTheDocument();
    expect(within(results).getByRole('region', { name: 'Node.js' })).toBeInTheDocument();
    // The shadow is still there, so success is not overclaimed.
    expect(screen.getByRole('note', { name: 'Warnings' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(onClose).toHaveBeenCalled();
  });

  it('disables both buttons while applying', async () => {
    fake.scale = 1;
    const user = userEvent.setup();
    mount();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Set up' })).toBeEnabled(), { timeout: 2000 });
    await user.click(screen.getByRole('button', { name: 'Set up' }));
    const busy = screen.getByRole('button', { name: 'Setting up…' });
    expect(busy).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Not now' })).toBeDisabled();
    expect(await screen.findByRole('heading', { name: 'rigg is set up' }, { timeout: 3000 })).toBeInTheDocument();
  });

  it('a stale preview reloads the status, says the PATH changed, and asks again', async () => {
    const user = userEvent.setup();
    mount();
    const button = await setUpButton();
    fake.editUserPath(`${OLD_USER_PATH};C:\\added-meanwhile`);
    await user.click(button);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(/PATH changed since it was shown/);
    // The new preview includes the entry added meanwhile, and the user can confirm again.
    expect((await screen.findAllByText('C:\\added-meanwhile', { selector: 'span' }, { timeout: 2000 })).length).toBe(2);
    expect(screen.queryByRole('heading', { name: 'rigg is set up' })).not.toBeInTheDocument();
    await user.click(await setUpButton());
    expect(await screen.findByRole('heading', { name: 'rigg is set up' })).toBeInTheDocument();
  });

  it('shows another failure with its message and hint, and stays on the preview', async () => {
    const user = userEvent.setup();
    mount();
    const button = await setUpButton();
    fake.failNext(
      new SetupCallError({
        code: 'io',
        message: 'Access is denied (registry).',
        hint: 'Close other programs that edit PATH.',
      }),
    );
    await user.click(button);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Access is denied (registry).');
    expect(alert).toHaveTextContent('Close other programs that edit PATH.');
    expect(screen.getByRole('button', { name: 'Set up' })).toBeEnabled();
  });
});
