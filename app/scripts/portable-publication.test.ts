import assert from 'node:assert/strict';
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { test, type TestContext } from 'node:test';
import {
  PUBLICATION_BACKUP_PREFIX,
  PUBLICATION_LOCK,
  RECOVERY_JOURNAL,
  RESTORE_SUFFIX,
  publishArtifactSet,
  type ArtifactMove,
  type ArtifactRenamer,
} from './portable-publication.ts';

const FILE_NAMES = ['package.zip', 'package.zip.sha256', 'package.zip.json'];
const SIDECAR_NAMES = FILE_NAMES.slice(1);
const ARCHIVE_NAME = FILE_NAMES[0];
const CHECKSUM_NAME = FILE_NAMES[1];
const MANIFEST_NAME = FILE_NAMES[2];
const RESTORATION_FAILURE_NAMES = [ARCHIVE_NAME, CHECKSUM_NAME];
const PUBLICATION_FAILURE = 'Fixture publication denied';
const RESTORATION_FAILURE = 'Fixture rollback denied';
const OTHER_PUBLISHER = 'Other publisher owns this lock';
const FIXTURE_PREFIX = 'macroloom-publication-';
const TEXT_ENCODING = 'utf8';

/** @param name Artifact basename. @returns Distinct previous file bytes so a mixed set is observable. */
function previousContent(name: string): string {
  return `previous ${name}`;
}

/** @param name Artifact basename. @returns Distinct replacement bytes for publication assertions. */
function replacementContent(name: string): string {
  return `replacement ${name}`;
}

/** @param context Test cleanup owner. @param existing Whether a previous set exists. @returns An isolated publication directory, staged replacements, and exact artifact moves. */
function fixture(context: TestContext, existing = true) {
  const root = mkdtempSync(join(tmpdir(), FIXTURE_PREFIX));
  context.after(
    /** @returns Nothing; removes only this test's exact mkdtemp-owned directory. */
    () => rmSync(root, { recursive: true, force: true }),
  );
  const output = join(root, 'published');
  const staged = join(root, 'staged');
  mkdirSync(output);
  mkdirSync(staged);
  const files = FILE_NAMES.map(
    /** @param name Artifact basename. @returns Its prepared source and published destination. */
    (name): ArtifactMove => {
      const destination = join(output, name);
      const source = join(staged, name);
      writeFileSync(source, replacementContent(name));
      if (existing) writeFileSync(destination, previousContent(name));
      return { source, destination };
    },
  );
  return { output, files };
}

/** @param files Expected artifact paths. @param expected Expected byte generator. @returns Nothing; checks every published file rather than only the failed sidecar. */
function assertSet(
  files: readonly ArtifactMove[],
  expected: (name: string) => string,
): void {
  for (const file of files)
    assert.equal(
      readFileSync(file.destination, TEXT_ENCODING),
      expected(basename(file.destination)),
    );
}

/** @param deniedName Sidecar basename whose commit rename fails. @returns A renamer that injects one publication failure while retaining real filesystem rollback. */
function denyPublication(deniedName: string): ArtifactRenamer {
  /** @param source Rename source. @param destination Rename destination. @returns Nothing; only the selected staged sidecar fails. */
  return (source, destination) => {
    if (String(source).endsWith(deniedName))
      throw new Error(PUBLICATION_FAILURE);
    renameSync(source, destination);
  };
}

/** A completed transaction replaces every artifact and leaves no publication lock or recovery debris. */
void test('successful publication replaces the complete artifact set', (context) => {
  const { output, files } = fixture(context);
  publishArtifactSet(files, output);
  assertSet(files, replacementContent);
  assert.deepEqual(readdirSync(output).sort(), [...FILE_NAMES].sort());
});

for (const sidecar of SIDECAR_NAMES) {
  /** Failing a later publication step restores every previously published byte and cleans the owned transaction files. */
  void test(`publication failure at ${sidecar} restores the previous set`, (context) => {
    const { output, files } = fixture(context);
    assert.throws(
      /** @returns Nothing; reaches the actual transaction with a deterministic sidecar rename failure. */
      () => publishArtifactSet(files, output, denyPublication(sidecar)),
      { message: PUBLICATION_FAILURE },
    );
    assertSet(files, previousContent);
    assert.deepEqual(readdirSync(output).sort(), [...FILE_NAMES].sort());
  });
}

