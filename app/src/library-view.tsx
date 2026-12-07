import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from 'react';
import { createPortal } from 'react-dom';
import { ActionIcon } from './action-icon';
import { RenameEditor } from './rename-editor';
import { RenamePencil } from './rename-pencil';
import { ConfigureShortcut } from './configure-shortcut';
import { DeleteShortcut } from './delete-shortcut';
import {
  ORDER_UI,
  canReorder,
  previewMacros,
  type LibraryOrderInteraction,
  type SaveOrder,
} from './library-order';
import { useLibraryOrder } from './use-library-order';
import { useDeleteSuccessFocus } from './delete-success-focus';
import { restoreRenameFocus } from './rename-focus';
import type { RenameBinding } from './rename-contract';
import { useRenameShortcut } from './rename-shortcut';
import { playbackKeyDown, playbackKeyUp } from './playback-activation';
import { isCompactView, sessionBanner } from './compact-presentation';
import { observeCompactLayout, restoreLibraryScroll } from './compact-layout';
import type { WindowViewRequest } from './compact-contract';
import {
  DeleteConfirmation,
  notifyDelete,
  type DeleteConfirmed,
} from './delete-confirmation';
import {
  DeleteDialog,
  restoreDeleteFocus,
  suppressRepeatedActivation,
} from './delete-dialog';
import {
  ACTION,
  LABEL,
  PHASE,
  SOURCE,
  TOOLBAR,
  actionTooltip,
  canRequest,
  formatDuration,
  requestAction,
  type ActionName,
  type ActionSource,
  type LibraryCallbacks,
  type LibraryAction,
  type LibrarySnapshot,
  type MacroSummary,
} from './library-model';

type ViewProps = LibraryCallbacks & {
  onReorder?: SaveOrder;
  rename?: RenameBinding;
  snapshot: LibrarySnapshot;
  notifications?: ReactNode;
  onDeleteConfirmed: DeleteConfirmed;
  onDeleteCancelled?: DeleteConfirmed;
  onDeleteOpening?: () => Promise<boolean>;
  onDeleteDisposed?: () => void;
  sessionControls?: ReactNode;
  onLayout?: (request: WindowViewRequest) => void;
};
type MenuAnchor = { macroId: string; x: number; y: number };
const MENU_GAP = 8;
const MENU_ACTIONS = [ACTION.rename, ACTION.configure, ACTION.delete] as const;
const MENU_EVENT = {
  pointerDown: 'pointerdown',
  blur: 'blur',
  resize: 'resize',
} as const;
const POINTER_CLICK = 'click';
const FIRST_CLICK = 1;
const RENAME_ROW_SELECTOR = 'button[data-macro-id]';

/** @param props Loaded identity, availability, and disposable gesture owner. @returns The dedicated focusable reorder handle. */
function OrderHandle({
  macro,
  snapshot,
  onReorder,
  ordering,
}: {
  macro: MacroSummary;
  snapshot: LibrarySnapshot;
  onReorder?: SaveOrder;
  ordering: LibraryOrderInteraction;
}) {
  return (
    <button
      type="button"
      className="macro-order-handle"
      data-reorder-id={macro.id}
      aria-label={`${ORDER_UI.label}: ${macro.name}`}
      title={ORDER_UI.hint}
      aria-disabled={!onReorder || !canReorder(snapshot)}
      onKeyDown={
        /** @param event Handle shortcut. @returns Nothing; preserves Tab navigation. */ (
          event,
        ) => ordering.key(event.nativeEvent, macro.id)
      }
      onPointerDown={
        /** @param event Dedicated handle gesture. @returns Nothing; row-body dragging remains inert. */ (
          event,
        ) => ordering.start(event.nativeEvent, macro.id, event.currentTarget)
      }
      onClick={ignoreHandleClick}
      onDoubleClick={ignoreHandleClick}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">
        <path d="m8 8 4-4 4 4M12 4v16m-4-4 4 4 4-4" />
      </svg>
    </button>
  );
}

/** @param event Inert handle activation. @returns Nothing; never selects or plays a macro. */
function ignoreHandleClick(event: MouseEvent<HTMLButtonElement>): void {
  event.preventDefault();
  event.stopPropagation();
}

/**
 * Sends an available action request to the host without changing library state.
 * @param props Supplied snapshot and host callbacks.
 * @param action Operation to request.
 * @param source Initiating interaction.
 * @param macroId Explicit clicked ID, defaulting to selection.
 * @returns Nothing; unavailable requests are ignored and callback failures propagate.
 */
