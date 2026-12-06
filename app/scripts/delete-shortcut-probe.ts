import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { LibraryView } from '../src/library-view';
import { DELETE_TEXT } from '../src/delete-confirmation';
import {
  ACTION,
  LABEL,
  PHASE,
  type LibraryAction,
  type LibrarySnapshot,
  type SelectionChange,
} from '../src/library-model';
import { SAMPLE_MACROS } from '../src/sample-macros';

const FIRST = 0;
const NEXT = 1;
const ONE = 1;
const NONE = 0;
const SETTLE_MS = 10;
const OPACITY = { hidden: '0', visible: '1' } as const;
const NO_OUTLINE = 'none';
const ORIGIN = SAMPLE_MACROS[FIRST];
const OTHER = SAMPLE_MACROS[NEXT];
const EVENT = { doubleClick: 'dblclick', cancel: 'cancel' } as const;
const ATTRIBUTE = { macroId: 'data-macro-id', label: 'aria-label' } as const;
const SELECTOR = {
  shortcut: '[data-delete-id]',
  icon: '.macro-delete-shortcut',
  row: 'button[data-macro-id]',
  dialog: 'dialog',
  confirm: '.delete-confirm',
  cancel: 'dialog footer button',
  outside: '#outside',
  root: '#root',
  report: '#shortcut-result',
  duration: '.macro-duration',
  library: '.macro-library',
} as const;
const INITIAL: LibrarySnapshot = {
  macros: SAMPLE_MACROS,
  selectedId: ORIGIN.id,
  phase: PHASE.idle,
  message: LABEL.ready,
};
const failures: string[] = [];
const selections: SelectionChange[] = [];
const actions: LibraryAction[] = [];
const confirmed: string[] = [];
let snapshot = INITIAL;
let root: ReturnType<typeof createRoot>;

/** @param selector Public UI control. @returns Its element, failing on missing presentation. */
function element(selector: string): HTMLElement {
  const result = document.querySelector<HTMLElement>(selector);
  if (!result) throw new Error(`Missing control: ${selector}`);
  return result;
}

/** @param condition Observable expectation. @param message Diagnostic. @returns Nothing; collects independent failures. */
function check(condition: boolean, message: string): void {
  if (!condition) failures.push(message);
}

/** @returns Completion after React effects and queued focus changes. */
async function settle(): Promise<void> {
  await new Promise(
    /** @param resolve Continuation after current updates. @returns Nothing. */
    (resolve) => window.setTimeout(resolve, SETTLE_MS),
  );
}

/** @param changes Host-provided library updates. @returns Nothing; renders the public production view with observable action callbacks. */
function render(changes: Partial<LibrarySnapshot> = {}): void {
  snapshot = { ...snapshot, ...changes };
  flushSync(
    /** Commits host snapshots before querying the resulting UI. */
    () =>
      root.render(
        createElement(LibraryView, {
          snapshot,
          onSelect:
            /** @param change Real row selection request. @returns Nothing; records accidental activation. */
            (change) => {
              selections.push(change);
              render({ selectedId: change.macroId });
            },
          onAction:
            /** @param action Non-delete operation escaping the view. @returns Nothing. */
            (action) => {
              actions.push(action);
            },
          onDeleteConfirmed:
            /** @param id Frozen identity passed to the existing disk workflow. @returns Nothing; exposes its pending state. */
            (id) => {
              confirmed.push(id);
              render({ deleting: id });
            },
        }),
      ),
  );
}

/** @returns Completion after opening the real modal using the row control. */
async function open(): Promise<void> {
  element(SELECTOR.shortcut).focus();
  element(SELECTOR.shortcut).click();
  element(SELECTOR.shortcut).dispatchEvent(
    new MouseEvent(EVENT.doubleClick, { bubbles: true }),
  );
  await settle();
  check(
    element(SELECTOR.dialog).textContent?.includes(ORIGIN.name) === true,
    'Dialog must name the clicked macro',
  );
  check(
    document.activeElement?.textContent === DELETE_TEXT.cancel,
    'Cancel must have initial focus',
  );
}

/** @returns Completion after a failed disk delete, proving the original row/selection and focus survive. */
async function failedDeletion(): Promise<void> {
  render({ ...INITIAL, deleting: null });
  await open();
  element(SELECTOR.confirm).click();
  await settle();
  render({ deleting: null });
  check(
    document.activeElement?.getAttribute(ATTRIBUTE.macroId) === ORIGIN.id,
    'Failure must preserve launching row focus',
  );
  check(
    snapshot.selectedId === ORIGIN.id && snapshot.macros.includes(ORIGIN),
    'Failure must preserve entry and selection',
  );
}

/** @returns Completion after moving focus/selection during pending deletion; completion must preserve both choices. */
async function movedFocus(): Promise<void> {
  render({ ...INITIAL, deleting: null });
  await open();
  element(SELECTOR.confirm).click();
  await settle();
  const other = Array.from(
    document.querySelectorAll<HTMLElement>(SELECTOR.row),
  ).find(
    /** @param row Public selection control. @returns Whether this is the user's new target. */
    (row) => row.dataset.macroId === OTHER.id,
  );
  if (!other) throw new Error('Missing next row');
  other.focus();
  other.click();
  element(SELECTOR.outside).focus();
  render({ macros: [OTHER], deleting: null });
  check(
    document.activeElement === element(SELECTOR.outside),
    'Completion must not steal user-moved focus',
  );
  check(
    snapshot.selectedId === OTHER.id,
    'Completion must preserve a different selection',
  );
}

