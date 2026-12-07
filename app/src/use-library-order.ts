import {
  useEffect,
  useLayoutEffect,
  useState,
  useSyncExternalStore,
} from 'react';
import { LibraryOrderInteraction, type SaveOrder } from './library-order.ts';
import type { LibrarySnapshot } from './library-model.ts';

/** @param snapshot Backend-derived state. @param save Native order persistence callback. @returns Disposable gesture owner and observed preview/announcement state. */
export function useLibraryOrder(snapshot: LibrarySnapshot, save?: SaveOrder) {
  const [interaction] = useState(
    /** Creates one gesture owner without listeners or disk work. */ () =>
      new LibraryOrderInteraction(),
  );
  const preview = useSyncExternalStore(
    interaction.subscribe,
    interaction.getSnapshot,
    interaction.getSnapshot,
  );
  useLayoutEffect(
    /** Updates guards before input can reach committed rows; session transitions cancel previews. */ () => {
      interaction.update(snapshot, save);
    },
    [interaction, snapshot, save],
  );
  useEffect(
    /** Registers lifecycle cleanup for capture, subscriptions, animation frames, and asynchronous focus. */ () => {
      /** Disposes the departing view's browser resources. */
      return () => interaction.dispose();
    },
    [interaction],
  );
  return { interaction, preview };
}
