import { render } from '@testing-library/react';
import type { ReactElement } from 'react';
import { vi } from 'vitest';
import { FakeJobRunner, resetFakeRunner } from '../api/fakeJobs';
import type { SetupStatus } from '../api/setup';
import NoticeTray from '../components/NoticeTray';
import { JobsProvider } from '../state/jobs';
import { SetupContext } from '../state/setup';
import { ToolchainsContext } from '../state/toolchains';
import { setupValue } from './setupBuilders';
import { ctx } from './toolchains';

export const rescanSpy = vi.fn();

/** A fresh fast fake runner for the browser path; returns it so a test can inject failures. */
export function freshRunner(scale = 0): FakeJobRunner {
  const r = new FakeJobRunner({ scale });
  resetFakeRunner(r);
  return r;
}

/**
 * Renders UI inside a toolchains context, the jobs provider, and the notice tray. `setup` is the setup
 * status the UI sees (null = not known yet).
 */
export function renderWithJobs(ui: ReactElement, setup: SetupStatus | null = null) {
  rescanSpy.mockReset();
  return render(
    <ToolchainsContext.Provider value={ctx({ status: 'loading' }, { rescan: rescanSpy })}>
      <SetupContext.Provider value={setupValue(setup)}>
        <JobsProvider>
          {ui}
          <NoticeTray />
        </JobsProvider>
      </SetupContext.Provider>
    </ToolchainsContext.Provider>,
  );
}
