import type { SetupValue } from '../state/setup';
import type { SetupStatus, Shadow } from '../api/setup';
import { FIXTURE_SHADOW, OLD_USER_PATH, SHIMS_DIR } from '../api/fixtures/setup';

export const makeShadow = (over: Partial<Shadow> = {}): Shadow => ({ ...FIXTURE_SHADOW, ...over });

/** A not-set-up status with no shadows; override what a test cares about. */
export function makeSetup(
  over: Partial<Omit<SetupStatus, 'userPath'>> & { userPath?: Partial<SetupStatus['userPath']> } = {},
): SetupStatus {
  const { userPath, ...rest } = over;
  const ready = rest.state === 'ready';
  return {
    state: 'not-set-up',
    shimsDir: SHIMS_DIR,
    shimSource: 'C:\\Program Files\\rigg\\rigg-shim.exe',
    shims: ['node.exe', 'npm.exe', 'npx.exe'].map((name) => ({ name, action: ready ? 'up-to-date' : 'create' })),
    inThisProcess: false,
    shadowedBy: [],
    configuredDefaults: { node: '24.22.3' },
    ...rest,
    userPath: {
      current: ready ? `${SHIMS_DIR};${OLD_USER_PATH}` : OLD_USER_PATH,
      proposed: ready ? `${SHIMS_DIR};${OLD_USER_PATH}` : `${SHIMS_DIR};${OLD_USER_PATH}`,
      afterUndo: OLD_USER_PATH,
      onUserPath: ready,
      first: ready,
      ...userPath,
    },
  };
}

/** A fixed setup context: the given status (null = still loading), no-op actions. */
export function setupValue(setup: SetupStatus | null): SetupValue {
  return {
    state: setup ? { status: 'ready', setup } : { status: 'loading' },
    refresh: () => {},
    apply: () => Promise.reject(new Error('not wired in this test')),
    undo: () => Promise.reject(new Error('not wired in this test')),
    dismissed: false,
    dismiss: () => {},
  };
}
