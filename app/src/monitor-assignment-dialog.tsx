import { useId, useLayoutEffect, useRef, type KeyboardEvent } from 'react';
import { suppressRepeatedActivation } from './delete-dialog';
import {
  assignmentsComplete,
  compatibleMonitor,
  MONITOR_TEXT,
  type MonitorAssignmentPlan,
  type MonitorChoices,
} from './monitor-assignment-contract';
import type { PhysicalDisplay } from './macro-contract';
import type { MacroSummary } from './library-model';

const TAB_KEY = 'Tab';
const FOCUSABLE = 'button:not(:disabled), select:not(:disabled)';
const FIRST_ITEM = 0;
const LAST_OFFSET = 1;
const DISPLAY_NUMBER_OFFSET = 1;
const UNKNOWN_MONITOR = 'Monitor';

type Props = {
  plan: MonitorAssignmentPlan;
  choices: MonitorChoices;
  pending: boolean;
  error: string;
  persisted?: boolean;
  onChange: (source: number, target: string) => void;
  onCancel: () => void;
  onConfirm: () => void;
};

/** @param display Physical monitor geometry/settings. @returns A label that distinguishes same-model monitors by current placement. */
function monitorLabel(display: PhysicalDisplay): string {
  return `${display.identity?.name ?? UNKNOWN_MONITOR} — ${display.width}×${display.height} at (${display.x}, ${display.y}), scale ${display.scaleFactor}×`;
}

/** @param props Selected script and backend-derived availability. @returns A per-script assignment entry point in the full library only. */
export function MonitorAssignmentPrompt(props: {
  macro: MacroSummary | undefined;
  available: boolean;
  compact: boolean;
  onOpen: (id: string) => void;
}) {
  const macro = props.macro;
  if (props.compact || !macro?.needsMonitorAssignment) return null;
  return (
    <section className="monitor-assignment-prompt">
      <span>{MONITOR_TEXT.prompt}</span>
      <button
        type="button"
        disabled={!props.available}
        onClick={
          /** Requests assignment for the frozen clicked script, without beginning playback. */ () =>
            props.onOpen(macro.id)
        }
      >
        {MONITOR_TEXT.title}
      </button>
    </section>
  );
}

/** @param event Modal keyboard gesture. @returns Nothing; wraps focus and suppresses repeat submissions. */
function containFocus(event: KeyboardEvent<HTMLDialogElement>): void {
  suppressRepeatedActivation(event);
  if (event.key !== TAB_KEY) return;
  const controls = event.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE);
  const first = controls[FIRST_ITEM];
  const last = controls[controls.length - LAST_OFFSET];
  if (document.activeElement === (event.shiftKey ? first : last)) {
    event.preventDefault();
    (event.shiftKey ? last : first)?.focus();
  }
}

/** @param props Frozen script, explicit mappings and outcome callbacks. @returns An owned native HTML modal; rendering performs no conversion or native requests. */
export function MonitorAssignmentDialog(props: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const title = useId();
  const complete = assignmentsComplete(props.plan, props.choices);
  useLayoutEffect(
    /** Opens the modal once, with Cancel as the default focus, and closes it on unmount. */
    () => {
      const element = dialog.current;
      element?.showModal();
      cancel.current?.focus();
      /** Releases browser background inertness; no save or cancellation is inferred from teardown. */
      return () => element?.close();
    },
    [],
  );
  return (
    <dialog
      ref={dialog}
      className="delete-dialog monitor-assignment-dialog"
      aria-modal="true"
      aria-labelledby={title}
      onKeyDownCapture={containFocus}
      onCancel={
        /** @param event Escape request. @returns Nothing; explicit cancellation remains disabled while persistence owns the result. */
        (event) => {
          event.preventDefault();
          if (!props.pending) props.onCancel();
        }
      }
    >
      <h2 id={title}>
        {MONITOR_TEXT.title}: {props.plan.name}
      </h2>
      <p>{MONITOR_TEXT.explanation}</p>
      <form
        onSubmit={
          /** @param event Deliberate form confirmation. @returns Nothing; incomplete or pending submissions never reach persistence. */
          (event) => {
            event.preventDefault();
            if (complete && !props.pending) props.onConfirm();
          }
        }
      >
        {props.plan.recorded.map(
          /** @param source One required recorded surface. @returns Its independently labelled, initially unassigned choice. */
          (source) => (
            <label key={source.index} className="monitor-assignment-field">
              Recorded display {source.index + DISPLAY_NUMBER_OFFSET}:{' '}
              {monitorLabel(source.display)}
              <select
                required
                value={props.choices[source.index] ?? ''}
                disabled={props.pending || props.persisted}
                onChange={
                  /** @param event Explicit monitor choice. @returns Nothing; stores only the selected identity. */
                  (event) =>
                    props.onChange(source.index, event.currentTarget.value)
                }
              >
                <option value="">{MONITOR_TEXT.choose}</option>
                {props.plan.available.map(
                  /** @param display Current unambiguous physical display. @returns A mode-compatible option with distinguishing placement. */
                  (display) => (
                    <option
                      key={display.identity?.id}
                      value={display.identity?.id}
                      disabled={!compatibleMonitor(source.display, display)}
                    >
                      {monitorLabel(display)}
                    </option>
                  ),
                )}
              </select>
            </label>
          ),
        )}
        {props.error && <p role="alert">{props.error}</p>}
        <div className="delete-dialog-actions">
          <button
            type="button"
            ref={cancel}
            disabled={props.pending}
            onClick={props.onCancel}
          >
            {props.persisted ? MONITOR_TEXT.close : MONITOR_TEXT.cancel}
          </button>
          <button
            type="submit"
            data-confirm-assignment="true"
            disabled={props.pending || !complete}
          >
            {props.pending
              ? MONITOR_TEXT.pending
              : props.persisted
                ? MONITOR_TEXT.finish
                : MONITOR_TEXT.save}
          </button>
        </div>
      </form>
    </dialog>
  );
}
