use crate::configure_placement::{
    self, Display as ConfigureDisplay, PlacementDesktop, Rect as ConfigureRect,
    Size as ConfigureSize,
};
use crate::session::Session;
use crate::session_control::{ControlRequest as ControlJob, QueuedControl};
use crate::shortcuts::{
    Availability, Control, KeySequences, PLAY_ID, PLAY_KEY, RECORD_ID, RECORD_KEY, STOP_ID,
    STOP_KEY,
};
use crate::window_view::{ContentSize, Position, WindowAdapter};
use crate::{EventKind, Held, MouseButton};
use sha2::Digest;
use std::cell::Cell;
use std::collections::VecDeque;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, LazyLock, Mutex};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use windows_sys::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, HDC,
    HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, MapVirtualKeyExW, RegisterHotKey, SendInput,
    UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC_EX, MOD_NOREPEAT,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    MOUSEINPUT,
};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetClientRect, GetCursorPos, GetForegroundWindow,
    GetMessageW, GetSystemMetrics, GetWindowLongW, GetWindowPlacement, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, KillTimer, PeekMessageW,
    PostThreadMessageW, SetTimer, SetWindowLongW, SetWindowPlacement, SetWindowPos,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, GWL_EXSTYLE, GWL_STYLE, HHOOK,
    HTCAPTION, HWND_NOTOPMOST, HWND_TOPMOST, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED,
    MA_NOACTIVATE, MSG, MSLLHOOKSTRUCT, PBT_APMSUSPEND, PM_NOREMOVE, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
    USER_TIMER_MINIMUM, WH_KEYBOARD_LL, WH_MOUSE_LL, WINDOWPLACEMENT, WM_APP, WM_CANCELMODE,
    WM_DISPLAYCHANGE, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_POWERBROADCAST, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_TIMER, WS_EX_NOACTIVATE, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_THICKFRAME,
};

static ENGINE: OnceLock<Arc<Session>> = OnceLock::new();
static HOOK_JOBS: OnceLock<mpsc::Sender<ReservationJob>> = OnceLock::new();
static CONTROL_JOBS: OnceLock<mpsc::Sender<QueuedControl>> = OnceLock::new();
static PENDING_CONTROLS: LazyLock<Mutex<VecDeque<QueuedControl>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static DISPLAY_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DISPLAY_WAKE: LazyLock<(Mutex<()>, std::sync::Condvar)> =
    LazyLock::new(|| (Mutex::new(()), std::sync::Condvar::new()));
const DISPLAY_QUERY_ATTEMPTS: usize = 5;
const MAX_DISPLAY_BUFFER: u32 = 4096;
const UNKNOWN_MONITOR_NAME: &str = "Monitor";

#[cfg(test)]
#[test]
#[ignore = "Requires an interactive Windows desktop; reads monitor identities without changing settings or injecting input"]
/// Reads the actual Windows display adapter and verifies the identity/geometry boundary on the owner's hardware.
fn native_monitor_identity_snapshot() {
    enable_physical_dpi();
    let displays = playback_displays().expect("Native monitor snapshot");
    assert!(!displays.is_empty());
    let mut identities = std::collections::HashSet::new();
    for display in &displays {
        let identity = display.identity.as_ref().expect("Identified monitor");
        assert!(identities.insert(&identity.id));
        assert!(display.scale_factor > 0.0);
        assert!(crate::display_binding::ORIENTATIONS.contains(&identity.orientation));
        println!(
            "{} {} origin=({}, {}) {}x{} scale={} rotation={}",
            identity.name,
            identity.id,
            display.x,
            display.y,
            display.width,
            display.height,
            display.scale_factor,
            identity.orientation
        );
    }
}
static RESERVED: LazyLock<Mutex<Availability>> =
    LazyLock::new(|| Mutex::new(Availability::default()));
static SEQUENCES: LazyLock<Mutex<KeySequences>> =
    LazyLock::new(|| Mutex::new(KeySequences::default()));
static OWN_KEY_SEQUENCES: LazyLock<Mutex<OwnKeySequences>> =
    LazyLock::new(|| Mutex::new(OwnKeySequences::default()));
static OWN_MOUSE_SEQUENCES: LazyLock<Mutex<OwnMouseSequences>> =
    LazyLock::new(|| Mutex::new(OwnMouseSequences::default()));
const RESERVATION_MESSAGE: u32 = WM_APP + 1;
const CONTROL_MESSAGE: u32 = WM_APP + 2;
const HOOK_TIMEOUT: Duration = Duration::from_secs(5);
const HOOK_FAILED: &str =
    "Native input capture is unavailable; Retry shortcuts or restart MacroLoom.";
const UNREGISTER_FAILED: &str = "Could not release a global shortcut reservation.";
const UNHOOK_FAILED: &str = "Could not release a native input hook.";
const SHUTDOWN_UNAVAILABLE: &str = "Native shutdown was not acknowledged. Use Retry cleanup.";
const SHUTDOWN_STOP_READY: &str = "Retry cleanup or press F8.";
const SHUTDOWN_STOP_UNAVAILABLE: &str = "F8 is unavailable; use Retry cleanup.";
const POWER_SUBCLASS: usize = 14;
const POWER_HOOK_FAILED: &str = "Could not observe computer sleep notifications.";
const COMPACT_COLLISION: &str =
    "Playback target overlaps MacroLoom; move the compact window and retry.";
const NORMALIZED_RANGE: i64 = 65536;
const NORMALIZED_PIXEL_CENTER: i64 = NORMALIZED_RANGE / 2;
const INVALID_PHYSICAL_PIXEL: &str = "Playback target is outside the current virtual desktop; restore the recorded layout and retry.";
const CONFLICT_HELPER_FAILED: &str = "The requested key is already reserved. Close MacroLoom/the conflicting application and try again.";
const CONFLICT_HELPER_DISABLED: &str = "Shortcut conflict helper is development-only.";
const CONFLICT_RECORD: &str = "record";
const CONFLICT_STOP: &str = "stop";
const CONFLICT_PLAY: &str = "play";
const CONFLICT_USAGE: &str = "Use: shortcut-conflict-check record|play|stop";
const EXTRA_INFO: usize = 0x4D4C_3038;
const BASE_DPI: u32 = 96;
const FULL_MIN_WIDTH: f64 = 360.0;
const FULL_MIN_HEIGHT: f64 = 230.0;
const WINDOW_BOUNDS_ERROR: &str = "Could not read window bounds";
const WINDOW_PLACEMENT_ERROR: &str = "Could not read full window placement";
const WINDOW_STYLE_ERROR: &str = "Could not change window frame";
const WINDOW_MOVE_ERROR: &str = "Could not change window bounds or topmost state";
const WINDOW_WORK_AREA_ERROR: &str = "Could not read display work area";
const WINDOW_CONTENT_ERROR: &str = "Compact content does not fit the display work area";
const WINDOW_RESTORE_ERROR: &str = "Could not restore full window placement";
const COMPACT_ROLLBACK_FAILED: &str = "compact rollback failed";
const KEYBOARD_LAYOUT_MASK: usize = 0xffff_ffff;
const FIRST_CAPTURE_KEY: u16 = 8;
const LAST_CAPTURE_KEY: u16 = 254;
const FIRST_PLAYBACK_KEY: u16 = 1;
const GENERIC_MODIFIERS: [u16; 3] = [0x10, 0x11, 0x12];
const SNAPSHOT_MODIFIERS: [u16; 8] = [0xa2, 0xa3, 0xa0, 0xa1, 0xa4, 0xa5, 0x5b, 0x5c];
pub(crate) const LEFT_MOUSE_KEY: u16 = 1;
const RIGHT_MOUSE_KEY: u16 = 2;
const SNAPSHOT_BUTTONS: [(u16, MouseButton); 2] = [
    (LEFT_MOUSE_KEY, MouseButton::Left),
    (RIGHT_MOUSE_KEY, MouseButton::Right),
];
const EXTENDED_SCAN_MASK: u32 = 0xff00;
const LOW_SCAN_MASK: u32 = 0xff;
const WHEEL_DATA_SHIFT: u32 = 16;
const SNAPSHOT_CONTROL_KEYS: [u16; 4] = [RECORD_KEY, STOP_KEY, 0x0d, 0x20];
const RESERVED_CAPTURE_KEYS: [u16; 2] = [RECORD_KEY, STOP_KEY];
const ENVIRONMENT_UNAVAILABLE: &str =
    "Could not read the recording keyboard layout or display configuration";
const COMPACT_DRAG_SUBCLASS: usize = 18;
const COMPACT_DRAG_TIMER: usize = 0x4D4C_0018;
const COMPACT_DRAG_ERROR: &str = "Could not move the compact window without activation";
const COMPACT_DRAG_TIMER_ERROR: &str = "Could not release the compact dragging timer";
const MOUSE_WORD_SHIFT: u32 = 16;

#[derive(Clone, Copy)]
/// Physical cursor/frame origins copied at a title-bar press; they never refer to native borrowed storage.
struct DragAnchor {
    cursor: POINT,
    window: POINT,
}

#[derive(Default)]
/// Event-thread-only compact interaction, owned by its native subclass until WM_NCDESTROY.
/// Cells permit synchronous reentrant window messages without an outstanding mutable borrow.
struct CompactDrag {
    enabled: Cell<bool>,
    anchor: Cell<Option<DragAnchor>>,
}

/// Clones the subclass's owned state on the owning thread so reentrant destruction cannot invalidate a callback's copy.
fn compact_drag_state(hwnd: HWND) -> Option<Rc<CompactDrag>> {
    let mut data = 0;
    // SAFETY: called only on this HWND's event thread; successful lookup returns the Rc installed by compact_drag_mode.
    if unsafe {
        GetWindowSubclass(
            hwnd,
            Some(compact_message),
            COMPACT_DRAG_SUBCLASS,
            &mut data,
        )
    } == 0
    {
        return None;
    }
    // SAFETY: the subclass owns one strong reference until WM_NCDESTROY; no native call occurs between increment and reconstruction.
    unsafe {
        Rc::increment_strong_count(data as *const CompactDrag);
        Some(Rc::from_raw(data as *const CompactDrag))
    }
}

/// Installs/toggles nonactivating title-bar handling on the window thread; full mode ends dragging and preserves ordinary activation.
fn compact_drag_mode(hwnd: HWND, enabled: bool) -> Result<(), String> {
    let state = match compact_drag_state(hwnd) {
        Some(state) => state,
        None if !enabled => return Ok(()),
        None => {
            let state = Rc::new(CompactDrag::default());
            let owned = Rc::into_raw(state.clone());
            // SAFETY: live same-thread HWND; the static callback owns this strong reference through native destruction.
            if unsafe {
                SetWindowSubclass(
                    hwnd,
                    Some(compact_message),
                    COMPACT_DRAG_SUBCLASS,
                    owned as usize,
                )
            } == 0
            {
                // SAFETY: installation failed, so no native callback owns the otherwise leaked strong reference.
                drop(unsafe { Rc::from_raw(owned) });
                return Err(COMPACT_DRAG_ERROR.into());
            }
            state
        }
    };
    state.enabled.set(enabled);
    if !enabled {
        finish_compact_drag(hwnd, &state);
    }
    Ok(())
}

/// Filters only compact title-bar dragging, forwarding all controls and full-window messages through Tauri's existing chain.
unsafe extern "system" fn compact_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: this installed subclass owns the pointer; clone before any operation capable of reentrant native destruction.
    let state = unsafe {
        Rc::increment_strong_count(data as *const CompactDrag);
        Rc::from_raw(data as *const CompactDrag)
    };
    if message == WM_NCDESTROY {
        finish_compact_drag(hwnd, &state);
        // SAFETY: removes only this same-thread subclass, leaving this callback's cloned Rc alive until return.
        if unsafe { RemoveWindowSubclass(hwnd, Some(compact_message), COMPACT_DRAG_SUBCLASS) } != 0
        {
            // SAFETY: successful removal relinquishes the subclass's one owned strong reference exactly once.
            drop(unsafe { Rc::from_raw(data as *const CompactDrag) });
        } else {
            eprintln!("{COMPACT_DRAG_ERROR}");
        }
    } else if state.enabled.get() {
        if let Some(result) = compact_drag_message(hwnd, &state, message, wparam, lparam) {
            return result;
        }
    }
    // SAFETY: original by-value arguments are forwarded through the remaining live native subclass chain.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// Handles short drag messages independently of recording/playback state; dragging never cancels or reschedules input.
fn compact_drag_message(
    hwnd: HWND,
    state: &CompactDrag,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match message {
        WM_MOUSEACTIVATE if lparam as u16 as u32 == HTCAPTION => Some(MA_NOACTIVATE as isize),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam == HTCAPTION as usize => {
            report_compact_drag(
                hwnd,
                state,
                begin_compact_drag(hwnd, state, screen_message_point(lparam)),
            );
            Some(0)
        }
        WM_MOUSEMOVE if state.anchor.get().is_some() => {
            report_compact_drag(hwnd, state, move_compact_from_client(hwnd, state, lparam));
            Some(0)
        }
        WM_TIMER if wparam == COMPACT_DRAG_TIMER => {
            report_compact_drag(hwnd, state, poll_compact_drag(hwnd, state));
            Some(0)
        }
        WM_LBUTTONUP | WM_CANCELMODE => {
            finish_compact_drag(hwnd, state);
            None
        }
        _ => None,
    }
}

/// Sign-extends native message words; unlike playback coordinates this is the Win32 mouse-message representation.
fn screen_message_point(value: LPARAM) -> POINT {
    POINT {
        x: i32::from(value as i16),
        y: i32::from((value >> MOUSE_WORD_SHIFT) as i16),
    }
}

/// Starts a bounded native timer instead of a foreground-activating modal move loop or foreground-only mouse capture.
fn begin_compact_drag(hwnd: HWND, state: &CompactDrag, cursor: POINT) -> Result<(), String> {
    let mut bounds = RECT::default();
    // SAFETY: live owned frame, initialized local output and a window-thread timer with no borrowed callback data.
    if unsafe { GetWindowRect(hwnd, &mut bounds) } == 0 {
        return Err(WINDOW_BOUNDS_ERROR.into());
    }
    // SAFETY: the timer is scoped to this live window/thread and handled by the static subclass, which cleans it up.
    if unsafe { SetTimer(hwnd, COMPACT_DRAG_TIMER, USER_TIMER_MINIMUM, None) } == 0 {
        return Err(COMPACT_DRAG_ERROR.into());
    }
    state.anchor.set(Some(DragAnchor {
        cursor,
        window: POINT {
            x: bounds.left,
            y: bounds.top,
        },
    }));
    Ok(())
}

/// Converts a delivered client mouse point before moving; the timer covers motion/release outside the inactive window.
fn move_compact_from_client(hwnd: HWND, state: &CompactDrag, value: LPARAM) -> Result<(), String> {
    let mut point = screen_message_point(value);
    // SAFETY: synchronous conversion writes an initialized local POINT for this live frame.
    if unsafe { ClientToScreen(hwnd, &mut point) } == 0 {
        return Err(COMPACT_DRAG_ERROR.into());
    }
    move_compact_drag(hwnd, state, point)
}

/// Polls only during an owned title-bar gesture, allowing background movement without consuming external keyboard input.
fn poll_compact_drag(hwnd: HWND, state: &CompactDrag) -> Result<(), String> {
    if !key_held(LEFT_MOUSE_KEY) {
        finish_compact_drag(hwnd, state);
        return Ok(());
    }
    let mut point = POINT::default();
    // SAFETY: initialized local storage is writable for the synchronous physical cursor query.
    if unsafe { GetCursorPos(&mut point) } == 0 {
        return Err(COMPACT_DRAG_ERROR.into());
    }
    move_compact_drag(hwnd, state, point)
}

/// Moves the shared-cursor drag without activation, resizing, z-order changes, focus restoration or playback control.
fn move_compact_drag(hwnd: HWND, state: &CompactDrag, point: POINT) -> Result<(), String> {
    let Some(anchor) = state.anchor.get() else {
        return Ok(());
    };
    let x =
        i32::try_from(i64::from(anchor.window.x) + i64::from(point.x) - i64::from(anchor.cursor.x))
            .map_err(|_| COMPACT_DRAG_ERROR)?;
    let y =
        i32::try_from(i64::from(anchor.window.y) + i64::from(point.y) - i64::from(anchor.cursor.y))
            .map_err(|_| COMPACT_DRAG_ERROR)?;
    // SAFETY: live same-thread window and checked signed physical coordinates; flags expressly forbid activation and resizing.
    if unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER,
        )
    } == 0
    {
        return Err(WINDOW_MOVE_ERROR.into());
    }
    Ok(())
}

/// Stops timer work on release, cancellation, restoration or destruction; repeated termination is harmless.
fn finish_compact_drag(hwnd: HWND, state: &CompactDrag) {
    if state.anchor.take().is_some() {
        // SAFETY: this identifier belongs only to the live frame's drag handler; no timer callback holds borrowed state.
        if unsafe { KillTimer(hwnd, COMPACT_DRAG_TIMER) } == 0 {
            eprintln!("{COMPACT_DRAG_TIMER_ERROR}");
        }
    }
}

