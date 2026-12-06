import {
  LABEL,
  PHASE,
  reconcileSelection,
  requestAction,
  canRequest,
  ACTION,
  SOURCE,
  type LibraryAction,
  type LibrarySnapshot,
  type SelectionChange,
  type MacroSummary,
} from './library-model.ts';
import type { BackendLibraryState, MacroDocument } from './macro-contract.ts';
import { ORDER_TEXT } from './macro-contract.ts';
import type { RecordingOutcome } from './session-contract.ts';
import {
  MONITOR_TEXT,
  type MonitorAssignmentCommit,
} from './monitor-assignment-contract.ts';
import { OutcomeQueue } from './outcome-queue.ts';
import { RENAME_TEXT, type RenameCompletion } from './rename-contract.ts';
import {
  CONFIGURE_TEXT,
  CONFIGURE_OUTCOME,
  INITIAL_CONFIGURE_ATTEMPT,
  type ConfigureCompletion,
} from './configure-contract.ts';

export type LibraryTransport = {
  listen: (
    receive: (state: BackendLibraryState) => void,
  ) => Promise<() => void>;
  load: () => Promise<BackendLibraryState>;
  read: (id: string) => Promise<MacroDocument>;
  delete: (id: string) => Promise<BackendLibraryState>;
  /** @param ids Complete stable-ID permutation. @returns Authoritative committed metadata or an atomic save failure. */
  reorder?: (ids: readonly string[]) => Promise<BackendLibraryState>;
  /** @param id Selected loaded identity or null. @returns Nothing; reports selection to an adapter that owns asynchronous failure feedback. */
  select?: (id: string | null) => void;
};
export type PreparedAction = Readonly<{
  request: LibraryAction;
  snapshot: MacroDocument;
}>;
const LOAD_ERROR = 'Could not load macros';
const ACTION_ERROR = 'Could not prepare macro';
const FILE_GUIDANCE =
  'Correct the file and restart MacroLoom. File left unchanged.';
const INITIAL_REVISION = -1;
const DELETE_MESSAGE = {
  pending: 'Deleting',
  success: 'Deleted',
  failure: 'Could not delete',
} as const;

/**
 * Owns a backend-derived library store, stable selection and once-per-failure notifications.
 * Event and command snapshots reconcile by revision; no events are retained in library state.
 */
export class LibraryController {
  readonly queue = new OutcomeQueue();
  private transport: LibraryTransport;
  private listeners = new Set<() => void>();
  private revision = INITIAL_REVISION;
  private seenFailures = 0;
  private seenOrderWarnings = 0;
  private pendingReorder = false;
  private nextOutcome = 0;
  private lastConfigureAttempt = INITIAL_CONFIGURE_ATTEMPT;
  private lastRenameAttempt = INITIAL_CONFIGURE_ATTEMPT;
  private recordingSequence = 0;
  private generation = 0;
  private pendingDelete: MacroSummary | null = null;
  private latestBackend: BackendLibraryState | null = null;
  private notifiedSelection: string | null | undefined;
  private state: LibrarySnapshot = {
    macros: [],
    selectedId: null,
    phase: PHASE.idle,
    message: LABEL.loading,
    loading: true,
    writable: false,
  };

