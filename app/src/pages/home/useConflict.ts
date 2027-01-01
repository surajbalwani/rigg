import type { MoveScan } from '../../api/move';
import { useMove } from '../../state/move';
import { useSetup } from '../../state/setup';

/**
 * The scan to fix it with, when a Node.js from outside runs before the app's own. Null when there is none, when the
 * move window could not help, or while either scan is still out.
 */
export function useConflict(): MoveScan | null {
  const setup = useSetup().state;
  const move = useMove().state;
  if (setup.status !== 'ready' || move.status !== 'ready' || !move.scan) return null;
  const wins = setup.setup.userPath.onUserPath && setup.setup.shadowedBy.length > 0;
  return wins && move.scan.groups.length > 0 && move.scan.rigg.versions.length > 0 ? move.scan : null;
}
