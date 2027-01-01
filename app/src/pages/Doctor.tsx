import { BUTTON, PRIMARY } from '../components/Modal';
import { PageHeader } from '../components/Page';
import { useSetup } from '../state/setup';
import DoctorChecks from './setup/DoctorChecks';
import { useDoctor } from './setup/useDoctor';
import { APP_NAME } from '../brand';

/** Doctor: every check `rigg doctor` runs, grouped by toolchain, with the fix for each problem. */
export default function Doctor({ onOpenSettings }: { onOpenSettings: () => void }) {
  const { state, rerun } = useDoctor();
  const setup = useSetup().state;
  const needsSetup = setup.status === 'ready' && setup.setup.state !== 'ready';
  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <PageHeader eyebrow="Diagnostics" title="Doctor" description="Find and fix toolchain problems." />
        <button type="button" onClick={rerun} disabled={state.status === 'loading'} className={BUTTON}>
          Re-run
        </button>
      </div>
      {needsSetup && (
        <section
          aria-label="Setup needed"
          className="mb-6 flex flex-wrap items-center justify-between gap-4 rounded-card border border-update/30 bg-update/[0.06] px-5 py-4"
        >
          <p className="text-[14px] leading-relaxed">
            {setup.setup.state === 'needs-repair'
              ? `Some of ${APP_NAME}'s files are missing or out of date, so some checks below will fail.`
              : `${APP_NAME} isn't on your PATH, so some checks below will fail.`}
          </p>
          <button type="button" onClick={onOpenSettings} className={PRIMARY}>
            Open Settings
          </button>
        </section>
      )}
      <DoctorChecks state={state} onRetry={rerun} />
    </>
  );
}