function emit(
  props: ViewProps,
  action: ActionName,
  source: ActionSource,
  macroId: string | null = props.snapshot.selectedId,
) {
  const request = requestAction(props.snapshot, action, source, macroId);
  if (request) props.onAction(request);
}

/** @param props State/callbacks controlling availability. @returns Icon-only actions with shortcut-aware names. */
function Toolbar(props: ViewProps) {
  return (
    <nav className="library-toolbar" aria-label={LABEL.controls}>
      {TOOLBAR.map(
        /** @param action Ordered toolbar operation. @returns Its icon button and guarded callback. */
        (action) => (
          <button
            type="button"
            key={action}
            className={`icon-button action-${action}`}
            data-action={action}
            aria-label={actionTooltip(props.snapshot, action)}
            title={actionTooltip(props.snapshot, action)}
            disabled={!canRequest(props.snapshot, action)}
            onKeyDown={action === ACTION.play ? playbackKeyDown : undefined}
            onKeyUp={
              action === ACTION.play
                ? /** @param event Completed keyboard gesture. @returns Nothing; rechecks availability at release. */
                  (event) =>
                    playbackKeyUp(
                      event,
                      /** Starts only the selected available macro. */ () =>
                        emit(props, action, SOURCE.toolbar),
                    )
                : undefined
            }
            onClick={
              /** Emits this toolbar action only when available. */ () =>
                emit(props, action, SOURCE.toolbar)
            }
          >
            <ActionIcon action={action} />
          </button>
        ),
      )}
    </nav>
  );
}

/** @param props Supplied status snapshot. @returns A polite two-line status with session progress or full-view shortcut hints. */
function MessageBanner({
  snapshot,
  controls,
}: {
  snapshot: LibrarySnapshot;
  controls?: ReactNode;
}) {
  const banner = sessionBanner(snapshot);
  return (
    <section
      className="library-banner"
      role="status"
      aria-live="polite"
      aria-atomic="true"
    >
      <span className={`status-dot ${banner.indicator}`} aria-hidden="true" />
      <div>
        <strong title={banner.title}>{banner.title}</strong>
        <span>{banner.detail}</span>
        {controls}
      </div>
    </section>
  );
}

/**
 * Clamps a measured menu to the viewport while retaining an edge gap.
 * @param element Mounted menu whose inline left/top positions are changed.
 * @param anchor Requested pointer coordinates in CSS viewport pixels.
 * @returns Nothing; must run after layout so menu dimensions are available.
 */
function placeMenu(element: HTMLDivElement, anchor: MenuAnchor) {
  const bounds = element.getBoundingClientRect();
  element.style.left = `${Math.max(MENU_GAP, Math.min(anchor.x, window.innerWidth - bounds.width - MENU_GAP))}px`;
  element.style.top = `${Math.max(MENU_GAP, Math.min(anchor.y, window.innerHeight - bounds.height - MENU_GAP))}px`;
}

/**
 * Portals Configure/Delete actions for the clicked macro into the document body.
 * @param props Snapshot/callbacks, pointer anchor, and menu-close callback.
 * @returns A clamped context menu; pointer/blur/resize listeners are removed on cleanup.
 */
