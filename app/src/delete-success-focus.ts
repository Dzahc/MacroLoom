import { useEffect, useLayoutEffect, useRef, type RefObject } from 'react';
import { PHASE, type LibrarySnapshot } from './library-model';

const ROW_SELECTOR = 'button[data-macro-id]';
const LIBRARY_SELECTOR = '.macro-library';
const FOCUS_EVENT = 'focusin';
const FOCUS_OUT_EVENT = 'focusout';
const BLUR_EVENT = 'blur';
const NEIGHBOR_OFFSET = 1;
type PendingFocus = {
  id: string;
  neighbors: readonly (string | undefined)[];
  row: HTMLButtonElement | undefined;
  armed: boolean;
  observedPending: boolean;
};

/** @param owner Mounted library root. @returns Selection buttons in current displayed order, including modal-disabled origins. */
function rows(owner: HTMLElement | null): HTMLButtonElement[] {
  return Array.from(
    owner?.querySelectorAll<HTMLButtonElement>(ROW_SELECTOR) ?? [],
  );
}

/** @param owner Library root. @param pending Removed row's neighbors. @returns Nothing; moves focus without selection or scrolling. */
function focusSuccessor(
  owner: HTMLElement | null,
  pending: PendingFocus,
): void {
  const available = rows(owner);
  for (const id of pending.neighbors) {
    const row = available.find(
      /** @param candidate Surviving row. @returns Stable neighbor identity match. */
      (candidate) => candidate.dataset.macroId === id && !candidate.disabled,
    );
    if (row) {
      row.focus({ preventScroll: true });
      return;
    }
  }
  owner
    ?.querySelector<HTMLElement>(LIBRARY_SELECTOR)
    ?.focus({ preventScroll: true });
}

/** @param owner Mounted library. @param snapshot Backend-derived current state. @returns A confirmation-time recorder for row-only focus recovery; listeners are released on unmount. */
export function useDeleteSuccessFocus(
  owner: RefObject<HTMLElement | null>,
  snapshot: LibrarySnapshot,
): (id: string) => void {
  const pending = useRef<PendingFocus | null>(null);
  useEffect(
    /** Watches deliberate focus changes and foreground loss while a deletion is tracked. */
    () => {
      /** @param event Focus entering another control. @returns Nothing; permanently relinquishes this attempt's recovery. */
      function moved(event: FocusEvent): void {
        const current = pending.current;
        if (current?.armed && event.target !== current.row)
          pending.current = null;
      }
      /** @param event Focus departing the origin. @returns Nothing; checks after React's commit because removal may emit blur before detachment. */
      function left(event: FocusEvent): void {
        const current = pending.current;
        if (current?.armed && event.target === current.row)
          queueMicrotask(
            /** Relinquishes intentional blur only if the origin survived the commit and this attempt still owns recovery. */
            () => {
              if (pending.current === current && current.row?.isConnected)
                pending.current = null;
            },
          );
      }
      /** Relinquishes focus recovery when the user leaves the window. */
      function blurred(): void {
        pending.current = null;
      }
      document.addEventListener(FOCUS_EVENT, moved);
      document.addEventListener(FOCUS_OUT_EVENT, left);
      window.addEventListener(BLUR_EVENT, blurred);
      /** Removes subscriptions and forgets any pending focus on owner teardown. */
      return () => {
        document.removeEventListener(FOCUS_EVENT, moved);
        document.removeEventListener(FOCUS_OUT_EVENT, left);
        window.removeEventListener(BLUR_EVENT, blurred);
        pending.current = null;
      };
    },
    [],
  );
  useLayoutEffect(
    /** Runs after dismissal restoration; reconciles early removal events and the final command snapshot once. */
    () => {
      const current = pending.current;
      if (!current) return;
      if (
        snapshot.phase !== PHASE.idle ||
        !document.hasFocus() ||
        snapshot.confirmationOpen
      ) {
        pending.current = null;
        return;
      }
      current.armed = true;
      if (snapshot.deleting) {
        current.observedPending = true;
        return;
      }
      const present = snapshot.macros.some(
        /** @param macro Current entry. @returns Whether deletion has not removed the target. */
        (macro) => macro.id === current.id,
      );
      if (present) {
        if (current.observedPending) pending.current = null;
        return;
      }
      pending.current = null;
      if (
        document.activeElement === current.row ||
        document.activeElement === document.body
      )
        focusSuccessor(owner.current, current);
    },
    [owner, snapshot],
  );
  /** @param id Deliberately confirmed row identity. @returns Nothing; captures current neighbors before asynchronous removal. */
  return (id: string): void => {
    const index = snapshot.macros.findIndex(
      /** @param macro Displayed entry. @returns Whether this is the confirmed target. */
      (macro) => macro.id === id,
    );
    pending.current = {
      id,
      neighbors: [
        snapshot.macros[index + NEIGHBOR_OFFSET]?.id,
        snapshot.macros[index - NEIGHBOR_OFFSET]?.id,
      ],
      row: rows(owner.current).find(
        /** @param row Mounted selection button. @returns Confirmed stable identity match. */
        (row) => row.dataset.macroId === id,
      ),
      armed: false,
      observedPending: false,
    };
  };
}
