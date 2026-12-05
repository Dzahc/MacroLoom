import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { SESSION_COMMAND, type SessionSnapshot } from './session-contract';
import {
  MONITOR_COMMAND,
  MONITOR_TEXT,
  assignmentsComplete,
  type MonitorAssignmentCommit,
  type MonitorAssignmentPlan,
  type MonitorChoices,
} from './monitor-assignment-contract';
import { MonitorAssignmentDialog } from './monitor-assignment-dialog';

const RELEASE_FAILED = 'Could not release monitor assignment dialog';

/** @param owner The exact native confirmation owner. @returns Release acknowledgement without touching another dialog's reservation. */
function release(owner: string): Promise<SessionSnapshot> {
  return invoke<SessionSnapshot>(SESSION_COMMAND.confirmation, {
    owner,
    blocked: false,
  });
}

/** @param reason Late teardown rejection. @returns Nothing; surfaces the asynchronous failure without an unhandled promise. */
function reportReleaseFailure(reason: unknown): void {
  console.error(RELEASE_FAILED, reason);
}

/** @param committed Receipt consumer for committed library metadata. @returns Explicit per-script assignment controls, with native ownership released on cancellation/unmount. */
export function useMonitorAssignment(
  committed: (receipt: MonitorAssignmentCommit) => void,
) {
  const [plan, setPlan] = useState<MonitorAssignmentPlan | null>(null);
  const [choices, setChoices] = useState<MonitorChoices>({});
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const [persisted, setPersisted] = useState(false);
  const owner = useRef<string | null>(null);
  const inFlight = useRef(false);
  const mounted = useRef(false);
  const savedReceipt = useRef<MonitorAssignmentCommit | null>(null);
  useEffect(
    /** Tracks ownership lifetime; an in-flight opening also releases itself when its late response arrives. */
    () => {
      mounted.current = true;
      /** Releases only this mounted attempt; conversion is never inferred from cleanup. */
      return () => {
        mounted.current = false;
        if (owner.current)
          void release(owner.current).catch(reportReleaseFailure);
      };
    },
    [],
  );

  /** @param id Deliberately selected legacy script. @returns Native plan completion; failures remain visible and never write a script. */
  async function open(id: string): Promise<void> {
    if (inFlight.current || owner.current) return;
    const token = crypto.randomUUID();
    owner.current = token;
    inFlight.current = true;
    setPending(true);
    setError('');
    savedReceipt.current = null;
    setPersisted(false);
    try {
      const result = await invoke<MonitorAssignmentPlan>(MONITOR_COMMAND.plan, {
        macroId: id,
        owner: token,
      });
      if (!mounted.current) {
        await release(token);
        return;
      }
      setChoices({});
      setPlan(result);
    } catch (reason) {
      void release(token).catch(reportReleaseFailure);
      owner.current = null;
      if (mounted.current) setError(String(reason));
    } finally {
      finish(token);
    }
  }
  /** @returns Explicit cancellation completion; a failed release retains the dialog for retry. */
  async function cancel(): Promise<void> {
    const token = owner.current;
    if (inFlight.current || !token) return;
    inFlight.current = true;
    setPending(true);
    try {
      await release(token);
      dismiss();
    } catch (reason) {
      if (mounted.current) setError(String(reason));
    } finally {
      finish(token);
    }
  }
  /** @returns Confirmation completion; the backend revalidates settings, fingerprint and reservation before atomically converting. */
  async function save(): Promise<void> {
    const token = owner.current;
    if (inFlight.current || !token || !plan) return;
    if (!assignmentsComplete(plan, choices)) return;
    inFlight.current = true;
    setPending(true);
    setError('');
    try {
      const receipt =
        savedReceipt.current ??
        (await invoke<MonitorAssignmentCommit>(MONITOR_COMMAND.submit, {
          macroId: plan.macroId,
          owner: token,
          fingerprint: plan.fingerprint,
          assignments: plan.recorded.map(
            /** @param source Required source. @returns Its explicitly chosen physical monitor reference. */
            (source) => ({
              source: source.index,
              target: choices[source.index],
            }),
          ),
        }));
      savedReceipt.current = receipt;
      if (mounted.current) setPersisted(true);
      await release(token);
      dismiss();
    } catch (reason) {
      saveError(reason);
    } finally {
      finish(token);
    }
  }
  /** @param reason Failed submit or acknowledgement. @returns Nothing; distinguishes a known commit from an uncertain response. */
  function saveError(reason: unknown): void {
    if (mounted.current)
      setError(
        `${savedReceipt.current ? MONITOR_TEXT.releaseFailed : MONITOR_TEXT.uncertain} ${String(reason)}`,
      );
  }
  /** Finishes only an acknowledged cancellation/commit and reconciles a known saved receipt exactly once. */
  function dismiss(): void {
    owner.current = null;
    const receipt = savedReceipt.current;
    savedReceipt.current = null;
    if (!mounted.current) return;
    setPlan(null);
    setError('');
    if (receipt) committed(receipt);
  }
  /** @param token Completed request owner. @returns Nothing; late mutation failures cannot retain an unmounted dialog's reservation. */
  function finish(token: string): void {
    inFlight.current = false;
    if (mounted.current) setPending(false);
    else void release(token).catch(reportReleaseFailure);
  }
  /** @param source Required recorded index. @param target Explicitly selected current identity. @returns Nothing; choice drafts survive failed saves. */
  function change(source: number, target: string): void {
    if (savedReceipt.current) return;
    setChoices(
      /** @param current Existing explicit mappings. @returns The replacement choice for this source only. */ (
        current,
      ) => ({ ...current, [source]: target }),
    );
  }
  return {
    busy: pending || plan !== null,
    open,
    error: plan ? '' : error,
    dialog: plan && (
      <MonitorAssignmentDialog
        plan={plan}
        choices={choices}
        pending={pending}
        persisted={persisted}
        error={error}
        onChange={change}
        onCancel={
          /** Initiates explicit cancellation; the hook handles all failures. */ () => {
            void cancel();
          }
        }
        onConfirm={
          /** Initiates one deliberate conversion; duplicate submissions are rejected. */ () => {
            void save();
          }
        }
      />
    ),
  };
}
