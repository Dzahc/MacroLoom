import {
  ACTION,
  PHASE,
  canRequest,
  type LibrarySnapshot,
  type MacroSummary,
} from './library-model.ts';
import { ORDER_TEXT } from './macro-contract.ts';
import { LibraryOrderFocus } from './library-order-focus.ts';

export const ORDER_UI = {
  label: 'Reorder macro',
  hint: 'Drag to reorder. Up/Down moves one position; Home/End moves to the beginning/end.',
  row: 'button[data-macro-id]',
  handle: '[data-reorder-id]',
  list: '.macro-list',
  item: 'li[data-order-id]',
  threshold: 4,
  edge: 32,
  scrollStep: 10,
  primary: 0,
  half: 2,
} as const;
const KEY = {
  up: 'ArrowUp',
  down: 'ArrowDown',
  first: 'Home',
  last: 'End',
  cancel: 'Escape',
} as const;
const EVENT = {
  move: 'pointermove',
  up: 'pointerup',
  cancel: 'pointercancel',
  lost: 'lostpointercapture',
  blur: 'blur',
  key: 'keydown',
} as const;

/** @param event Native shortcut candidate. @returns Whether a modifier reserves the gesture for its existing control behavior. */
function modified(event: KeyboardEvent): boolean {
  return event.altKey || event.ctrlKey || event.metaKey || event.shiftKey;
}

/** @param snapshot Current library presentation. @returns Whether focus may remain in the list, including while an order commit is pending. */
function canKeepFocus(snapshot: LibrarySnapshot): boolean {
  return snapshot.phase === PHASE.idle && !snapshot.confirmationOpen;
}

/** @param event Pointer release in CSS viewport coordinates. @param bounds Actual list bounds. @returns Whether the release is inside the commit surface. */
function insideList(event: PointerEvent, bounds: DOMRect): boolean {
  return (
    event.clientX >= bounds.left &&
    event.clientX <= bounds.right &&
    event.clientY >= bounds.top &&
    event.clientY <= bounds.bottom
  );
}
export type SaveOrder = (ids: readonly string[]) => Promise<boolean>;
type Presentation = Readonly<{
  ids: readonly string[] | null;
  draggingId: string | null;
  announcement: string;
}>;
type Drag = {
  id: string;
  pointer: number;
  list: HTMLElement;
  startX: number;
  startY: number;
  x: number;
  y: number;
  moved: boolean;
  ids: readonly string[];
};

/** @param snapshot Current backend-derived availability. @returns Whether local ordering is permitted. */
export function canReorder(snapshot: LibrarySnapshot): boolean {
  return canRequest(snapshot, ACTION.delete, snapshot.macros[0]?.id ?? null);
}

/** @param snapshot Latest backend entries. @param ids Temporary insertion preview. @returns Metadata in preview order, retaining only current identities. */
export function previewMacros(
  snapshot: LibrarySnapshot,
  ids: readonly string[] | null,
): readonly MacroSummary[] {
  if (!ids) return snapshot.macros;
  const byId = new Map(
    snapshot.macros.map(
      /** @param macro Backend entry. @returns An identity lookup pair. */ (
        macro,
      ) => [macro.id, macro],
    ),
  );
  return ids.flatMap(
    /** @param id Preview identity. @returns Current matching metadata. */ (
      id,
    ) => {
      const macro = byId.get(id);
      return macro ? [macro] : [];
    },
  );
}

/** @param ids Current sequence. @param id Moving identity. @param index Final zero-based position. @returns A new sequence preserving all other relative positions. */
function move(ids: readonly string[], id: string, index: number): string[] {
  const remaining = ids.filter(
    /** @param candidate Stable identity. @returns Whether it survives in place. */ (
      candidate,
    ) => candidate !== id,
  );
  remaining.splice(index, 0, id);
  return remaining;
}

/** Owns one disposable pointer preview and local keyboard requests; backend metadata remains authoritative. */
export class LibraryOrderInteraction {
  private snapshot: LibrarySnapshot | null = null;
  private save: SaveOrder | undefined;
  private listeners = new Set<() => void>();
  private state: Presentation = {
    ids: null,
    draggingId: null,
    announcement: '',
  };
  private drag: Drag | null = null;
  private frame: number | null = null;
  private pending = false;
  private generation = 0;
  private focus = new LibraryOrderFocus(
    /** Preserves list focus through pending native order events without enabling another mutation. */ () =>
      this.snapshot !== null && canKeepFocus(this.snapshot),
  );