/// Terminates only a failed window gesture; playback and recording continue under their existing lifecycle owners.
fn report_compact_drag(hwnd: HWND, state: &CompactDrag, result: Result<(), String>) {
    if let Err(error) = result {
        finish_compact_drag(hwnd, state);
        eprintln!("{COMPACT_DRAG_ERROR}: {error}");
    }
}

/// Atomically moves a flushed staging file without replacement, even when another process wins the filename race.
pub fn commit_new_recording(source: &Path, destination: &Path) -> std::io::Result<()> {
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: both buffers are live nul-terminated paths throughout this synchronous call. No replacement flag is set.
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

const PHYSICAL_COORDINATE_RANGE: &str = "Mouse target exceeds the signed physical coordinate range";

/// Converts desktop pixels into one monitor's local pixels with checked signed arithmetic; no native state is read or changed.
pub(crate) fn monitor_local_position(
    display: &crate::macro_format::Display,
    x: i32,
    y: i32,
) -> Result<(i32, i32), String> {
    Ok((
        x.checked_sub(display.x).ok_or(PHYSICAL_COORDINATE_RANGE)?,
        y.checked_sub(display.y).ok_or(PHYSICAL_COORDINATE_RANGE)?,
    ))
}

/// Adds a current signed origin to local mouse pixels without scaling, clamping, or altering key events.
pub(crate) fn translate_monitor_event(
    kind: &EventKind,
    display: &crate::macro_format::Display,
) -> Result<EventKind, String> {
    let mut translated = kind.clone();
    match &mut translated {
        EventKind::Key { .. } => {}
        EventKind::Mouse { x, y, .. }
        | EventKind::Move { x, y }
        | EventKind::Wheel { x, y, .. } => {
            *x = display.x.checked_add(*x).ok_or(PHYSICAL_COORDINATE_RANGE)?;
            *y = display.y.checked_add(*y).ok_or(PHYSICAL_COORDINATE_RANGE)?;
        }
    }
    Ok(translated)
}

/// Reads foreground keyboard layout without enumerating displays; keyboard-only playback has no display prerequisite.
pub fn keyboard_layout() -> Result<String, String> {
    // SAFETY: getters accept OS-owned HWND and a null optional process output; no handles are retained.
    let thread = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), null_mut()) };
    let layout = unsafe { GetKeyboardLayout(thread) };
    if layout.is_null() {
        return Err(ENVIRONMENT_UNAVAILABLE.into());
    }
    Ok(format!("{:08X}", layout as usize & KEYBOARD_LAYOUT_MASK))
}

/// Captures identity-aware recording metadata; unreadable identities/settings refuse capture rather than guessing.
pub fn recording_environment() -> Result<crate::macro_format::RecordingEnvironment, String> {
    let layout = keyboard_layout()?;
    let displays = playback_displays()?;
    if displays.is_empty()
        || displays
            .iter()
            .any(|display| display.identity.is_none() || display.scale_factor <= 0.0)
    {
        return Err(ENVIRONMENT_UNAVAILABLE.into());
    }
    let mut environment = crate::recording::environment(layout, displays);
    environment.coordinate_space = crate::macro_format::MONITOR_COORDINATES.into();
    Ok(environment)
}

/// Reads active CCD paths in physical pixels, retaining unknown per-display metadata for required-only failure handling.
pub fn playback_displays() -> Result<Vec<crate::macro_format::Display>, String> {
    let (paths, modes) = display_paths()?;
    let mut displays = paths
        .iter()
        .map(|path| path_display(path, &modes))
        .collect::<Result<Vec<_>, _>>()?;
    displays.sort_by_key(|display| (display.x, display.y, display.width, display.height));
    Ok(displays)
}

/// Gets bounded, owned CCD buffers and retries only the documented buffer-resizing race.
fn display_paths() -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>), String> {
    for _ in 0..DISPLAY_QUERY_ATTEMPTS {
        let (mut path_count, mut mode_count) = (0, 0);
        // SAFETY: counts are initialized writable locals; only active paths are requested.
        let result = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        check_display_result(result as i32)?;
        if path_count > MAX_DISPLAY_BUFFER || mode_count > MAX_DISPLAY_BUFFER {
            return Err(ENVIRONMENT_UNAVAILABLE.into());
        }
        let mut paths: Vec<_> =
            std::iter::repeat_n(DISPLAYCONFIG_PATH_INFO::default(), path_count as usize).collect();
        let mut modes: Vec<_> =
            std::iter::repeat_n(DISPLAYCONFIG_MODE_INFO::default(), mode_count as usize).collect();
        // SAFETY: arrays own their initialized capacities until the synchronous call returns; topology output must be null for active queries.
        let result = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                null_mut(),
            )
        };
        if result == windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        check_display_result(result as i32)?;
        paths.truncate(path_count as usize);
        modes.truncate(mode_count as usize);
        return Ok((paths, modes));
    }
    Err(ENVIRONMENT_UNAVAILABLE.into())
}

/// Converts a native error into observation failure, never an empty desktop or a cached successful query.
fn check_display_result(result: i32) -> Result<(), String> {
    if result == 0 {
        Ok(())
    } else {
        Err(format!(
            "{ENVIRONMENT_UNAVAILABLE}: {}",
            std::io::Error::from_raw_os_error(result)
        ))
    }
}

/// Reads a path's validated source union and its target identity; absent names are explicitly unknown, not substituted.
fn path_display(
    path: &DISPLAYCONFIG_PATH_INFO,
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> Result<crate::macro_format::Display, String> {
    // SAFETY: queries omit QDC_VIRTUAL_MODE_AWARE, so modeInfoIdx is the active union member.
    let index = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
    let mode = modes.get(index).ok_or(ENVIRONMENT_UNAVAILABLE)?;
    if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE || mode.id != path.sourceInfo.id {
        return Err(ENVIRONMENT_UNAVAILABLE.into());
    }
    // SAFETY: infoType is checked above and the union comes from this query's initialized mode buffer.
    let source = unsafe { mode.Anonymous.sourceMode };
    Ok(crate::macro_format::Display {
        identity: target_identity(path),
        x: source.position.x,
        y: source.position.y,
        width: source.width,
        height: source.height,
        scale_factor: source_scale(&source)?,
        extra: Default::default(),
    })
}

/// Measures effective DPI at this exact source surface; a failed per-display read stays unknown (zero), never a guessed scale.
fn source_scale(source: &DISPLAYCONFIG_SOURCE_MODE) -> Result<f64, String> {
    let bounds = RECT {
        left: source.position.x,
        top: source.position.y,
        right: source
            .position
            .x
            .checked_add_unsigned(source.width)
            .ok_or(ENVIRONMENT_UNAVAILABLE)?,
        bottom: source
            .position
            .y
            .checked_add_unsigned(source.height)
            .ok_or(ENVIRONMENT_UNAVAILABLE)?,
    };
    // SAFETY: initialized physical RECT is borrowed only during the lookup; null fallback forbids another monitor substitution.
    let monitor = unsafe {
        MonitorFromRect(
            &bounds,
            windows_sys::Win32::Graphics::Gdi::MONITOR_DEFAULTTONULL,
        )
    };
    if monitor.is_null() {
        return Ok(0.0);
    }
    let (mut dpi_x, mut dpi_y) = (0, 0);
    // SAFETY: the OS-owned monitor is used synchronously and both DPI pointers address initialized locals.
    let result = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    if result < 0 {
        return Ok(0.0);
    }
    Ok(f64::from(dpi_x) / f64::from(BASE_DPI))
}

/// Builds exactly the identity tested by the disposable diagnostic; friendly names and connector numbering are excluded.
fn target_identity(path: &DISPLAYCONFIG_PATH_INFO) -> Option<crate::macro_format::DisplayIdentity> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: header is the first field in the initialized repr(C) target request; size describes the complete writable allocation.
    if unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut name).cast()) } != 0 {
        return None;
    }
    let device_path = display_text(&name.monitorDevicePath)?;
    if device_path.is_empty() {
        return None;
    }
    let digest = sha2::Sha256::digest(device_path.to_lowercase().as_bytes());
    let id = format!("{}{:x}", crate::display_binding::ID_PREFIX, digest);
    let friendly = display_text(&name.monitorFriendlyDeviceName)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| UNKNOWN_MONITOR_NAME.into());
    Some(crate::macro_format::DisplayIdentity {
        id,
        name: friendly,
        orientation: path.targetInfo.rotation as u32,
        extra: Default::default(),
    })
}

/// Decodes a bounded UTF-16 device-name buffer without reading beyond its first terminator.
fn display_text(buffer: &[u16]) -> Option<String> {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16(&buffer[..end]).ok()
}

/// Returns the native display invalidation epoch without querying hardware or holding session state.
pub fn display_revision() -> u64 {
    DISPLAY_REVISION.load(Ordering::Acquire)
}

/// Wakes the background status worker after topology/settings changes; this callback work never enumerates hardware.
fn invalidate_displays() {
    let _guard = DISPLAY_WAKE.0.lock();
    DISPLAY_REVISION.fetch_add(1, Ordering::AcqRel);
    DISPLAY_WAKE.1.notify_all();
}

/// Sleeps until a native invalidation or the periodic fallback deadline, with no lost notification at wait entry.
pub fn wait_display_refresh(revision: u64, interval: Duration) {
    if let Ok(guard) = DISPLAY_WAKE.0.lock() {
        let _wait = DISPLAY_WAKE
            .1
            .wait_timeout_while(guard, interval, |_| display_revision() == revision);
    } else {
        std::thread::sleep(interval);
    }
}

/// Snapshots held inputs without injecting anything: modifiers first, then keys, then supported buttons.
pub fn initial_recording_inputs() -> Vec<EventKind> {
    let own_focus = own_window_focused();
    let (x, y) = cursor_position();
    let Ok(mut keys) = OWN_KEY_SEQUENCES.lock() else {
        return Vec::new();
    };
    let mut inputs = keys.initial_snapshot(own_focus, POINT { x, y }, false, key_held);
    drop(keys);
    if let Ok(mut mouse) = OWN_MOUSE_SEQUENCES.lock() {
        inputs.extend(mouse.initial_snapshot(POINT { x, y }, own_point(POINT { x, y }), key_held));
    }
    inputs
}

#[derive(Default)]
/// Tracks each held button's control/external origin independently until its observed release.
struct OwnMouseSequences {
    origins: [Option<bool>; 2],
}
impl OwnMouseSequences {
    /// Converts a native event and excludes control-origin buttons; external drags retain movement and wheel over controls.
    fn capture(&mut self, message: u32, input: &MSLLHOOKSTRUCT, own: bool) -> Option<EventKind> {
        let kind = mouse_kind(message, input)?;
        let excluded = match &kind {
            EventKind::Mouse { button, down, .. } => self.button(*button, *down, own),
            EventKind::Move { .. } | EventKind::Wheel { .. } => {
                own && !self.origins.contains(&Some(false))
            }
            EventKind::Key { .. } => true,
        };
        (!excluded).then_some(kind)
    }

    /// Returns the gesture's exclusion status, preserving the press origin across window crossings and other button changes.
    fn button(&mut self, button: MouseButton, down: bool, own: bool) -> bool {
        let origin = self.origins[button.index()].unwrap_or(own);
        self.origins[button.index()] = if down { Some(origin) } else { None };
        origin
    }

    /// Reconciles physical holds at recording start and returns only external buttons, in deterministic order at the current position.
    fn initial_snapshot(
        &mut self,
        position: POINT,
        own: bool,
        held: impl Fn(u16) -> bool,
    ) -> Vec<EventKind> {
        let mut inputs = Vec::new();
        for (key, button) in SNAPSHOT_BUTTONS {
            let origin = if held(key) {
                Some(self.origins[button.index()].unwrap_or(own))
            } else {
                None
            };
            self.origins[button.index()] = origin;
            if origin == Some(false) {
                inputs.push(EventKind::Mouse {
                    button,
                    down: true,
                    x: position.x,
                    y: position.y,
                });
            }
        }
        inputs
    }
}
#[derive(Default)]
/// Tracks control-origin exclusions and recording-owned initial presses through their actual releases.
struct OwnKeySequences {
    ignored: std::collections::HashSet<u16>,
    recorded: std::collections::HashSet<u16>,
}
impl OwnKeySequences {
    /// Transfers snapshotted key gestures to recording ownership, leaving excluded activation gestures untouched.
    fn initial_snapshot(
        &mut self,
        own_focus: bool,
        position: POINT,
        capture_buttons: bool,
        held: impl Fn(u16) -> bool,
    ) -> Vec<EventKind> {
        let inputs = ordered_initial_inputs(
            own_focus,
            position,
            capture_buttons,
            // Startup may outlive focus: a held activation gesture retains its control origin.
            |key| {
                held(key) && !(SNAPSHOT_CONTROL_KEYS.contains(&key) && self.ignored.contains(&key))
            },
        );
        self.recorded.clear();
        for input in &inputs {
            if let EventKind::Key { vk, down: true, .. } = input {
                self.ignored.remove(vk);
                self.recorded.insert(*vk);
            }
        }
        inputs
    }
    /// Returns whether a complete key gesture belongs to MacroLoom controls, retaining its origin across focus changes.
    fn key(&mut self, key: u16, down: bool, own: bool) -> bool {
        if self.recorded.contains(&key) {
            if !down {
                self.recorded.remove(&key);
            }
            return false;
        }
        if down && own {
            self.ignored.insert(key);
        }
        let excluded = own || self.ignored.contains(&key);
        if !down {
            self.ignored.remove(&key);
        }
        excluded
    }
}
/// Applies the boundary ordering/exclusion policy to a held-state reader; the reader never injects or mutates input.
fn ordered_initial_inputs(
    own_focus: bool,
    position: POINT,
    capture_buttons: bool,
    held: impl Fn(u16) -> bool,
) -> Vec<EventKind> {
    let mut inputs = Vec::new();
    for key in SNAPSHOT_MODIFIERS {
        if held(key) {
            append_initial_key(&mut inputs, key);
        }
    }
    for key in FIRST_CAPTURE_KEY..=LAST_CAPTURE_KEY {
        if initial_key_excluded(key, own_focus) || !held(key) {
            continue;
        }
        append_initial_key(&mut inputs, key);
    }
    if capture_buttons {
        for (key, button) in SNAPSHOT_BUTTONS {
            if held(key) {
                inputs.push(EventKind::Mouse {
                    button,
                    down: true,
                    x: position.x,
                    y: position.y,
                });
            }
        }
    }
    inputs
}
/// Excludes duplicate generic modifiers and complete Record/Stop or focused keyboard activation controls.
fn initial_key_excluded(key: u16, own_focus: bool) -> bool {
    if SNAPSHOT_MODIFIERS.contains(&key) || GENERIC_MODIFIERS.contains(&key) {
        return true;
    }
    if RESERVED_CAPTURE_KEYS.contains(&key) {
        return true;
    }
    if key == PLAY_KEY && consumed_play_key() {
        return true;
    }
    own_focus && SNAPSHOT_CONTROL_KEYS.contains(&key)
}
/// Reports the actual down state without changing the user's keyboard or mouse state.
fn key_held(key: u16) -> bool {
    // SAFETY: this value-only getter accepts a supported virtual key and retains no pointer.
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

/// Refuses playback while any physical key or button remains down, including MacroLoom activation gestures.
/// This is a startup snapshot, not an input lock; later manual input remains enabled and can interfere.
pub fn playback_inputs_released() -> Result<(), String> {
    if (FIRST_PLAYBACK_KEY..=LAST_CAPTURE_KEY).any(key_held) {
        return Err(crate::playback::INPUT_HELD.into());
    }
    Ok(())
}
/// Adds one held native key with scan-code metadata from the foreground application's keyboard layout.
fn append_initial_key(inputs: &mut Vec<EventKind>, vk: u16) {
    // SAFETY: getters use the current foreground thread's OS-owned layout; conversion has no pointer parameters.
    let thread = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), null_mut()) };
    let layout = unsafe { GetKeyboardLayout(thread) };
    let scan = unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC_EX, layout) };
    inputs.push(EventKind::Key {
        vk,
        scan: (scan & LOW_SCAN_MASK) as u16,
        extended: scan & EXTENDED_SCAN_MASK != 0,
        down: true,
    });
}

#[cfg(feature = "native-checks")]
#[path = "session_window_tests.rs"]
mod session_window_tests;

#[cfg(feature = "native-checks")]
/// Runs the isolated session check using genuine OS reservations and hook-dispatch fixtures, with no desktop injection.
pub(crate) fn check_session_controls() {
    session_window_tests::run();
}

