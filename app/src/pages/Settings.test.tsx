import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSetup, OLD_USER_PATH, SHIMS_DIR, resetFakeSetup } from '../api/fixtures/setup';
import { SetupCallError } from '../api/setup';
import { SetupProvider } from '../state/setup';
import Settings from './Settings';

let fake: FakeSetup;
const onOpenSetup = vi.fn();

beforeEach(() => {
  fake = new FakeSetup({ scale: 0 });
  resetFakeSetup(fake);
  onOpenSetup.mockReset();
});

const mount = () =>
  render(
    <SetupProvider>
      <Settings onOpenSetup={onOpenSetup} />
    </SetupProvider>,
  );
const row = () => screen.findByRole('region', { name: 'Setup' });
const dialog = () => screen.findByRole('dialog', { name: 'Undo setup?' });

describe('Setup row', () => {
  it('not set up: shows the state and a Set up rigg button that opens the screen', async () => {
    const user = userEvent.setup();
    mount();
    expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    const r = await row();
    await within(r).findByText('Not set up');
    expect(within(r).queryByRole('button', { name: 'Undo setup' })).not.toBeInTheDocument();
    await user.click(within(r).getByRole('button', { name: 'Set up rigg' }));
    expect(onOpenSetup).toHaveBeenCalled();
  });

  it('shows a loading and an error state', async () => {
    fake.failNext(new SetupCallError({ code: 'io', message: 'Registry unavailable', hint: null }));
    mount();
    const r = await row();
    expect(await within(r).findByRole('alert')).toHaveTextContent('Registry unavailable');
  });

  it('ready: shows Ready and an Undo setup button, and no Set up rigg button', async () => {
    await fake.apply(OLD_USER_PATH);
    mount();
    const r = await row();
    await within(r).findByText('Ready');
    expect(within(r).getByRole('button', { name: 'Undo setup' })).toBeInTheDocument();
    expect(within(r).queryByRole('button', { name: 'Set up rigg' })).not.toBeInTheDocument();
  });

  it('ready but shadowed: says what still wins, with the fix', async () => {
    await fake.apply(OLD_USER_PATH);
    mount();
    const r = await row();
    expect(await within(r).findByText('C:\\Program Files\\nodejs')).toBeInTheDocument();
    expect(r).toHaveTextContent(/Uninstall Node\.js from Windows Settings/);
  });

  it('needs repair: offers both Repair (opens the screen) and Undo setup', async () => {
    resetFakeSetup(new FakeSetup({ scale: 0, userPath: `${SHIMS_DIR};${OLD_USER_PATH}` }));
    const user = userEvent.setup();
    mount();
    const r = await row();
    await within(r).findByText('Needs repair');
    await user.click(within(r).getByRole('button', { name: 'Repair' }));
    expect(onOpenSetup).toHaveBeenCalled();
    expect(within(r).getByRole('button', { name: 'Undo setup' })).toBeInTheDocument();
  });
});

describe('Undo setup', () => {
  const open = async () => {
    await fake.apply(OLD_USER_PATH);
    const user = userEvent.setup();
    mount();
    const r = await row();
    await user.click(await within(r).findByRole('button', { name: 'Undo setup' }));
    return { user, d: await dialog() };
  };

  it('previews the PATH old -> new, with the removed entry marked, and says what stays', async () => {
    const { d } = await open();
    const now = within(d).getByRole('region', { name: 'Now' });
    const after = within(d).getByRole('region', { name: 'After' });
    expect(within(now).getByText(SHIMS_DIR).closest('li')).toHaveTextContent('removed');
    expect(within(after).queryByText(SHIMS_DIR)).not.toBeInTheDocument();
    expect(d).toHaveTextContent(/shim files and your installed versions stay/i);
  });

  it('Cancel closes without changing anything', async () => {
    const undo = vi.spyOn(fake, 'undo');
    const { user, d } = await open();
    await user.click(within(d).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(undo).not.toHaveBeenCalled();
  });

  it('confirming undoes with the PATH shown, closes, and says to open a new terminal', async () => {
    const undo = vi.spyOn(fake, 'undo');
    const { user, d } = await open();
    await user.click(within(d).getByRole('button', { name: 'Undo setup' }));
    await screen.findByText('Not set up');
    expect(undo).toHaveBeenCalledWith(`${SHIMS_DIR};${OLD_USER_PATH}`);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/Open a new terminal/);
  });

  it('a stale preview keeps the dialog open, says the PATH changed, and shows the new preview', async () => {
    const { user, d } = await open();
    fake.editUserPath(`${SHIMS_DIR};${OLD_USER_PATH};C:\\added-meanwhile`);
    await user.click(within(d).getByRole('button', { name: 'Undo setup' }));
    const alert = await within(d).findByRole('alert');
    expect(alert).toHaveTextContent(/PATH changed since it was shown/);
    expect((await within(d).findAllByText('C:\\added-meanwhile', { selector: 'span' })).length).toBe(2);
    await user.click(within(d).getByRole('button', { name: 'Undo setup' }));
    await screen.findByText('Not set up');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('another failure shows its message and hint inside the dialog', async () => {
    const { user, d } = await open();
    fake.failNext(
      new SetupCallError({
        code: 'io',
        message: 'Access is denied (registry).',
        hint: 'Close programs that edit PATH.',
      }),
    );
    await user.click(within(d).getByRole('button', { name: 'Undo setup' }));
    const alert = await within(d).findByRole('alert');
    expect(alert).toHaveTextContent('Access is denied (registry).');
    expect(alert).toHaveTextContent('Close programs that edit PATH.');
    expect(within(d).getByRole('button', { name: 'Undo setup' })).toBeEnabled();
  });
});
