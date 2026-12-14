import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeJobRunner, resetFakeRunner } from '../api/fakeJobs';
import type { JobRequest, JobSummary } from '../api/jobs';
import { emitTauriEvent, invokeMock, listenerCount, resetTauriMocks, setTauri } from '../test/tauri';
import { ctx } from '../test/toolchains';
import { JobsProvider, useJob, useJobs, type StartOptions } from './jobs';
import { ToolchainsContext } from './toolchains';

vi.mock('@tauri-apps/api/core', async () => (await import('../test/tauri')).coreMock);
vi.mock('@tauri-apps/api/event', async () => (await import('../test/tauri')).eventMock);

const INSTALL: JobRequest = { kind: 'install', toolchain: 'node', spec: '22' };

beforeEach(() => {
  resetTauriMocks();
  resetFakeRunner(new FakeJobRunner({ scale: 0 }));
});

let api: ReturnType<typeof useJobs>;
let lastId = '';
function Probe({ id = '' }: { id?: string }) {
  // The probe hands the hook's value to the test body, which reads it after render.
  // eslint-disable-next-line react-hooks/globals -- test helper, not app code
  api = useJobs();
  const job = useJob(id || null);
  return (
    <div>
      <p data-testid="jobs">{api.jobs.map((j) => `${j.jobId}:${j.state}:${j.stage ?? '-'}`).join(',')}</p>
      <p data-testid="epoch">{api.nodeEpoch}</p>
      <p data-testid="one">{job ? job.state : 'none'}</p>
      <ul>
        {api.notices.map((n) => (
          <li key={n.id}>{n.title}</li>
        ))}
      </ul>
    </div>
  );
}

const rescan = vi.fn();
function mount(id?: string) {
  rescan.mockReset();
  return render(
    <ToolchainsContext.Provider value={ctx({ status: 'loading' }, { rescan })}>
      <JobsProvider>
        <Probe id={id} />
      </JobsProvider>
    </ToolchainsContext.Provider>,
  );
}

const start = (req: JobRequest = INSTALL, o?: StartOptions) =>
  act(async () => {
    lastId = await api.start(req, o);
  });

const summary = (over: Partial<JobSummary> = {}): JobSummary => ({
  jobId: 'j1',
  request: INSTALL,
  state: 'succeeded',
  startedAt: null,
  finishedAt: null,
  result: { kind: 'install', version: '22.23.5', path: 'p', alreadyInstalled: false, setAsDefault: false },
  error: null,
  ...over,
});

describe('in a browser (fake runner)', () => {
  it('runs a job to success, rescans on rigg://changed, and toasts', async () => {
    mount();
    await start();
    await waitFor(() => expect(screen.getByTestId('jobs')).toHaveTextContent(`${lastId}:succeeded`), { timeout: 5000 });
    await waitFor(() =>
      expect(screen.getByRole('listitem')).toHaveTextContent('Node.js 22.23.5 was already installed'),
    );
    expect(rescan).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId('epoch')).toHaveTextContent('1');
  });

  it('cancel stops a running job', async () => {
    mount();
    await start({ kind: 'install', toolchain: 'node', spec: '18' });
    await waitFor(() => expect(screen.getByTestId('jobs')).toHaveTextContent(/running:(index|signature|download)/));
    act(() => api.cancel(lastId));
    await waitFor(() => expect(screen.getByTestId('jobs')).toHaveTextContent(`${lastId}:cancelled`));
    expect(screen.getByRole('listitem')).toHaveTextContent(/Cancelled/);
  });

  it('cancel swallows a failure of the cancel command', async () => {
    mount();
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'cancel_job' ? Promise.reject('nope') : Promise.resolve([]),
    );
    act(() => api.cancel('x'));
    await Promise.resolve();
    expect(invokeMock).toHaveBeenCalledWith('cancel_job', { jobId: 'x' });
  });

  it('a start failure (the fake rejects nothing, so force one) becomes a failed job with a toast', async () => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'start_job'
        ? Promise.reject({ code: 'busy', message: 'Node 22 is being installed.', hint: null })
        : Promise.resolve([]),
    );
    mount();
    await start();
    expect(lastId).toMatch(/^local-/);
    expect(screen.getByTestId('jobs')).toHaveTextContent(`${lastId}:failed`);
    expect(screen.getByRole('listitem')).toHaveTextContent('Already in progress');
  });

  it('a start failure with a plain string reports it as an error toast', async () => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'start_job' ? Promise.reject('queue is closed') : Promise.resolve([]),
    );
    mount();
    await start();
    expect(screen.getByRole('listitem')).toHaveTextContent("Couldn't install Node.js 22");
  });

  it('dismissNotice removes a toast', async () => {
    mount();
    await start(INSTALL);
    await screen.findByRole('listitem', undefined, { timeout: 5000 });
    act(() => api.dismissNotice(lastId));
    expect(screen.queryByRole('listitem')).not.toBeInTheDocument();
  });

  it('useJob is undefined for no id or an unknown id', () => {
    mount('nope');
    expect(screen.getByTestId('one')).toHaveTextContent('none');
  });
});