/// Enables per-monitor physical-coordinate handling before creating any application windows.
pub fn enable_physical_dpi() {
    // SAFETY: this process-wide Win32 call takes a documented constant, with no borrowed pointers.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[derive(Clone, Copy)]
/// Full native placement, physical visible bounds, and original frame/activation styles retained through compact movement.
pub struct FullWindowPlacement {
    bounds: RECT,
    placement: WINDOWPLACEMENT,
    style: i32,
    extended_style: i32,
}

/// Windows adapter for the owned live Tauri main window; all mutations run on its native event thread.
pub struct DesktopWindow {
    constraints: Box<dyn Fn(bool) -> Result<(), String> + Send + Sync>,
    hwnd: isize,
    last_bounds: Cell<Option<RECT>>,
}

impl DesktopWindow {
    /// Keeps Tauri ownership alongside its HWND; fails before storing an invalid handle.
    pub fn new(window: tauri::WebviewWindow) -> Result<Self, String> {
        let hwnd = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
        Ok(Self {
            hwnd,
            last_bounds: Cell::new(None),
            constraints: Box::new(move |compact| {
                // Captured Tauri ownership keeps the HWND alive and applies only toolkit size constraints.
                if compact {
                    window.set_min_size::<tauri::LogicalSize<f64>>(None)
                } else {
                    window.set_min_size(Some(tauri::LogicalSize::new(
                        FULL_MIN_WIDTH,
                        FULL_MIN_HEIGHT,
                    )))
                }
                .map_err(|error| error.to_string())
            }),
        })
    }

    #[cfg(test)]
    /// Binds a test-owned native frame without Tauri size constraints; the test destroys it only after the adapter drops.
    fn unconstrained(hwnd: isize) -> Self {
        Self {
            hwnd,
            last_bounds: Cell::new(None),
            constraints: Box::new(|_| Ok(())),
        }
    }

    /// Changes the requested native frame/activation style with explicit error handling; the documented index accepts values, not pointers.
    fn style(&self, index: i32, style: i32) -> Result<(), String> {
        // SAFETY: HWND remains owned by the live main window; the documented style indices accept values, not borrowed pointers.
        unsafe {
            SetLastError(0);
        }
        // SAFETY: the same live HWND and documented style index are valid throughout this event-thread operation.
        let previous = unsafe { SetWindowLongW(self.hwnd as HWND, index, style) };
        // SAFETY: thread-local last-error inspection has no pointer or lifetime requirements.
        if previous == 0 && unsafe { GetLastError() } != 0 {
            return Err(WINDOW_STYLE_ERROR.into());
        }
        Ok(())
    }

    /// Moves/sizes the owned frame and changes topmost state without activating or changing owner ordering.
    fn place(&self, bounds: RECT, compact: bool) -> Result<(), String> {
        let order = if compact {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        // SAFETY: live HWND and by-value signed physical coordinates; no borrowed pointers survive this call.
        let moved = unsafe {
            SetWindowPos(
                self.hwnd as HWND,
                order,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            )
        };
        if moved == 0 {
            return Err(WINDOW_MOVE_ERROR.into());
        }
        self.last_bounds.set(Some(bounds));
        Ok(())
    }

    /// Reads physical geometry, retaining the last real frame while minimized instead of persisting Windows' iconic sentinel.
    fn bounds(&self) -> Result<RECT, String> {
        // SAFETY: this adapter retains the owned live main window throughout this synchronous query.
        if unsafe { IsIconic(self.hwnd as HWND) } != 0 {
            return self
                .last_bounds
                .get()
                .ok_or_else(|| WINDOW_BOUNDS_ERROR.into());
        }
        // SAFETY: zero is a valid initialized RECT representation, and the live HWND writes only this local value.
        let mut bounds: RECT = unsafe { std::mem::zeroed() };
        // SAFETY: bounds points to initialized writable storage for this synchronous OS call.
        if unsafe { GetWindowRect(self.hwnd as HWND, &mut bounds) } == 0 {
            return Err(WINDOW_BOUNDS_ERROR.into());
        }
        self.last_bounds.set(Some(bounds));
        Ok(bounds)
    }

    /// Converts measured logical content to a physical decorated frame using the window's current monitor DPI.
    fn content_bounds(
        &self,
        position: Position,
        size: ContentSize,
        style: i32,
    ) -> Result<RECT, String> {
        // SAFETY: live HWND; getters return values and retain no borrowed pointers.
        let dpi = unsafe { GetDpiForWindow(self.hwnd as HWND) }.max(BASE_DPI);
        let scale = f64::from(dpi) / f64::from(BASE_DPI);
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: (size.width * scale).ceil() as i32,
            bottom: (size.height * scale).ceil() as i32,
        };
        // SAFETY: style getter uses the owned live HWND and a documented by-value index.
        let extended = unsafe { GetWindowLongW(self.hwnd as HWND, GWL_EXSTYLE) } as u32;
        // SAFETY: bounds is initialized writable local storage; the style/DPI values belong to this same window.
        if unsafe { AdjustWindowRectExForDpi(&mut bounds, style as u32, 0, extended, dpi) } == 0 {
            return Err(WINDOW_STYLE_ERROR.into());
        }
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let requested = RECT {
            left: position.x,
            top: position.y,
            right: position.x + width,
            bottom: position.y + height,
        };
        clamp_window_bounds(requested)
    }

    /// Applies an owned placement, constraints, frame, and stacking mode without activation; callers roll back partial failure.
    fn apply_placement(&self, saved: &FullWindowPlacement, compact: bool) -> Result<(), String> {
        compact_drag_mode(self.hwnd as HWND, compact)?;
        let mut placement = saved.placement;
        placement.showCmd = SW_SHOWNOACTIVATE as u32;
        // SAFETY: live HWND; captured initialized placement is local and its show command forbids activation.
        if unsafe { SetWindowPlacement(self.hwnd as HWND, &placement) } == 0 {
            return Err(WINDOW_RESTORE_ERROR.into());
        }
        (self.constraints)(compact)?;
        self.style(GWL_STYLE, saved.style)?;
        self.style(GWL_EXSTYLE, saved.extended_style)?;
        self.place(saved.bounds, compact)
    }
}

impl WindowAdapter for DesktopWindow {
    type Saved = FullWindowPlacement;

    /// Saves native restore geometry and full visible bounds before any size/constraint/style mutation.
    fn save(&self) -> Result<Self::Saved, String> {
        let bounds = self.bounds()?;
        // SAFETY: WINDOWPLACEMENT permits zero initialization when its length is filled before calling Win32.
        let mut placement: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        // SAFETY: live HWND; placement points to correctly sized initialized writable local storage.
        if unsafe { GetWindowPlacement(self.hwnd as HWND, &mut placement) } == 0 {
            return Err(WINDOW_PLACEMENT_ERROR.into());
        }
        // SAFETY: documented value getter on the owned main window.
        let style = unsafe { GetWindowLongW(self.hwnd as HWND, GWL_STYLE) };
        // SAFETY: extended style is another by-value getter on the same live window.
        let extended_style = unsafe { GetWindowLongW(self.hwnd as HWND, GWL_EXSTYLE) };
        Ok(FullWindowPlacement {
            bounds,
            placement,
            style,
            extended_style,
        })
    }

    /// Returns the full view's signed physical upper-left position as the initial compact anchor.
    fn saved_position(&self, saved: &Self::Saved) -> Position {
        Position {
            x: saved.bounds.left,
            y: saved.bounds.top,
        }
    }

    /// Reads actual moved compact coordinates rather than reusing the full-window anchor.
    fn position(&self) -> Result<Position, String> {
        let bounds = self.bounds()?;
        Ok(Position {
            x: bounds.left,
            y: bounds.top,
        })
    }

    /// Disables native sizing/maximizing, obtains destination DPI, and fits the entire compact frame on its work area.
    fn enter(&mut self, position: Position, size: ContentSize) -> Result<(), String> {
        (self.constraints)(true)?;
        // SAFETY: live main HWND and by-value documented style index; no pointer is retained.
        let style = unsafe { GetWindowLongW(self.hwnd as HWND, GWL_STYLE) } as u32
            & !(WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MAXIMIZE);
        self.style(GWL_STYLE, style as i32)?;
        // SAFETY: getter reads this owned window's activation policy before preserving its other extended style bits.
        let extended = unsafe { GetWindowLongW(self.hwnd as HWND, GWL_EXSTYLE) } as u32;
        self.style(GWL_EXSTYLE, (extended | WS_EX_NOACTIVATE) as i32)?;
        let current = self.bounds()?;
        self.place(
            RECT {
                left: position.x,
                top: position.y,
                right: position.x + current.right - current.left,
                bottom: position.y + current.bottom - current.top,
            },
            true,
        )?;
        self.place(self.content_bounds(position, size, style as i32)?, true)?;
        compact_drag_mode(self.hwnd as HWND, true)
    }

    /// Restores full placement without activation; partial failure rolls back the prior compact frame and retains restoration data.
    fn restore(&mut self, saved: &Self::Saved) -> Result<(), String> {
        let previous = self.save()?;
        if let Err(error) = self.apply_placement(saved, false) {
            return match self.apply_placement(&previous, true) {
                Ok(()) => Err(error),
                Err(rollback) => Err(format!("{error}; {COMPACT_ROLLBACK_FAILED}: {rollback}")),
            };
        }
        Ok(())
    }

    /// Applies DPI/work-area corrections after compact movement only when the actual frame needs changing.
    fn fit(&mut self, size: ContentSize) -> Result<(), String> {
        if !displayed_window(self.hwnd) {
            return Ok(());
        }
        let current = self.bounds()?;
        let position = Position {
            x: current.left,
            y: current.top,
        };
        // SAFETY: live owned HWND; style getter returns a value and retains no pointer.
        let style = unsafe { GetWindowLongW(self.hwnd as HWND, GWL_STYLE) };
        let fitted = self.content_bounds(position, size, style)?;
        if (current.left, current.top, current.right, current.bottom)
            == (fitted.left, fitted.top, fitted.right, fitted.bottom)
        {
            return Ok(());
        }
        self.place(fitted, true)
    }
}

/// Returns whether an owned frame has a displayed rectangle; occlusion by other windows does not change this policy.
fn displayed_window(hwnd: isize) -> bool {
    // SAFETY: callers retain their live owned window; both Win32 queries accept the handle by value and retain no pointers.
    unsafe { IsWindowVisible(hwnd as HWND) != 0 && IsIconic(hwnd as HWND) == 0 }
}

/// Clamps a decorated physical frame to its nearest monitor work area, failing if its content cannot fit.
fn clamp_window_bounds(bounds: RECT) -> Result<RECT, String> {
    // SAFETY: bounds is initialized and borrowed only synchronously; MONITORINFO allows zero initialization with cbSize set.
    let monitor = unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST) };
    // SAFETY: all-zero MONITORINFO is valid local output storage once cbSize is initialized.
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    // SAFETY: monitor is an OS-owned nearest-monitor handle; info is correctly sized writable local storage.
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return Err(WINDOW_WORK_AREA_ERROR.into());
    }
    let width = bounds.right - bounds.left;
    let height = bounds.bottom - bounds.top;
    if width > info.rcWork.right - info.rcWork.left || height > info.rcWork.bottom - info.rcWork.top
    {
        return Err(WINDOW_CONTENT_ERROR.into());
    }
    let left = bounds
        .left
        .clamp(info.rcWork.left, info.rcWork.right - width);
    let top = bounds
        .top
        .clamp(info.rcWork.top, info.rcWork.bottom - height);
    Ok(RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

/// Converts one Win32 physical rectangle into the platform-independent Configure policy shape.
fn configure_rect(rect: RECT) -> ConfigureRect {
    ConfigureRect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

/// Converts policy geometry back to a by-value Win32 rectangle without DPI reinterpretation.
fn configure_native_rect(rect: ConfigureRect) -> RECT {
    RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

/// Reads one live window's outer physical bounds; missing native information remains an explicit error.
fn configure_bounds(hwnd: isize) -> Result<ConfigureRect, String> {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: caller supplies an application-owned live HWND; rect is writable initialized local output storage.
    if unsafe { GetWindowRect(hwnd as HWND, &mut rect) } == 0 {
        return Err(WINDOW_BOUNDS_ERROR.into());
    }
    Ok(configure_rect(rect))
}

/// Copies the current work/full bounds from an OS-owned monitor; no monitor handles escape this synchronous call.
fn configure_monitor(monitor: HMONITOR) -> Result<ConfigureDisplay, String> {
    // SAFETY: MONITORINFO permits zero initialization after its documented size is supplied.
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    // SAFETY: monitor is supplied by the OS; info points to correctly sized writable local storage.
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return Err(WINDOW_WORK_AREA_ERROR.into());
    }
    const PRIMARY_MONITOR_FLAG: u32 = 1;
    Ok(ConfigureDisplay {
        bounds: configure_rect(info.rcMonitor),
        work: configure_rect(info.rcWork),
        primary: info.dwFlags & PRIMARY_MONITOR_FLAG != 0,
    })
}

/// Collects only readable monitors; a failed monitor does not hide otherwise reachable displays.
unsafe extern "system" fn configure_monitor_callback(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    output: LPARAM,
) -> i32 {
    if let Ok(display) = configure_monitor(monitor) {
        // SAFETY: the synchronous enumerator exclusively borrows this Vec until all callbacks return.
        unsafe { &mut *(output as *mut Vec<ConfigureDisplay>) }.push(display);
    }
    1
}

/// Enumerates displays, using direct nearest/primary queries when enumeration is unavailable or incomplete.
pub(crate) fn configure_displays(owner: isize) -> Result<Vec<ConfigureDisplay>, String> {
    let mut displays: Vec<ConfigureDisplay> = Vec::new();
    // SAFETY: callback uses this uniquely borrowed Vec synchronously and retains no pointer.
    let enumerated = unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(configure_monitor_callback),
            &mut displays as *mut _ as LPARAM,
        )
    };
    if enumerated == 0 || displays.is_empty() {
        for (window, policy) in [
            (owner, MONITOR_DEFAULTTONEAREST),
            (0, MONITOR_DEFAULTTOPRIMARY),
        ] {
            // SAFETY: owner is an application HWND; null/invalid handles yield an OS fallback or a checked metadata error.
            if let Ok(display) =
                configure_monitor(unsafe { MonitorFromWindow(window as HWND, policy) })
            {
                if !displays
                    .iter()
                    .any(|existing| existing.bounds == display.bounds)
                {
                    displays.push(display);
                }
            }
        }
    }
    if displays.is_empty() {
        return Err(WINDOW_WORK_AREA_ERROR.into());
    }
    Ok(displays)
}

/// Resolves a still-current display and its DPI, rejecting stale geometry rather than applying the wrong conversion.
fn configure_display_dpi(display: &ConfigureDisplay) -> Result<u32, String> {
    let bounds = configure_native_rect(display.bounds);
    // SAFETY: initialized bounds are borrowed synchronously; returned monitor remains OS-owned.
    let monitor = unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST) };
    let current = configure_monitor(monitor)?;
    if current.bounds != display.bounds || current.work != display.work {
        return Err(WINDOW_WORK_AREA_ERROR.into());
    }
    let mut x = BASE_DPI;
    let mut y = BASE_DPI;
    // SAFETY: OS-owned monitor; initialized writable DPI outputs are not retained.
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } < 0 || x == 0 {
        return Err(WINDOW_WORK_AREA_ERROR.into());
    }
    Ok(x)
}

/// Converts trusted logical content to a decorated physical size using this editor's styles and the destination's DPI.
fn configure_frame_size(
    editor: isize,
    content: ContentSize,
    dpi: u32,
) -> Result<ConfigureSize, String> {
    let scale = f64::from(dpi) / f64::from(BASE_DPI);
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: (content.width * scale).ceil() as i32,
        bottom: (content.height * scale).ceil() as i32,
    };
    // SAFETY: the editor HWND is live and owned; getters return style values without retaining borrowed memory.
    let style = unsafe { GetWindowLongW(editor as HWND, GWL_STYLE) } as u32;
    let extended = unsafe { GetWindowLongW(editor as HWND, GWL_EXSTYLE) } as u32;
    // SAFETY: frame is initialized local storage; style values and destination DPI describe this decorated editor.
    if unsafe { AdjustWindowRectExForDpi(&mut frame, style, 0, extended, dpi) } == 0 {
        return Err(WINDOW_STYLE_ERROR.into());
    }
    Ok(ConfigureSize {
        width: frame.right - frame.left,
        height: frame.bottom - frame.top,
    })
}

/// Reads the existing editor's logical content size so display recovery preserves resizing and never reloads its form.
fn configure_content_size(editor: isize) -> Result<ContentSize, String> {
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: live owned editor; client is writable initialized output storage.
    if unsafe { GetClientRect(editor as HWND, &mut client) } == 0 {
        return Err(WINDOW_BOUNDS_ERROR.into());
    }
    // SAFETY: the editor remains alive for the synchronous recovery operation.
    let dpi = unsafe { GetDpiForWindow(editor as HWND) };
    if dpi == 0 {
        return Err(WINDOW_BOUNDS_ERROR.into());
    }
    let scale = f64::from(dpi) / f64::from(BASE_DPI);
    Ok(ContentSize {
        width: f64::from(client.right - client.left) / scale,
        height: f64::from(client.bottom - client.top) / scale,
    })
}

/// Native Configure adapter; handles are borrowed only during one event-thread opening/recovery operation.
struct ConfigureDesktop {
    owner: isize,
    editor: isize,
    content: ContentSize,
}

