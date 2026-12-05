import type { BackendLibraryState, PhysicalDisplay } from './macro-contract';
import { ACTION, canRequest, type LibrarySnapshot } from './library-model.ts';

export const MONITOR_COMMAND = {
  plan: 'monitor_assignment',
  submit: 'assign_monitors',
} as const;
export const MONITOR_TEXT = {
  title: 'Assign monitors',
  prompt: 'Assign this script’s monitors before playback.',
  explanation:
    'Choose the current monitor for each recorded display. An original-file copy will be kept before saving.',
  choose: 'Choose a monitor…',
  save: 'Save assignments',
  cancel: 'Cancel',
  close: 'Close',
  finish: 'Finish',
  releaseFailed:
    'Assignments were saved, but the dialog could not close. Use Finish or Close to try again.',
  pending: 'Saving assignments…',
  uncertain:
    'Could not confirm the assignment result. Check the script before retrying.',
  saved:
    'Monitor assignments saved. The original-file copy is retained. You can now play this script.',
} as const;
export type MonitorAssignment = Readonly<{ source: number; target: string }>;
export type MonitorAssignmentPlan = Readonly<{
  macroId: string;
  name: string;
  durationMs: number;
  fingerprint: string;
  recorded: readonly Readonly<{ index: number; display: PhysicalDisplay }>[];
  available: readonly PhysicalDisplay[];
}>;
export type MonitorAssignmentCommit = Readonly<{
  backup: string;
  library: BackendLibraryState | null;
  warning: string;
}>;
export type MonitorChoices = Readonly<Record<number, string>>;

/** @param snapshot Backend-derived library availability. @param busy Active editor/dialog operation. @returns Whether the full view can open a per-script assignment; backend commands recheck exclusion. */
export function canAssignMonitors(
  snapshot: LibrarySnapshot,
  busy: boolean,
): boolean {
  return (
    canRequest(snapshot, ACTION.configure) &&
    !busy &&
    snapshot.writable !== false
  );
}

/** @param recorded Original monitor settings. @param current Candidate current monitor. @returns Whether resolution and scale permit an explicit legacy assignment. */
export function compatibleMonitor(
  recorded: PhysicalDisplay,
  current: PhysicalDisplay,
): boolean {
  return (
    recorded.width === current.width &&
    recorded.height === current.height &&
    recorded.scaleFactor === current.scaleFactor
  );
}

/** @param plan Frozen per-script sources and current choices. @param choices Explicit user selections. @returns Whether every source has a distinct compatible physical target. */
export function assignmentsComplete(
  plan: MonitorAssignmentPlan,
  choices: MonitorChoices,
): boolean {
  const targets = plan.recorded.map(
    /** @param source One required original surface. @returns Its selected physical identity. */
    (source) => choices[source.index],
  );
  return (
    new Set(targets).size === plan.recorded.length &&
    plan.recorded.every(
      /** @param source Required original surface. @returns Whether its selected candidate remains compatible. */
      (source) =>
        plan.available.some(
          /** @param display Current physical monitor. @returns Whether this is the deliberately selected compatible target. */
          (display) =>
            display.identity?.id === choices[source.index] &&
            compatibleMonitor(source.display, display),
        ),
    )
  );
}