function ContextMenu({
  anchor,
  close,
  ...props
}: ViewProps & { anchor: MenuAnchor; close: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(
    /** Measures the mounted menu and clamps it before painting. */
    () => {
      if (ref.current) placeMenu(ref.current, anchor);
    },
    [anchor],
  );
  useEffect(
    /** Registers menu dismissal listeners and returns their cleanup. */
    () => {
      /** @param event Pointer interaction closing the menu when outside its mounted node. @returns Nothing. */
      function outside(event: PointerEvent) {
        if (
          event.target instanceof Node &&
          !ref.current?.contains(event.target)
        )
          close();
      }
      document.addEventListener(MENU_EVENT.pointerDown, outside);
      window.addEventListener(MENU_EVENT.blur, close);
      window.addEventListener(MENU_EVENT.resize, close);
      /** Removes all menu dismissal listeners when the anchor/owner changes or unmounts. */
      return () => {
        document.removeEventListener(MENU_EVENT.pointerDown, outside);
        window.removeEventListener(MENU_EVENT.blur, close);
        window.removeEventListener(MENU_EVENT.resize, close);
      };
    },
    [close],
  );
  return createPortal(
    <div
      ref={ref}
      className="macro-menu"
      role="menu"
      aria-label={LABEL.controls}
      style={{ left: anchor.x, top: anchor.y }}
    >
      {MENU_ACTIONS.map(
        /** @param action Context operation. @returns A menu item using the anchored macro ID. */
        (action) => (
          <button
            type="button"
            role="menuitem"
            key={action}
            disabled={!canRequest(props.snapshot, action, anchor.macroId)}
            onClick={
              /** Emits the anchored request and closes the menu after dispatch. */
              () => {
                emit(props, action, SOURCE.context, anchor.macroId);
                close();
              }
            }
          >
            <ActionIcon action={action} />
            <span>{LABEL[action]}</span>
          </button>
        ),
      )}
    </div>,
    document.body,
  );
}

/**
 * Renders one macro with stable-ID selection and explicit clicked-ID actions.
 * @param props Macro, supplied state/callbacks, and context-menu opener.
 * @returns A selectable row disabled while busy; full names remain accessible.
 */
function MacroRow({
  macro,
  openMenu,
  ordering,
  marker,
  ...props
}: ViewProps & {
  macro: MacroSummary;
  openMenu: (event: MouseEvent, id: string) => void;
  ordering: LibraryOrderInteraction;
  marker: boolean;
}) {
  const selected = macro.id === props.snapshot.selectedId;
  const disabled =
    props.snapshot.phase !== PHASE.idle ||
    props.snapshot.confirmationOpen === true;
  const duration = formatDuration(macro.durationMs);
  /** Sends this row's identity/source to the host; does not mutate the supplied snapshot. */
  function select() {
    props.onSelect({ macroId: macro.id, source: SOURCE.row });
  }
  /** Selects this row and emits one available Play request without waiting for selection updates. */
  function play() {
    props.onSelect({ macroId: macro.id, source: SOURCE.doubleClick });
    emit(props, ACTION.play, SOURCE.doubleClick, macro.id);
  }
  return (
    <li
      data-order-id={macro.id}
      className={marker ? 'order-insertion' : undefined}
    >
      {props.rename?.snapshot.draft?.macroId === macro.id ? (
        <RenameEditor rename={props.rename} />
      ) : (
        <div
          className={`macro-row ${selected ? 'selected' : ''}`}
          aria-disabled={disabled}
          onContextMenu={
            /** @param event Context interaction forwarded with this row's ID. @returns Nothing. */
            (event) => openMenu(event, macro.id)
          }
        >
          <button
            type="button"
            className="macro-row-select"
            data-macro-id={macro.id}
            aria-pressed={selected}
            aria-label={`${macro.name} ${duration}`}
            disabled={disabled}
            onClick={select}
            onDoubleClick={play}
            title={macro.name}
            onKeyDown={
              /** @param event Focused row shortcut. @returns Nothing; only local reorder keys are intercepted. */ (
                event,
              ) => ordering.key(event.nativeEvent, macro.id)
            }
          />
          <span className="macro-name" aria-hidden="true">
            {macro.name}
          </span>
          <span className="macro-rename-slot">
            {selected && (
              <RenamePencil
                snapshot={props.snapshot}
                macroId={macro.id}
                editorAvailable={Boolean(props.rename)}
                onAction={props.onAction}
              />
            )}
          </span>
          <span className="macro-configure-slot">
            {selected && (
              <ConfigureShortcut
                snapshot={props.snapshot}
                macroId={macro.id}
                onAction={props.onAction}
              />
            )}
          </span>
          <span className="macro-delete-slot">
            {selected && (
              <DeleteShortcut
                snapshot={props.snapshot}
                macroId={macro.id}
                onAction={props.onAction}
              />
            )}
          </span>
          <span className="macro-duration" aria-hidden="true">
            {duration}
          </span>
          <OrderHandle
            macro={macro}
            snapshot={props.snapshot}
            onReorder={props.onReorder}
            ordering={ordering}
          />
        </div>
      )}
    </li>
  );
}

/**
 * Renders the production library with owned context-menu and delete-confirmation state.
 * @param props Snapshot, typed callbacks, optional cancellation observer, and notifications.
 * @returns Toolbar, status, list, and an optional modal; confirmation never mutates library data.
 */
export function LibraryView(props: ViewProps) {
  const [menu, setMenu] = useState<MenuAnchor | null>(null);
  const [attempt, setAttempt] = useState<DeleteConfirmation | null>(null);
  const opening = useRef(false);
  const ownerGeneration = useRef(0);
  const disposed = props.onDeleteDisposed;
  useEffect(
    /** Tracks dialog ownership and releases native confirmation resources on child unmount or owner replacement. */
    () => {
      ownerGeneration.current += 1;
      /** Invalidates pending open replies before releasing the owner's native reservation. */
      return () => {
        ownerGeneration.current += 1;
        if (disposed) disposed();
      };
    },
    [disposed],
  );
  const owner = useRef<HTMLElement>(null);
  const previousAttempt = useRef<DeleteConfirmation | null>(null);
  const suppressDismissalGesture = useRef(false);
  const scrollPosition = useRef(0);
  const panelScrollPosition = useRef(0);
  const compact = isCompactView(props.snapshot);
  const renameFocus = props.rename?.snapshot.focusId;
  const takeRenameFocus = props.rename?.takeFocus;
  useLayoutEffect(
    /** Consumes each Save/Cancel restoration once, preserving foreground and session focus through later transitions. */
    () => {
      restoreRenameFocus(takeRenameFocus, props.snapshot.phase, {
        /** @returns Whether restoring a row would preserve the foreground document. */
        hasFocus: () => document.hasFocus(),
        /** @param macroId Requested origin. @returns Nothing; only an existing stable-ID row may receive focus. */
        focusRow: (macroId) => {
          const rows =
            owner.current?.querySelectorAll<HTMLButtonElement>(
              RENAME_ROW_SELECTOR,
            );
          rows?.forEach(
            /** @param row Mounted row. @returns Nothing; avoids user-controlled selector interpolation. */ (
              row,
            ) => {
              if (row.dataset.macroId === macroId)
                row.focus({ preventScroll: true });
            },
          );
        },
      });
    },
    [renameFocus, takeRenameFocus, props.snapshot.phase],
  );
  const onLayout = props.onLayout;
  useLayoutEffect(
    /** Observes external layout measurements and restores list scroll without activating controls. */
    () => {
      if (!owner.current) return;
      if (!compact)
        restoreLibraryScroll(
          owner.current,
          scrollPosition.current,
          panelScrollPosition.current,
        );
      if (onLayout)
        return observeCompactLayout(owner.current, compact, onLayout);
    },
    [compact, onLayout],
  );
  useLayoutEffect(
    /** Restores a dismissed dialog's origin after controls update, using the latest session phase. */
    () => {
      const dismissed = previousAttempt.current;
      previousAttempt.current = attempt;
      if (dismissed && !attempt)
        restoreDeleteFocus(owner.current, dismissed, props.snapshot);
    },
    [attempt, props.snapshot],
  );
  const viewProps = {
    ...props,
    snapshot: {
      ...props.snapshot,
      confirmationOpen: props.snapshot.confirmationOpen || attempt !== null,
    },
    onAction: action,
  };
  const trackDeleteFocus = useDeleteSuccessFocus(owner, props.snapshot);
  useRenameShortcut(viewProps.snapshot, props.rename);
  const { interaction: ordering, preview } = useLibraryOrder(
    viewProps.snapshot,
    props.onReorder,
  );
  const orderedMacros = previewMacros(props.snapshot, preview.ids);

  /** @param request Available typed request; Delete opens a frozen confirmation rather than executing an action. @returns Nothing. */
  function action(request: LibraryAction) {
    const macroId =
      'macroId' in request ? request.macroId : props.snapshot.selectedId;
    if (attempt || !canRequest(props.snapshot, request.action, macroId)) return;
    if (request.action === ACTION.rename) {
      const target = props.snapshot.macros.find(
        /** @param macro Existing requested row. @returns Identity match. */ (
          macro,
        ) => macro.id === request.macroId,
      );
      if (target) props.rename?.open(target);
      return;
    }
    if (request.action !== ACTION.delete) {
      props.onAction(request);
      return;
    }
    const target = props.snapshot.macros.find(
      /** @param macro Library entry. @returns Whether it is the explicitly requested target. */
      (macro) => macro.id === request.macroId,
    );
    if (!target) return;
    void openDelete(target, request.source);
  }

  /** @param target Frozen library metadata. @param source Initiating control. @returns Completion after reserving native exclusion, or no dialog after rejection. */
  async function openDelete(target: MacroSummary, source: ActionSource) {
    if (opening.current) return;
    opening.current = true;
    const generation = ownerGeneration.current;
    try {
      if (props.onDeleteOpening) {
        if (!(await props.onDeleteOpening())) return;
      }
      if (generation !== ownerGeneration.current) {
        if (disposed) disposed();
        return;
      }
      setMenu(null);
      setAttempt(new DeleteConfirmation(target, source));
    } finally {
      opening.current = false;
    }
  }

  /** @param event Optional pointer cancellation; absent for Escape/invalidation. @returns Nothing; closes without confirmation and consumes pointer continuations. */
  function cancelDelete(event?: MouseEvent<HTMLButtonElement>) {
    if (!attempt) return;
    suppressDismissalGesture.current =
      event !== undefined && event.detail >= FIRST_CLICK;
    attempt.cancel();
    setAttempt(null);
    if (props.onDeleteCancelled)
      notifyDelete(props.onDeleteCancelled, attempt.target.id);
  }

  /** @param event Deliberate pointer or keyboard activation. @returns Nothing; emits the displayed ID once, closes, and consumes pointer continuations. */
  function confirmDelete(event: MouseEvent<HTMLButtonElement>) {
    if (!attempt) return;
    suppressDismissalGesture.current = event.detail >= FIRST_CLICK;
    setAttempt(null);
    attempt.confirm(
      props.snapshot,
      /** @param id Frozen confirmed identity, forwarded with handled callback failures. */
      (id) => {
        if (attempt.source === SOURCE.row) trackDeleteFocus(id);
        notifyDelete(props.onDeleteConfirmed, id);
      },
    );
  }

  /**
   * Consumes multi-click continuations after a pointer dismissal so they cannot select or play an underlying row.
   * @param event Library click/double-click, including events bubbled from the portaled dialog.
   * @returns Nothing; the next fresh click releases the guard without a timer.
   */
  function suppressFollowingClicks(event: MouseEvent<HTMLElement>) {
    if (!suppressDismissalGesture.current) return;
    if (event.detail > FIRST_CLICK) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    if (event.type === POINTER_CLICK) suppressDismissalGesture.current = false;
  }
  /**
   * Selects a valid idle row and opens its menu at the pointer, suppressing the browser menu.
   * @param event Context interaction carrying viewport coordinates.
   * @param macroId Stable identity of the clicked row.
   * @returns Nothing; unavailable requests leave the application menu closed.
   */
  function openMenu(event: MouseEvent, macroId: string) {
    event.preventDefault();
    if (!canRequest(viewProps.snapshot, ACTION.configure, macroId)) return;
    props.onSelect({ macroId, source: SOURCE.context });
    setMenu({ macroId, x: event.clientX, y: event.clientY });
  }
  const menuVisible =
    menu !== null &&
    canRequest(viewProps.snapshot, ACTION.configure, menu.macroId);
  return (
    <main
      className={`library-window${compact ? ' compact' : ''}`}
      ref={owner}
      onKeyDownCapture={suppressRepeatedActivation}
      onClickCapture={suppressFollowingClicks}
      onDoubleClickCapture={suppressFollowingClicks}
      onScrollCapture={
        /** @param event Library scroll event. @returns Nothing; retains both full-view scroll surfaces independently of compact layout. */
        (event) => {
          setMenu(null);
          if (!compact && event.target instanceof HTMLElement) {
            if (event.target.classList.contains('macro-list'))
              scrollPosition.current = event.target.scrollTop;
            if (event.target === owner.current)
              panelScrollPosition.current = event.target.scrollTop;
          }
        }
      }
    >
      <Toolbar {...viewProps} />
      <MessageBanner
        snapshot={props.snapshot}
        controls={props.sessionControls}
      />
      {props.notifications}
      <span
        className="order-announcement"
        role="status"
        aria-live="polite"
        aria-atomic="true"
      >
        {preview.announcement}
      </span>
      <section
        className="macro-library"
        aria-label={LABEL.macros}
        tabIndex={-1}
        hidden={compact}
      >
        <div className="library-heading">
          <h1>{LABEL.macros}</h1>
          <span aria-hidden="true">{props.snapshot.macros.length}</span>
        </div>
        {props.snapshot.macros.length === 0 ? (
          <div className="empty-library">
            <p>{props.snapshot.loading ? LABEL.loading : LABEL.empty}</p>
          </div>
        ) : (
          <ul className="macro-list">
            {orderedMacros.map(
              /** @param macro Valid entry. @returns Its row keyed by stable identity. */
              (macro) => (
                <MacroRow
                  key={macro.id}
                  macro={macro}
                  openMenu={openMenu}
                  ordering={ordering}
                  marker={preview.draggingId === macro.id}
                  {...viewProps}
                />
              ),
            )}
          </ul>
        )}
      </section>
      {menuVisible && (
        <ContextMenu
          {...viewProps}
          anchor={menu}
          close={/** Clears transient menu state. */ () => setMenu(null)}
        />
      )}
      {attempt && (
        <DeleteDialog
          attempt={attempt}
          snapshot={props.snapshot}
          onCancel={cancelDelete}
          onConfirm={confirmDelete}
        />
      )}
    </main>
  );
}
