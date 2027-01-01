import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeSetup, OLD_USER_PATH, SHIMS_DIR, resetFakeSetup } from '../api/fixtures/setup';
import { SetupCallError } from '../api/setup';
import { SetupProvider } from '../state/setup';
import Doctor from './Doctor';

let fake: FakeSetup;
const onOpenSettings = vi.fn();

beforeEach(() => {
  fake = new FakeSetup({ scale: 0 });
  resetFakeSetup(fake);
  onOpenSettings.mockReset();
});

const mount = () =>
  render(
    <SetupProvider>
      <Doctor onOpenSettings={onOpenSettings} />
    </SetupProvider>,
  );

describe('Doctor fixes and messages (S5)', () => {
  const withChecks = (checks: import('../api/setup').DoctorCheck[]) => {
    const f = new FakeSetup({ scale: 0 });
    f.doctor = async () => ({ checks });
    resetFakeSetup(f);
  };

  it('a "Run: cmd" fix shows a Run label and the command in monospace, never "Fix: Run:"', async () => {
    withChecks([{ id: 'shims', toolchain: null, status: 'warn', message: 'files missing', fix: 'Run: rigg setup' }]);
    mount();
    const li = (await screen.findByText('Files missing')).closest('li')!;
    expect(li).toHaveTextContent('Run rigg setup');
    expect(li).not.toHaveTextContent('Fix');
    expect(li).not.toHaveTextContent('Run:');
    const cmd = within(li).getByText('rigg setup');
    expect(cmd.className).toMatch(/font-mono/);
  });

  it('a sentence fix shows a Fix label and plain text', async () => {
    withChecks([
      {
        id: 'shims',
        toolchain: null,
        status: 'warn',
        message: 'files missing',
        fix: 'Open Settings and press Add to PATH.',
      },
    ]);
    mount();
    const li = (await screen.findByText('Files missing')).closest('li')!;
    const fix = within(li).getByText('Open Settings and press Add to PATH.');
    expect(li).toHaveTextContent('Fix Open Settings and press Add to PATH.');
    expect(fix.className).not.toMatch(/font-mono/);
  });

  it('capitalizes the first letter of messages, but not a leading path', async () => {
    withChecks([
      { id: 'shims', toolchain: null, status: 'ok', message: 'files are fine', fix: null },
      {
        id: 'path',
        toolchain: null,
        status: 'warn',
        message: 'C:\\Program Files\\nodejs\\node.exe runs first',
        fix: null,
      },
    ]);
    mount();
    expect(await screen.findByText('Files are fine')).toBeInTheDocument();
    expect(screen.getByText('C:\\Program Files\\nodejs\\node.exe runs first')).toBeInTheDocument();
  });
});

describe('Doctor page', () => {
  it('runs the checks and groups them, rigg-wide first, with a status in words', async () => {
    mount();
    expect(screen.getByRole('heading', { level: 1, name: 'Doctor' })).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Running checks');
    const rigg = await screen.findByRole('region', { name: 'rigg' });
    const node = screen.getByRole('region', { name: 'Node.js' });
    expect(rigg.compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const shims = within(rigg)
      .getByText(/ome of rigg's files are missing/)
      .closest('li')!;
    expect(shims).toHaveTextContent('Failed');
    expect(shims).toHaveTextContent('Fix Open Settings and press Add to PATH.');
    expect(
      within(node)
        .getByText(/igg's default Node\.js/)
        .closest('li'),
    ).toHaveTextContent('OK');
    const project = within(node)
      .getByText(/reached end of life/)
      .closest('li')!;
    expect(project).toHaveTextContent('Warning');
    expect(project).toHaveTextContent(/Run rigg pin 24/);
    expect(project).not.toHaveTextContent('Run:');
  });

  it('summarises the counts', async () => {
    mount();
    await screen.findByRole('region', { name: 'rigg' });
    expect(screen.getByText(/OK · .* warnings? · 1 failed/)).toBeInTheDocument();
  });

  it('Re-run runs the checks again and is disabled meanwhile', async () => {
    const doctor = vi.spyOn(fake, 'doctor');
    const user = userEvent.setup();
    mount();
    await screen.findByRole('region', { name: 'rigg' });
    expect(doctor).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: 'Re-run' }));
    await screen.findByRole('region', { name: 'rigg' });
    expect(doctor).toHaveBeenCalledTimes(2);
  });

  it('Re-run is disabled while the checks run', async () => {
    fake.scale = 1;
    mount();
    expect(screen.getByRole('button', { name: 'Re-run' })).toBeDisabled();
    expect(await screen.findByRole('region', { name: 'rigg' }, { timeout: 3000 })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Re-run' })).toBeEnabled();
  });

  it('shows a failure and lets you try again', async () => {
    fake.failNext(new SetupCallError({ code: 'io', message: 'Could not read the registry', hint: null }));
    const user = userEvent.setup();
    mount();
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not read the registry');
    // failNext applies to whichever command ran first (status or doctor), so retry until the checks show.
    await user.click(screen.getAllByRole('button', { name: 'Try again' })[0]);
    expect(await screen.findByRole('region', { name: 'rigg' })).toBeInTheDocument();
  });

  it('while setup is not ready, a card at the top leads to Settings', async () => {
    const user = userEvent.setup();
    mount();
    const card = await screen.findByRole('region', { name: 'Setup needed' });
    expect(card).toHaveTextContent(/isn't on your PATH/);
    await user.click(within(card).getByRole('button', { name: 'Open Settings' }));
    expect(onOpenSettings).toHaveBeenCalled();
  });

  it('says what is wrong on a half-set-up PC', async () => {
    resetFakeSetup(new FakeSetup({ scale: 0, userPath: `${SHIMS_DIR};${OLD_USER_PATH}` }));
    mount();
    expect(await screen.findByRole('region', { name: 'Setup needed' })).toHaveTextContent(/missing or out of date/i);
  });

  it('has no setup card once rigg is ready', async () => {
    await fake.apply(OLD_USER_PATH);
    mount();
    await screen.findByRole('region', { name: 'rigg' });
    expect(screen.queryByRole('region', { name: 'Setup needed' })).not.toBeInTheDocument();
  });
});

describe('Doctor page (Tauri responses)', () => {
  it('shows an error when run_doctor returns something that is not a report', async () => {
    const f = new FakeSetup({ scale: 0 });
    resetFakeSetup(f);
    f.doctor = async () => ({}) as never;
    mount();
    expect(await screen.findByRole('alert')).toHaveTextContent('unexpected Doctor report');
  });
});
