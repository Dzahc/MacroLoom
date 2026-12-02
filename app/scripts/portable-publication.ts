import {
  closeSync,
  copyFileSync,
  existsSync,
  mkdtempSync,
  openSync,
  renameSync,
  rmSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { basename, join } from 'node:path';

export const PUBLICATION_LOCK = '.portable-publication.lock';
export const PUBLICATION_BACKUP_PREFIX = '.previous-package-';
export const RECOVERY_JOURNAL = 'recovery.json';
export const RESTORE_SUFFIX = '.restore';
const EXCLUSIVE_CREATE = 'wx';

export type ArtifactMove = { source: string; destination: string };
type PreviousArtifact = ArtifactMove & { backup: string | null };
export type ArtifactRenamer = typeof renameSync;

/** @param cleanup Cleanup operation for an owned resource. @param resource Resource description. @returns Nothing; reports cleanup failures without turning a completed publication into a failed transaction. */
function attemptCleanup(cleanup: () => void, resource: string): void {
  try {
    cleanup();
  } catch (error) {
    console.warn(`Could not clean up ${resource}: ${String(error)}`);
  }
}

/** @param directory Exact temporary directory created by this invocation. @returns Nothing; reports a retained directory if cleanup is denied. */
export function cleanPackageDirectory(directory: string): void {
  attemptCleanup(
    /** @returns Nothing; removes only the caller's exact mkdtemp-owned directory. */
    () => rmSync(directory, { recursive: true, force: true }),
    directory,
  );
}

/** @param files Prepared artifact moves with distinct destination basenames. @param directory Owned recovery directory. @returns Previous-file snapshots; no published file is modified until every backup and the recovery journal are written. */
function snapshotArtifacts(
  files: readonly ArtifactMove[],
  directory: string,
): PreviousArtifact[] {
  const previous = files.map(
    /** @param file A prepared replacement. @returns Its previous-file location, or null if rollback must remove a newly created file. */
    (file) => {
      const backup = existsSync(file.destination)
        ? join(directory, basename(file.destination))
        : null;
      if (backup !== null) copyFileSync(file.destination, backup);
      return { ...file, backup };
    },
  );
  writeFileSync(join(directory, RECOVERY_JOURNAL), JSON.stringify(previous));
  return previous;
}

/** @param replaced Successfully replaced files in publication order. @param rename Rename implementation. @returns Rollback failures after attempting every restoration in reverse order. */
function restoreArtifacts(
  replaced: readonly PreviousArtifact[],
  rename: ArtifactRenamer,
): unknown[] {
  const failures: unknown[] = [];
  for (const file of [...replaced].reverse()) {
    try {
      if (file.backup === null) unlinkSync(file.destination);
      else {
        const restoration = `${file.backup}${RESTORE_SUFFIX}`;
        copyFileSync(file.backup, restoration);
        rename(restoration, file.destination);
      }
    } catch (error) {
      failures.push(error);
    }
  }
  return failures;
}

/** @param files Prepared files. @param directory Owned recovery directory. @param rename Rename implementation. @returns Nothing; rolls back failed publications, retaining recovery copies and their journal if restoration is also denied. */
function replaceArtifacts(
  files: readonly ArtifactMove[],
  directory: string,
  rename: ArtifactRenamer,
): void {
  const replaced: PreviousArtifact[] = [];
  let retainRecovery = false;
  try {
    const previous = snapshotArtifacts(files, directory);
    for (const file of previous) {
      rename(file.source, file.destination);
      replaced.push(file);
    }
  } catch (error) {
    const failures = restoreArtifacts(replaced, rename);
    if (failures.length !== 0) {
      retainRecovery = true;
      throw new AggregateError(
        [error, ...failures],
        `Portable publication and rollback failed. Previous artifact backups and recovery journal retained at ${directory}`,
        { cause: error },
      );
    }
    throw error;
  } finally {
    if (!retainRecovery) cleanPackageDirectory(directory);
  }
}

/** @param files Prepared artifact moves with distinct destination basenames. @param output Artifact directory. @param rename Rename implementation, substitutable for deterministic filesystem-failure tests. @returns Nothing; serializes cooperating publishers and restores the prior set on detected publication failures. */
export function publishArtifactSet(
  files: readonly ArtifactMove[],
  output: string,
  rename: ArtifactRenamer = renameSync,
): void {
  const lockPath = join(output, PUBLICATION_LOCK);
  // A failed exclusive create leaves the existing publisher's lock untouched.
  const lock = openSync(lockPath, EXCLUSIVE_CREATE);
  try {
    const recovery = mkdtempSync(join(output, PUBLICATION_BACKUP_PREFIX));
    replaceArtifacts(files, recovery, rename);
  } finally {
    attemptCleanup(
      /** @returns Nothing; releases only the descriptor and lock file acquired by this publication. */
      () => {
        closeSync(lock);
        unlinkSync(lockPath);
      },
      lockPath,
    );
  }
}
