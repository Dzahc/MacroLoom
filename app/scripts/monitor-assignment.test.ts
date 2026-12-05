import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { before, test } from 'node:test';
import { pathToFileURL } from 'node:url';
import { build } from 'esbuild';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

const OUTPUT = '.quality-output/monitor-assignment';
const ENTRY = 'src/monitor-assignment-dialog.tsx';
const FIRST_ID = 'windows-monitor-path-v1:first';
const SECOND_ID = 'windows-monitor-path-v1:second';
const DISPLAY = { x: 0, y: 0, width: 1920, height: 1080, scaleFactor: 1 };
const PLAN = {
  macroId: '68833c94-3d18-4fb2-8a59-0cc72382b616',
  name: 'Two display script',
  durationMs: 100,
  fingerprint: 'original-fingerprint',
  recorded: [
    { index: 0, display: DISPLAY },
    { index: 1, display: { ...DISPLAY, x: -1920 } },
  ],
  available: [
    {
      ...DISPLAY,
      identity: { id: FIRST_ID, name: 'Same model', orientation: 1 },
    },
    {
      ...DISPLAY,
      x: -1920,
      identity: { id: SECOND_ID, name: 'Same model', orientation: 1 },
    },
  ],
};
let dialog: typeof import('../src/monitor-assignment-dialog.tsx');

/** Bundles the actual reassignment UI; server rendering never performs native reads or writes. */
before(async () => {
  const output = join(process.cwd(), OUTPUT);
  await mkdir(output, { recursive: true });
  await build({
    absWorkingDir: process.cwd(),
    entryPoints: [join(process.cwd(), ENTRY)],
    tsconfig: join(process.cwd(), 'tsconfig.json'),
    outdir: output,
    outExtension: { '.js': '.mjs' },
    bundle: true,
    platform: 'node',
    format: 'esm',
    packages: 'external',
    jsx: 'automatic',
  });
  dialog = (await import(
    pathToFileURL(join(output, 'monitor-assignment-dialog.mjs')).href
  )) as typeof dialog;
});

/** The assignment prompt is visible only for the selected legacy script in the full library. */
void test('legacy assignment prompt does not alter the compact view', () => {
  const props = {
    macro: {
      id: PLAN.macroId,
      name: PLAN.name,
      durationMs: PLAN.durationMs,
      createdAt: '',
      needsMonitorAssignment: true,
    },
    available: true,
    compact: false,
    /** Rendering never opens native assignment. */ onOpen: () => {},
  };
  assert.match(
    renderToStaticMarkup(createElement(dialog.MonitorAssignmentPrompt, props)),
    /Assign monitors/,
  );
  assert.equal(
    renderToStaticMarkup(
      createElement(dialog.MonitorAssignmentPrompt, {
        ...props,
        compact: true,
      }),
    ),
    '',
  );
  assert.equal(
    renderToStaticMarkup(
      createElement(dialog.MonitorAssignmentPrompt, {
        ...props,
        macro: { ...props.macro, needsMonitorAssignment: false },
      }),
    ),
    '',
  );
});

/** Each required source needs a deliberate choice, same-model options are distinguishable, and backup preservation is explained. */
void test('assignment dialog requires explicit per-display choices before confirmation', () => {
  const props = {
    plan: PLAN,
    choices: {},
    pending: false,
    error: '',
    /** Rendering does not change a selection. */ onChange: () => {},
    /** Rendering does not cancel an owner. */ onCancel: () => {},
    /** Rendering never submits a conversion. */ onConfirm: () => {},
  };
  const unassigned = renderToStaticMarkup(
    createElement(dialog.MonitorAssignmentDialog, props),
  );
  assert.equal(
    (unassigned.match(/<select/g) ?? []).length,
    PLAN.recorded.length,
  );
  assert.match(unassigned, /original.*copy/i);
  assert.match(unassigned, /0, 0/);
  assert.match(unassigned, /-1920, 0/);
  assert.match(unassigned, /data-confirm-assignment="true"[^>]*disabled/);
  const assigned = renderToStaticMarkup(
    createElement(dialog.MonitorAssignmentDialog, {
      ...props,
      choices: { 0: FIRST_ID, 1: SECOND_ID },
    }),
  );
  assert.doesNotMatch(assigned, /data-confirm-assignment="true"[^>]*disabled/);
});
