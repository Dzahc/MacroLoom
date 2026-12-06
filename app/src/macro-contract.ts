import type { MacroSummary } from './library-model';

export type PlaybackProperties = Readonly<{
  speed: number;
  repeatMode: 'once' | 'fixed' | 'indefinite';
  totalRuns: number;
  intervalMs: number;
}>;
export type StoredMacroSummary = MacroSummary &
  Readonly<{ playback: PlaybackProperties }>;
export type LoadFailure = Readonly<{
  file: string;
  field: string;
  message: string;
}>;
export type BackendLibraryState = Readonly<{
  revision: number;
  loading: boolean;
  writable: boolean;
  deleting: string | null;
  macros: readonly StoredMacroSummary[];
  failures: readonly LoadFailure[];
  reordering?: boolean;
  orderWarnings?: readonly string[];
}>;
export type NativeKey = Readonly<{
  scanCode: number;
  virtualKey: number;
  extended: boolean;
}>;
export type RecordedEvent = Readonly<{ atMs: number; display?: string }> &
  (
    | Readonly<{ type: 'key_down' | 'key_up'; key: string; native: NativeKey }>
    | Readonly<{
        type: 'mouse_down' | 'mouse_up';
        button: 'left' | 'right';
        x: number;
        y: number;
      }>
    | Readonly<{ type: 'mouse_move'; x: number; y: number }>
    | Readonly<{
        type: 'mouse_wheel';
        axis: 'vertical';
        delta: number;
        x: number;
        y: number;
      }>
  );
export type MacroDocument = Readonly<{
  schemaVersion: number;
  id: string;
  name: string;
  createdAt: string;
  updatedAt: string;
  recording: Readonly<{
    platform: 'windows';
    coordinateSpace: 'screen_physical_pixels' | 'monitor_local_physical_pixels';
    keyboardLayout: string;
    displays: readonly PhysicalDisplay[];
  }>;
  durationMs: number;
  playback: PlaybackProperties;
  events: readonly RecordedEvent[];
}>;

export type PhysicalDisplay = Readonly<{
  x: number;
  y: number;
  width: number;
  height: number;
  scaleFactor: number;
  identity?: Readonly<{ id: string; name: string; orientation: number }>;
}>;

export const LIBRARY_COMMAND = {
  load: 'load_library',
  snapshot: 'macro_snapshot',
  delete: 'delete_macro',
  reorder: 'reorder_macros',
} as const;
export const LIBRARY_EVENT = 'library-state';
export const ORDER_TEXT = {
  failure: 'Could not save library order',
  failureAnnouncement: 'Could not save library order.',
  fallbackName: 'Macro',
} as const;