  /** @returns Stable interaction state for React subscriptions. */
  getSnapshot = (): Presentation => this.state;
  /** @param listener React observer. @returns Idempotent observer cleanup. */
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    /** Removes only this observer. */
    return () => {
      this.listeners.delete(listener);
    };
  };
  /** @param snapshot Latest host state. @param save Native controller callback. @returns Nothing; unavailable sessions immediately cancel previews. */
  update(snapshot: LibrarySnapshot, save?: SaveOrder): void {
    this.snapshot = snapshot;
    this.save = save;
    if (!canReorder(snapshot)) this.cancel();
    if (canKeepFocus(snapshot)) this.focus.restore();
    else this.focus.release();
  }
  /** @returns Whether a move may start now, including synchronous client exclusion before React rerenders. */
  private available(): boolean {
    return (
      this.snapshot !== null &&
      canReorder(this.snapshot) &&
      !!this.save &&
      !this.pending
    );
  }
  /** @param event Native keyboard event. @param id Focused row/handle identity. @returns Nothing; text fields and other row controls retain their keys. */
  key(event: KeyboardEvent, id: string): void {
    if (!(event.target instanceof HTMLElement)) return;
    if (!event.target.matches(`${ORDER_UI.row},${ORDER_UI.handle}`)) return;
    if (!this.available() || this.drag) return;
    if (modified(event)) return;
    const ids = this.snapshot!.macros.map(
      /** @param macro Loaded metadata. @returns Stable identity. */ (macro) =>
        macro.id,
    );
    const index = ids.indexOf(id);
    const destination = this.destination(event.key, index, ids.length);
    if (destination === null) return;
    event.preventDefault();
    if (destination !== index) {
      this.focus.claim(event.target, true);
      void this.commit(move(ids, id, destination), id);
    }
  }
  /** @param key Unmodified key. @param index Current position. @param length Library count. @returns Requested bounded position or null for unrelated keys. */
  private destination(
    key: string,
    index: number,
    length: number,
  ): number | null {
    switch (key) {
      case KEY.up:
        return Math.max(0, index - 1);
      case KEY.down:
        return Math.min(length - 1, index + 1);
      case KEY.first:
        return 0;
      case KEY.last:
        return length - 1;
      default:
        return null;
    }
  }
  /** @param event Native handle press. @param id Loaded identity. @param origin Initiating handle used to locate its list. @returns Nothing; capture/listeners exist only for an accepted primary gesture. */
  start(event: PointerEvent, id: string, origin: HTMLElement): void {
    if (event.button !== ORDER_UI.primary || !this.available()) return;
    const list = origin.closest<HTMLElement>(ORDER_UI.list);
    if (!list) return;
    this.cancel();
    event.preventDefault();
    if (
      document.activeElement instanceof HTMLElement &&
      list.contains(document.activeElement)
    )
      this.focus.claim(document.activeElement, false);
    this.drag = {
      id,
      pointer: event.pointerId,
      list,
      startX: event.clientX,
      startY: event.clientY,
      x: event.clientX,
      y: event.clientY,
      moved: false,
      ids: this.snapshot!.macros.map(
        /** @param macro Loaded metadata. @returns Identity. */ (macro) =>
          macro.id,
      ),
    };
    try {
      list.setPointerCapture(event.pointerId);
    } catch {
      this.cancel();
      return;
    }
    window.addEventListener(EVENT.move, this.pointerMove);
    window.addEventListener(EVENT.up, this.pointerUp);
    window.addEventListener(EVENT.cancel, this.pointerCancel);
    window.addEventListener(EVENT.blur, this.cancel);
    document.addEventListener(EVENT.key, this.escape, true);
    list.addEventListener(EVENT.lost, this.pointerCancel);
  }
  /** @param event Pointer movement for the captured identity. @returns Nothing; starts preview only beyond the click threshold. */
  private pointerMove = (event: PointerEvent): void => {
    const drag = this.drag;
    if (!drag || event.pointerId !== drag.pointer) return;
    drag.x = event.clientX;
    drag.y = event.clientY;
    if (
      Math.hypot(drag.x - drag.startX, drag.y - drag.startY) <
        ORDER_UI.threshold &&
      !drag.moved
    )
      return;
    drag.moved = true;
    this.preview();
    if (this.frame === null) this.frame = requestAnimationFrame(this.scroll);
  };
  /** Recomputes the insertion destination from real row bounds after pointer movement or scrolling. */
  private preview(): void {
    const drag = this.drag;
    if (!drag) return;
    const rows = Array.from(
      drag.list.querySelectorAll<HTMLElement>(ORDER_UI.item),
    ).filter(
      /** @param row Mounted library item. @returns Whether it is another macro. */ (
        row,
      ) => row.dataset.orderId !== drag.id,
    );
    let index = rows.findIndex(
      /** @param row Positioned item. @returns Whether insertion precedes its midpoint. */ (
        row,
      ) =>
        drag.y <
        row.getBoundingClientRect().top +
          row.getBoundingClientRect().height / ORDER_UI.half,
    );
    if (index < 0) index = rows.length;
    const ids = move(drag.ids, drag.id, index);
    if (
      this.state.draggingId === drag.id &&
      this.state.ids?.every(
        /** @param id Current preview identity. @param position Existing position. @returns Whether the insertion destination is unchanged. */ (
          id,
          position,
        ) => id === ids[position],
      )
    )
      return;
    this.setState({
      ...this.state,
      ids,
      draggingId: drag.id,
    });
  }
  /** Scrolls near list edges and resamples the insertion marker; every outstanding frame is cancelled on termination. */
  private scroll = (): void => {
    this.frame = null;
    const drag = this.drag;
    if (!drag) return;
    const bounds = drag.list.getBoundingClientRect();
    if (drag.x >= bounds.left && drag.x <= bounds.right) {
      if (drag.y < bounds.top + ORDER_UI.edge)
        drag.list.scrollTop -= ORDER_UI.scrollStep;
      else if (drag.y > bounds.bottom - ORDER_UI.edge)
        drag.list.scrollTop += ORDER_UI.scrollStep;
    }
    this.preview();
    this.frame = requestAnimationFrame(this.scroll);
  };
  /** @param event Captured release. @returns Nothing; only an actual move released inside the list can persist. */
  private pointerUp = (event: PointerEvent): void => {
    const drag = this.drag;
    if (!drag || event.pointerId !== drag.pointer) return;
    const bounds = drag.list.getBoundingClientRect();
    const inside = insideList(event, bounds);
    drag.x = event.clientX;
    drag.y = event.clientY;
    if (inside && drag.moved) this.preview();
    const ids = this.state.ids;
    this.endDrag(true);
    if (inside && drag.moved && ids) void this.commit(ids, drag.id);
    else this.focus.release();
  };
  /** @param event Native cancellation/capture loss. @returns Nothing; unrelated pointers cannot cancel an active drag. */
  private pointerCancel = (event: PointerEvent): void => {
    if (event.pointerId === this.drag?.pointer) this.cancel();
  };
  /** @param event Global drag cancellation key. @returns Nothing; Escape cancels without saving or activating controls. */
  private escape = (event: KeyboardEvent): void => {
    if (event.key === KEY.cancel) {
      event.preventDefault();
      event.stopPropagation();
      this.cancel();
    }
  };
  /** Releases capture, listeners, and scrolling before clearing preview; repeated cleanup is harmless. */
  cancel = (): void => {
    this.endDrag(false);
  };
  /** @param retainFocus Whether an accepted drop transfers focus ownership to its pending commit. @returns Nothing; releases every drag resource. */
  private endDrag(retainFocus: boolean): void {
    const drag = this.drag;
    this.drag = null;
    if (this.frame !== null) cancelAnimationFrame(this.frame);
    this.frame = null;
    window.removeEventListener(EVENT.move, this.pointerMove);
    window.removeEventListener(EVENT.up, this.pointerUp);
    window.removeEventListener(EVENT.cancel, this.pointerCancel);
    window.removeEventListener(EVENT.blur, this.cancel);
    document.removeEventListener(EVENT.key, this.escape, true);
    if (drag) this.release(drag);
    if (this.state.ids)
      this.setState({ ...this.state, ids: null, draggingId: null });
    if (!retainFocus && !this.pending) this.focus.release();
  }
  /** @param drag Captured gesture. @returns Nothing; browser-initiated loss may have already released capture. */
  private release(drag: Drag): void {
    drag.list.removeEventListener(EVENT.lost, this.pointerCancel);
    if (drag.list.hasPointerCapture(drag.pointer))
      drag.list.releasePointerCapture(drag.pointer);
  }
  /** @param ids Final permutation. @param id Moving macro. @returns Completion after native success/failure; abandoned owners cannot restore focus. */
  private async commit(ids: readonly string[], id: string): Promise<void> {
    if (!this.available()) {
      this.focus.release();
      return;
    }
    if (
      ids.every(
        /** @param candidate Identity. @param index Position. @returns Whether the effective order is unchanged. */ (
          candidate,
          index,
        ) => candidate === this.snapshot!.macros[index]?.id,
      )
    ) {
      this.focus.release();
      return;
    }
    this.pending = true;
    const generation = this.generation;
    try {
      const success = await this.save!(ids);
      if (generation !== this.generation) return;
      if (success)
        this.setState({
          ...this.state,
          announcement: `${this.snapshot!.macros.find(/** @param macro Loaded entry. @returns Identity match. */ (macro) => macro.id === id)?.name ?? ORDER_TEXT.fallbackName}: position ${ids.indexOf(id) + 1} of ${ids.length}`,
        });
    } catch {
      if (generation !== this.generation) return;
      this.setState({
        ...this.state,
        announcement: ORDER_TEXT.failureAnnouncement,
      });
    } finally {
      this.pending = false;
      if (generation === this.generation) this.focus.finish();
    }
  }
  /** @param state New observable preview/announcement. @returns Nothing; subscribers receive stable snapshots until the next change. */
  private setState(state: Presentation): void {
    this.state = state;
    this.listeners.forEach(
      /** @param listener Mounted subscriber. @returns Nothing. */ (listener) =>
        listener(),
    );
  }
  /** Invalidates asynchronous focus delivery and releases all native browser resources on owner cleanup. */
  dispose(): void {
    this.generation++;
    this.focus.release();
    this.cancel();
  }
}
