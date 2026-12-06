import { test } from 'node:test';
import {
  SHORTCUT_BROWSER_OPTIONS,
  verifyShortcutBrowser,
} from './shortcut-browser.ts';

/** Real browser focus and React events verify the public library/dialog seam without touching saved macros or desktop input. */
void test(
  'row Delete reuses confirmation and restores focus without selecting or playing',
  SHORTCUT_BROWSER_OPTIONS,
  /** @returns Completion after the Delete browser probe passes. */
  () =>
    verifyShortcutBrowser({
      directory: '.quality-output/delete-shortcut-browser',
      entryPoint: 'scripts/delete-shortcut-probe.ts',
      globalName: 'DeleteShortcutProbe',
      preview: true,
    }),
);
