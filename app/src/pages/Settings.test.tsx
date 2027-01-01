import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeMove, resetFakeMove } from '../api/fixtures/move';
import { FakeSetup, OLD_USER_PATH, SHIMS_DIR, resetFakeSetup } from '../api/fixtures/setup';
import { SetupCallError } from '../api/setup';
import { MoveProvider } from '../state/move';
import { SetupProvider } from '../state/setup';
import Settings from './Settings';

let fake: FakeSetup;
const onMove = vi.fn();

beforeEach(() => {
  fake = new FakeSetup({ scale: 0 });
  resetFakeSetup(fake);
  onMove.mockReset();
  resetFakeMove(new FakeMove('none', 0));
});

const mount = () =>
  render(
    <SetupProvider>
      <MoveProvider>
        <Settings onMove={onMove} />
      </MoveProvider>
    </SetupProvider>,
  );
const row = () => screen.findByRole('region', { name: 'Setup' });
const dialog = () => screen.findByRole('dialog', { name: 'Undo setup?' });

describe('Setup row', () => {
  it('not set up: Add to PATH applies the PATH shown and says to open a new terminal', async () => {
    const apply = vi.spyOn(fake, 'apply');
    const user = userEvent.setup();
    mount();
    expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
    const r = await row();
    await within(r).findByText('Not set up');
    expect(within(r).queryByRole('button', { name: 'Undo setup' })).not.toBeInTheDocument();
    await user.click(within(r).getByRole('button', { name: 'Add to PATH' }));
    await within(r).findByText('Ready');
    expect(apply).toHaveBeenCalledWith(OLD_USER_PATH);
    expect(within(r).getByRole('status')).toHaveTextContent(/Open a new terminal/);
    expect(within(r).queryByRole('button', { name: 'Add to PATH' })).not.toBeInTheDocument();
  });

  it('Do it yourself shows the steps with the folder to copy, and notices when it is done', async () => {
    const user = userEvent.setup();
    mount();
    const r = await row();
    const toggle = await within(r).findByRole('button', { name: 'Do it yourself' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await user.click(toggle);
    const steps = within(r).getByRole('list', { name: 'Steps' });
    await user.click(within(steps).getByRole('button', { name: `Copy: ${SHIMS_DIR}` }));
    expect(await navigator.clipboard.readText()).toBe(SHIMS_DIR);
    fake.addToPath();
    window.dispatchEvent(new Event('focus'));
    await within(r).findByText('Ready');
    expect(within(r).queryByRole('list', { name: 'Steps' })).not.toBeInTheDocument();
    expect(within(r).getByRole('status')).toHaveTextContent(/Open a new terminal/);
  });

  it('a stale PATH is reloaded and said, and pressing again works', async () => {
    const user = userEvent.setup();
    mount();
    const r = await row();
    await within(r).findByText('Not set up');
    fake.editUserPath(`${OLD_USER_PATH};C:\\meanwhile`);
    await user.click(within(r).getByRole('button', { name: 'Add to PATH' }));
    expect(await within(r).findByRole('alert')).toHaveTextContent('Your PATH changed. Press the button again.');
    await user.click(within(r).getByRole('button', { name: 'Add to PATH' }));
    await within(r).findByText('Ready');
    expect(within(r).queryByRole('alert')).not.toBeInTheDocument();
  });

  it('a failed add shows why', async () => {
    const user = userEvent.setup();
    mount();
    const r = await row();
    await within(r).findByText('Not set up');
    fake.failNext(new SetupCallError({ code: 'io', message: 'Access is denied.', hint: 'Try again later.' }));
    await user.click(within(r).getByRole('button', { name: 'Add to PATH' }));
    const alert = await within(r).findByRole('alert');
    expect(alert).toHaveTextContent('Access is denied.');
    expect(alert).toHaveTextContent('Try again later.');
  });

  it("cannot add when one of the app's files is missing, and says so", async () => {
    const status = fake.status.bind(fake);
    fake.status = async () => ({ ...(await status()), shimSource: null });
    mount();
    const r = await row();
    expect(await within(r).findByRole('alert')).toHaveTextContent(/files is missing/);
    expect(within(r).getByRole('button', { name: 'Add to PATH' })).toBeDisabled();
  });

  it('shows a loading and an error state', async () => {
    fake.failNext(new SetupCallError({ code: 'io', message: 'Registry unavailable', hint: null }));
    mount();
    const r = await row();
    expect(await within(r).findByRole('alert')).toHaveTextContent('Registry unavailable');
  });

  it('ready: shows Ready and Undo setup, and no other setup button', async () => {
    await fake.apply(OLD_USER_PATH);
    mount();
    const r = await row();
    await within(r).findByText('Ready');
    expect(within(r).getByRole('button', { name: 'Undo setup' })).toBeInTheDocument();
    expect(within(r).queryByRole('button', { name: 'Add to PATH' })).not.toBeInTheDocument();
    expect(within(r).queryByRole('button', { name: 'Repair' })).not.toBeInTheDocument();
  });

  it('needs repair: Repair applies, and Undo setup is there too', async () => {
    fake = new FakeSetup({ scale: 0, userPath: `${SHIMS_DIR};${OLD_USER_PATH}` });
    resetFakeSetup(fake);
    const user = userEvent.setup();
    mount();
    const r = await row();
    await within(r).findByText('Needs repair');
    expect(within(r).getByRole('button', { name: 'Undo setup' })).toBeInTheDocument();
    await user.click(within(r).getByRole('button', { name: 'Repair' }));
    await within(r).findByText('Ready');
  });
});

describe('Node outside rigg', () => {
  it('is a row with Move into rigg while there is something to move', async () => {
    resetFakeMove(new FakeMove('nvm', 0));
    const user = userEvent.setup();
    mount();
    const r = await row();
    expect(await within(r).findByText('Node outside rigg')).toBeInTheDocument();
    await user.click(within(r).getByRole('button', { name: 'Move into rigg' }));
    expect(onMove).toHaveBeenCalled();
  });

  it('is not there with nothing to move', async () => {
    mount();
    const r = await row();
    await within(r).findByText('Not set up');
    expect(screen.queryByText('Node outside rigg')).not.toBeInTheDocument();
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
    expect(d).toHaveTextContent(/your installed versions stay/i);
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