/** A failed initial publication removes files that had no predecessor, instead of leaving a partial first artifact set. */
void test('first publication failure removes newly created artifact files', (context) => {
  const { output, files } = fixture(context, false);
  assert.throws(
    /** @returns Nothing; denies the checksum after the new archive is installed. */
    () => publishArtifactSet(files, output, denyPublication(CHECKSUM_NAME)),
    { message: PUBLICATION_FAILURE },
  );
  assert.deepEqual(readdirSync(output), []);
});

/** Another cooperating publisher's lock prevents snapshotting or changing its files, and is never removed by a failed contender. */
void test('publication respects an existing exclusive lock', (context) => {
  const { output, files } = fixture(context);
  const lock = join(output, PUBLICATION_LOCK);
  writeFileSync(lock, OTHER_PUBLISHER);
  assert.throws(
    /** @returns Nothing; attempts publication while another owner holds the lock. */
    () => publishArtifactSet(files, output),
    /EEXIST/,
  );
  assertSet(files, previousContent);
  assert.equal(readFileSync(lock, TEXT_ENCODING), OTHER_PUBLISHER);
  assert.equal(readdirSync(output).length, FILE_NAMES.length + 1);
});

for (const deniedRestoration of RESTORATION_FAILURE_NAMES) {
  /** If rollback itself is denied, independent restorations continue and all previous files remain recoverable with both errors reported. */
  void test(`rollback failure for ${deniedRestoration} preserves complete recovery copies`, (context) => {
    const { output, files } = fixture(context);
    const rename: ArtifactRenamer =
      /** @param source Rename source. @param destination Rename destination. @returns Nothing; denies manifest publication and one restoration while allowing other restorations. */
      (source, destination) => {
        if (String(source).endsWith(MANIFEST_NAME))
          throw new Error(PUBLICATION_FAILURE);
        if (
          String(source).endsWith(RESTORE_SUFFIX) &&
          basename(String(destination)) === deniedRestoration
        )
          throw new Error(RESTORATION_FAILURE);
        renameSync(source, destination);
      };
    assert.throws(
      /** @returns Nothing; forces an error in publication followed by an error restoring one replaced file. */
      () => publishArtifactSet(files, output, rename),
      /** @param error Publication failure. @returns Whether original and rollback errors, plus the retained recovery directory, are all exposed. */
      (error: unknown) => {
        assert.ok(error instanceof AggregateError);
        assert.equal(error.cause, error.errors[0]);
        assert.match(error.message, /retained at/);
        assert.deepEqual(
          error.errors.map(
            /** @param failure Captured publication or rollback error. @returns Its message after verifying the error shape. */
            (failure: unknown) => {
              assert.ok(failure instanceof Error);
              return failure.message;
            },
          ),
          [PUBLICATION_FAILURE, RESTORATION_FAILURE],
        );
        return true;
      },
    );
    const recoveryDirectories = readdirSync(output).filter(
      /** @param name Output entry basename. @returns Whether it is the retained recovery snapshot. */
      (name) => name.startsWith(PUBLICATION_BACKUP_PREFIX),
    );
    assert.equal(recoveryDirectories.length, 1);
    const recovery = join(output, recoveryDirectories[0]);
    for (const name of FILE_NAMES)
      assert.equal(
        readFileSync(join(recovery, name), TEXT_ENCODING),
        previousContent(name),
      );
    const journal: unknown = JSON.parse(
      readFileSync(join(recovery, RECOVERY_JOURNAL), TEXT_ENCODING),
    );
    assert.ok(Array.isArray(journal));
    assert.equal(journal.length, files.length);
    assertSet(
      files,
      /** @param name Artifact basename. @returns Previous bytes unless this file's restoration was explicitly denied. */
      (name) =>
        name === deniedRestoration
          ? replacementContent(name)
          : previousContent(name),
    );
    assert.equal(readdirSync(output).includes(PUBLICATION_LOCK), false);
  });
}
