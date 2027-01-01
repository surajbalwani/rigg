import { createContext, useContext } from 'react';
import { PRESETS, type Choices } from './model';

export interface StartError {
  message: string;
  hint: string | null;
}

interface SandboxValue {
  /** Developer mode is on: the app is working in the sandbox. */
  active: boolean;
  choices: Choices;
  setChoices: (next: Choices) => void;
  /** What starting is doing now; null when it isn't running. */
  step: string | null;
  error: StartError | null;
  /** Builds the chosen situation and reloads into it. Stops at the first error. */
  start: () => Promise<void>;
}

export const SandboxContext = createContext<SandboxValue>({
  active: false,
  choices: PRESETS[0].choices,
  setChoices: () => {},
  step: null,
  error: null,
  start: async () => {},
});

export const useSandbox = (): SandboxValue => useContext(SandboxContext);
