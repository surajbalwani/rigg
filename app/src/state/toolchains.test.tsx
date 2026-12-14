import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ToolchainsReport } from '../api/toolchains';
import { makeReport } from '../test/toolchains';
import { ToolchainsProvider, useToolchains } from './toolchains';

const scan = vi.hoisted(() => vi.fn());
vi.mock('../api/toolchains', () => ({ scanToolchains: scan }));

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function Probe() {
  const { state, scanning, rescan } = useToolchains();
  return (
    <div>
      <p data-testid="status">{state.status}</p>
      <p data-testid="scanning">{String(scanning)}</p>
      <p data-testid="detail">
        {state.status === 'ready' ? state.report.scanDir : state.status === 'error' ? state.message : ''}
      </p>
      <button onClick={rescan}>rescan</button>
    </div>
  );
}

const renderProbe = () =>
  render(
    <ToolchainsProvider>
      <Probe />
    </ToolchainsProvider>,
  );
const status = () => screen.getByTestId('status').textContent;

beforeEach(() => scan.mockReset());

describe('ToolchainsProvider', () => {
  it('starts loading, scans once, then is ready with the report', async () => {
    const d = deferred<ToolchainsReport>();
    scan.mockReturnValue(d.promise);
    renderProbe();
    expect(status()).toBe('loading');
    expect(screen.getByTestId('scanning')).toHaveTextContent('true');
    await act(async () => d.resolve(makeReport({}, 'C:\\here')));
    expect(status()).toBe('ready');
    expect(screen.getByTestId('detail')).toHaveTextContent('C:\\here');
    expect(screen.getByTestId('scanning')).toHaveTextContent('false');
    expect(scan).toHaveBeenCalledTimes(1);
  });

  it('reports an Error message', async () => {
    scan.mockRejectedValueOnce(new Error('detector crashed'));
    renderProbe();
    await screen.findByText('error');
    expect(screen.getByTestId('detail')).toHaveTextContent('detector crashed');
    expect(screen.getByTestId('scanning')).toHaveTextContent('false');
  });

  it('stringifies a non-Error rejection', async () => {
    scan.mockRejectedValueOnce('plain text');
    renderProbe();
    await screen.findByText('error');
    expect(screen.getByTestId('detail')).toHaveTextContent('plain text');
  });

  it('Retry after an error goes back to loading, then ready', async () => {
    scan.mockRejectedValueOnce(new Error('first'));
    renderProbe();
    await screen.findByText('error');
    const d = deferred<ToolchainsReport>();
    scan.mockReturnValue(d.promise);
    await userEvent.setup().click(screen.getByText('rescan'));
    expect(status()).toBe('loading');
    await act(async () => d.resolve(makeReport({}, 'C:\\again')));
    expect(status()).toBe('ready');
  });

  it('a rescan keeps showing the previous report while scanning', async () => {
    scan.mockResolvedValueOnce(makeReport({}, 'C:\\one'));
    renderProbe();
    await screen.findByText('ready');
    const d = deferred<ToolchainsReport>();
    scan.mockReturnValue(d.promise);
    await userEvent.setup().click(screen.getByText('rescan'));
    expect(status()).toBe('ready');
    expect(screen.getByTestId('detail')).toHaveTextContent('C:\\one');
    expect(screen.getByTestId('scanning')).toHaveTextContent('true');
    await act(async () => d.resolve(makeReport({}, 'C:\\two')));
    expect(screen.getByTestId('detail')).toHaveTextContent('C:\\two');
    expect(screen.getByTestId('scanning')).toHaveTextContent('false');
  });

  it('a failed rescan replaces the report with the error', async () => {
    scan.mockResolvedValueOnce(makeReport());
    renderProbe();
    await screen.findByText('ready');
    scan.mockRejectedValueOnce(new Error('second failed'));
    await userEvent.setup().click(screen.getByText('rescan'));
    await screen.findByText('error');
    expect(screen.getByTestId('detail')).toHaveTextContent('second failed');
  });

  it('ignores a slow earlier scan that resolves after a newer one', async () => {
    const slow = deferred<ToolchainsReport>();
    const fast = deferred<ToolchainsReport>();
    scan.mockReturnValueOnce(slow.promise).mockReturnValueOnce(fast.promise);
    renderProbe();
    await userEvent.setup().click(screen.getByText('rescan'));
    await act(async () => fast.resolve(makeReport({}, 'C:\\fast')));
    await act(async () => slow.resolve(makeReport({}, 'C:\\slow')));
    expect(screen.getByTestId('detail')).toHaveTextContent('C:\\fast');
  });

  it('ignores a failure from a superseded scan', async () => {
    const slow = deferred<ToolchainsReport>();
    const fast = deferred<ToolchainsReport>();
    scan.mockReturnValueOnce(slow.promise).mockReturnValueOnce(fast.promise);
    renderProbe();
    await userEvent.setup().click(screen.getByText('rescan'));
    await act(async () => fast.resolve(makeReport({}, 'C:\\fast')));
    await act(async () => slow.reject(new Error('late failure')));
    expect(status()).toBe('ready');
  });

  it('does not set state after unmount', async () => {
    const d = deferred<ToolchainsReport>();
    scan.mockReturnValue(d.promise);
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const { unmount } = renderProbe();
    unmount();
    d.resolve(makeReport());
    await Promise.resolve();
    expect(spy).not.toHaveBeenCalled();
  });
});

describe('useToolchains without a provider', () => {
  it('reads as loading with a no-op rescan', async () => {
    render(<Probe />);
    expect(status()).toBe('loading');
    expect(screen.getByTestId('scanning')).toHaveTextContent('false');
    await userEvent.setup().click(screen.getByText('rescan'));
    expect(scan).not.toHaveBeenCalled();
  });
});
