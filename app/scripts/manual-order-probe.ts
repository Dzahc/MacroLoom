import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { LibraryView } from '../src/library-view';
import { SAMPLE_MACROS } from '../src/sample-macros';
import { LABEL, PHASE, type LibrarySnapshot } from '../src/library-model';
import { ORDER_UI, LibraryOrderInteraction } from '../src/library-order';

const FIRST = 0;
const NEXT = 1;
const SETTLE_MS = 20;
const POINTER_ID = 17;
const OUTSIDE_COORDINATE = -20;
const MANY_MACROS = 20;
const LATE_FAILURE = 'Delayed native order failure';
const KEY_DOWN = 'keydown';
const DOWN = 'ArrowDown';
const FIRST_FRAME = 10000;
const FOCUS = { blur: 'blur', outside: 'outside', retain: 'retain' } as const;
const SELECTOR = {
  root: '#root',
  row: 'button[data-macro-id]',
  handle: '[data-reorder-id]',
  report: '#shortcut-result',
  outside: '#outside',
} as const;
const failures: string[] = [];
let snapshot: LibrarySnapshot = {
  macros: SAMPLE_MACROS,
  selectedId: SAMPLE_MACROS[NEXT].id,
  phase: PHASE.idle,
  message: LABEL.ready,
};
let root: ReturnType<typeof createRoot>;
let writes = 0;
let selections = 0;
let actions = 0;
let delayedSave: ((ids: readonly string[]) => Promise<boolean>) | null = null;

/** @param selector Public DOM selector. @returns Mounted element, rejecting a missing control. */
function element(selector: string): HTMLElement {
  const result = document.querySelector<HTMLElement>(selector);
  if (!result) throw new Error(`Missing ${selector}`);
  return result;
}
/** @param condition Observed behavior. @param message Failed expectation. @returns Nothing. */
function check(condition: boolean, message: string): void {
  if (!condition) failures.push(message);
}
/** @returns Completion after effects and asynchronous interaction handlers. */
async function settle(): Promise<void> {
  await new Promise(
    /** @param resolve Browser continuation. */ (resolve) =>
      setTimeout(resolve, SETTLE_MS),
  );
}
/** @param changes Backend-derived presentation updates. @returns Nothing; commits the real view. */
function render(changes: Partial<LibrarySnapshot> = {}): void {
  snapshot = { ...snapshot, ...changes };
  flushSync(
    /** Commits the host-controlled snapshot. */ () =>
      root.render(
        createElement(LibraryView, {
          snapshot,
          onSelect: /** Observes unintended selection. */ () => {
            selections++;
          },
          onAction: /** Observes unintended playback/actions. */ () => {
            actions++;
          },
          onDeleteConfirmed: /** No deletion in this fixture. */ () => {},
          onReorder:
            /** @param ids Accepted order. @returns Success after the host publishes authoritative metadata. */ (
              ids: readonly string[],
            ) => {
              writes++;
              if (delayedSave) return delayedSave(ids);
              render({
                macros: ids.map(
                  /** @param id Loaded identity. @returns Its existing metadata. */ (
                    id,
                  ) =>
                    snapshot.macros.find(
                      /** @param macro Candidate row. @returns Identity match. */ (
                        macro,
                      ) => macro.id === id,
                    )!,
                ),
              });
              return Promise.resolve(true);
            },
        }),
      ),
  );
}
/** @param target Focused row/handle. @param key Local reorder shortcut. @returns Nothing; dispatches through real React handlers. */
function key(target: HTMLElement, key: string): void {
  target.dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
  );
}

