import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  LibraryController,
  type LibraryTransport,
} from '../src/library-controller.ts';
import {
  ACTION,
  SOURCE,
  LABEL,
  type LibraryAction,
} from '../src/library-model.ts';
import type {
  BackendLibraryState,
  MacroDocument,
  StoredMacroSummary,
} from '../src/macro-contract.ts';

const ID = '68833c94-3d18-4fb2-8a59-0cc72382b616';
const OTHER_ID = '78833c94-3d18-4fb2-8a59-0cc72382b616';
const ORDER_FAILURE = 'Could not persist order';
const ORDER_WARNING =
  'Library order could not be loaded; showing newest first.';
const ONE_OUTCOME = 1;
const FIRST_OUTCOME = 0;
const DATE = '2026-09-28T21:32:08Z';
const SUMMARY: StoredMacroSummary = {
  id: ID,
  name: 'Fill form',
  durationMs: 1600,
  createdAt: DATE,
  playback: { speed: 1, repeatMode: 'once', totalRuns: 1, intervalMs: 0 },
};
const FAILURE = {
  file: 'broken.json',
  field: 'events[0].atMs',
  message: 'must be within durationMs',
};
const LOADING: BackendLibraryState = {
  revision: 1,
  loading: true,
  writable: true,
  deleting: null,
  macros: [SUMMARY],
  failures: [],
};
const COMPLETE: BackendLibraryState = {
  ...LOADING,
  revision: 2,
  loading: false,
  failures: [FAILURE],
};
const DOCUMENT = {
  ...SUMMARY,
  schemaVersion: 1,
  updatedAt: DATE,
  recording: {
    platform: 'windows',
    coordinateSpace: 'screen_physical_pixels',
    keyboardLayout: '00000409',
    displays: [],
  },
  events: [],
} satisfies MacroDocument;

void test('order warnings stay timed toasts and a failed reorder preserves the backend order and selection' /** Checks failure feedback through the public controller and queue. */, async () => {
  const initial = {
    ...COMPLETE,
    macros: [SUMMARY, { ...SUMMARY, id: OTHER_ID }],
    failures: [],
    orderWarnings: [ORDER_WARNING],
  };
  const controller = new LibraryController({
    /** @returns Disposable native subscription. */
    listen: () => Promise.resolve(/** Releases fixture listener. */ () => {}),
    /** @returns Completed discovery with an order-only warning. */
    load: () => Promise.resolve(initial),
    /** @returns Existing fixture. */
    read: () => Promise.resolve(DOCUMENT),
    /** @returns Unused delete result. */
    delete: () => Promise.resolve(initial),
    /** @returns Native failure without a changed backend snapshot. */
    reorder: () => Promise.reject(new Error(ORDER_FAILURE)),
  });
  const disconnect = controller.connect();
  await new Promise<void>(
    /** @param resolve Lets loading settle. */ (resolve) =>
      setImmediate(resolve),
  );
  assert.equal(controller.queue.getSnapshot().length, ONE_OUTCOME);
  assert.equal(
    controller.queue.getSnapshot()[FIRST_OUTCOME].persistent,
    undefined,
  );
  assert.equal(controller.getSnapshot().message, LABEL.ready);
  controller.select({ macroId: ID, source: SOURCE.row });
  assert.equal(await controller.reorder([OTHER_ID, ID]), false);
  assert.deepEqual(controller.getSnapshot().macros, initial.macros);
  assert.equal(controller.getSnapshot().selectedId, ID);
  assert.equal(controller.getSnapshot().reordering, false);
  assert.equal(controller.getSnapshot().message, LABEL.ready);
  assert.ok(
    controller.queue
      .getSnapshot()
      .at(-ONE_OUTCOME)
      ?.message.includes(ORDER_FAILURE),
  );
  disconnect();
  controller.dispose();
});

