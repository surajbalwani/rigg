import { render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { JobsContext, type JobsValue } from '../state/jobs';
import { makeReport, makeTool } from '../test/builders';
import GlobalTools from './GlobalTools';

const scan = vi.hoisted(() => vi.fn());
const check = vi.hoisted(() => vi.fn());
vi.mock('../api/globalTools', () => ({ scanGlobalTools: scan, checkGlobalUpdates: check }));

const jobs = (nodeEpoch: number): JobsValue => ({
  jobs: [],
  notices: [],
  nodeEpoch,
  start: () => Promise.resolve(''),
  cancel: () => {},
  dismissNotice: () => {},
});

const page = (epoch: number) => (
  <JobsContext.Provider value={jobs(epoch)}>
    <GlobalTools onOpenDoctor={() => {}} />
  </JobsContext.Provider>
);

beforeEach(() => {
  scan.mockReset();
  check.mockReset();
  scan.mockResolvedValue(
    makeReport([makeTool({ id: 'typescript', name: 'TypeScript', package: 'typescript', bin: 'tsc' })]),
  );
  check.mockResolvedValue({ updates: [], checkedAt: '' });
});

describe('Global tools and Node changes', () => {
  it('scans once on mount', async () => {
    render(page(0));
    await screen.findByText('TypeScript');
    expect(scan).toHaveBeenCalledTimes(1);
  });

  it('rescans when a job changed Node (the epoch moves), and not on unrelated renders', async () => {
    const { rerender } = render(page(0));
    await screen.findByText('TypeScript');
    rerender(page(0));
    expect(scan).toHaveBeenCalledTimes(1);
    rerender(page(1));
    await waitFor(() => expect(scan).toHaveBeenCalledTimes(2));
    rerender(page(1));
    expect(scan).toHaveBeenCalledTimes(2);
  });
});