/** @param target Pointer dispatch surface. @param type Native pointer event. @param x Viewport x. @param y Viewport y. @returns Nothing. */
function pointer(
  target: EventTarget,
  type: string,
  x: number,
  y: number,
): void {
  target.dispatchEvent(
    new PointerEvent(type, {
      pointerId: POINTER_ID,
      button: ORDER_UI.primary,
      clientX: x,
      clientY: y,
      bubbles: true,
      cancelable: true,
    }),
  );
}
/** @returns The active list with only pointer capture substituted, since synthetic events have no OS-owned pointer. */
function captureList(): HTMLElement {
  const list = element(ORDER_UI.list);
  Object.defineProperties(list, {
    setPointerCapture: {
      configurable: true,
      /** Synthetic browser boundary; production calls the real capture API. */ value:
        () => {},
    },
    hasPointerCapture: {
      configurable: true,
      /** Synthetic pointers do not own OS capture. */ value: () => false,
    },
  });
  return list;
}
/** @returns A started drag from the first row toward the final row, using actual browser row bounds. */
async function drag(): Promise<{ x: number; y: number }> {
  captureList();
  const handle = element(SELECTOR.handle);
  const first = handle.getBoundingClientRect();
  const rows = document.querySelectorAll<HTMLElement>(ORDER_UI.item);
  const last = rows[rows.length - NEXT].getBoundingClientRect();
  const x = first.left + first.width / ORDER_UI.half;
  const y = last.bottom - NEXT;
  pointer(handle, 'pointerdown', x, first.top + first.height / ORDER_UI.half);
  pointer(window, 'pointermove', x, y);
  await settle();
  return { x, y };
}
/** @returns Completion after drag commit/cancellation, row-body isolation, and auto-scroll cleanup evidence. */
async function pointerChecks(): Promise<void> {
  render({ macros: SAMPLE_MACROS, phase: PHASE.idle, reordering: false });
  const focused = document.querySelectorAll<HTMLElement>(SELECTOR.row)[NEXT];
  focused.focus();
  const focusedDrop = await drag();
  pointer(window, 'pointerup', focusedDrop.x, focusedDrop.y);
  await settle();
  await settle();
  check(
    document.activeElement === focused,
    'Pointer reorder must retain actual launch focus rather than focus an unselected handle',
  );
  render({ macros: SAMPLE_MACROS });
  let before = writes;
  const handle = element(SELECTOR.handle);
  const bounds = handle.getBoundingClientRect();
  pointer(handle, 'pointerdown', bounds.left, bounds.top);
  pointer(window, 'pointerup', bounds.left, bounds.top);
  await settle();
  check(writes === before, 'Click-only handle must not save');
  await drag();
  key(document.body, 'Escape');
  pointer(window, 'pointerup', bounds.left, bounds.top);
  await settle();
  check(
    writes === before && !document.querySelector('.order-insertion'),
    'Escape must cancel the preview without persistence',
  );
  await drag();
  pointer(window, 'pointerup', OUTSIDE_COORDINATE, OUTSIDE_COORDINATE);
  await settle();
  check(writes === before, 'Release outside list must cancel');
  await drag();
  pointer(window, 'pointercancel', bounds.left, bounds.top);
  await settle();
  check(
    writes === before && !document.querySelector('.order-insertion'),
    'Pointer cancellation must clean preview',
  );
  const destination = await drag();
  check(
    document.querySelector('.order-insertion') !== null,
    'Active drag must show an insertion marker',
  );
  pointer(window, 'pointerup', destination.x, destination.y);
  await settle();
  check(writes === before + NEXT, 'Inside drop must commit exactly once');
  check(
    snapshot.macros[snapshot.macros.length - NEXT].id ===
      SAMPLE_MACROS[FIRST].id,
    'Drag must move the source to its destination',
  );
  render({ macros: SAMPLE_MACROS });
  before = writes;
  const firstPosition = element(SELECTOR.handle).getBoundingClientRect();
  await drag();
  pointer(
    window,
    'pointerup',
    firstPosition.left + NEXT,
    firstPosition.top + NEXT,
  );
  await settle();
  check(
    writes === before && snapshot.macros[FIRST].id === SAMPLE_MACROS[FIRST].id,
    'Drop must use final release position rather than a stale preview',
  );
  before = writes;
  await drag();
  render({ phase: PHASE.playing });
  pointer(window, 'pointerup', destination.x, destination.y);
  await settle();
  check(
    writes === before && !document.querySelector('.order-insertion'),
    'Session transition must cancel preview',
  );
  await scrollCleanup();
}