impl PlacementDesktop for ConfigureDesktop {
    /// Reads the main frame at each placement pass; unavailable geometry invokes the policy's primary fallback.
    fn owner(&self) -> Option<ConfigureRect> {
        configure_bounds(self.owner).ok()
    }
    /// Refreshes monitor/work-area information for every placement pass.
    fn displays(&self) -> Result<Vec<ConfigureDisplay>, String> {
        configure_displays(self.owner)
    }
    /// Converts the preferred size and existing minimum at the destination's effective DPI, including decorations.
    fn sizes(&self, display: &ConfigureDisplay) -> Result<(ConfigureSize, ConfigureSize), String> {
        let dpi = configure_display_dpi(display)?;
        let minimum = ContentSize {
            width: crate::configure::MIN_WIDTH,
            height: crate::configure::MIN_HEIGHT,
        };
        Ok((
            configure_frame_size(self.editor, self.content, dpi)?,
            configure_frame_size(self.editor, minimum, dpi)?,
        ))
    }
    /// Applies the frame twice to settle cross-monitor DPI notifications, then verifies actual work-area containment and minimum content.
    fn apply(&self, frame: ConfigureRect, display: &ConfigureDisplay) -> Result<(), String> {
        const DPI_SETTLE_PASSES: usize = 2;
        for _ in 0..DPI_SETTLE_PASSES {
            // SAFETY: live owned editor, signed physical pixels, and explicit flags forbid activation and stacking changes.
            if unsafe {
                SetWindowPos(
                    self.editor as HWND,
                    null_mut(),
                    frame.left,
                    frame.top,
                    frame.right - frame.left,
                    frame.bottom - frame.top,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                )
            } == 0
            {
                return Err(WINDOW_MOVE_ERROR.into());
            }
        }
        configure_display_dpi(display)?;
        let actual = configure_bounds(self.editor)?;
        let content = configure_content_size(self.editor)?;
        if !configure_contains(display.work, actual)
            || content.width < crate::configure::MIN_WIDTH
            || content.height < crate::configure::MIN_HEIGHT
        {
            return Err(configure_placement::PLACEMENT_FAILED.into());
        }
        Ok(())
    }
}

/// Returns whether a valid decorated frame lies wholly inside one usable work area.
fn configure_contains(work: ConfigureRect, frame: ConfigureRect) -> bool {
    frame.valid()
        && frame.left >= work.left
        && frame.top >= work.top
        && frame.right <= work.right
        && frame.bottom <= work.bottom
}

/// Places an owned Configure window before showing it, or recovers the same resized window without activating it.
pub fn place_configure(owner: isize, editor: isize, initial: bool) -> Result<(), String> {
    let content = if initial {
        ContentSize {
            width: crate::configure::WIDTH,
            height: crate::configure::HEIGHT,
        }
    } else {
        configure_content_size(editor)?
    };
    configure_placement::place(&ConfigureDesktop {
        owner,
        editor,
        content,
    })?;
    Ok(())
}

/// Checks actual current editor bounds against current usable areas after a display/work-area/DPI change.
pub fn configure_reachable(owner: isize, editor: isize) -> Result<bool, String> {
    let frame = configure_bounds(editor)?;
    Ok(configure_placement::reachable(
        frame,
        &configure_displays(owner)?,
    ))
}

/// Shows the already-positioned editor without activation, preserving external foreground focus during recovery.
pub fn show_configure(editor: isize) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOMOVE;
    // SAFETY: owned live editor; showing retains its verified geometry and never changes foreground or z-order.
    if unsafe {
        SetWindowPos(
            editor as HWND,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_SHOWWINDOW
                | SWP_NOMOVE
                | SWP_NOSIZE
                | SWP_NOACTIVATE
                | SWP_NOZORDER
                | SWP_NOOWNERZORDER,
        )
    } == 0
    {
        return Err(WINDOW_MOVE_ERROR.into());
    }
    Ok(())
}

/// Reports whether an owned native window currently has foreground focus, without requesting activation.
pub fn configure_has_focus(hwnd: isize) -> bool {
    // SAFETY: by-value comparison with an OS-owned foreground HWND; no pointers are dereferenced.
    unsafe { GetForegroundWindow() == hwnd as HWND }
}

#[cfg(feature = "native-checks")]
/// Creates a disposable native focus stand-in on its event thread; only the integration harness receives its owned handle.
pub(crate) fn create_configure_focus_fixture() -> Result<isize, String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, SetForegroundWindow, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    const CLASS: &str = "STATIC";
    const TITLE: &str = "Configure focus preservation check";
    const ORIGIN: i32 = 100;
    const SIZE: i32 = 200;
    let class: Vec<u16> = CLASS.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: OS-owned STATIC class, initialized terminated strings, no borrowed creation context; handle is owned by this same-thread check.
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            ORIGIN,
            ORIGIN,
            SIZE,
            SIZE,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    if hwnd.is_null() {
        return Err(WINDOW_MOVE_ERROR.into());
    }
    // SAFETY: foreground request targets only the check-owned live disposable HWND.
    unsafe {
        SetForegroundWindow(hwnd);
    }
    Ok(hwnd as isize)
}

#[cfg(feature = "native-checks")]
/// Releases only the disposable focus stand-in on the thread that created it; no production command accepts this handle.
pub(crate) fn destroy_configure_focus_fixture(hwnd: isize) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
    // SAFETY: this feature-only caller owns the HWND and dispatches destruction on its creating event thread.
    if unsafe { DestroyWindow(hwnd as HWND) } == 0 {
        return Err(WINDOW_MOVE_ERROR.into());
    }
    Ok(())
}

#[cfg(feature = "native-checks")]
/// Sends a work-area-change notification only to a disposable integration editor, exercising the actual native observer.
pub(crate) fn notify_configure_check(editor: isize) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };
    const NOTIFICATION_TIMEOUT_MS: u32 = 1000;
    const NOTIFICATION_FAILED: &str = "Could not send Configure check notification";
    let mut result = 0;
    // SAFETY: the explicit harness owns this live editor; WM_SETTINGCHANGE requires synchronous delivery, and null lParam denotes no settings string.
    if unsafe {
        SendMessageTimeoutW(
            editor as HWND,
            WM_SETTINGCHANGE,
            0,
            0,
            SMTO_ABORTIFHUNG,
            NOTIFICATION_TIMEOUT_MS,
            &mut result,
        )
    } == 0
    {
        return Err(NOTIFICATION_FAILED.into());
    }
    Ok(())
}

const CONFIGURE_DISPLAY_SUBCLASS: usize = 47;
const CONFIGURE_DISPLAY_MESSAGE: u32 = WM_APP + 47;
const CONFIGURE_WATCH_FAILED: &str = "Could not observe Configure display changes";

/// Same-thread observer coalesces topology notifications; its native subclass owns one Rc until destruction.
struct ConfigureDisplayObserver {
    notify: Box<dyn Fn()>,
    queued: Cell<bool>,
}

/// Installs display/work-area/DPI observation on a live editor's event thread, retaining only an owned callback.
pub fn watch_configure_displays(editor: isize, notify: impl Fn() + 'static) -> Result<(), String> {
    let observer = Rc::new(ConfigureDisplayObserver {
        notify: Box::new(notify),
        queued: Cell::new(false),
    });
    let owned = Rc::into_raw(observer);
    // SAFETY: live same-thread editor; the static subclass owns this Rc until WM_NCDESTROY.
    if unsafe {
        SetWindowSubclass(
            editor as HWND,
            Some(configure_display_message),
            CONFIGURE_DISPLAY_SUBCLASS,
            owned as usize,
        )
    } == 0
    {
        // SAFETY: installation failed; the native callback never acquired the strong reference.
        drop(unsafe { Rc::from_raw(owned) });
        return Err(CONFIGURE_WATCH_FAILED.into());
    }
    Ok(())
}

/// Forwards native notifications first, then schedules one recovery check after DPI/default processing has settled.
unsafe extern "system" fn configure_display_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PostMessageW, WM_DPICHANGED, WM_SETTINGCHANGE,
    };
    // SAFETY: installed on this owning thread; clone before any native forwarding can reentrantly destroy the editor.
    let observer = unsafe {
        Rc::increment_strong_count(data as *const ConfigureDisplayObserver);
        Rc::from_raw(data as *const ConfigureDisplayObserver)
    };
    if message == CONFIGURE_DISPLAY_MESSAGE {
        observer.queued.set(false);
        (observer.notify)();
        return 0;
    }
    if message == WM_NCDESTROY {
        // SAFETY: remove only this installed same-thread subclass; local Rc keeps callback data alive through return.
        if unsafe {
            RemoveWindowSubclass(
                hwnd,
                Some(configure_display_message),
                CONFIGURE_DISPLAY_SUBCLASS,
            )
        } != 0
        {
            // SAFETY: successful removal releases the subclass's owned reference exactly once.
            drop(unsafe { Rc::from_raw(data as *const ConfigureDisplayObserver) });
        }
    }
    // SAFETY: forwards unchanged by-value arguments through the remaining native subclass chain.
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if matches!(message, WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED)
        && !observer.queued.replace(true)
    {
        // SAFETY: queues a scalar message to this live editor; no borrowed data escapes native dispatch.
        if unsafe { PostMessageW(hwnd, CONFIGURE_DISPLAY_MESSAGE, 0, 0) } == 0 {
            observer.queued.set(false);
            (observer.notify)();
        }
    }
    result
}

/// Owns native registration requests on the same message thread that installed the hooks.
struct ReservationJob {
    start_keys: bool,
    stop: bool,
    shutdown: bool,
    reply: mpsc::SyncSender<Result<Availability, String>>,
}
/// Actual thread-owned reservations plus the last explicit Stop availability check.
struct HookRuntime {
    record: bool,
    play: bool,
    stop: bool,
    stop_available: bool,
    hooks_ready: bool,
}
impl HookRuntime {
    /// Reacquires Stop independently of failed Record release; publishes actual ownership for native control dispatch.
    fn recover_stop(&mut self) -> Result<bool, String> {
        self.stop = update_registration(self.stop, STOP_ID, STOP_KEY, true)?;
        self.stop_available = self.stop;
        *RESERVED.lock().map_err(|_| HOOK_FAILED)? = Availability {
            record: self.record,
            play: self.play,
            stop: self.stop,
        };
        Ok(self.stop)
    }
    /// Reconciles physical reservations; errors retain actual ownership rather than pretending unregistration succeeded.
    fn apply(&mut self, start_keys: bool, stop: bool) -> Result<Availability, String> {
        if !self.hooks_ready && (start_keys || stop) {
            return Err(HOOK_FAILED.into());
        }
        let result = self.apply_keys(start_keys, stop);
        *RESERVED.lock().map_err(|_| HOOK_FAILED)? = Availability {
            record: self.record,
            play: self.play,
            stop: self.stop,
        };
        result?;
        Ok(Availability {
            record: self.record,
            play: self.play,
            stop: self.stop_available,
        })
    }
    /// Updates individual physical reservations; the caller publishes actual ownership even after partial failure.
    fn apply_keys(&mut self, start_keys: bool, stop: bool) -> Result<(), String> {
        self.record = update_registration(self.record, RECORD_ID, RECORD_KEY, start_keys)?;
        self.play = update_registration(self.play, PLAY_ID, PLAY_KEY, start_keys)?;
        self.stop = update_registration(self.stop, STOP_ID, STOP_KEY, stop)?;
        if stop {
            self.stop_available = self.stop;
        }
        Ok(())
    }
}
/// Registers/unregisters one OS key on the hook thread, retaining current ownership on failure.
fn update_registration(current: bool, id: i32, key: u16, wanted: bool) -> Result<bool, String> {
    if current == wanted {
        return Ok(current);
    }
    if wanted {
        // SAFETY: thread-owned hotkey identifiers and by-value virtual key/modifier constants; no pointers are retained.
        return Ok(unsafe { RegisterHotKey(null_mut(), id, MOD_NOREPEAT, u32::from(key)) } != 0);
    }
    // SAFETY: this thread owns this successfully registered identifier and uses a null HWND for thread registration.
    if unsafe { UnregisterHotKey(null_mut(), id) } == 0 {
        return Err(UNREGISTER_FAILED.into());
    }
    Ok(false)
}
/// Updates native reservations and waits for acknowledgement only from a worker, never a hook/UI callback.
pub fn configure_shortcuts(start_keys: bool, stop: bool) -> Result<Availability, String> {
    if !hooks_running() && !start_keys && !stop {
        return Ok(Availability::default());
    }
    let jobs = HOOK_JOBS.get().ok_or(HOOK_FAILED)?;
    let (reply, receive) = mpsc::sync_channel(1);
    jobs.send(ReservationJob {
        start_keys,
        stop,
        shutdown: false,
        reply,
    })
    .map_err(|_| HOOK_FAILED)?;
    wake_hook(RESERVATION_MESSAGE)?;
    receive
        .recv_timeout(HOOK_TIMEOUT)
        .map_err(|_| HOOK_FAILED)?
}
/// Thread-owned installed handles; successful partial teardown clears only the released handle for safe retry.
struct HookHandles {
    keyboard: HHOOK,
    mouse: HHOOK,
}
impl HookHandles {
    /// Releases live installed hooks without losing ownership of any rejected native release.
    fn release(&mut self) -> Result<(), String> {
        // Keep the keyboard hook available for F8 if either native release is rejected.
        release_hook(&mut self.mouse)?;
        release_hook(&mut self.keyboard)
    }
}
/// Unhooks one valid thread-owned handle and clears it only after the synchronous OS acknowledgement.
fn release_hook(handle: &mut HHOOK) -> Result<(), String> {
    if handle.is_null() {
        return Ok(());
    }
    // SAFETY: this is the live handle returned by this thread's installation; it is retained unchanged on failure.
    if unsafe { UnhookWindowsHookEx(*handle) } == 0 {
        return Err(UNHOOK_FAILED.into());
    }
    *handle = null_mut();
    Ok(())
}
/// Acknowledges complete reservation/hook teardown on its owning thread; only workers may wait here.
/// Timeout or release failure retains the running owner and is never treated as safe exit.
pub fn shutdown_hooks_checked() -> Result<(), String> {
    if !hooks_running() {
        return Ok(());
    }
    let (reply, receive) = mpsc::sync_channel(1);
    HOOK_JOBS
        .get()
        .ok_or(SHUTDOWN_UNAVAILABLE)?
        .send(ReservationJob {
            start_keys: false,
            stop: false,
            shutdown: true,
            reply,
        })
        .map_err(|_| SHUTDOWN_UNAVAILABLE)?;
    wake_hook(RESERVATION_MESSAGE).map_err(|_| SHUTDOWN_UNAVAILABLE)?;
    receive
        .recv_timeout(HOOK_TIMEOUT)
        .map_err(|_| SHUTDOWN_UNAVAILABLE)??;
    Ok(())
}
/// Reports whether this application owns a session hook service, including an already acknowledged shutdown.
pub fn has_session_hooks() -> bool {
    ENGINE.get().is_some()
}
/// Posts a by-value thread message to the live hook thread; no borrowed data crosses threads.
fn wake_hook(message: u32) -> Result<(), String> {
    let thread = HOOK_THREAD.load(Ordering::Acquire);
    // SAFETY: the thread created its message queue before publishing its ID; the message contains no borrowed pointers.
    if unsafe { PostThreadMessageW(thread, message, 0, 0) } == 0 {
        return Err(HOOK_FAILED.into());
    }
    Ok(())
}
/// Installs capture callbacks and starts a backend control worker; failures remain distinct from shortcut conflicts.
pub fn start_hooks(session: Arc<Session>, hwnd: isize) -> Result<(), String> {
    ENGINE.set(session.clone()).map_err(|_| HOOK_FAILED)?;
    MAIN_HWND.store(hwnd, Ordering::Release);
    let (jobs, receive_jobs) = mpsc::channel();
    HOOK_JOBS.set(jobs).map_err(|_| HOOK_FAILED)?;
    let (controls, receive_controls) = mpsc::channel();
    CONTROL_JOBS.set(controls).map_err(|_| HOOK_FAILED)?;
    let (ready, startup) = mpsc::sync_channel(1);
    std::thread::spawn(move || hook_loop(receive_jobs, ready));
    startup
        .recv_timeout(HOOK_TIMEOUT)
        .map_err(|_| HOOK_FAILED)??;
    std::thread::spawn(move || control_loop(session, receive_controls));
    Ok(())
}
/// Processes direct backend controls sequentially, reporting errors even when the frontend is disconnected.
fn control_loop(session: Arc<Session>, controls: mpsc::Receiver<QueuedControl>) {
    while let Ok(control) = controls.recv() {
        let result = control.execute(&session);
        if let Err(error) = result {
            if error != crate::session::ACTIVE_SESSION {
                session.report(error);
            }
        }
    }
}
/// Pumps hooks and reservation jobs; every installed hook and actual registration is released before thread exit.
fn hook_loop(jobs: mpsc::Receiver<ReservationJob>, ready: mpsc::SyncSender<Result<(), String>>) {
    // SAFETY: initialized MSG is synchronous output storage; peeking creates this thread's queue before its ID is shared.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
    }
    HOOK_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    // SAFETY: static callbacks remain live until these hooks are uninstalled; global Session ownership outlives the loop.
    let keyboard = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), null_mut(), 0) };
    // SAFETY: the same static-lifetime callback and process-local thread hook contract applies to mouse input.
    let mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), null_mut(), 0) };
    let mut handles = HookHandles { keyboard, mouse };
    if let Err(error) = seed_control_sequences() {
        let _ = handles.release();
        HOOK_THREAD.store(0, Ordering::Release);
        let _ = ready.send(Err(error));
        return;
    }
    let mut runtime = HookRuntime {
        record: false,
        play: false,
        stop: false,
        stop_available: false,
        hooks_ready: !keyboard.is_null() && !mouse.is_null(),
    };
    if runtime.hooks_ready {
        let _ = runtime.apply(false, true);
        let _ = runtime.apply(false, false);
    }
    let _ = ready.send(Ok(()));
    // SAFETY: message is initialized writable storage and each successful call returns a valid thread/window message.
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
        if pump_hook_message(&message, &jobs, &mut runtime, &mut handles) {
            return;
        }
    }
    let _ = runtime.apply(false, false);
    let _ = handles.release();
    HOOK_THREAD.store(0, Ordering::Release);
}
/// Seeds already-held controls after hook installation but before reservation and pumping; poison fails startup without claiming keys.
fn seed_control_sequences() -> Result<(), String> {
    *SEQUENCES.lock().map_err(|_| HOOK_FAILED)? = KeySequences::with_held(key_held);
    Ok(())
}
/// Applies reservation jobs without callback work; reserved keyboard callbacks already queue control actions directly.
fn pump_hook_message(
    message: &MSG,
    jobs: &mpsc::Receiver<ReservationJob>,
    runtime: &mut HookRuntime,
    handles: &mut HookHandles,
) -> bool {
    if message.message == CONTROL_MESSAGE {
        dispatch_controls();
        return false;
    }
    if message.message == RESERVATION_MESSAGE {
        while let Ok(job) = jobs.try_recv() {
            let result = runtime
                .apply(job.start_keys, job.stop)
                .and_then(|availability| {
                    if job.shutdown {
                        handles.release()?;
                        runtime.hooks_ready = false;
                        HOOK_THREAD.store(0, Ordering::Release);
                    }
                    Ok(availability)
                });
            let result = match result {
                Err(error) if job.shutdown => Err(shutdown_recovery(runtime, error)),
                result => result,
            };
            let stopped = job.shutdown && result.is_ok();
            let _ = job.reply.send(result);
            if stopped {
                return true;
            }
        }
    } else if message.message != WM_HOTKEY {
        // SAFETY: caller supplied an initialized message returned by GetMessageW; dispatch retains no local pointer.
        unsafe {
            TranslateMessage(message);
            DispatchMessageW(message);
        }
    }
    false
}
/// Makes every shutdown failure actionable, naming F8 only when actual reservation recovery succeeded.
fn shutdown_recovery(runtime: &mut HookRuntime, error: String) -> String {
    let guidance = match runtime.recover_stop() {
        Ok(true) => SHUTDOWN_STOP_READY,
        _ => SHUTDOWN_STOP_UNAVAILABLE,
    };
    format!("{error} {guidance}")
}
/// Queues a control without waiting for a frontend callback; Stop freezes/cancels input before worker delivery.
fn queue_control(control: ControlJob) {
    let Some(session) = ENGINE.get() else {
        return;
    };
    match control.receive(session) {
        Ok(Some(job)) => {
            if let Err(error) = defer_control(job) {
                let _ = session.signal_stop(false);
                session.report(error);
            }
        }
        Ok(None) => {}
        Err(error) => session.report(error),
    }
}
/// Defers native controls in arrival order until the callback returns, so physical F10 is up before Play preflight.
fn defer_control(job: QueuedControl) -> Result<(), String> {
    PENDING_CONTROLS
        .lock()
        .map_err(|_| HOOK_FAILED)?
        .push_back(job);
    wake_hook(CONTROL_MESSAGE)
}
/// Forwards captured controls FIFO after Windows returns from callbacks; later F9 cannot overtake a released F10.
fn dispatch_controls() {
    let Ok(mut jobs) = PENDING_CONTROLS.lock() else {
        return;
    };
    while let Some(job) = jobs.pop_front() {
        let delivered = CONTROL_JOBS
            .get()
            .is_some_and(|sender| sender.send(job).is_ok());
        if !delivered {
            if let Some(session) = ENGINE.get() {
                let _ = session.signal_stop(false);
            }
        }
    }
}
/// Reads consumed F10 ownership for initial recording capture; passed/unreserved F10 remains ordinary input.
fn consumed_play_key() -> bool {
    SEQUENCES
        .lock()
        .map_or(true, |sequences| sequences.play_consumed())
}
/// Requests worker-owned cleanup following a native close request.
pub fn queue_stop() {
    if let Some(session) = ENGINE.get() {
        match session.close_cleanup() {
            Ok(request) => {
                if let Some(sender) = CONTROL_JOBS.get() {
                    let _ = sender.send(QueuedControl::Cleanup(request));
                }
            }
            Err(error) => session.report(error),
        }
    }
}
/// Stops native hook pumping when the owned main window is destroyed.
pub fn shutdown_hooks() {
    let _ = wake_hook(WM_QUIT);
}
/// Returns whether the hook message thread remains live, for bounded progress-worker teardown.
pub fn hooks_running() -> bool {
    HOOK_THREAD.load(Ordering::Acquire) != 0
}
/// Checks external target focus; process-owned control windows are never captured.
fn own_window_focused() -> bool {
    // SAFETY: foreground HWND is OS-owned; process output points to initialized local storage for the synchronous getter.
    let foreground = unsafe { GetForegroundWindow() };
    let mut process = 0;
    if !foreground.is_null() {
        unsafe {
            GetWindowThreadProcessId(foreground, &mut process);
        }
    }
    // SAFETY: this by-value process identifier getter has no pointer or lifetime requirements.
    process == unsafe { GetCurrentProcessId() }
}

