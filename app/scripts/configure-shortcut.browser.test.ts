import { test } from 'node:test';
import {
  SHORTCUT_BROWSER_OPTIONS,
  verifyShortcutBrowser,
} from './shortcut-browser.ts';

/** Real browser focus and React events verify the public library/editor seam without touching saved macros or desktop input. */
void test(
  'row Configure opens the existing editor and restores its own focus after dismissal',
  SHORTCUT_BROWSER_OPTIONS,
  /** @returns Completion after the Configure browser probe passes. */
  () =>
    verifyShortcutBrowser({
      directory: '.quality-output/configure-shortcut-browser',
      entryPoint: 'scripts/configure-shortcut-probe.ts',
      globalName: 'ConfigureShortcutProbe',
    }),
);