/** @returns Completion after a pending keyboard move respects deliberate blur and user-moved focus. */
async function pendingFocusChecks(): Promise<void> {
  for (const choice of [FOCUS.blur, FOCUS.outside, FOCUS.retain]) {
    render({ macros: SAMPLE_MACROS, phase: PHASE.idle, reordering: false });
    let finish: () => void =
      /** Assigned when the host accepts the move. */ () => {};
    delayedSave =
      /** @param ids Accepted pending permutation. @returns A deliberately delayed native result. */ (
        ids,
      ) =>
        new Promise(
          /** @param resolve Finishes persistence after the user moves focus. */ (
            resolve,
          ) => {
            render({
              reordering: true,
              macros: ids.map(
                /** @param id Native event identity. @returns Existing row metadata. */ (
                  id,
                ) =>
                  snapshot.macros.find(
                    /** @param macro Fixture entry. @returns Identity match. */ (
                      macro,
                    ) => macro.id === id,
                  )!,
              ),
            });
            finish =
              /** Publishes the native result before resolving its command. */ () => {
                render({
                  reordering: false,
                  macros: ids.map(
                    /** @param id Saved identity. @returns Existing fixture metadata. */ (
                      id,
                    ) =>
                      snapshot.macros.find(
                        /** @param macro Fixture entry. @returns Identity match. */ (
                          macro,
                        ) => macro.id === id,
                      )!,
                  ),
                });
                resolve(true);
              };
          },
        );
    const row = element(SELECTOR.row);
    row.focus();
    key(row, 'ArrowDown');
    check(
      document.activeElement === row,
      'Early backend order event must retain row focus while the command is pending',
    );
    if (choice === FOCUS.blur) row.blur();
    if (choice === FOCUS.outside) element(SELECTOR.outside).focus();
    await settle();
    finish();
    await settle();
    await settle();
    const expected =
      choice === FOCUS.blur
        ? document.body
        : choice === FOCUS.outside
          ? element(SELECTOR.outside)
          : row;
    check(
      document.activeElement === expected,
      'Pending reorder must preserve intentional blur or changed focus',
    );
    delayedSave = null;
  }
}
/** @returns Completion after a glyph press within the focused pending handle preserves its ownership through a late order event. */
async function pendingGlyphFocus(): Promise<void> {
  render({ macros: SAMPLE_MACROS, phase: PHASE.idle, reordering: false });
  let finish: () => void =
    /** Assigned after the order is requested. */ () => {};
  delayedSave =
    /** @param ids Accepted sequence. @returns Native completion after a nested glyph press. */ (
      ids,
    ) =>
      new Promise(
        /** @param resolve Controlled save result. */ (resolve) => {
          render({ reordering: true });
          finish =
            /** Publishes a final order event before command resolution. */ () => {
              render({
                reordering: false,
                macros: ids.map(
                  /** @param id Saved identity. @returns Existing metadata. */ (
                    id,
                  ) =>
                    snapshot.macros.find(
                      /** @param macro Loaded entry. @returns Identity match. */ (
                        macro,
                      ) => macro.id === id,
                    )!,
                ),
              });
              resolve(true);
            };
        },
      );
  const handle = element(SELECTOR.handle);
  handle.focus();
  key(handle, DOWN);
  const bounds = handle.getBoundingClientRect();
  pointer(
    handle.querySelector('path')!,
    'pointerdown',
    bounds.left + NEXT,
    bounds.top + NEXT,
  );
  finish();
  await settle();
  await settle();
  check(
    document.activeElement === handle,
    'Nested handle glyph must retain pending focus ownership',
  );
  delayedSave = null;
}

/** @returns Completion after a disposed public keyboard handler ignores a delayed native rejection. */
async function disposedRejection(): Promise<void> {
  const handler = new LibraryOrderInteraction();
  const row = element(SELECTOR.row);
  const id = row.dataset.macroId!;
  let reject: (
    reason: Error,
  ) => void = /** Bound when the native callback starts. */ () => {};
  handler.update(
    { ...snapshot, phase: PHASE.idle, reordering: false },
    /** @returns A native boundary that rejects after owner cleanup. */ () =>
      new Promise(
        /** @param _resolve Unused success path. @param fail Controlled native failure. */ (
          _resolve,
          fail,
        ) => {
          reject = fail;
        },
      ),
  );
  /** @param event Real browser event. @returns Nothing; invokes the exported rendered handler seam. */
  function dispatch(event: KeyboardEvent): void {
    handler.key(event, id);
  }
  row.addEventListener(KEY_DOWN, dispatch);
  row.focus();
  const original = handler.getSnapshot();
  key(row, DOWN);
  handler.dispose();
  row.removeEventListener(KEY_DOWN, dispatch);
  reject(new Error(LATE_FAILURE));
  await settle();
  check(
    handler.getSnapshot() === original,
    'Disposed handler must ignore a delayed failed reply',
  );
}