/** @returns Nothing; keyboard reveal must preserve row/name/duration geometry and visible focus. */
function visibility(): void {
  element(SELECTOR.outside).focus();
  const row = element(SELECTOR.row);
  const before = JSON.stringify(row.getBoundingClientRect());
  const duration = JSON.stringify(
    element(SELECTOR.duration).getBoundingClientRect(),
  );
  check(
    getComputedStyle(element(SELECTOR.icon)).opacity === OPACITY.hidden,
    'Delete must be hidden without row hover/focus',
  );
  row.focus();
  check(
    getComputedStyle(element(SELECTOR.icon)).opacity === OPACITY.visible,
    'Keyboard row focus must reveal Delete',
  );
  check(
    before === JSON.stringify(row.getBoundingClientRect()),
    'Reveal must preserve row geometry',
  );
  check(
    duration ===
      JSON.stringify(element(SELECTOR.duration).getBoundingClientRect()),
    'Reveal must preserve duration position',
  );
  element(SELECTOR.shortcut).focus();
  check(
    getComputedStyle(element(SELECTOR.shortcut)).outlineStyle !== NO_OUTLINE,
    'Keyboard Delete must have visible focus',
  );
  check(
    element(SELECTOR.icon).title === LABEL.delete,
    'Tooltip must match existing Delete',
  );
}

/** @returns Nothing; mounts a fixture for manual hover and native keyboard inspection without accessing saved macros. */
export function preview(): void {
  root = createRoot(element(SELECTOR.root));
  render();
}

/** @param macros List order before deletion. @param expectedId Next/previous identity or empty fallback. @returns Completion after both backend event and command receipt update the public view. */
async function successfulDeletion(
  macros: LibrarySnapshot['macros'],
  expectedId: string | null,
): Promise<void> {
  render({ ...INITIAL, macros, deleting: null });
  await open();
  element(SELECTOR.confirm).click();
  await settle();
  render({
    macros: macros.filter(
      /** @param macro Backend survivor. @returns Whether its file remains. */
      (macro) => macro.id !== ORIGIN.id,
    ),
    selectedId: null,
  });
  render({ deleting: null });
  await settle();
  const focused = document.activeElement as HTMLElement | null;
  check(
    expectedId === null
      ? focused?.matches(SELECTOR.library) === true
      : focused?.dataset.macroId === expectedId,
    'Successful deletion must focus next, previous, or empty library',
  );
  check(
    snapshot.selectedId === null,
    'Focus recovery must not select a successor',
  );
}

/** @returns Integration observations for row visibility, explicit target routing, event isolation, and cancellation. */
export async function run(): Promise<void> {
  Object.defineProperty(document, 'hasFocus', {
    /** Headless foreground boundary; element focus remains real browser behavior. */
    value: () => true,
  });
  root = createRoot(element(SELECTOR.root));
  render();
  visibility();
  check(
    element(SELECTOR.shortcut).getAttribute(ATTRIBUTE.label) === LABEL.delete,
    'Delete must have accessible name',
  );
  await open();
  element(SELECTOR.cancel).click();
  await settle();
  check(
    document.activeElement === element(SELECTOR.shortcut),
    'Cancel must return focus to inline Delete',
  );
  check(confirmed.length === NONE, 'Cancel must never delete');
  await open();
  element(SELECTOR.dialog).dispatchEvent(
    new Event(EVENT.cancel, { cancelable: true }),
  );
  await settle();
  check(
    document.activeElement === element(SELECTOR.shortcut),
    'Escape cancellation must return to inline Delete',
  );
  await open();
  render({ selectedId: OTHER.id });
  element(SELECTOR.confirm).click();
  await settle();
  check(
    confirmed.length === ONE && confirmed[FIRST] === ORIGIN.id,
    'Confirmation must preserve clicked stable ID after selection changes',
  );
  check(
    selections.length === NONE,
    'Delete click/double-click must never select',
  );
  check(
    actions.every(
      /** @param action Request after deliberate row playback while deletion is pending. @returns Whether unavailable playback was suppressed. */
      (action) => action.action !== ACTION.play,
    ),
    'Delete must not leak playback',
  );
  await successfulDeletion(SAMPLE_MACROS, OTHER.id);
  await successfulDeletion([OTHER, ORIGIN], OTHER.id);
  await successfulDeletion([ORIGIN], null);
  await failedDeletion();
  await movedFocus();
  render({ ...INITIAL, deleting: null });
  await open();
  element(SELECTOR.confirm).click();
  await settle();
  element(SELECTOR.row).blur();
  await settle();
  render({ macros: [OTHER], selectedId: null, deleting: null });
  check(
    document.activeElement === document.body,
    'Completion must preserve intentional blur to blank space',
  );
  root.unmount();
  element(SELECTOR.report).textContent = JSON.stringify({ failures });
}
