import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { getSandboxStatus, sandboxAdd, sandboxFail, sandboxReset } from '../api/sandbox';
import { applySetup, getSetupStatus } from '../api/setup';
import { APP_NAME } from '../brand';
import { SandboxContext, type StartError } from '../pages/devOptions/context';
import { PRESETS, installsFor, type Choices } from '../pages/devOptions/model';
import { MOVE_SKIPPED_KEY } from './move';

const CHOICES_KEY = 'rigg:sandbox.choices';
/** Every key the app keeps in localStorage starts like this. */
const STORAGE_PREFIX = MOVE_SKIPPED_KEY.slice(0, MOVE_SKIPPED_KEY.indexOf('.') + 1);

function loadChoices(): Choices {
  try {
    const raw = sessionStorage.getItem(CHOICES_KEY);
    if (raw) return JSON.parse(raw) as Choices;
  } catch {
    // Unreadable: start over.
  }
  return PRESETS[0].choices;
}

function clearAppStorage(): void {
  for (const key of Object.keys(localStorage)) if (key.startsWith(STORAGE_PREFIX)) localStorage.removeItem(key);
}

function asStartError(e: unknown): StartError {
  // Setup and sandbox errors carry `error`; anything else speaks for itself.
  const { message, hint } = (e as { error?: StartError }).error ?? { message: String(e), hint: null };
  return { message, hint };
}

const reloadWindow = () => window.location.reload();

export function SandboxProvider({ children, reload = reloadWindow }: { children: ReactNode; reload?: () => void }) {
  const [active, setActive] = useState(false);
  const [choices, setChosen] = useState(loadChoices);
  const [step, setStep] = useState<string | null>(null);
  const [error, setError] = useState<StartError | null>(null);
  const running = useRef(false);

  useEffect(() => {
    getSandboxStatus().then(
      (s) => setActive(s?.active === true),
      () => setActive(false), // an app without developer mode
    );
  }, []);

  const setChoices = useCallback((next: Choices) => {
    setChosen(next);
    setError(null);
  }, []);

  const start = useCallback(async () => {
    if (running.current) return;
    running.current = true;
    setError(null);
    try {
      setStep('Clearing the test folder');
      await sandboxReset();
      // Installs come before the failures, or "No internet" would stop their own download.
      for (const { kind, version, globals } of installsFor(choices)) {
        setStep(`Installing Node ${version}`);
        await sandboxAdd(kind, version, globals);
      }
      if (choices.addToPath) {
        setStep(`Adding ${APP_NAME} to PATH`);
        const { userPath } = await getSetupStatus();
        await applySetup(userPath.current);
      }
      await sandboxFail(choices.failures);
      clearAppStorage();
      sessionStorage.setItem(CHOICES_KEY, JSON.stringify(choices));
      reload(); // still "running" until the page is gone
    } catch (e) {
      setError(asStartError(e));
      setStep(null);
      running.current = false;
    }
  }, [choices, reload]);

  const value = useMemo(
    () => ({ active, choices, setChoices, step, error, start }),
    [active, choices, setChoices, step, error, start],
  );
  return <SandboxContext.Provider value={value}>{children}</SandboxContext.Provider>;
}
