import { test } from 'node:test';
import {
  SHORTCUT_BROWSER_OPTIONS,
  verifyShortcutBrowser,
} from './shortcut-browser.ts';

void test(
  'manual ordering preserves selection and focus through keyboard and pointer gestures',
  SHORTCUT_BROWSER_OPTIONS,
  /** @returns Real React/browser interaction evidence without native input or saved macros. */
  () =>
    verifyShortcutBrowser({
      directory: '.quality-output/manual-order-browser',
      entryPoint: 'scripts/manual-order-probe.ts',
      globalName: 'ManualOrderProbe',
      preview: true,
    }),
);