#[cfg(feature = "native-checks")]
static CHECK_KEY_DELIVERY: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "native-checks")]
static CHECK_EXPECTED_KEY: AtomicU32 = AtomicU32::new(RECORD_KEY as u32);
#[cfg(feature = "native-checks")]
const CHECK_KEY_DOWN: u32 = 1;
#[cfg(feature = "native-checks")]
const CHECK_KEY_UP: u32 = 2;
#[cfg(feature = "native-checks")]
const CHECK_KEY_COMPLETE: u32 = CHECK_KEY_UP;
#[cfg(feature = "native-checks")]
const CHECK_KEY_POLL: Duration = Duration::from_millis(10);
#[cfg(feature = "native-checks")]
const KEY_FOCUS_REQUIRED: &str =
    "The isolated check must own foreground focus before sending control releases";
#[cfg(feature = "native-checks")]
const KEY_FOCUS_LOST: &str = "The isolated check lost foreground focus during shortcut delivery";
#[cfg(feature = "native-checks")]
const KEY_DELIVERY_FAILED: &str = "Control hook delivery missing";
#[cfg(feature = "native-checks")]
const CHECK_STOP_NOT_CONSUMED: &str = "Native F8 check was not consumed";

#[cfg(feature = "native-checks")]
/// Owns one isolated observation thread; dropping it stops the pump and releases its test hook before returning.
struct DeliveryObserver {
    thread: u32,
    worker: Option<std::thread::JoinHandle<()>>,
}
#[cfg(feature = "native-checks")]
impl DeliveryObserver {
    /// Starts a genuine low-level observer with a message pump, publishing its thread only after successful installation.
    fn start() -> Result<Self, String> {
        let (ready, receive) = mpsc::sync_channel(1);
        let worker = std::thread::spawn(move || delivery_observer_loop(ready));
        let thread = receive
            .recv_timeout(HOOK_TIMEOUT)
            .map_err(|error| error.to_string())??;
        Ok(Self {
            thread,
            worker: Some(worker),
        })
    }
}
#[cfg(feature = "native-checks")]
impl Drop for DeliveryObserver {
    /// Requests shutdown of only this test-owned pump; joining ensures the static callback is uninstalled before later checks.
    fn drop(&mut self) {
        // SAFETY: startup publishes this thread only after creating its queue; WM_QUIT carries no pointers.
        unsafe {
            PostThreadMessageW(self.thread, WM_QUIT, 0, 0);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
#[cfg(feature = "native-checks")]
/// Observes OS-delivered tagged control down/up without consuming them; negative codes and unrelated input chain normally.
unsafe extern "system" fn delivery_observer(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: Windows provides live callback storage for a nonnegative code; nothing is retained beyond this call.
        let input = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        if input.dwExtraInfo == EXTRA_INFO
            && input.vkCode == CHECK_EXPECTED_KEY.load(Ordering::Acquire)
        {
            let bit = match message as u32 {
                WM_KEYDOWN => CHECK_KEY_DOWN,
                WM_KEYUP => CHECK_KEY_UP,
                _ => 0,
            };
            CHECK_KEY_DELIVERY.fetch_or(bit, Ordering::Release);
        }
    }
    // SAFETY: the original live hook arguments are forwarded without retaining the callback pointer.
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}
#[cfg(feature = "native-checks")]
/// Installs and pumps the test observer on its own thread; every successful installation is unhooked before thread exit.
fn delivery_observer_loop(ready: mpsc::SyncSender<Result<u32, String>>) {
    // SAFETY: zeroed MSG is writable output storage; peeking creates this thread's message queue before it is published.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
    }
    // SAFETY: the callback is static and the hook is uninstalled on this thread before it exits.
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(delivery_observer), null_mut(), 0) };
    if hook.is_null() {
        let _ = ready.send(Err(HOOK_FAILED.into()));
        return;
    }
    // SAFETY: this getter has no borrowed pointers and identifies the thread owning the hook and initialized queue.
    if ready.send(Ok(unsafe { GetCurrentThreadId() })).is_err() {
        // SAFETY: startup was abandoned; this thread still owns the live hook and releases it before returning.
        unsafe {
            UnhookWindowsHookEx(hook);
        }
        return;
    }
    // SAFETY: message remains initialized synchronous output storage throughout this test-owned message pump.
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {}
    // SAFETY: this thread still owns the valid hook returned above, after its message loop has stopped dispatching.
    unsafe {
        UnhookWindowsHookEx(hook);
    }
}
#[cfg(feature = "native-checks")]
/// Checks actual Windows-to-hook delivery while a test app window is focused, rather than directly calling our handler.
/// Sends only tagged F9/F10 releases, avoiding injected holds even if dispatch fails; requires an interactive quiet desktop.
pub(crate) fn check_focused_key_delivery() -> Result<(), String> {
    if !own_window_focused() {
        return Err(KEY_FOCUS_REQUIRED.into());
    }
    for key in [RECORD_KEY, PLAY_KEY] {
        check_key_delivery(key)?;
    }
    if !own_window_focused() {
        return Err(KEY_FOCUS_LOST.into());
    }
    Ok(())
}
#[cfg(feature = "native-checks")]
/// Requires one tagged release to traverse the real Windows hook chain; this probe never activates controls or records input.
fn check_key_delivery(key: u16) -> Result<(), String> {
    CHECK_EXPECTED_KEY.store(u32::from(key), Ordering::Release);
    let _observer = DeliveryObserver::start()?;
    CHECK_KEY_DELIVERY.store(0, Ordering::Release);
    send(&[keyboard(key, 0, false, false)])?;
    let deadline = std::time::Instant::now() + HOOK_TIMEOUT;
    while CHECK_KEY_DELIVERY.load(Ordering::Acquire) != CHECK_KEY_COMPLETE {
        if std::time::Instant::now() >= deadline {
            return Err(format!("{KEY_DELIVERY_FAILED}: key={key}, observed mask={}, expected mask={CHECK_KEY_COMPLETE}", CHECK_KEY_DELIVERY.load(Ordering::Acquire)));
        }
        std::thread::sleep(CHECK_KEY_POLL);
    }
    Ok(())
}
#[cfg(feature = "native-checks")]
const EXTERNAL_TITLE_ENV: &str = "MACROLOOM_DELIVERY_TITLE";
#[cfg(feature = "native-checks")]
const EXTERNAL_PROCESS: &str = "powershell.exe";
#[cfg(feature = "native-checks")]
const EXTERNAL_TITLE_PREFIX: &str = "MacroLoom delivery check";
#[cfg(feature = "native-checks")]
const EXTERNAL_FOCUS_FAILED: &str = "Could not focus the external test window";
#[cfg(feature = "native-checks")]
const EXTERNAL_EARLY_EXIT: &str = "External test window exited before readiness";
#[cfg(feature = "native-checks")]
const EXTERNAL_NOT_READY: &str = "External test window did not become ready";
#[cfg(feature = "native-checks")]
const EXTERNAL_NOT_FOCUSED: &str = "External target did not acquire focus";
#[cfg(feature = "native-checks")]
const EXTERNAL_FOCUS_LOST: &str = "MacroLoom changed external target focus";
#[cfg(feature = "native-checks")]
const EXTERNAL_WINDOW_SCRIPT: &str = "Add-Type -AssemblyName System.Windows.Forms; $deliveryForm = New-Object System.Windows.Forms.Form; $deliveryForm.Text = $env:MACROLOOM_DELIVERY_TITLE; [void]$deliveryForm.ShowDialog()";
#[cfg(feature = "native-checks")]
const EXTERNAL_ARGUMENTS: [&str; 6] = [
    "-NoProfile",
    "-STA",
    "-WindowStyle",
    "Hidden",
    "-Command",
    EXTERNAL_WINDOW_SCRIPT,
];
#[cfg(feature = "native-checks")]
/// Owns only the newly spawned empty external test process; no existing user application is reused or closed.
struct ExternalDeliveryTarget(std::process::Child);
#[cfg(feature = "native-checks")]
impl Drop for ExternalDeliveryTarget {
    /// Terminates and waits for only this test-owned process, including on probe/activation failure.
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[cfg(feature = "native-checks")]
/// Opens an empty external WinForms window with a hidden PowerShell host; returns only its verified process-owned HWND.
fn external_delivery_target() -> Result<(ExternalDeliveryTarget, HWND), String> {
    use std::os::windows::process::CommandExt;
    let title = format!("{EXTERNAL_TITLE_PREFIX} {}", uuid::Uuid::new_v4());
    let child = std::process::Command::new(EXTERNAL_PROCESS)
        .args(EXTERNAL_ARGUMENTS)
        .env(EXTERNAL_TITLE_ENV, &title)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut target = ExternalDeliveryTarget(child);
    let hwnd = wait_external_window(&mut target, &title)?;
    // SAFETY: the HWND was verified against the still-owned child's process; it is used synchronously before target is dropped.
    if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd) } == 0 {
        return Err(EXTERNAL_FOCUS_FAILED.into());
    }
    Ok((target, hwnd))
}

#[cfg(feature = "native-checks")]
/// Retains a blank external process while native playback checks send bounded harmless input to its client area.
pub(crate) struct PlaybackCheckTarget {
    _process: ExternalDeliveryTarget,
    hwnd: isize,
}
#[cfg(feature = "native-checks")]
impl PlaybackCheckTarget {
    /// Opens only an owned empty target, rejecting physical holds before any check input can be injected.
    pub(crate) fn new() -> Result<Self, String> {
        playback_inputs_released()?;
        let (process, hwnd) = external_delivery_target()?;
        position_playback_target(hwnd)?;
        Ok(Self {
            _process: process,
            hwnd: hwnd as isize,
        })
    }
    /// Focuses the disposable target before a sample; product transitions must retain this foreground.
    pub(crate) fn focus(&self) -> Result<(), String> {
        // SAFETY: the child process retains this verified live target handle throughout the check.
        if unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(self.hwnd as HWND)
        } == 0
        {
            return Err(EXTERNAL_FOCUS_FAILED.into());
        }
        self.require_focus()
    }
    /// Verifies external focus without attempting to repair a product focus regression.
    pub(crate) fn require_focus(&self) -> Result<(), String> {
        // SAFETY: read-only foreground observation retains no pointers or borrowed handles.
        if unsafe { GetForegroundWindow() } as isize == self.hwnd {
            Ok(())
        } else {
            Err(EXTERNAL_FOCUS_LOST.into())
        }
    }
    /// Returns the blank target's physical client center, away from title-bar controls.
    pub(crate) fn point(&self) -> Result<(i32, i32), String> {
        const HALF: i32 = 2;
        let mut rect = RECT::default();
        // SAFETY: this owned child remains live; initialized local outputs are borrowed only for these calls.
        if unsafe { GetClientRect(self.hwnd as HWND, &mut rect) } == 0 {
            return Err(WINDOW_BOUNDS_ERROR.into());
        }
        let mut point = POINT {
            x: rect.right / HALF,
            y: rect.bottom / HALF,
        };
        if unsafe { ClientToScreen(self.hwnd as HWND, &mut point) } == 0 {
            return Err(WINDOW_BOUNDS_ERROR.into());
        }
        Ok((point.x, point.y))
    }
}

#[cfg(feature = "native-checks")]
/// Places only the blank owned target in its monitor's lower-right work area, away from the check's compact toolbar.
fn position_playback_target(hwnd: HWND) -> Result<(), String> {
    let bounds = configure_bounds(hwnd as isize)?;
    // SAFETY: the fixture process owns hwnd; the OS retains its monitor for this synchronous query.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let display = configure_monitor(monitor)?;
    // SAFETY: only this test-owned child is moved; NOACTIVATE preserves its already established focus.
    if unsafe {
        SetWindowPos(
            hwnd,
            HWND_NOTOPMOST,
            display.work.right - (bounds.right - bounds.left),
            display.work.bottom - (bounds.bottom - bounds.top),
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        )
    } == 0
    {
        return Err(WINDOW_MOVE_ERROR.into());
    }
    Ok(())
}

