import { ActionIcon } from './action-icon';
import {
  ACTION,
  LABEL,
  SOURCE,
  canRequest,
  requestAction,
  type LibraryCallbacks,
  type LibrarySnapshot,
} from './library-model';

/** @param props Selected identity, current availability, and action receiver. @returns An isolated Delete button using the existing confirmation request. */
export function DeleteShortcut({
  snapshot,
  macroId,
  onAction,
}: {
  snapshot: LibrarySnapshot;
  macroId: string;
  onAction: LibraryCallbacks['onAction'];
}) {
  return (
    <span className="macro-delete-shortcut" title={LABEL.delete}>
      <button
        type="button"
        className="macro-delete-button"
        data-action={ACTION.delete}
        data-delete-id={macroId}
        aria-label={LABEL.delete}
        disabled={!canRequest(snapshot, ACTION.delete, macroId)}
        onClick={
          /** @param event Deliberate activation. @returns Nothing; requests confirmation for this ID without selecting or playing. */
          (event) => {
            event.stopPropagation();
            const request = requestAction(
              snapshot,
              ACTION.delete,
              SOURCE.row,
              macroId,
            );
            if (request) onAction(request);
          }
        }
      >
        <ActionIcon action={ACTION.delete} />
      </button>
    </span>
  );
}
