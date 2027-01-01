import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeMove, resetFakeMove, type MoveCase } from '../../api/fixtures/move';
import { FakeSetup, OLD_USER_PATH, resetFakeSetup, type FakeSetupOptions } from '../../api/fixtures/setup';
import { SetupCallError } from '../../api/setup';
import { MoveProvider } from '../../state/move';
import { SetupProvider } from '../../state/setup';
import Alerts from './Alerts';

const onFix = vi.fn();
let setup: FakeSetup;
let move: FakeMove;

/** Renders the alerts again on the same PC, once both of its scans are in. */
async function again() {
  const status = vi.spyOn(setup, 'status');
  const scan = vi.spyOn(move, 'scan');
  const view = render(
    <SetupProvider>
      <MoveProvider>
        <Alerts onFix={onFix} />
      </MoveProvider>
    </SetupProvider>,
  );
  await waitFor(() => expect(status).toHaveBeenCalled());
  await waitFor(() => expect(scan).toHaveBeenCalled());
  await act(async () => void (await Promise.all([...status.mock.results, ...scan.mock.results].map((r) => r.value))));
  return view;
}
async function mount(options: FakeSetupOptions, pc: MoveCase = 'none', versions: string[] = []) {
  setup = new FakeSetup({ scale: 0, ...options });
  move = new FakeMove(pc, 0);
  move.riggHas(...versions);
  resetFakeSetup(setup);
  resetFakeMove(move);
  return again();
}
const button = (name: string) => screen.queryByRole('button', { name });
const ON = { ready: true };

beforeEach(() => {
  localStorage.clear();
  onFix.mockReset();
});

describe('not on PATH', () => {
  it('Add to PATH adds it and says what to do next', async () => {
    const user = userEvent.setup();
    await mount({});
    const apply = vi.spyOn(setup, 'apply');
    await user.click(button('Add to PATH')!);
    expect(await screen.findByText(/Open a new terminal/)).toBeInTheDocument();
    expect(apply).toHaveBeenCalledWith(OLD_USER_PATH);
    expect(button('Add to PATH')).not.toBeInTheDocument();
    await user.click(button('Dismiss')!);
    expect(screen.queryByText(/Open a new terminal/)).not.toBeInTheDocument();
  });

  it('a failure says why, and the button still works', async () => {
    const user = userEvent.setup();
    await mount({});
    setup.failNext(new SetupCallError({ code: 'io', message: 'Access is denied.', hint: null }));
    await user.click(button('Add to PATH')!);
    expect(await screen.findByRole('alert')).toHaveTextContent('Access is denied.');
    await user.click(button('Add to PATH')!);
    expect(await screen.findByText(/Open a new terminal/)).toBeInTheDocument();
  });

  it('dismissing it is forever', async () => {
    const { unmount } = await mount({});
    await userEvent.setup().click(button('Dismiss')!);
    expect(button('Add to PATH')).not.toBeInTheDocument();
    unmount();
    await again();
    expect(button('Add to PATH')).not.toBeInTheDocument();
  });
});

describe('another Node.js wins', () => {
  it('Fix it opens the window', async () => {
    await mount(ON, 'installer', ['24.22.3']);
    await userEvent.setup().click(button('Fix it')!);
    expect(onFix).toHaveBeenCalledTimes(1);
  });

  it.each<[string, FakeSetupOptions, MoveCase, string[]]>([
    ['nothing runs before the one in rigg', { ...ON, shadows: [] }, 'nvm', ['24.22.3']],
    ['rigg has no version of its own', ON, 'installer', []],
    ['the window has nothing to offer', ON, 'none', ['24.22.3']],
  ])('is not shown when %s', async (_name, options, pc, versions) => {
    await mount(options, pc, versions);
    expect(button('Fix it')).not.toBeInTheDocument();
  });

  it('the PATH alert comes first', async () => {
    await mount({}, 'installer', ['24.22.3']);
    expect(button('Add to PATH')).toBeInTheDocument();
    expect(button('Fix it')).not.toBeInTheDocument();
  });

  it('dismissing it holds until something else is found', async () => {
    const { unmount } = await mount(ON, 'installer', ['24.22.3']);
    await userEvent.setup().click(button('Dismiss')!);
    unmount();
    const second = await again();
    expect(button('Fix it')).not.toBeInTheDocument();
    second.unmount();
    await mount(ON, 'both', ['24.22.3']);
    expect(button('Fix it')).toBeInTheDocument();
  });
});