/** @returns A controlled browser animation-frame clock; production DOM measurement and scroll mutation remain real. */
function frameClock() {
  const request = window.requestAnimationFrame.bind(window);
  const cancel = window.cancelAnimationFrame.bind(window);
  const frames = new Map<number, FrameRequestCallback>();
  let sequence = FIRST_FRAME;
  window.requestAnimationFrame =
    /** @param callback Next browser frame work. @returns A unique cancellable frame identity. */ (
      callback,
    ) => {
      frames.set(++sequence, callback);
      return sequence;
    };
  window.cancelAnimationFrame =
    /** @param id Owned scheduled frame. @returns Nothing; removes only that callback. */ (
      id,
    ) => {
      frames.delete(id);
    };
  return {
    /** Runs one deterministic animation tick, preserving newly scheduled callbacks for the next tick. */
    step: () => {
      const current = Array.from(frames.values());
      frames.clear();
      current.forEach(
        /** @param callback Pending production frame callback. @returns Nothing. */ (
          callback,
        ) => callback(performance.now()),
      );
    },
    /** @returns Outstanding production frame count after cancellation/unmount. */
    pending: () => frames.size,
    /** Restores the browser clock after the isolated scrolling observation. */
    restore: () => {
      window.requestAnimationFrame = request;
      window.cancelAnimationFrame = cancel;
    },
  };
}

/** @returns Completion after observing real scroll movement and deterministic frame cancellation on Escape/unmount. */
async function scrollCleanup(): Promise<void> {
  const clock = frameClock();
  try {
    render({
      phase: PHASE.idle,
      macros: Array.from(
        { length: MANY_MACROS },
        /** @param _unused Unused array slot. @param index Unique fixture identity. @returns A library row. */ (
          _unused,
          index,
        ) => ({ ...SAMPLE_MACROS[FIRST], id: `scroll-${index}` }),
      ),
    });
    const list = captureList();
    list.style.height = '120px';
    list.style.flex = 'none';
    const handle = element(SELECTOR.handle);
    const bounds = list.getBoundingClientRect();
    const first = handle.getBoundingClientRect();
    const x = first.left + NEXT;
    pointer(handle, 'pointerdown', x, first.top + NEXT);
    pointer(window, 'pointermove', x, bounds.bottom - NEXT);
    await settle();
    clock.step();
    await settle();
    check(list.scrollTop > FIRST, 'Dragging near the edge must auto-scroll');
    key(document.body, 'Escape');
    const stopped = list.scrollTop;
    check(
      clock.pending() === FIRST,
      'Cancelled drag must release its animation frame',
    );
    clock.step();
    await settle();
    await settle();
    check(list.scrollTop === stopped, 'Cancelled drag must stop auto-scroll');
    list.scrollTop = FIRST;
    pointer(element(SELECTOR.handle), 'pointerdown', x, first.top + NEXT);
    pointer(window, 'pointermove', x, bounds.bottom - NEXT);
    await settle();
    clock.step();
    root.unmount();
    const unmounted = list.scrollTop;
    await settle();
    check(list.scrollTop === unmounted, 'Unmount must stop auto-scroll');
    check(
      clock.pending() === FIRST,
      'Unmount must release every animation frame',
    );
  } finally {
    clock.restore();
  }
}

/** @returns Completion after public keyboard ordering and handle isolation assertions. */
export async function run(): Promise<void> {
  Object.defineProperty(document, 'hasFocus', {
    /** Headless document activation boundary. */ value: () => true,
  });
  root = createRoot(element(SELECTOR.root));
  render();
  const origin = snapshot.macros[FIRST];
  const row = element(SELECTOR.row);
  row.focus();
  key(row, 'ArrowDown');
  await settle();
  check(
    snapshot.macros[NEXT].id === origin.id,
    'Down must move the focused unselected macro',
  );
  check(
    snapshot.selectedId === SAMPLE_MACROS[NEXT].id,
    'Reorder must preserve selected identity',
  );
  check(document.activeElement === row, 'Keyboard move must retain row focus');
  key(row, 'Home');
  await settle();
  const before = writes;
  key(row, 'Home');
  await settle();
  check(writes === before, 'Boundary moves must not persist');
  element(SELECTOR.handle).click();
  element(SELECTOR.handle).dispatchEvent(
    new MouseEvent('dblclick', { bubbles: true }),
  );
  check(
    selections === FIRST && actions === FIRST,
    'Handle activation must not select or play',
  );
  render({ reordering: true });
  key(row, 'End');
  await settle();
  check(writes === before, 'Pending commit must reject further local moves');
  render({ reordering: false, phase: PHASE.playing });
  key(row, 'End');
  await settle();
  check(writes === before, 'Active sessions must reject reorder');
  await disposedRejection();
  await pendingFocusChecks();
  await pendingGlyphFocus();
  await pointerChecks();
  element(SELECTOR.report).textContent = JSON.stringify({ failures });
}

/** Renders the production library controls with an in-memory host for manual browser inspection; no saved files or input injection. */
export function preview(): void {
  root = createRoot(element(SELECTOR.root));
  render();
}