describe('inside Tauri (events from Rust)', () => {
  beforeEach(() => {
    setTauri(true);
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'start_job' ? Promise.resolve({ jobId: 'j1' }) : Promise.resolve([]),
    );
  });

  it('subscribes on mount and unsubscribes on unmount', async () => {
    const { unmount } = mount();
    await waitFor(() => expect(listenerCount('rigg://job')).toBe(1));
    expect(listenerCount('rigg://changed')).toBe(1);
    unmount();
    expect(listenerCount('rigg://job')).toBe(0);
    expect(listenerCount('rigg://changed')).toBe(0);
  });

  it('unmounting before the subscription resolves still cleans up', async () => {
    const { unmount } = mount();
    unmount();
    await waitFor(() => expect(listenerCount('rigg://job')).toBe(0));
  });

  it('tracks stage and progress live from rigg://job events', async () => {
    mount('j1');
    await waitFor(() => expect(listenerCount('rigg://job')).toBe(1));
    await start(INSTALL, { version: '22.23.5' });
    act(() => {
      emitTauriEvent('rigg://job', { jobId: 'j1', type: 'state', state: 'running' });
      emitTauriEvent('rigg://job', { jobId: 'j1', type: 'stage', stage: 'download' });
      emitTauriEvent('rigg://job', { jobId: 'j1', type: 'progress', stage: 'download', done: 5, total: 10 });
    });
    expect(screen.getByTestId('jobs')).toHaveTextContent('j1:running:download');
    expect(api.jobs[0].progress).toEqual({ stage: 'download', done: 5, total: 10 });
    expect(api.jobs[0].version).toBe('22.23.5');
  });

  it('on a terminal state it fetches the summary for the result, then toasts', async () => {
    mount('j1');
    await waitFor(() => expect(listenerCount('rigg://job')).toBe(1));
    await start();
    invokeMock.mockImplementation((cmd: string) =>
      Promise.resolve(cmd === 'list_jobs' ? [summary()] : { jobId: 'j1' }),
    );
    act(() => emitTauriEvent('rigg://job', { jobId: 'j1', type: 'state', state: 'succeeded' }));
    await waitFor(() => expect(screen.getByRole('listitem')).toHaveTextContent('Installed Node.js 22.23.5'));
    expect(api.jobs[0].result).toMatchObject({ version: '22.23.5' });
  });

  it('when the final event carries the result, list_jobs is not needed', async () => {
    mount('j1');
    await waitFor(() => expect(listenerCount('rigg://job')).toBe(1));
    await start();
    invokeMock.mockClear();
    const result = { kind: 'install', version: '22.23.5', path: 'p', alreadyInstalled: false, setAsDefault: false };
    act(() => emitTauriEvent('rigg://job', { jobId: 'j1', type: 'state', state: 'succeeded', result }));
    await waitFor(() => expect(screen.getByRole('listitem')).toHaveTextContent('Installed Node.js 22.23.5'));
    expect(invokeMock).not.toHaveBeenCalledWith('list_jobs', undefined);
  });

  it('a failed event carries its error into the toast', async () => {
    mount('j1');
    await waitFor(() => expect(listenerCount('rigg://job')).toBe(1));
    await start();
    act(() =>
      emitTauriEvent('rigg://job', {
        jobId: 'j1',
        type: 'state',
        state: 'failed',
        error: { code: 'signature', message: 'Bad signature.', hint: null },
      }),
    );
    expect(await screen.findByRole('listitem')).toHaveTextContent("Couldn't install");
    expect(api.jobs[0].error?.message).toBe('Bad signature.');
  });

  it('if the summary cannot be fetched, a failed job still ends with a message', async () => {
    mount('j1');
    await waitFor(() => expect(listenerCount('rigg://job')).toBe(1));
    await start();
    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'list_jobs' ? Promise.reject('gone') : Promise.resolve({ jobId: 'j1' }),
    );
    act(() => emitTauriEvent('rigg://job', { jobId: 'j1', type: 'state', state: 'failed' }));
    await waitFor(() => expect(screen.getByRole('listitem')).toHaveTextContent("Couldn't install"));
  });

  it('a non-list reply from list_jobs is ignored', async () => {
    invokeMock.mockResolvedValue({ not: 'a list' });
    mount();
    await waitFor(() => expect(listenerCount('rigg://job')).toBe(1));
    expect(screen.getByTestId('jobs')).toHaveTextContent('');
  });

  it('rigg://changed rescans, and only bumps the node epoch for node', async () => {
    mount();
    await waitFor(() => expect(listenerCount('rigg://changed')).toBe(1));
    act(() => emitTauriEvent('rigg://changed', { toolchains: ['python'] }));
    expect(rescan).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId('epoch')).toHaveTextContent('0');
    act(() => emitTauriEvent('rigg://changed', { toolchains: ['node'] }));
    expect(rescan).toHaveBeenCalledTimes(2);
    expect(screen.getByTestId('epoch')).toHaveTextContent('1');
  });

  it('picks up jobs that were already running when the window opened', async () => {
    invokeMock.mockImplementation((cmd: string) =>
      Promise.resolve(cmd === 'list_jobs' ? [summary({ jobId: 'old', state: 'running', result: null })] : null),
    );
    mount();
    await waitFor(() => expect(screen.getByTestId('jobs')).toHaveTextContent('old:running'));
  });

  it('a subscription that fails does not break the app', async () => {
    const { listenMock } = await import('../test/tauri');
    listenMock.mockRejectedValueOnce(new Error('no bus'));
    mount();
    await start();
    expect(screen.getByTestId('jobs')).toHaveTextContent('j1');
  });
});

describe('default context', () => {
  it('works without a provider (pages render in isolation)', async () => {
    const user = userEvent.setup();
    function Bare() {
      const j = useJobs();
      return <button onClick={() => void j.start(INSTALL).then(() => j.cancel('x'))}>go {j.jobs.length}</button>;
    }
    render(<Bare />);
    await user.click(screen.getByRole('button', { name: 'go 0' }));
  });
});
