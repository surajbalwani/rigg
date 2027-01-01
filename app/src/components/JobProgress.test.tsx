import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { JobView } from '../state/jobsReducer';
import JobProgress from './JobProgress';

const job = (over: Partial<JobView> = {}): JobView => ({
  jobId: 'j',
  request: null,
  version: null,
  state: 'running',
  stage: null,
  seen: [],
  progress: null,
  step: null,
  logs: [],
  result: null,
  error: null,
  settled: false,
  watch: null,
  offerDefault: false,
  ...over,
});

const steps = () => within(screen.getByRole('list', { name: 'Install steps' })).getAllByRole('listitem');

describe('JobProgress', () => {
  it('shows the stepper with the current step marked and spoken statuses', () => {
    render(<JobProgress job={job({ stage: 'download', seen: ['signature', 'download'] })} />);
    expect(steps().map((li) => li.textContent)).toEqual([
      '✓Signature (done)',
      '2Download (in progress)',
      '3Verify (waiting)',
      '4Extract (waiting)',
      '5Finish (waiting)',
    ]);
    expect(steps()[1]).toHaveAttribute('aria-current', 'step');
    expect(steps()[0]).not.toHaveAttribute('aria-current');
  });

  it('shows the optional release-list step only when it ran', () => {
    render(<JobProgress job={job({ stage: 'index', seen: ['index'] })} />);
    expect(steps()[0]).toHaveTextContent('Release list');
  });

  it('a bytes bar with MB, valuenow and a percentage width while downloading', () => {
    render(
      <JobProgress
        job={job({ stage: 'download', progress: { stage: 'download', done: 18_200_000, total: 36_400_000 } })}
      />,
    );
    const bar = screen.getByRole('progressbar', { name: 'Download' });
    expect(bar).toHaveAttribute('aria-valuenow', '18200000');
    expect(bar).toHaveAttribute('aria-valuemax', '36400000');
    expect(bar).toHaveAttribute('aria-valuetext', '18.2 of 36.4 MB');
    expect((bar.firstElementChild as HTMLElement).style.width).toBe('50%');
    expect(screen.getByText('18.2 of 36.4 MB')).toBeInTheDocument();
  });

  it('an unknown total is an indeterminate bar with no value', () => {
    render(
      <JobProgress job={job({ stage: 'download', progress: { stage: 'download', done: 5_000_000, total: null } })} />,
    );
    const bar = screen.getByRole('progressbar');
    expect(bar).not.toHaveAttribute('aria-valuenow');
    expect(bar).toHaveAttribute('aria-valuetext', '5.0 MB');
  });

  it('extraction counts files, labelled Extraction', () => {
    render(<JobProgress job={job({ stage: 'extract', progress: { stage: 'extract', done: 320, total: 2840 } })} />);
    expect(screen.getByRole('progressbar', { name: 'Extraction' })).toHaveAttribute(
      'aria-valuetext',
      '320 of 2,840 files',
    );
  });

  it('the bar never exceeds 100%', () => {
    render(<JobProgress job={job({ stage: 'download', progress: { stage: 'download', done: 50, total: 10 } })} />);
    expect((screen.getByRole('progressbar').firstElementChild as HTMLElement).style.width).toBe('100%');
  });

  it('no bar before progress, or once finished', () => {
    const { rerender } = render(<JobProgress job={job()} />);
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    rerender(
      <JobProgress
        job={job({ state: 'succeeded', stage: 'finalize', progress: { stage: 'extract', done: 1, total: 1 } })}
      />,
    );
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
  });

  it('announces the current activity politely, and nothing once finished', () => {
    const { rerender } = render(<JobProgress job={job({ stage: 'signature' })} />);
    expect(screen.getByRole('status')).toHaveTextContent('Checking the release signature');
    rerender(<JobProgress job={job({ state: 'queued' })} />);
    expect(screen.getByRole('status')).toHaveTextContent('Waiting for its turn');
    rerender(<JobProgress job={job()} />);
    expect(screen.getByRole('status')).toHaveTextContent('Starting');
    rerender(<JobProgress job={job({ state: 'failed', stage: 'verify' })} />);
    expect(screen.getByRole('status')).toHaveTextContent('');
    expect(steps().map((li) => li.textContent)).toContain('!Verify (stopped)');
  });
});

describe('JobProgress for adopt', () => {
  const adopt = (over: Partial<JobView> = {}) =>
    job({ request: { kind: 'adopt', toolchain: 'node', path: 'C:\\n' }, ...over });
  const adoptSteps = () => within(screen.getByRole('list', { name: 'Adopt steps' })).getAllByRole('listitem');

  it('lists verify, copy, finalize, not the install stages', () => {
    render(<JobProgress job={adopt({ stage: 'copy', seen: ['verify', 'copy'] })} />);
    expect(adoptSteps().map((li) => li.textContent)).toEqual([
      '\u2713Verify (done)',
      '2Copy (in progress)',
      '3Finish (waiting)',
    ]);
    expect(screen.queryByRole('list', { name: 'Install steps' })).not.toBeInTheDocument();
  });

  it('shows a Copy bar in MB while copying', () => {
    render(
      <JobProgress job={adopt({ stage: 'copy', progress: { stage: 'copy', done: 49_000_000, total: 98_000_000 } })} />,
    );
    const bar = screen.getByRole('progressbar', { name: 'Copy' });
    expect(bar).toHaveAttribute('aria-valuetext', '49.0 of 98.0 MB');
    expect((bar.firstElementChild as HTMLElement).style.width).toBe('50%');
  });

  it('speaks what the adopt stages do', () => {
    render(<JobProgress job={adopt({ stage: 'copy' })} />);
    expect(screen.getByRole('status')).toHaveTextContent('Copying the folder into rigg');
  });

  it('verify speaks about the folder, not a download', () => {
    render(<JobProgress job={adopt({ stage: 'verify' })} />);
    expect(screen.getByRole('status')).toHaveTextContent('Checking the folder');
  });
});