void test('reorder commits backend order once, keeps selection, and rejects repeated pending moves' /** Verifies the public controller at the native transport seam. */, async () => {
  const other = { ...SUMMARY, id: OTHER_ID };
  const initial = { ...COMPLETE, macros: [SUMMARY, other], failures: [] };
  let finish: (
    value: BackendLibraryState,
  ) => void = /** Inactive completion until native save starts. */ () => {};
  let writes = 0;
  const controller = new LibraryController({
    /** @returns A disposable native event subscription. */
    listen: () =>
      Promise.resolve(/** Releases the fixture subscription. */ () => {}),
    /** @returns Completed startup state. */
    load: () => Promise.resolve(initial),
    /** @returns Validated fixture data. */
    read: () => Promise.resolve(DOCUMENT),
    /** @returns Unused deletion result. */
    delete: () => Promise.resolve(initial),
    /** @returns Pending native order save, deliberately completed later. */
    reorder: () => {
      writes++;
      return new Promise(
        /** @param resolve Completes the pending order save. */ (resolve) => {
          finish = resolve;
        },
      );
    },
  });
  const disconnect = controller.connect();
  await new Promise<void>(
    /** @param resolve Flushes native subscription and loading. */ (resolve) =>
      setImmediate(resolve),
  );
  controller.select({ macroId: ID, source: SOURCE.row });
  const pending = controller.reorder([OTHER_ID, ID]);
  await controller.reorder([OTHER_ID, ID]);
  assert.equal(writes, 1);
  assert.equal(controller.getSnapshot().reordering, true);
  finish({
    ...initial,
    revision: initial.revision + 1,
    macros: [other, SUMMARY],
  });
  await pending;
  assert.deepEqual(
    controller
      .getSnapshot()
      .macros.map(
        /** @param macro Saved entry. @returns Stable identity. */ (macro) =>
          macro.id,
      ),
    [OTHER_ID, ID],
  );
  assert.equal(controller.getSnapshot().selectedId, ID);
  assert.equal(controller.getSnapshot().reordering, false);
  disconnect();
  controller.dispose();
});

void test('progressive snapshots preserve selection, deduplicate persistent failures and reject stale updates' /** @returns A promise checking public controller updates and cleanup at the native transport boundary. */, async () => {
  let receive: (
    state: BackendLibraryState,
  ) => void = /** Initial inactive event sink. */ () => {};
  let disconnected = false;
  const transport: LibraryTransport = {
    /** @param callback Backend event subscriber. @returns Native listener cleanup. */
    listen: (callback) => {
      receive = callback;
      return Promise.resolve(
        /** Releases the fake native listener. */ () => {
          disconnected = true;
        },
      );
    },
    /** @returns Final command result, deliberately older than an emitted event. */
    load: () => {
      receive(LOADING);
      return Promise.resolve(LOADING);
    },
    /** @param id Requested stable ID. @returns Its document; records identity through assertion. */
    read: (id) => {
      assert.equal(id, ID);
      return Promise.resolve(DOCUMENT);
    },
    /** @returns Committed metadata; deletion is unused in this progressive-loading test. */
    delete: () => Promise.resolve(COMPLETE),
  };
  const controller = new LibraryController(transport);
  const disconnect = controller.connect();
  await new Promise<void>(
    /** @param resolve Microtask turn completion. */ (resolve) =>
      queueMicrotask(resolve),
  );
  controller.select({ macroId: ID, source: SOURCE.row });
  receive(COMPLETE);
  receive(LOADING);
  assert.equal(controller.getSnapshot().selectedId, ID);
  assert.equal(controller.getSnapshot().loading, false);
  assert.equal(controller.queue.getSnapshot().length, 1);
  assert.equal(controller.queue.getSnapshot()[0].persistent, true);
  assert.ok(controller.queue.getSnapshot()[0].message.includes(FAILURE.field));
  receive(COMPLETE);
  assert.equal(controller.queue.getSnapshot().length, 1);
  const action: LibraryAction = {
    action: ACTION.play,
    macroId: ID,
    source: SOURCE.doubleClick,
  };
  const prepared = await controller.prepare(action);
  assert.equal(prepared?.snapshot.id, ID);
  assert.equal(
    await controller.prepare({ ...action, macroId: OTHER_ID }),
    null,
  );
  disconnect();
  controller.dispose();
  receive({ ...COMPLETE, revision: 3, macros: [] });
  assert.equal(controller.getSnapshot().selectedId, ID);
  assert.equal(disconnected, true);
  assert.notEqual(controller.getSnapshot().message, LABEL.loading);
});