  /** @param transport Native command/event boundary; failures become user-visible notifications. */
  constructor(transport: LibraryTransport) {
    this.transport = transport;
  }
  /** @returns Immutable presentation state, stable between meaningful updates. */
  getSnapshot = (): LibrarySnapshot => this.state;
  /** @param listener Store subscriber. @returns Idempotent unsubscribe with no disk side effects. */
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    /** Removes the owner listener without affecting native discovery. */
    return () => {
      this.listeners.delete(listener);
    };
  };

  /**
   * Subscribes before starting discovery so progressive events cannot be missed.
   * @returns Cleanup suppressing pending callbacks and releasing late listener registrations.
   * Backend discovery remains idempotent across React StrictMode cleanup/remount.
   */
  connect(): () => void {
    this.generation += 1;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    /** @param state Revisioned backend state, ignored after disconnect. */
    const receive = (state: BackendLibraryState) => {
      if (!disposed) this.apply(state);
    };
    void this.transport
      .listen(receive)
      .then(
        /** @param cleanup Native listener cleanup. @returns Discovery completion, or nothing after disposal. */
        async (cleanup) => {
          if (disposed) {
            cleanup();
            return;
          }
          unlisten = cleanup;
          receive(await this.transport.load());
        },
      )
      .catch(
        /** @param reason Subscription/startup failure, ignored after owner disconnect. */
        (reason: unknown) => {
          if (!disposed) this.failLoad(reason);
        },
      );
    /** Suppresses in-flight work and releases the registered listener, when available. */
    return () => {
      disposed = true;
      this.generation += 1;
      this.pendingDelete = null;
      this.pendingReorder = false;
      if (unlisten) unlisten();
    };
  }

  /** @param change Clicked ID/source. @returns Nothing; only present idle entries may become selected. */
  select(change: SelectionChange): void {
    if (this.state.phase !== PHASE.idle) return;
    if (reconcileSelection(this.state.macros, change.macroId) === null) return;
    this.notifiedSelection = undefined;
    this.state = { ...this.state, selectedId: change.macroId };
    this.notify();
  }
  /** @param outcome Backend recording receipt. @returns Nothing; selects a new recording only after its disk commit. */
  recorded(outcome: RecordingOutcome | null): void {
    if (!outcome || outcome.sequence <= this.recordingSequence) return;
    this.recordingSequence = outcome.sequence;
    if (!outcome.success || !outcome.library) return;
    this.apply(outcome.library);
    this.select({ macroId: outcome.id, source: SOURCE.row });
  }

  /**
   * Obtains an action-owned validated snapshot lazily; later stories consume the returned request/data.
   * @param request Typed clicked-ID operation. @returns Prepared data, or null for unavailable/non-macro actions.
   * External-file failures produce a persistent toast; this does not save, delete or inject input.
   */
  async prepare(request: LibraryAction): Promise<PreparedAction | null> {
    if (!('macroId' in request)) return null;
    if (
      !requestAction(
        this.state,
        request.action,
        request.source,
        request.macroId,
      )
    )
      return null;
    const generation = this.generation;
    try {
      const snapshot = await this.transport.read(request.macroId);
      if (generation !== this.generation) return null;
      return { request, snapshot };
    } catch (reason) {
      if (generation !== this.generation) return null;
      this.failure(`${ACTION_ERROR}: ${String(reason)}`);
      return null;
    }
  }

  /**
   * Deletes a deliberately confirmed ID through the native boundary, without loading its contents.
   * @param macroId Frozen confirmation identity, independently checked against current availability.
   * @returns Completion after reporting a timed outcome; repeat requests are ignored while pending.
   * Backend snapshots own removal; failures retain entries and selection. Disconnect suppresses delivery.
   */
  async deleteConfirmed(macroId: string): Promise<void> {
    if (!canRequest(this.state, ACTION.delete, macroId)) return;
    const target = this.state.macros.find(
      /** @param macro Cached metadata. @returns Whether it is the confirmed target. */
      (macro) => macro.id === macroId,
    );
    if (!target) return;
    const generation = this.generation;
    this.pendingDelete = target;
    this.state = {
      ...this.state,
      deleting: macroId,
      message: `${DELETE_MESSAGE.pending} “${target.name}”…`,
    };
    this.notify();
    try {
      const result = await this.transport.delete(macroId);
      if (generation !== this.generation) return;
      this.apply(result);
      this.pendingDelete = null;
      this.apply(this.latestBackend ?? result);
      this.outcome('success', `${DELETE_MESSAGE.success} “${target.name}”`);
    } catch (reason) {
      if (generation !== this.generation) return;
      this.pendingDelete = null;
      this.state = { ...this.state, deleting: null, message: LABEL.ready };
      this.notify();
      this.outcome(
        'failure',
        `${DELETE_MESSAGE.failure} “${target.name}”: ${String(reason)}`,
      );
    }
  }

  /** @param ids Requested complete sequence. @returns Whether native persistence succeeded; busy/no-op requests never queue. */
  reorder = async (ids: readonly string[]): Promise<boolean> => {
    if (
      !this.transport.reorder ||
      !canRequest(this.state, ACTION.delete, ids[0])
    )
      return false;
    if (
      ids.every(
        /** @param id Candidate identity. @param index Current position. @returns Whether the order is unchanged. */ (
          id,
          index,
        ) => id === this.state.macros[index]?.id,
      )
    )
      return false;
    const generation = this.generation;
    this.pendingReorder = true;
    this.state = { ...this.state, reordering: true };
    this.notify();
    try {
      const result = await this.transport.reorder(ids);
      if (generation !== this.generation) return false;
      this.pendingReorder = false;
      this.apply(result);
      return true;
    } catch (reason) {
      if (generation !== this.generation) return false;
      this.pendingReorder = false;
      this.outcome('failure', `${ORDER_TEXT.failure}: ${String(reason)}`);
      return false;
    } finally {
      if (generation === this.generation) {
        this.state = { ...this.state, reordering: false };
        this.notify();
      }
    }
  };

  /** @param completion Backend-owned saved result. @returns Nothing; reconciles committed metadata and announces each changed save once, preserving selection. */
  configured(completion: ConfigureCompletion): void {
    if (completion.attemptId <= this.lastConfigureAttempt) return;
    this.lastConfigureAttempt = completion.attemptId;
    this.propertySaved(completion);
  }

  /** @param completion Inline rename receipt. @returns Nothing; each native attempt produces at most one committed-name outcome. */
  renamed(completion: RenameCompletion): void {
    if (completion.attemptId <= this.lastRenameAttempt) return;
    this.lastRenameAttempt = completion.attemptId;
    if (!completion.result.ok && !completion.discarded) {
      this.outcome(
        CONFIGURE_OUTCOME.failure,
        `${RENAME_TEXT.failure}: ${completion.result.message}`,
      );
      return;
    }
    this.propertySaved(completion, RENAME_TEXT.updated);
  }

  /** @param receipt Authoritative assignment commit. @returns Nothing; reconciles backend metadata and explains preserved originals without changing selection. */
  reassigned(receipt: MonitorAssignmentCommit): void {
    if (receipt.library) this.apply(receipt.library);
    this.outcome(
      receipt.warning ? 'failure' : 'success',
      receipt.warning || MONITOR_TEXT.saved,
    );
  }

  /** @param completion Authoritative property receipt. @returns Nothing; selection and list order follow committed metadata only. */
  private propertySaved(
    completion: ConfigureCompletion,
    verb: string = CONFIGURE_TEXT.updated,
  ): void {
    if (completion.library) this.apply(completion.library);
    const result = completion.result;
    if (!result.ok || !result.changed) return;
    if (result.warning) {
      this.state = { ...this.state, message: result.warning };
      this.notify();
    }
    this.outcome(
      result.warning ? CONFIGURE_OUTCOME.failure : CONFIGURE_OUTCOME.success,
      result.warning
        ? `“${result.name}”: ${result.warning}`
        : `${verb} “${result.name}”`,
    );
  }

  /** @param kind Disk outcome. @param message Accessible action/name feedback. @returns Nothing; uses the ordinary toast timeout. */
  private outcome(kind: 'success' | 'failure', message: string): void {
    this.nextOutcome += 1;
    this.queue.enqueue({ id: this.nextOutcome, kind, message });
  }

  /** Cancels owned toast timers and resets failure delivery for a StrictMode reconnection. */
  dispose(): void {
    this.queue.dispose();
    this.seenFailures = 0;
    this.seenOrderWarnings = 0;
  }

  /** @param incoming Backend snapshot. @returns Nothing; stale results cannot rewind loading or selection. */
  private apply(incoming: BackendLibraryState): void {
    if (incoming.revision < this.revision) return;
    this.revision = incoming.revision;
    this.latestBackend = incoming;
    const deleting = this.pendingDelete?.id ?? incoming.deleting;
    const target =
      this.pendingDelete ??
      incoming.macros.find(
        /** @param macro Backend metadata. @returns Whether it is being deleted. */
        (macro) => macro.id === deleting,
      );
    this.state = {
      ...this.state,
      macros: incoming.macros,
      loading: incoming.loading,
      writable: incoming.writable,
      deleting,
      reordering: this.pendingReorder || incoming.reordering === true,
      message:
        target && deleting
          ? `${DELETE_MESSAGE.pending} “${target.name}”…`
          : incoming.loading
            ? LABEL.loading
            : LABEL.ready,
      selectedId: reconcileSelection(incoming.macros, this.state.selectedId),
    };
    incoming.failures.slice(this.seenFailures).forEach(
      /** @param failure New filename/field diagnostic. @returns Nothing; queues one persistent message. */
      (failure) =>
        this.failure(
          `${failure.file} — ${failure.field}: ${failure.message}. ${FILE_GUIDANCE}`,
        ),
    );
    this.seenFailures = incoming.failures.length;
    const warnings = incoming.orderWarnings ?? [];
    warnings.slice(this.seenOrderWarnings).forEach(
      /** @param message Order-only diagnostic. @returns Nothing; toast feedback never enters session/library banners. */
      (message) => this.outcome('failure', message),
    );
    this.seenOrderWarnings = warnings.length;
    this.notify();
  }
  /** @param reason Load/subscribe failure. @returns Nothing; ends loading without silently changing storage. */
  private failLoad(reason: unknown): void {
    this.state = {
      ...this.state,
      loading: false,
      writable: false,
      message: `${LOAD_ERROR}: ${String(reason)}`,
    };
    this.failure(this.state.message);
    this.notify();
  }
  /** @param message Actionable failure text. @returns Nothing; allocates a unique queue identity. */
  private failure(message: string): void {
    this.nextOutcome += 1;
    this.queue.enqueue({
      id: this.nextOutcome,
      kind: 'failure',
      persistent: true,
      message,
    });
  }
  /** Signals changed selection to its native adapter before notifying local subscribers; subscribers own cleanup. */
  private notify(): void {
    if (this.state.selectedId !== this.notifiedSelection) {
      this.notifiedSelection = this.state.selectedId;
      if (this.transport.select) this.transport.select(this.state.selectedId);
    }
    this.listeners.forEach(
      /** @param listener Store subscriber to invoke. */ (listener) =>
        listener(),
    );
  }
}
