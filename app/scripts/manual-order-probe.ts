import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { LibraryView } from '../src/library-view';
import { SAMPLE_MACROS } from '../src/sample-macros';
import { LABEL, PHASE, type LibrarySnapshot } from '../src/library-model';
import { ORDER_UI } from '../src/library-order';

const FIRST = 0;
const NEXT = 1;
const SETTLE_MS = 20;
const POINTER_ID = 17;
const OUTSIDE_COORDINATE = -20;
const MANY_MACROS = 20;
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
/** @returns Completion after observing real scroll movement and termination after cancellation/unmount. */
async function scrollCleanup(): Promise<void> {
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
  await settle();
  check(list.scrollTop > FIRST, 'Dragging near the edge must auto-scroll');
  key(document.body, 'Escape');
  const stopped = list.scrollTop;
  await settle();
  await settle();
  check(list.scrollTop === stopped, 'Cancelled drag must stop auto-scroll');
  list.scrollTop = FIRST;
  pointer(element(SELECTOR.handle), 'pointerdown', x, first.top + NEXT);
  pointer(window, 'pointermove', x, bounds.bottom - NEXT);
  await settle();
  root.unmount();
  const unmounted = list.scrollTop;
  await settle();
  check(list.scrollTop === unmounted, 'Unmount must stop auto-scroll');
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
  await pointerChecks();
  element(SELECTOR.report).textContent = JSON.stringify({ failures });
}

/** Renders the production library controls with an in-memory host for manual browser inspection; no saved files or input injection. */
export function preview(): void {
  root = createRoot(element(SELECTOR.root));
  render();
}
