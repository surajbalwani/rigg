import { createContext, useContext } from 'react';
import type { UpdateStatus } from '../api/updates';

export interface UpdatesValue {
  /** Null until the first answer. */
  status: UpdateStatus | null;
  /** Why the status could not be read. */
  loadError: string | null;
  /** Why the last check, download, restart or switch did not happen. */
  error: { from: 'action' | 'restart' | 'auto'; message: string } | null;
  reload: () => void;
  check: () => void;
  download: () => void;
  restart: () => void;
  setAuto: (auto: boolean) => void;
  openNotes: () => void;
}

export const UpdatesContext = createContext<UpdatesValue>({
  status: null,
  loadError: null,
  error: null,
  reload: () => {},
  check: () => {},
  download: () => {},
  restart: () => {},
  setAuto: () => {},
  openNotes: () => {},
});

export const useUpdates = (): UpdatesValue => useContext(UpdatesContext);
