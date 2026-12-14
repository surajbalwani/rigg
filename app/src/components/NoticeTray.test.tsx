import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { JobsContext, useJobs, type JobsValue } from '../state/jobs';
import type { Notice } from '../state/jobsReducer';
import NoticeTray, { AUTO_DISMISS_MS } from './NoticeTray';
import { freshRunner, renderWithJobs } from '../test/jobs';
import { makeSetup, makeShadow, setupValue } from '../test/setupBuilders';
import { SetupContext } from '../state/setup';

const notice = (over: Partial<Notice> = {}): Notice => ({
  id: 'n1',
  jobId: 'n1',
  tone: 'success',
  title: 'Installed Node.js 24.22.3',
  detail: null,
  action: null,
  ...over,
});

const dismiss = vi.fn();
const start = vi.fn(() => Promise.resolve('x'));
const tray = (notices: Notice[]) => {
  const value: JobsValue = { jobs: [], notices, nodeEpoch: 0, start, cancel: () => {}, dismissNotice: dismiss };
  return (
    <JobsContext.Provider value={value}>
      <NoticeTray />
    </JobsContext.Provider>
  );
};

beforeEach(() => {
  dismiss.mockReset();
  start.mockClear();
});
afterEach(() => vi.useRealTimers());

describe('NoticeTray', () => {
  it('is a polite live region that is empty when there is nothing to say', () => {
    render(tray([]));
    const region = screen.getByRole('status', { name: 'Notifications' });
    expect(region).toHaveAttribute('aria-live', 'polite');
    expect(region).toBeEmptyDOMElement();
  });

  it('announces each notice with its detail inside the live region', () => {
    render(
      tray([
        notice(),
        notice({ id: 'n2', tone: 'error', title: "Couldn't install Node.js 22", detail: 'connection reset Retry' }),
      ]),
    );
    const region = screen.getByRole('status', { name: 'Notifications' });
    expect(within(region).getByText('Installed Node.js 24.22.3')).toBeInTheDocument();
    expect(within(region).getByText('connection reset Retry')).toBeInTheDocument();
  });

  it('dismisses with the button', async () => {
    const user = userEvent.setup();
    render(tray([notice()]));
    await user.click(screen.getByRole('button', { name: 'Dismiss: Installed Node.js 24.22.3' }));
    expect(dismiss).toHaveBeenCalledWith('n1');
  });

  it('success and info toasts dismiss themselves, errors stay', () => {
    vi.useFakeTimers();
    render(tray([notice(), notice({ id: 'i', tone: 'info' }), notice({ id: 'e', tone: 'error' })]));
    act(() => vi.advanceTimersByTime(AUTO_DISMISS_MS + 10));
    expect(dismiss.mock.calls.map((c) => c[0]).sort()).toEqual(['i', 'n1']);
  });

  it('a re-render does not restart the timer', () => {
    vi.useFakeTimers();
    const { rerender } = render(tray([notice()]));
    act(() => vi.advanceTimersByTime(AUTO_DISMISS_MS - 100));
    rerender(tray([notice()]));
    act(() => vi.advanceTimersByTime(150));
    expect(dismiss).toHaveBeenCalledTimes(1);
  });

  it('an action button runs its request and dismisses the toast', async () => {
    const user = userEvent.setup();
    const request = { kind: 'set-default', toolchain: 'node', version: '26.13.1' } as const;
    render(tray([notice({ action: { label: 'Set as default', request } })]));
    await user.click(screen.getByRole('button', { name: 'Set as default' }));
    expect(start).toHaveBeenCalledWith(request);
    expect(dismiss).toHaveBeenCalledWith('n1');
  });
});

describe('NoticeTray: adopt advice appears once (A1/A2)', () => {
  const SHADOW = makeShadow({
    dir: 'C:\\Program Files\\nodejs',
    fix: 'Uninstall Node.js from Windows Settings > Apps (after adopting it into rigg), or remove it from PATH.',
    fixAdopted: 'Uninstall Node.js from Windows Settings > Apps, or remove it from PATH.',
  });
  const adopted = (over: Partial<Notice> = {}) =>
    notice({ title: 'Adopted Node.js v26.13.1 into rigg', adoptedFrom: 'C:\\Program Files\\nodejs', ...over });
  const withSetup = (notices: Notice[], setup = makeSetup({ state: 'ready', shadowedBy: [SHADOW] })) => {
    const value: JobsValue = { jobs: [], notices, nodeEpoch: 0, start, cancel: () => {}, dismissNotice: dismiss };
    return (
      <SetupContext.Provider value={setupValue(setup)}>
        <JobsContext.Provider value={value}>
          <NoticeTray />
        </JobsContext.Provider>
      </SetupContext.Provider>
    );
  };

  it('with a "Not active" reason there is no Next line and the fix shows exactly once, as fixAdopted', () => {
    render(withSetup([adopted({ defaultOf: 'node' })]));
    const region = screen.getByRole('status', { name: 'Notifications' });
    expect(within(region).getByText(/^Not active: C:\\Program Files\\nodejs\\node\.exe runs first/)).toHaveTextContent(
      'Uninstall Node.js from Windows Settings > Apps, or remove it from PATH.',
    );
    expect(within(region).queryByText(/Next:/)).not.toBeInTheDocument();
    expect(region.textContent?.match(/Uninstall Node\.js/g)).toHaveLength(1);
    expect(region).not.toHaveTextContent('after adopting');
  });

  it('without a reason, "Next: <fixAdopted>"', () => {
    render(withSetup([adopted()]));
    const region = screen.getByRole('status', { name: 'Notifications' });
    expect(
      within(region).getByText('Next: Uninstall Node.js from Windows Settings > Apps, or remove it from PATH.'),
    ).toBeInTheDocument();
    expect(region).not.toHaveTextContent('after adopting');
  });

  it('a default-set toast for something not adopted keeps the plain fix', () => {
    render(withSetup([notice({ defaultOf: 'node' })]));
    expect(screen.getByRole('status', { name: 'Notifications' })).toHaveTextContent('(after adopting it into rigg)');
  });
});

describe('NoticeTray with real jobs', () => {
  it('announces a background job finishing', async () => {
    freshRunner();
    function Go() {
      const jobs = useJobs();
      return (
        <button onClick={() => void jobs.start({ kind: 'uninstall', toolchain: 'node', version: '22.23.5' })}>
          go
        </button>
      );
    }
    const user = userEvent.setup();
    renderWithJobs(<Go />);
    await user.click(screen.getByRole('button', { name: 'go' }));
    const region = screen.getByRole('status', { name: 'Notifications' });
    expect(await within(region).findByText('Removed Node.js 22.23.5')).toBeInTheDocument();
  });
});