#[cfg(feature = "native-checks")]
/// Drives a fresh non-injected F8 callback through the production handler and queued cleanup, without injecting a desktop control key.
pub(crate) fn check_physical_stop() -> Result<std::time::Instant, String> {
    let input = KBDLLHOOKSTRUCT {
        vkCode: u32::from(STOP_KEY),
        ..Default::default()
    };
    let start = std::time::Instant::now();
    if !handle_keyboard(&input, WM_KEYDOWN as usize) || !handle_keyboard(&input, WM_KEYUP as usize)
    {
        return Err(CHECK_STOP_NOT_CONSUMED.into());
    }
    Ok(start)
}

#[cfg(feature = "native-checks")]
/// Observes fixture-owned native holds; the caller rejects physical input before starting each sample.
pub(crate) fn check_input_held(key: u16) -> bool {
    key_held(key)
}
#[cfg(feature = "native-checks")]
/// Waits boundedly for the unique child window and verifies its process identity before returning its OS-owned handle.
fn wait_external_window(target: &mut ExternalDeliveryTarget, title: &str) -> Result<HWND, String> {
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let deadline = std::time::Instant::now() + HOOK_TIMEOUT;
    while std::time::Instant::now() < deadline {
        if target
            .0
            .try_wait()
            .map_err(|error| error.to_string())?
            .is_some()
        {
            return Err(EXTERNAL_EARLY_EXIT.into());
        }
        // SAFETY: the title is NUL-terminated UTF-16 borrowed only by this synchronous lookup; process output is initialized.
        let hwnd = unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(null_mut(), title.as_ptr())
        };
        let mut process = 0;
        if !hwnd.is_null() {
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut process);
            }
        }
        if process == target.0.id() {
            return Ok(hwnd);
        }
        std::thread::sleep(CHECK_KEY_POLL);
    }
    Err(EXTERNAL_NOT_READY.into())
}
#[cfg(feature = "native-checks")]
/// Probes real OS key delivery and runs native controls with an isolated external application focused, retaining that focus.
fn check_external_delivery(operation: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let (_target, hwnd) = external_delivery_target()?;
    // SAFETY: target retains the child window for this entire probe; this getter retains no borrowed handle.
    if unsafe { GetForegroundWindow() } != hwnd {
        return Err(EXTERNAL_NOT_FOCUSED.into());
    }
    for key in [RECORD_KEY, PLAY_KEY] {
        check_key_delivery(key)?;
    }
    operation()?;
    // SAFETY: the same live child owns hwnd until _target is dropped after this invariant check.
    if unsafe { GetForegroundWindow() } != hwnd {
        return Err(EXTERNAL_FOCUS_LOST.into());
    }
    Ok(())
}
/// Returns whether a physical position is inside the current actual main-window frame.
fn own_point(point: POINT) -> bool {
    point_in_window(MAIN_HWND.load(Ordering::Acquire), point).unwrap_or(true)
}
/// Reads actual physical native bounds, propagating failure instead of assuming hidden library geometry.
fn point_in_window(hwnd: isize, point: POINT) -> Result<bool, String> {
    // SAFETY: zero RECT is valid initialized output storage; the HWND is retained by the owned live Tauri window.
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetWindowRect(hwnd as HWND, &mut rect) } == 0 {
        return Err(WINDOW_BOUNDS_ERROR.into());
    }
    if !displayed_window(hwnd) {
        return Ok(false);
    }
    Ok(
        point.x >= rect.left
            && point.x < rect.right
            && point.y >= rect.top
            && point.y < rect.bottom,
    )
}
/// Consumes physical reserved key sequences including repeats and trailing releases after reservation changes.
fn control_key(input: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    if input.flags & LLKHF_INJECTED != 0 {
        return false;
    }
    let Ok(reserved) = RESERVED.lock() else {
        return false;
    };
    let Ok(mut sequences) = SEQUENCES.lock() else {
        return false;
    };
    let modified = input.vkCode as u16 == PLAY_KEY && SNAPSHOT_MODIFIERS.into_iter().any(key_held);
    let fresh_stop = sequences.fresh_stop(input.vkCode as u16, down);
    let (consumed, control) =
        sequences.physical_key(input.vkCode as u16, down, modified, *reserved);
    drop(sequences);
    drop(reserved);
    observe_unreserved_stop(fresh_stop, consumed);
    if let Some(control) = control {
        queue_control(match control {
            Control::Record => ControlJob::Record,
            Control::PlayPress => ControlJob::PlayPress,
            Control::PlayRelease => ControlJob::PlayRelease,
            Control::Stop => ControlJob::Stop,
        });
    }
    consumed
}
/// A fresh unreserved F8 invalidates queued starts or unfinished F10 before its worker arms Stop; the whole gesture still passes.
fn observe_unreserved_stop(fresh_stop: bool, consumed: bool) {
    if !consumed && fresh_stop {
        if let Some(session) = ENGINE.get() {
            if session.pending_start().unwrap_or(false) {
                queue_control(ControlJob::Stop);
            }
        }
    }
}
/// Copies valid native key data into capture, or consumes reserved controls; negative hook codes always chain.
unsafe extern "system" fn keyboard_hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: a nonnegative hook code supplies a KBDLLHOOKSTRUCT valid for this callback; no pointer is retained.
        let input = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        if handle_keyboard(input, message) {
            return 1;
        }
    }
    // SAFETY: chaining passes Windows' original hook arguments without retaining their pointers.
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}
/// Handles a valid down/up message; unrelated messages and injected MacroLoom input are ignored.
fn handle_keyboard(input: &KBDLLHOOKSTRUCT, message: WPARAM) -> bool {
    let down = message == WM_KEYDOWN as usize || message == WM_SYSKEYDOWN as usize;
    let up = message == WM_KEYUP as usize || message == WM_SYSKEYUP as usize;
    if !down && !up {
        return false;
    }
    if control_key(input, down) {
        return true;
    }
    if RESERVED_CAPTURE_KEYS.contains(&(input.vkCode as u16)) {
        return false;
    }
    if input.dwExtraInfo == EXTRA_INFO || own_key_sequence(input.vkCode as u16, down) {
        return false;
    }
    if let Some(session) = ENGINE.get() {
        session.capture_with_layout(
            EventKind::Key {
                vk: input.vkCode as u16,
                scan: input.scanCode as u16,
                extended: input.flags & LLKHF_EXTENDED != 0,
                down,
            },
            &recording_keyboard_layout(),
        );
    }
    false
}
/// Reads only the foreground layout for an input-boundary compatibility check; monitor enumeration stays off hook callbacks.
fn recording_keyboard_layout() -> String {
    // SAFETY: OS-owned foreground HWND and layout are queried synchronously without retaining borrowed state.
    let thread = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), null_mut()) };
    let layout = unsafe { GetKeyboardLayout(thread) };
    format!("{:08X}", layout as usize & KEYBOARD_LAYOUT_MASK)
}
/// Excludes the complete key gesture originating in a MacroLoom control, even if focus changes before release.
fn own_key_sequence(key: u16, down: bool) -> bool {
    let Ok(mut keys) = OWN_KEY_SEQUENCES.lock() else {
        return true;
    };
    keys.key(key, down, own_window_focused())
}

#[cfg(test)]
#[path = "windows_mouse_tests.rs"]
mod mouse_recording_tests;
#[cfg(test)]
#[path = "windows_recording_regression_tests.rs"]
mod recording_regression_tests;
/// Copies valid native mouse data before chaining; tagged injections and complete control-origin gestures are excluded.
unsafe extern "system" fn mouse_hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: Windows supplies a live MSLLHOOKSTRUCT for nonnegative codes, copied before this callback returns.
        let input = unsafe { &*(data as *const MSLLHOOKSTRUCT) };
        handle_mouse(message as u32, input);
    }
    // SAFETY: original arguments are forwarded while Windows' callback storage remains valid.
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}
/// Classifies one native mouse callback without retaining the origin mutex while acquiring session ownership.
fn handle_mouse(message: u32, input: &MSLLHOOKSTRUCT) {
    if input.dwExtraInfo == EXTRA_INFO {
        return;
    }
    let kind = match OWN_MOUSE_SEQUENCES.lock() {
        Ok(mut mouse) => mouse.capture(message, input, own_point(input.pt)),
        Err(_) => None,
    };
    if let (Some(session), Some(kind)) = (ENGINE.get(), kind) {
        session.capture(kind);
    }
}
/// Converts supported positioned mouse transitions without inventing gestures or free movement playback.
fn mouse_kind(message: u32, input: &MSLLHOOKSTRUCT) -> Option<EventKind> {
    let point = input.pt;
    let transition = match message {
        WM_LBUTTONDOWN => Some((MouseButton::Left, true)),
        WM_LBUTTONUP => Some((MouseButton::Left, false)),
        WM_RBUTTONDOWN => Some((MouseButton::Right, true)),
        WM_RBUTTONUP => Some((MouseButton::Right, false)),
        _ => None,
    };
    if let Some((button, down)) = transition {
        return Some(EventKind::Mouse {
            button,
            down,
            x: point.x,
            y: point.y,
        });
    }
    if message == WM_MOUSEMOVE {
        return Some(EventKind::Move {
            x: point.x,
            y: point.y,
        });
    }
    if message == WM_MOUSEWHEEL {
        return Some(EventKind::Wheel {
            delta: i32::from((input.mouseData >> WHEEL_DATA_SHIFT) as i16),
            x: point.x,
            y: point.y,
        });
    }
    None
}
/// Installs a main-thread subclass for computer-sleep notification without replacing Tauri's window procedure.
pub fn watch_suspend(hwnd: isize) -> Result<(), String> {
    // SAFETY: called on the thread that owns the live main HWND; callback is static and retains no borrowed data.
    if unsafe { SetWindowSubclass(hwnd as HWND, Some(power_message), POWER_SUBCLASS, 0) } == 0 {
        return Err(POWER_HOOK_FAILED.into());
    }
    Ok(())
}
/// Signals interruption immediately on sleep, then lets the backend worker finish cleanup and retained capture.
unsafe extern "system" fn power_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_POWERBROADCAST && wparam == PBT_APMSUSPEND as usize {
        queue_control(ControlJob::Suspend);
    }
    if matches!(
        message,
        WM_DISPLAYCHANGE
            | windows_sys::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE
            | windows_sys::Win32::UI::WindowsAndMessaging::WM_DPICHANGED
    ) {
        invalidate_displays();
    }
    if message == WM_DISPLAYCHANGE {
        if let Some(session) = ENGINE.get() {
            if let Err(error) = session.interrupt_recording(crate::recording::ENVIRONMENT_CHANGED) {
                session.report(error);
            }
        }
    }
    if message == WM_NCDESTROY {
        // SAFETY: this subclass identifier was installed on this same HWND; callback is removed before native destruction finishes.
        unsafe {
            RemoveWindowSubclass(hwnd, Some(power_message), POWER_SUBCLASS);
        }
        shutdown_hooks();
    }
    // SAFETY: forwards original arguments through the remaining valid subclass chain.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// Reads current signed physical cursor coordinates; initialized zero coordinates are retained if the getter fails.
pub fn cursor_position() -> (i32, i32) {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: the OS writes to an initialized, live POINT on this stack.
    unsafe {
        GetCursorPos(&mut point);
    }
    (point.x, point.y)
}

/// Builds a physical virtual-desktop movement event tagged to exclude our own injected input from capture.
fn mouse_move(x: i32, y: i32) -> Result<INPUT, String> {
    // SAFETY: GetSystemMetrics takes only documented metric identifiers.
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    let dx = normalize_pixel(x, left, width)?;
    let dy = normalize_pixel(y, top, height)?;
    Ok(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                time: 0,
                dwExtraInfo: EXTRA_INFO,
            },
        },
    })
}

/// Targets the center of a signed pixel's absolute-input interval, avoiding one-pixel rounding errors at the interval edge.
/// Invalid metrics or coordinates fail rather than clamping a requested destination to another physical pixel.
fn normalize_pixel(pixel: i32, origin: i32, span: i32) -> Result<i32, String> {
    let offset = i64::from(pixel) - i64::from(origin);
    if span <= 0 || offset < 0 || offset >= i64::from(span) {
        return Err(INVALID_PHYSICAL_PIXEL.into());
    }
    Ok(((offset * NORMALIZED_RANGE + NORMALIZED_PIXEL_CENTER) / i64::from(span)) as i32)
}

/// Builds one tagged supported mouse-button transition without moving the cursor.
fn mouse_button(button: MouseButton, down: bool) -> INPUT {
    let flags = match (button, down) {
        (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
        (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
        (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
        (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: EXTRA_INFO,
            },
        },
    }
}

/// Builds a tagged vertical wheel event without normalizing its signed amount or changing button ownership.
fn mouse_wheel(delta: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: delta as u32,
                dwFlags: MOUSEEVENTF_WHEEL,
                time: 0,
                dwExtraInfo: EXTRA_INFO,
            },
        },
    }
}

/// Builds a tagged keyboard transition, preferring scan codes and preserving extended-key metadata.
fn keyboard(vk: u16, scan: u16, extended: bool, down: bool) -> INPUT {
    let mut flags = if scan != 0 { KEYEVENTF_SCANCODE } else { 0 };
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: if scan != 0 { 0 } else { vk },
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: EXTRA_INFO,
            },
        },
    }
}

/// Sends initialized inputs and rejects partial/failed injection instead of claiming success.
fn send(inputs: &[INPUT]) -> Result<(), String> {
    // SAFETY: inputs is a live contiguous slice of initialized INPUT values;
    // its count and size describe exactly that slice for the duration of the call.
    let count = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if count != inputs.len() as u32 {
        Err("Windows rejected an injected input event".into())
    } else {
        Ok(())
    }
}

/// Injects one supported event; positioned mouse dispatch splits movement from transition so successful holds are trackable.
pub fn send_event(kind: &EventKind) -> Result<(), String> {
    match kind {
        EventKind::Key {
            vk,
            scan,
            extended,
            down,
        } => send(&[keyboard(*vk, *scan, *extended, *down)]),
        EventKind::Mouse { button, down, x, y } => {
            send(&[mouse_move(*x, *y)?])?;
            send(&[mouse_button(*button, *down)])
        }
        EventKind::Move { x, y } => send(&[mouse_move(*x, *y)?]),
        EventKind::Wheel { delta, x, y } => {
            send(&[mouse_move(*x, *y)?])?;
            send(&[mouse_wheel(*delta)])
        }
    }
}

/// Rejects physical targets overlapping the actual compact frame before any movement or button injection.
pub fn send_session_event(hwnd: isize, kind: &EventKind) -> Result<(), String> {
    let target = match kind {
        EventKind::Key { .. } => None,
        EventKind::Mouse { x, y, .. }
        | EventKind::Move { x, y }
        | EventKind::Wheel { x, y, .. } => Some(POINT { x: *x, y: *y }),
    };
    if let Some(point) = target {
        if point_in_window(hwnd, point)? {
            return Err(COMPACT_COLLISION.into());
        }
    }
    send_event(kind)
}
/// Releases one session-owned injected input at its current position and propagates rejection for Retry cleanup.
pub fn release(held: Held) -> Result<(), String> {
    match held {
        Held::Key(vk, scan, extended) => send(&[keyboard(vk, scan, extended, false)]),
        Held::Button(button) => send(&[mouse_button(button, false)]),
    }
}

/// Holds a development-only global key until Enter; RAII always releases the reservation on normal/error exit.
pub fn hold_conflict_shortcut() -> Result<(), String> {
    if !cfg!(debug_assertions) {
        return Err(CONFLICT_HELPER_DISABLED.into());
    }
    let requested = std::env::args().nth(1).ok_or(CONFLICT_USAGE)?;
    let (id, key) = match requested.as_str() {
        CONFLICT_RECORD => (RECORD_ID, RECORD_KEY),
        CONFLICT_STOP => (STOP_ID, STOP_KEY),
        CONFLICT_PLAY => (PLAY_ID, PLAY_KEY),
        _ => return Err(CONFLICT_USAGE.into()),
    };
    if !update_registration(false, id, key, true)? {
        return Err(CONFLICT_HELPER_FAILED.into());
    }
    let _reservation = TestReservation(id);
    println!("Holding {requested} shortcut. Test MacroLoom, then press Enter here to release it.");
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|error| error.to_string())?;
    Ok(())
}
/// Test/helper-owned key on the current thread; never overlaps session-owned registration identifiers in another process.
struct TestReservation(i32);
impl Drop for TestReservation {
    /// Releases only this successfully reserved identifier before the helper's owning thread exits.
    fn drop(&mut self) {
        // SAFETY: constructed only after successful thread-local registration; null HWND matches that registration.
        unsafe {
            UnregisterHotKey(null_mut(), self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEST_KEY: u16 = 0x41;
    const CONTROL_MODIFIER: u16 = 0xa2;
    const SNAPSHOT_X: i32 = -20;
    const SNAPSHOT_Y: i32 = 100;
    const EXPECTED_SNAPSHOT: [u16; 3] = [CONTROL_MODIFIER, TEST_KEY, LEFT_MOUSE_KEY];
    const GUI_START_KEYS: [u16; 5] = [RECORD_KEY, STOP_KEY, 0x0d, 0x20, LEFT_MOUSE_KEY];
    #[test]
    /// Held-state snapshot orders modifiers before keys/buttons and never saves reserved controls or duplicate generic modifiers.
    fn held_snapshot_orders_inputs_and_excludes_control_gestures() {
        let inputs = ordered_initial_inputs(
            false,
            POINT {
                x: SNAPSHOT_X,
                y: SNAPSHOT_Y,
            },
            true,
            // Simulates simultaneous held keys, including generic Ctrl and the reserved Record key.
            |key| {
                [
                    CONTROL_MODIFIER,
                    GENERIC_MODIFIERS[1],
                    TEST_KEY,
                    RECORD_KEY,
                    STOP_KEY,
                    LEFT_MOUSE_KEY,
                ]
                .contains(&key)
            },
        );
        let actual: Vec<u16> = inputs
            .iter()
            .map(
                // Reduces events to their input identity while checking the saved initial mouse position.
                |input| match input {
                    EventKind::Key { vk, down, .. } => {
                        assert!(*down);
                        *vk
                    }
                    EventKind::Mouse { x, y, .. } => {
                        assert_eq!((*x, *y), (SNAPSHOT_X, SNAPSHOT_Y));
                        LEFT_MOUSE_KEY
                    }
                    EventKind::Move { .. } | EventKind::Wheel { .. } => {
                        panic!("Initial snapshot cannot contain movement or wheel input")
                    }
                },
            )
            .collect();
        assert_eq!(actual, EXPECTED_SNAPSHOT);
        assert!(ordered_initial_inputs(
            true,
            POINT {
                x: SNAPSHOT_X,
                y: SNAPSHOT_Y
            },
            false,
            // A GUI activation gesture must remain absent from the boundary snapshot.
            |key| GUI_START_KEYS.contains(&key)
        )
        .is_empty());
    }

    #[test]
    /// Negative monitor origins map to the same bounded absolute coordinates as positive desktop pixels.
    fn maps_negative_virtual_desktop_coordinates_to_absolute_input() {
        const VIRTUAL_ORIGIN: i32 = -1920;
        const VIRTUAL_SPAN: i32 = 3840;
        const FINAL_PIXEL: i32 = 1919;
        const FIRST_PIXEL_BIN_CENTER: i32 = 8;
        const FINAL_PIXEL_BIN_CENTER: i32 = 65527;
        const NEGATIVE_SEAM_PIXEL: i32 = -1;
        const PRIMARY_ORIGIN: i32 = 0;
        assert_eq!(
            normalize_pixel(VIRTUAL_ORIGIN, VIRTUAL_ORIGIN, VIRTUAL_SPAN)
                .expect("Leftmost physical pixel"),
            FIRST_PIXEL_BIN_CENTER
        );
        assert_eq!(
            normalize_pixel(FINAL_PIXEL, VIRTUAL_ORIGIN, VIRTUAL_SPAN)
                .expect("Rightmost physical pixel"),
            FINAL_PIXEL_BIN_CENTER
        );
        assert!(
            normalize_pixel(NEGATIVE_SEAM_PIXEL, VIRTUAL_ORIGIN, VIRTUAL_SPAN)
                .expect("Negative seam pixel")
                < normalize_pixel(PRIMARY_ORIGIN, VIRTUAL_ORIGIN, VIRTUAL_SPAN)
                    .expect("Primary seam pixel")
        );
        assert!(normalize_pixel(i32::MIN, VIRTUAL_ORIGIN, VIRTUAL_SPAN).is_err());
    }
    #[test]
    #[ignore = "Requires an interactive Windows desktop with F8/F9 initially unreserved"]
    /// Lost native F9 ownership makes shutdown fail; the real shutdown-job boundary still reserves F8 for recovery.
    fn native_shutdown_reservation_failure_restores_stop() {
        let mut runtime = HookRuntime {
            record: false,
            play: false,
            stop: false,
            stop_available: false,
            hooks_ready: true,
        };
        assert!(
            runtime
                .apply(true, false)
                .expect("Reserve fixture F9")
                .record
        );
        update_registration(true, RECORD_ID, RECORD_KEY, false)
            .expect("Simulate lost OS reservation");
        let _stop_cleanup = TestReservation(STOP_ID);
        let (jobs, receive_jobs) = mpsc::channel();
        let (reply, receive_reply) = mpsc::sync_channel(1);
        jobs.send(ReservationJob {
            start_keys: false,
            stop: false,
            shutdown: true,
            reply,
        })
        .expect("Queue shutdown");
        // SAFETY: zero initializes writable by-value MSG storage; only its initialized message field is inspected here.
        let mut message: MSG = unsafe { std::mem::zeroed() };
        message.message = RESERVATION_MESSAGE;
        let mut handles = HookHandles {
            keyboard: null_mut(),
            mouse: null_mut(),
        };
        assert!(!pump_hook_message(
            &message,
            &receive_jobs,
            &mut runtime,
            &mut handles
        ));
        assert!(receive_reply
            .recv_timeout(HOOK_TIMEOUT)
            .expect("Shutdown acknowledgement")
            .is_err());
        assert!(
            runtime.stop,
            "Reservation failure must preserve F8 recovery"
        );
        let competing = std::thread::spawn(|| {
            let acquired =
                update_registration(false, STOP_ID, STOP_KEY, true).expect("Competing F8 check");
            let _reservation = acquired.then_some(TestReservation(STOP_ID));
            acquired
        })
        .join()
        .expect("Competing owner");
        assert!(!competing, "Recovery owns the real F8 reservation");
    }

    #[test]
    #[ignore = "Requires an interactive Windows desktop with F8/F9 initially unreserved"]
    /// Real hooks and both shortcut reservations are acknowledged as released before another thread can acquire them.
    fn native_hook_shutdown_acknowledges_and_releases_shortcuts() {
        let (jobs, receive_jobs) = mpsc::channel();
        assert!(
            HOOK_JOBS.set(jobs).is_ok(),
            "One hook owner per isolated test process"
        );
        let (ready, startup) = mpsc::sync_channel(1);
        let worker = std::thread::spawn(move || hook_loop(receive_jobs, ready));
        startup
            .recv_timeout(HOOK_TIMEOUT)
            .expect("Hook thread ready")
            .expect("Hook startup");
        let available = configure_shortcuts(true, true).expect("Reserve F9/F8");
        let shutdown = shutdown_hooks_checked();
        assert!(shutdown.is_ok(), "{shutdown:?}");
        worker.join().expect("Native hook worker exits");
        assert!(!hooks_running());
        assert!(
            available.record && available.play && available.stop,
            "F9/F10/F8 must be free before this native check"
        );
        for (id, key) in [
            (RECORD_ID, RECORD_KEY),
            (PLAY_ID, PLAY_KEY),
            (STOP_ID, STOP_KEY),
        ] {
            assert!(update_registration(false, id, key, true).expect("Native handoff"));
            let _reservation = TestReservation(id);
        }
        shutdown_hooks_checked().expect("Repeated shutdown is idempotent");
    }

    #[test]
    #[ignore = "Requires an interactive Windows desktop with F8 initially unreserved"]
    /// Actual OS conflict blocks required Stop, recovery acquires it, and terminal unregistration returns F8 to another owner.
    fn native_shortcut_conflict_recovers_and_releases_stop() {
        let (ready, installed) = mpsc::sync_channel(1);
        let (release, wait_release) = mpsc::sync_channel(1);
        let helper = std::thread::spawn(move || {
            let registered = update_registration(false, STOP_ID, STOP_KEY, true)
                .expect("Native fixture registration call");
            let _reservation = registered.then_some(TestReservation(STOP_ID));
            ready
                .send(registered)
                .expect("Fixture receiver remains alive");
            wait_release
                .recv()
                .expect("Fixture release is sent before join");
        });
        let installed = installed
            .recv_timeout(HOOK_TIMEOUT)
            .expect("Native fixture must become ready");
        if !installed {
            release.send(()).expect("Release fixture");
            helper.join().expect("Fixture thread");
            panic!("F8 is already reserved by another application; close it before this integration check");
        }
        let mut runtime = HookRuntime {
            record: false,
            play: false,
            stop: false,
            stop_available: false,
            hooks_ready: true,
        };
        assert!(
            !runtime
                .apply(false, true)
                .expect("Conflict is an availability outcome")
                .stop
        );
        release.send(()).expect("Release fixture");
        helper.join().expect("Fixture thread");
        assert!(
            runtime
                .apply(false, true)
                .expect("Retry acquires Stop")
                .stop
        );
        runtime
            .apply(false, false)
            .expect("Terminal cleanup releases Stop");
        assert!(update_registration(false, STOP_ID, STOP_KEY, true)
            .expect("Another owner can acquire released Stop"));
        let _reservation = TestReservation(STOP_ID);
    }
}

#[cfg(test)]
mod native_view_tests {
    use super::*;
    use crate::window_view::{ViewRequest, WindowView, MIN_CONTENT_WIDTH};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetClientRect, IsZoomed, SendMessageW, SetForegroundWindow,
        ShowWindow, HTCAPTION, MA_ACTIVATE, MA_NOACTIVATE, SW_MAXIMIZE, WM_CANCELMODE,
        WM_MOUSEACTIVATE, WM_NCLBUTTONDOWN, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    const CLASS: &str = "MacroLoom native targeting fixture";
    const PIXEL_TARGET_CLASS: &str = "BUTTON";
    const MAIN_TITLE: &str = "MacroLoom compact native integration";
    const TARGET_TITLE: &str = "MacroLoom integration target";
    const FULL_WIDTH: i32 = 600;
    const FULL_HEIGHT: i32 = 480;
    const ORIGIN: i32 = 100;
    const CONTENT_HEIGHT: f64 = 156.0;
    const STATUS_UPDATES: usize = 20;
    // Keep the off-screen test origin within Win32's signed 16-bit window-position limit.
    const OFF_SCREEN: i32 = 30_000;
    const CONSTRAINT_FAILURE: &str = "Injected constraint failure after placement changed";
    const DRAG_DELTA_X: i32 = 64;
    const DRAG_DELTA_Y: i32 = 32;
    const CAPTION_OFFSET: i32 = 20;
    const CLIENT_DRAG_Y: i32 = 40;
    const PIXEL_SAMPLES: i32 = 64;
    const CURSOR_SETTLE: Duration = Duration::from_millis(10);
    const MAX_NATIVE_MESSAGES: usize = 100;
    const NATIVE_SETTLE: Duration = Duration::from_millis(50);
    const FRAME_MIDPOINT_DIVISOR: i32 = 2;
    const CURSOR_RESTORE_FAILED: &str =
        "Could not restore the native check's original cursor position";

    #[test]
    #[ignore = "Requires an interactive Windows desktop; minimizes only disposable native windows"]
    /// Minimized/hidden compact frames stay invisible, never collide, and retain their visible anchor through terminal restoration.
    fn minimized_compact_bounds_preserve_visibility_and_restoration() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, IsWindowVisible, SW_HIDE, SW_MINIMIZE,
        };
        enable_physical_dpi();
        let windows = TestWindows::new();
        let target = windows.focus_target();
        let full = rectangle(windows.main);
        let mut view = WindowView::new(DesktopWindow::unconstrained(windows.main as isize));
        let compact = ViewRequest {
            compact: true,
            width: MIN_CONTENT_WIDTH,
            height: CONTENT_HEIGHT,
        };
        assert!(view.update(compact).error.is_none());
        let anchor = rectangle(windows.main);
        // SAFETY: both calls act only on the test-owned frame; target focus was established before this transition.
        unsafe {
            ShowWindow(windows.main, SW_MINIMIZE);
        }
        let iconic = rectangle(windows.main);
        for _ in 0..STATUS_UPDATES {
            assert!(view.refresh().error.is_none());
        }
        // SAFETY: by-value visibility observation of the owned live fixture window.
        assert_ne!(unsafe { IsIconic(windows.main) }, 0);
        assert_eq!(rectangle(windows.main), iconic);
        assert!(!point_in_window(
            windows.main as isize,
            POINT {
                x: iconic.0,
                y: iconic.1
            }
        )
        .expect("Invisible collision query"));
        assert!(view
            .update(ViewRequest {
                compact: false,
                ..compact
            })
            .error
            .is_none());
        assert_eq!(rectangle(windows.main), full);
        // SAFETY: these read-only observations retain no pointers or borrowed handles.
        assert_eq!(unsafe { IsIconic(windows.main) }, 0);
        assert_eq!(unsafe { GetForegroundWindow() }, target);
        assert!(view.update(compact).error.is_none());
        assert_eq!(
            rectangle(windows.main),
            anchor,
            "Minimized sentinel must not become the next compact anchor"
        );
        // SAFETY: only this disposable frame is hidden; its normal rectangle remains owned and readable.
        unsafe {
            ShowWindow(windows.main, SW_HIDE);
        }
        assert!(view.refresh().error.is_none());
        assert_eq!(unsafe { IsWindowVisible(windows.main) }, 0);
        assert!(!point_in_window(
            windows.main as isize,
            POINT {
                x: anchor.0,
                y: anchor.1
            }
        )
        .expect("Hidden collision query"));
        assert!(view
            .update(ViewRequest {
                compact: false,
                ..compact
            })
            .error
            .is_none());
        assert_eq!(rectangle(windows.main), full);
    }

    #[test]
    #[ignore = "Requires an interactive Windows desktop; injects one bounded title-bar drag on a disposable native window"]
    /// A real mouse gesture drives the compact timer/message path without activating the frame or leaving its button held.
    fn native_mouse_gesture_drags_compact_without_activation() {
        enable_physical_dpi();
        playback_inputs_released().expect("Release physical input before this isolated check");
        let _cursor = RestoreCursor(cursor_position());
        let windows = TestWindows::new();
        let mut view = WindowView::new(DesktopWindow::unconstrained(windows.main as isize));
        assert!(view
            .update(ViewRequest {
                compact: true,
                width: MIN_CONTENT_WIDTH,
                height: CONTENT_HEIGHT
            })
            .error
            .is_none());
        settle_native_messages();
        // SAFETY: observes the existing foreground without queuing a fixture activation that could complete during injected input.
        let target = unsafe { GetForegroundWindow() };
        assert!(!target.is_null());
        assert_ne!(target, windows.main);
        let before = rectangle(windows.main);
        let x = (before.0 + before.2) / FRAME_MIDPOINT_DIVISOR;
        let y = before.1 + CAPTION_OFFSET;
        // SAFETY: these by-value native hit tests verify the fixture owns the title-bar destination before any button injection.
        unsafe {
            assert_eq!(
                SendMessageW(
                    windows.main,
                    windows_sys::Win32::UI::WindowsAndMessaging::WM_NCHITTEST,
                    0,
                    packed_point(POINT { x, y })
                ),
                HTCAPTION as isize
            );
            assert_eq!(
                windows_sys::Win32::UI::WindowsAndMessaging::WindowFromPoint(POINT { x, y }),
                windows.main
            );
        }
        send_event(&EventKind::Mouse {
            button: MouseButton::Left,
            down: true,
            x,
            y,
        })
        .expect("Owned title-bar press");
        let gesture = ReleaseTestButton;
        settle_native_messages();
        send_event(&EventKind::Move {
            x: x + DRAG_DELTA_X,
            y: y + DRAG_DELTA_Y,
        })
        .expect("Owned title-bar movement");
        settle_native_messages();
        drop(gesture);
        settle_native_messages();
        let moved = rectangle(windows.main);
        assert_eq!(
            (moved.0, moved.1),
            (before.0 + DRAG_DELTA_X, before.1 + DRAG_DELTA_Y)
        );
        // SAFETY: foreground observation never requests focus restoration or activation.
        assert_eq!(
            unsafe { GetForegroundWindow() },
            target,
            "main={:?}, fixture target={:?}",
            windows.main,
            windows.target
        );
        playback_inputs_released().expect("The simulated manual drag releases its button");
    }

    /// Owns only the left press injected by the isolated native drag check, including panic cleanup.
    struct ReleaseTestButton;
    impl Drop for ReleaseTestButton {
        /// Releases the fixture's injected button at its current position before any test-owned windows are destroyed.
        fn drop(&mut self) {
            if let Err(error) = release(Held::Button(MouseButton::Left)) {
                eprintln!("{error}");
            }
        }
    }

    /// Gives the disposable event thread enough bounded pump cycles to process input and the short drag timer.
    fn settle_native_messages() {
        let end = std::time::Instant::now() + NATIVE_SETTLE;
        while std::time::Instant::now() < end {
            pump_native_messages();
            std::thread::sleep(CURSOR_SETTLE);
        }
        pump_native_messages();
    }

    #[test]
    #[ignore = "Requires an interactive Windows desktop; moves the shared cursor only over disposable native target windows"]
    /// Actual virtual-desktop injection lands at each requested physical pixel, beyond merely monotonic normalized coordinates.
    fn native_positioned_movement_lands_on_exact_physical_pixels() {
        enable_physical_dpi();
        playback_inputs_released().expect("Release physical input before this isolated check");
        let cursor = RestoreCursor(cursor_position());
        let environment = recording_environment().expect("Physical display metadata");
        eprintln!("Physical targeting environment: {environment:?}");
        for display in &environment.displays {
            check_physical_landing(display);
        }
        drop(cursor);
    }

    /// Moves only disposable frames onto one unchanged monitor and checks physical samples below the compact toolbar.
    fn check_physical_landing(display: &crate::macro_format::Display) {
        let windows = TestWindows::with_target_class(PIXEL_TARGET_CLASS);
        for hwnd in [windows.main, windows.target] {
            // SAFETY: only test-owned windows move; destination pixels are on an enumerated current monitor and activation is forbidden.
            assert_ne!(
                unsafe {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        display.x + ORIGIN,
                        display.y + ORIGIN,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    )
                },
                0
            );
        }
        let mut view = WindowView::new(DesktopWindow::unconstrained(windows.main as isize));
        assert!(view
            .update(ViewRequest {
                compact: true,
                width: MIN_CONTENT_WIDTH,
                height: CONTENT_HEIGHT
            })
            .error
            .is_none());
        windows.focus_target();
        // SAFETY: raises only this test-owned target without activation, ensuring every sampled mouse point belongs to the fixture.
        assert_ne!(
            unsafe {
                SetWindowPos(
                    windows.target,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE
                        | SWP_NOSIZE
                        | windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOMOVE,
                )
            },
            0
        );
        let frame = rectangle(windows.main);
        let target = rectangle(windows.target);
        let y = frame.3 + CAPTION_OFFSET;
        assert!(y < target.3 - CAPTION_OFFSET);
        for offset in 0..PIXEL_SAMPLES {
            let x = target.0 + CAPTION_OFFSET + offset;
            let y = y + offset;
            assert!(y < target.3 - CAPTION_OFFSET);
            // SAFETY: value-only hit testing confirms the test owns the destination before any shared-cursor movement.
            assert_eq!(
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::WindowFromPoint(POINT { x, y })
                },
                windows.target
            );
            send_session_event(windows.main as isize, &EventKind::Move { x, y })
                .expect("Isolated positioned movement");
            pump_native_messages();
            std::thread::sleep(CURSOR_SETTLE);
            pump_native_messages();
            assert_eq!(
                cursor_position(),
                (x, y),
                "Physical cursor landing differs from the requested target"
            );
        }
    }

    /// Services the disposable target's input queue so Windows can process injected motion before physical-position assertions.
    fn pump_native_messages() {
        let mut message = MSG::default();
        for _ in 0..MAX_NATIVE_MESSAGES {
            // SAFETY: initialized local MSG and this test thread's queue; no other thread's window messages are dispatched.
            if unsafe {
                PeekMessageW(
                    &mut message,
                    null_mut(),
                    0,
                    0,
                    windows_sys::Win32::UI::WindowsAndMessaging::PM_REMOVE,
                )
            } == 0
            {
                break;
            }
            // SAFETY: PeekMessageW initialized this by-value message; its target belongs to the current event thread.
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    /// Retains the pre-check shared-cursor position so both successful assertions and panics restore it.
    struct RestoreCursor((i32, i32));
    impl Drop for RestoreCursor {
        /// Restores only the physical pointer, without injecting buttons, keys or a target-window activation.
        fn drop(&mut self) {
            let (x, y) = self.0;
            // SAFETY: signed coordinates were read from the OS immediately before the bounded test.
            if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos(x, y) } == 0 {
                eprintln!("{CURSOR_RESTORE_FAILED}");
            }
        }
    }

    #[test]
    #[ignore = "Requires an interactive Windows desktop; opens disposable native test windows"]
    /// A real compact frame accepts title-bar input without activating itself or restoring another window's focus.
    fn native_compact_titlebar_drag_preserves_focus() {
        enable_physical_dpi();
        let windows = TestWindows::new();
        let mut view = WindowView::new(DesktopWindow::unconstrained(windows.main as isize));
        assert!(view
            .update(ViewRequest {
                compact: true,
                width: MIN_CONTENT_WIDTH,
                height: CONTENT_HEIGHT,
            })
            .error
            .is_none());
        let target = windows.focus_target();
        let activation = ((WM_NCLBUTTONDOWN as isize) << MOUSE_WORD_SHIFT) | HTCAPTION as isize;
        // SAFETY: the test owns the live native window; WM_MOUSEACTIVATE takes only by-value native parameters.
        assert_eq!(
            unsafe {
                SendMessageW(
                    windows.main,
                    WM_MOUSEACTIVATE,
                    windows.main as usize,
                    activation,
                )
            },
            MA_NOACTIVATE as isize
        );
        // SAFETY: getter returns an OS-owned handle only; the target remains alive for this test.
        assert_eq!(unsafe { GetForegroundWindow() }, target);
        let before = rectangle(windows.main);
        let anchor = POINT {
            x: before.0 + CAPTION_OFFSET,
            y: before.1 + CAPTION_OFFSET,
        };
        assert_eq!(
            send_session_event(
                windows.main as isize,
                &EventKind::Move {
                    x: anchor.x,
                    y: anchor.y
                }
            )
            .err()
            .as_deref(),
            Some(COMPACT_COLLISION)
        );
        let mut client = POINT {
            x: 0,
            y: CLIENT_DRAG_Y,
        };
        // SAFETY: the live test window converts initialized local client coordinates synchronously.
        assert_ne!(
            unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(windows.main, &mut client) },
            0
        );
        let movement = packed_point(POINT {
            x: anchor.x + DRAG_DELTA_X - client.x,
            y: anchor.y + DRAG_DELTA_Y - client.y + CLIENT_DRAG_Y,
        });
        // SAFETY: controlled messages target only our test-owned frame; no shared cursor movement or input injection occurs.
        unsafe {
            SendMessageW(
                windows.main,
                WM_NCLBUTTONDOWN,
                HTCAPTION as usize,
                packed_point(anchor),
            );
            SendMessageW(windows.main, WM_MOUSEMOVE, 0, movement);
            SendMessageW(windows.main, WM_CANCELMODE, 0, 0);
        }
        let moved = rectangle(windows.main);
        assert_eq!(
            (moved.0, moved.1),
            (before.0 + DRAG_DELTA_X, before.1 + DRAG_DELTA_Y)
        );
        // SAFETY: foreground getter observes the still-live target without changing activation.
        assert_eq!(unsafe { GetForegroundWindow() }, target);
        assert_eq!(
            send_session_event(
                windows.main as isize,
                &EventKind::Move {
                    x: moved.0 + CAPTION_OFFSET,
                    y: moved.1 + CAPTION_OFFSET
                }
            )
            .err()
            .as_deref(),
            Some(COMPACT_COLLISION)
        );
        assert!(view
            .update(ViewRequest {
                compact: false,
                width: MIN_CONTENT_WIDTH,
                height: CONTENT_HEIGHT
            })
            .error
            .is_none());
        // SAFETY: default activation behavior is observed only through a by-value message on the owned restored window.
        assert_eq!(
            unsafe {
                SendMessageW(
                    windows.main,
                    WM_MOUSEACTIVATE,
                    windows.main as usize,
                    activation,
                )
            },
            MA_ACTIVATE as isize
        );
    }

    /// Packs bounded fixture coordinates into the signed-word representation used by native mouse messages.
    fn packed_point(point: POINT) -> LPARAM {
        (u32::from(point.x as u16) | (u32::from(point.y as u16) << MOUSE_WORD_SHIFT)) as isize
    }

    /// Builds a real native adapter with a one-shot constraint failure after full-placement mutation.
    fn faultable_adapter(hwnd: isize, fail_restore: Arc<AtomicBool>) -> DesktopWindow {
        let mut adapter = DesktopWindow::unconstrained(hwnd);
        adapter.constraints = Box::new(
            // Compact rollback succeeds; the first requested full constraint change deliberately fails.
            move |compact| {
                if !compact && fail_restore.swap(false, Ordering::SeqCst) {
                    return Err(CONSTRAINT_FAILURE.into());
                }
                Ok(())
            },
        );
        adapter
    }

    /// Owns disposable native test windows; production adapters never accept an external HWND through IPC.
    struct TestWindows {
        main: HWND,
        target: HWND,
        previous: HWND,
    }

    impl TestWindows {
        /// Creates a main frame and another application's focus stand-in on the calling native thread.
        fn new() -> Self {
            Self::with_target_class(CLASS)
        }
        /// Selects a nontransparent system class when a test must verify ownership of injected mouse destinations.
        fn with_target_class(target_class: &str) -> Self {
            // SAFETY: OS-owned foreground handle is retained only for best-effort cleanup.
            let previous = unsafe { GetForegroundWindow() };
            Self {
                main: create(MAIN_TITLE),
                target: create_class(TARGET_TITLE, target_class),
                previous,
            }
        }
        /// Makes the target foreground before measurements; setup may activate, product transitions may not.
        fn focus_target(&self) -> HWND {
            // SAFETY: target is owned by this test and remains live until Drop.
            unsafe {
                SetForegroundWindow(self.target);
            }
            settle_native_messages();
            // SAFETY: getter returns an OS-owned value with no borrowed pointer.
            let foreground = unsafe { GetForegroundWindow() };
            // Windows may deny test foreground setup; an already foreground external window is equally valid evidence.
            assert!(!foreground.is_null());
            assert_ne!(
                foreground, self.main,
                "An external window must have focus before the product transition"
            );
            foreground
        }
    }

    impl Drop for TestWindows {
        /// Releases only these test-owned HWNDs and best-effort restores the user's pre-test foreground.
        fn drop(&mut self) {
            // SAFETY: both HWNDs were created on this thread and remain owned until this cleanup; previous is never dereferenced.
            unsafe {
                DestroyWindow(self.main);
                DestroyWindow(self.target);
                SetForegroundWindow(self.previous);
            }
        }
    }

    /// Creates a disposable decorated frame of the registered fixture class; native ownership lasts until TestWindows drops.
    fn create(title: &str) -> HWND {
        create_class(title, CLASS)
    }

    /// Creates a decorated frame of the selected OS-owned class; initialized UTF-16 strings live through CreateWindowExW.
    fn create_class(title: &str, class: &str) -> HWND {
        if class == CLASS {
            register_frame_class();
        }
        let class: Vec<u16> = class.encode_utf16().chain(std::iter::once(0)).collect();
        let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: registered/system class, initialized terminated strings and the current executable module; no borrowed context survives the call.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                ORIGIN,
                ORIGIN,
                FULL_WIDTH,
                FULL_HEIGHT,
                null_mut(),
                null_mut(),
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null_mut()),
                null_mut(),
            )
        };
        assert!(!hwnd.is_null());
        hwnd
    }

    /// Registers a real decorated-frame class once; control classes such as STATIC return transparent nonclient hit tests.
    fn register_frame_class() {
        static ATOM: OnceLock<u16> = OnceLock::new();
        ATOM.get_or_init(|| {
            let class: Vec<u16> = CLASS.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: queries this test executable's module; the class name is copied synchronously by RegisterClassW.
            let description = windows_sys::Win32::UI::WindowsAndMessaging::WNDCLASSW {
                lpfnWndProc: Some(windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW),
                hInstance: unsafe {
                    windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null_mut())
                },
                lpszClassName: class.as_ptr(),
                ..Default::default()
            };
            // SAFETY: initialized class description and static system window procedure remain valid throughout this synchronous registration.
            let atom = unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::RegisterClassW(&description)
            };
            assert_ne!(atom, 0, "The disposable native frame class must register");
            atom
        });
    }

    /// Reads initialized physical bounds of a test-owned live HWND for independent native assertions.
    fn rectangle(hwnd: HWND) -> (i32, i32, i32, i32) {
        // SAFETY: RECT accepts zero initialization; caller supplies a live test-owned handle.
        let mut rect: RECT = unsafe { std::mem::zeroed() };
        // SAFETY: local writable RECT remains live through the synchronous call.
        assert_ne!(unsafe { GetWindowRect(hwnd, &mut rect) }, 0);
        (rect.left, rect.top, rect.right, rect.bottom)
    }

    /// Independently checks every edge of the real native frame against its monitor's physical work area.
    fn assert_on_work_area(hwnd: HWND) {
        // SAFETY: initialized output values; caller owns the live native test window.
        let mut rect: RECT = unsafe { std::mem::zeroed() };
        let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<MONITORINFO>() as u32;
        // SAFETY: synchronous getters write correctly sized local storage; monitor handle remains OS-owned.
        unsafe {
            assert_ne!(GetWindowRect(hwnd, &mut rect), 0);
            let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
            assert_ne!(GetMonitorInfoW(monitor, &mut info), 0);
        }
        assert!(rect.left >= info.rcWork.left && rect.top >= info.rcWork.top);
        assert!(rect.right <= info.rcWork.right && rect.bottom <= info.rcWork.bottom);
    }

    /// Verifies the public native adapter's actual bounds, frame, topmost, focus, and restoration on an interactive desktop.
    fn exercise(maximized: bool) {
        let windows = TestWindows::new();
        if maximized {
            // SAFETY: main is test-owned; activation is allowed during test setup before target focus is established.
            unsafe {
                ShowWindow(windows.main, SW_MAXIMIZE);
            }
        }
        let full = rectangle(windows.main);
        let target = windows.focus_target();
        let fail_restore = Arc::new(AtomicBool::new(false));
        let mut view = WindowView::new(faultable_adapter(
            windows.main as isize,
            fail_restore.clone(),
        ));
        let request = ViewRequest {
            compact: true,
            width: MIN_CONTENT_WIDTH,
            height: CONTENT_HEIGHT,
        };
        let result = view.update(request);
        assert!(result.error.is_none(), "{:?}", result.error);
        // SAFETY: getters operate on the test-owned main HWND and initialized output storage only.
        let mut client: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            assert_ne!(GetClientRect(windows.main, &mut client), 0);
        }
        // SAFETY: the test-owned main HWND is live; DPI/style getters return values only.
        let dpi = unsafe { GetDpiForWindow(windows.main) };
        let scale = f64::from(dpi) / f64::from(BASE_DPI);
        eprintln!("Native compact check: DPI {dpi}, maximized {maximized}");
        assert_eq!(
            client.right - client.left,
            (MIN_CONTENT_WIDTH * scale).ceil() as i32
        );
        assert_eq!(
            client.bottom - client.top,
            (CONTENT_HEIGHT * scale).ceil() as i32
        );
        // SAFETY: live test window; by-value native style getters retain no pointers.
        unsafe {
            assert_ne!(
                GetWindowLongW(windows.main, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST,
                0
            );
            assert_eq!(
                GetWindowLongW(windows.main, GWL_STYLE) as u32 & (WS_THICKFRAME | WS_MAXIMIZEBOX),
                0
            );
        }
        for _ in 0..STATUS_UPDATES {
            assert!(view.update(request).error.is_none());
        }
        // SAFETY: foreground getter returns an OS-owned value only.
        assert_eq!(unsafe { GetForegroundWindow() }, target);
        // SAFETY: moves only the owned compact test window; size and focus stay unchanged.
        unsafe {
            assert_ne!(
                SetWindowPos(
                    windows.main,
                    HWND_TOPMOST,
                    OFF_SCREEN,
                    OFF_SCREEN,
                    0,
                    0,
                    SWP_NOACTIVATE | windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
                ),
                0
            );
        }
        let off_screen = rectangle(windows.main);
        assert_eq!((off_screen.0, off_screen.1), (OFF_SCREEN, OFF_SCREEN));
        assert!(view.refresh().error.is_none());
        let moved = rectangle(windows.main);
        assert!(moved.0 < OFF_SCREEN && moved.1 < OFF_SCREEN);
        assert_on_work_area(windows.main);
        fail_restore.store(true, Ordering::SeqCst);
        let failed_restore = view.update(ViewRequest {
            compact: false,
            ..request
        });
        assert!(failed_restore.compact);
        assert_eq!(failed_restore.error.as_deref(), Some(CONSTRAINT_FAILURE));
        assert_eq!(rectangle(windows.main), moved);
        // SAFETY: test-owned HWND remains live; getters return values without side effects.
        unsafe {
            assert_eq!(GetForegroundWindow(), target);
            assert_ne!(
                GetWindowLongW(windows.main, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST,
                0
            );
            assert_eq!(
                GetWindowLongW(windows.main, GWL_STYLE) as u32 & (WS_THICKFRAME | WS_MAXIMIZEBOX),
                0
            );
        }
        let restored = view.update(ViewRequest {
            compact: false,
            ..request
        });
        assert!(restored.error.is_none(), "{:?}", restored.error);
        assert_eq!(rectangle(windows.main), full);
        // SAFETY: test-owned HWND remains live and getters have no pointer/lifetime side effects.
        unsafe {
            assert_eq!(GetForegroundWindow(), target);
            assert_eq!(
                GetWindowLongW(windows.main, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST,
                0
            );
            assert_eq!(IsZoomed(windows.main) != 0, maximized);
        }
    }

    #[test]
    #[ignore = "Requires an interactive Windows desktop; opens disposable native test windows"]
    /// Normal and maximized transitions preserve external focus through repeated updates and restoration.
    fn native_compact_bounds_focus_and_maximized_restoration() {
        enable_physical_dpi();
        exercise(false);
        exercise(true);
    }
}
