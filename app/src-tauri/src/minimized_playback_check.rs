//! Real Tauri playback/minimization feedback loop, independent of frontend rendering.

use crate::library_commands::LibraryService;
use crate::repository::Repository;
use crate::session::{Phase, Session, ACTIVE_SESSION};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Manager, WebviewWindow};

const TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(20);
const OBSERVE: Duration = Duration::from_millis(500);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(2);
const INITIAL_WAIT_MS: u64 = 600_000;
const FIXTURE_ID: &str = "19168ad1-f838-437d-a47a-26981a8739ac";
const FIXTURE_NAME: &str = "ML-60 isolated wait";
const FIXTURE_KEY: &str = "F24";
const FIXTURE_VK: u16 = 0x87;
const FAILURE: i32 = 1;
const SUCCESS: i32 = 0;
const SAMPLES: usize = 20;
const P95_NUMERATOR: usize = 95;
const PERCENT: usize = 100;
const STOP_TARGET: Duration = Duration::from_millis(100);
const RESTORE_CYCLES: usize = 3;
const SAMPLE_SETTLE: Duration = Duration::from_millis(30);
const DRAG_STEP: Duration = Duration::from_millis(10);
const DRAG_PIXELS: i32 = 8;
const LIBRARY_PREFIX: &str = "macroloom-ML-60-";
const FINITE_RUNS: u64 = 3;
const FINITE_SPEED: f64 = 2.0;
const FINITE_DURATION: Duration = Duration::from_millis(200);
const FINITE_INTERVAL_MS: u64 = 20;
const FIXTURE_FILE: &str = "wait.json";
const INVALID_FIXTURE: &str = "Diagnostic fixture failed validation";
const FROZEN_EVENT_LOOP: &str = "Native event loop froze after minimizing playback";
const CONDITION_TIMEOUT: &str = "Native check condition did not complete before its deadline";
const PHASE_CHANGED: &str = "Minimize changed playback state";
const TERMINAL_MINIMIZED: &str = "Terminal cleanup left the window minimized";
const STOP_TOO_SLOW: &str = "Native Stop p95 exceeded the existing 100 ms target";
const FINITE_FAILED: &str = "Finite minimized playback did not complete its configured runs";
const COMPLETION_MINIMIZED: &str = "Completion left the window minimized";
const MAIN_READY: &str = "Boolean(document.querySelector('[data-action=record]') && document.querySelector('[data-macro-id]'))";
const IDLE_READY: &str = "Boolean(document.querySelector('[data-action=record]')?.disabled === false && document.querySelector('[data-action=stop]')?.disabled === true)";
const CLEANUP_GRACE: Duration = Duration::from_secs(1);
static CHECK_SESSION: OnceLock<Arc<Session>> = OnceLock::new();

/// Owns only the unique temporary library created by this invocation.
struct CheckLibrary(std::path::PathBuf);
impl Drop for CheckLibrary {
    /// Removes the verified fixture root after normal app exit; watchdog failures retain their diagnostic files.
    fn drop(&mut self) {
        assert_eq!(self.0.parent(), Some(std::env::temp_dir().as_path()));
        assert!(self
            .0
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(LIBRARY_PREFIX)));
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("ML-60 fixture cleanup failed: {error}");
        }
    }
}

/// Signals backend cancellation and permits owned cleanup before test-process failure; never guesses which physical inputs to release.
fn cancel_check() {
    if let Some(session) = CHECK_SESSION.get() {
        let _ = session.signal_stop(false);
        std::thread::sleep(CLEANUP_GRACE);
    }
}

#[derive(Clone, Copy, Debug)]
/// Native wait/hold cases use the production scheduler; only physical F8 arrival is supplied at its callback boundary.
enum Scenario {
    Wait,
    Hold,
    Drag,
    Interval,
}

impl Scenario {
    /// Returns the native hold that must be observed before the corresponding cancellation sample.
    fn held(self) -> Option<u16> {
        match self {
            Self::Hold => Some(FIXTURE_VK),
            Self::Drag => Some(crate::windows::LEFT_MOUSE_KEY),
            _ => None,
        }
    }
    /// Builds bounded input for the owned blank target, with ordinary future input far beyond the check deadline.
    fn capture(self, point: (i32, i32)) -> crate::input::Capture {
        use crate::input::{Capture, Event, EventKind, MouseButton};
        let future = Duration::from_millis(INITIAL_WAIT_MS);
        let at = match self {
            Self::Wait => future,
            _ => Duration::ZERO,
        };
        let key = |down| EventKind::Key {
            vk: FIXTURE_VK,
            scan: 0,
            extended: false,
            down,
        };
        let mut capture = Capture::default();
        capture.duration = future;
        capture.events = vec![
            Event {
                at,
                kind: key(true),
            },
            Event {
                at: future,
                kind: key(false),
            },
        ];
        match self {
            Self::Interval => {
                capture.duration = Duration::ZERO;
                capture.events[1].at = Duration::ZERO;
            }
            Self::Drag => {
                let (x, y) = point;
                capture.events = vec![
                    Event {
                        at: Duration::ZERO,
                        kind: EventKind::Mouse {
                            button: MouseButton::Left,
                            down: true,
                            x,
                            y,
                        },
                    },
                    Event {
                        at: DRAG_STEP,
                        kind: EventKind::Move {
                            x: x + DRAG_PIXELS,
                            y,
                        },
                    },
                    Event {
                        at: future,
                        kind: EventKind::Mouse {
                            button: MouseButton::Left,
                            down: false,
                            x: x + DRAG_PIXELS,
                            y,
                        },
                    },
                ];
            }
            _ => {}
        }
        capture
    }
}

/// Creates only a uniquely named fixture library, using the actual current recording environment.
fn library() -> Result<(LibraryService, CheckLibrary), String> {
    let path = std::env::temp_dir().join(format!("{LIBRARY_PREFIX}{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).map_err(|error| error.to_string())?;
    let mut document =
        crate::recording::Recording::new(crate::windows::recording_environment()?)?.document;
    document.id = FIXTURE_ID.into();
    document.name = FIXTURE_NAME.into();
    document.duration_ms = INITIAL_WAIT_MS;
    document.events = vec![key_event(true), key_event(false)];
    let bytes = serde_json::to_vec(&document).map_err(|error| error.to_string())?;
    std::fs::write(path.join(FIXTURE_FILE), bytes).map_err(|error| error.to_string())?;
    let repository = Arc::new(Repository::new(path.clone()));
    repository.load(|_| {});
    if !repository.snapshot()?.failures.is_empty() {
        return Err(INVALID_FIXTURE.into());
    }
    Ok((LibraryService(Ok(repository)), CheckLibrary(path)))
}

/// Builds a harmless key transition that is never due before the independent fixture watchdog expires.
fn key_event(down: bool) -> crate::macro_format::RecordedEvent {
    use crate::macro_format::{EventData, NativeKey, RecordedEvent};
    let native = NativeKey {
        scan_code: 0,
        virtual_key: FIXTURE_VK,
        extended: false,
        extra: Default::default(),
    };
    let data = if down {
        EventData::KeyDown {
            key: FIXTURE_KEY.into(),
            native,
        }
    } else {
        EventData::KeyUp {
            key: FIXTURE_KEY.into(),
            native,
        }
    };
    RecordedEvent {
        display: None,
        at_ms: INITIAL_WAIT_MS,
        data,
        extra: Default::default(),
    }
}

/// Requires real event-thread dispatch to complete within a deadline, catching a frozen native window.
fn heartbeat(window: &WebviewWindow) -> Result<(), String> {
    let (sender, receiver) = mpsc::channel();
    window
        .run_on_main_thread(move || {
            let _ = sender.send(());
        })
        .map_err(|error| error.to_string())?;
    receiver
        .recv_timeout(HEARTBEAT_TIMEOUT)
        .map_err(|_| FROZEN_EVENT_LOOP.to_string())
}

/// Reads actual rendered controls, excluding loading/error pages and stale active controls from successful restoration.
fn ui_ready(webview: &tauri::Webview, script: &str) -> Result<bool, String> {
    let (sender, receiver) = mpsc::channel();
    webview
        .eval_with_callback(script, move |value| {
            let _ = sender.send(value);
        })
        .map_err(|error| error.to_string())?;
    let value = receiver
        .recv_timeout(HEARTBEAT_TIMEOUT)
        .map_err(|error| error.to_string())?;
    serde_json::from_str(&value).map_err(|error| error.to_string())
}

/// Starts real saved playback, minimizes during its event wait, and checks both backend and window liveness.
fn reproduce(window: &WebviewWindow, session: &Arc<Session>) -> Result<(), String> {
    wait_for(|| Ok(session.snapshot()?.can_record))?;
    wait_for(|| Ok(crate::windows::playback_inputs_released().is_ok()))?;
    eprintln!("ML-60: starting saved playback with no input due for ten minutes");
    session.play_macro_requested(session.start_request()?.ok_or(ACTIVE_SESSION)?, FIXTURE_ID)?;
    require_phase(session, Phase::Playing)?;
    eprintln!("ML-60: minimizing active playback");
    window.minimize().map_err(|error| error.to_string())?;
    std::thread::sleep(OBSERVE);
    eprintln!("ML-60: checking native event-loop heartbeat");
    heartbeat(window)?;
    require_phase(session, Phase::Playing)?;
    restore_and_stop(window, session)
}

/// Restores and cancels one waiting run through the backend, waiting for its asynchronous cleanup.
fn restore_and_stop(window: &WebviewWindow, session: &Arc<Session>) -> Result<(), String> {
    eprintln!("ML-60: restoring and stopping playback");
    window.unminimize().map_err(|error| error.to_string())?;
    heartbeat(window)?;
    session.complete_stop(session.stop_request(false)?)?;
    heartbeat(window)?;
    wait_for(|| Ok(session.snapshot()?.phase == Phase::Idle))
}

/// Waits for a public observation, bounding both absent native progress and incorrect fixture preconditions.
fn wait_for(mut condition: impl FnMut() -> Result<bool, String>) -> Result<(), String> {
    let deadline = Instant::now() + HEARTBEAT_TIMEOUT;
    while !condition()? {
        if Instant::now() >= deadline {
            return Err(CONDITION_TIMEOUT.into());
        }
        std::thread::sleep(POLL);
    }
    Ok(())
}

/// Rejects any visibility-induced lifecycle transition while a wait/hold session should still be active.
fn require_phase(session: &Session, phase: Phase) -> Result<(), String> {
    if session.snapshot()?.phase == phase {
        Ok(())
    } else {
        Err(PHASE_CHANGED.into())
    }
}

/// Persists the measured scenario through the real recording repository, using current target metadata.
fn save_scenario(
    window: &WebviewWindow,
    scenario: Scenario,
    point: (i32, i32),
) -> Result<String, String> {
    let mut recording = crate::recording::Recording::new(crate::windows::recording_environment()?)?;
    recording
        .freeze(&scenario.capture(point))
        .expect("Recording must freeze");
    if matches!(scenario, Scenario::Interval) {
        recording.document.playback.repeat_mode = crate::macro_format::RepeatMode::Indefinite;
        recording.document.playback.interval_ms = INITIAL_WAIT_MS;
    }
    window
        .state::<LibraryService>()
        .repository()?
        .save_recording(&mut recording)?;
    Ok(recording.document.id)
}

/// Measures native callback-to-Idle (including input cleanup and window restoration), a conservative bound on held-input release.
fn stop_sample(
    window: &WebviewWindow,
    session: &Arc<Session>,
    target: &crate::windows::PlaybackCheckTarget,
    scenario: Scenario,
    id: &str,
) -> Result<Duration, String> {
    begin_sample(session, target, scenario, id)?;
    window.minimize().map_err(|error| error.to_string())?;
    std::thread::sleep(SAMPLE_SETTLE);
    heartbeat(window)?;
    target.require_focus()?;
    measured_stop(window, session, target)
}

/// Starts a sample only on a quiet desktop and waits for its actual native hold or interval.
fn begin_sample(
    session: &Arc<Session>,
    target: &crate::windows::PlaybackCheckTarget,
    scenario: Scenario,
    id: &str,
) -> Result<(), String> {
    target.focus()?;
    wait_for(|| Ok(crate::windows::playback_inputs_released().is_ok()))?;
    session.play_macro_requested(session.start_request()?.ok_or(ACTIVE_SESSION)?, id)?;
    wait_for(|| match scenario.held() {
        Some(key) => Ok(crate::windows::check_input_held(key)),
        None => Ok(session.snapshot()?.phase
            == if matches!(scenario, Scenario::Interval) {
                Phase::Interval
            } else {
                Phase::Playing
            }),
    })
}

/// Checks callback-to-terminal cleanup and actual native releases without including fixture startup in the latency.
fn measured_stop(
    window: &WebviewWindow,
    session: &Session,
    target: &crate::windows::PlaybackCheckTarget,
) -> Result<Duration, String> {
    let start = crate::windows::check_physical_stop()?;
    wait_for(|| Ok(session.snapshot()?.phase == Phase::Idle))?;
    let elapsed = start.elapsed();
    crate::windows::playback_inputs_released()?;
    target.require_focus()?;
    if window.is_minimized().map_err(|error| error.to_string())? {
        return Err(TERMINAL_MINIMIZED.into());
    }
    Ok(elapsed)
}

/// Reports per-case p95 and sample counts, retaining a clear distinction from physical-key-to-hook transit time.
fn benchmark(window: &WebviewWindow, session: &Arc<Session>) -> Result<(), String> {
    // Test setup may activate its own frame; all measured product transitions must preserve the external target afterwards.
    window.set_focus().map_err(|error| error.to_string())?;
    heartbeat(window)?;
    let target = crate::windows::PlaybackCheckTarget::new()?;
    for scenario in [
        Scenario::Wait,
        Scenario::Hold,
        Scenario::Drag,
        Scenario::Interval,
    ] {
        let id = save_scenario(window, scenario, target.point()?)?;
        measure_scenario(window, session, &target, scenario, &id)?;
    }
    finite_completion(window, session, &target)
}

/// Collects bounded samples for one cancellation state and cleans up fixture-owned holds before reporting a failed observation.
fn measure_scenario(
    window: &WebviewWindow,
    session: &Arc<Session>,
    target: &crate::windows::PlaybackCheckTarget,
    scenario: Scenario,
    id: &str,
) -> Result<(), String> {
    let mut samples = Vec::new();
    for _ in 0..SAMPLES {
        let result = stop_sample(window, session, target, scenario, id);
        if result.is_err() {
            cancel_check();
        }
        samples.push(result?);
    }
    samples.sort_unstable();
    let p95 = samples[(SAMPLES * P95_NUMERATOR).div_ceil(PERCENT) - 1];
    eprintln!(
        "ML-60 native F8 callback-to-Idle {scenario:?}: samples={SAMPLES}, p95={p95:?}, max={:?}",
        samples.last()
    );
    if p95 > STOP_TARGET {
        return Err(STOP_TOO_SLOW.into());
    }
    Ok(())
}

/// Completes three speed-scaled runs while minimized and verifies that natural completion reveals the full view without activation.
fn finite_completion(
    window: &WebviewWindow,
    session: &Arc<Session>,
    target: &crate::windows::PlaybackCheckTarget,
) -> Result<(), String> {
    target.focus()?;
    let mut capture = Scenario::Interval.capture(target.point()?);
    capture.duration = FINITE_DURATION;
    let mut recording = crate::recording::Recording::new(crate::windows::recording_environment()?)?;
    recording.freeze(&capture).expect("Recording must freeze");
    recording.document.playback.repeat_mode = crate::macro_format::RepeatMode::Fixed;
    recording.document.playback.total_runs = FINITE_RUNS;
    recording.document.playback.speed = FINITE_SPEED;
    recording.document.playback.interval_ms = FINITE_INTERVAL_MS;
    window
        .state::<LibraryService>()
        .repository()?
        .save_recording(&mut recording)?;
    complete_minimized(window, session, target, &recording.document.id)
}

/// Observes the completed public snapshot and native visibility after the real repeat scheduler and cleanup finish.
fn complete_minimized(
    window: &WebviewWindow,
    session: &Arc<Session>,
    target: &crate::windows::PlaybackCheckTarget,
    id: &str,
) -> Result<(), String> {
    session.play_macro_requested(session.start_request()?.ok_or(ACTIVE_SESSION)?, id)?;
    window.minimize().map_err(|error| error.to_string())?;
    wait_for(|| Ok(session.snapshot()?.run == FINITE_RUNS))?;
    wait_for(|| Ok(session.snapshot()?.phase == Phase::Idle))?;
    verify_completion(window, session, target)?;
    crate::windows::playback_inputs_released()?;
    eprintln!("PASS: three runs at 2x complete while minimized and restore without activating");
    Ok(())
}

/// Checks terminal success and native restoration; Idle intentionally resets its progress counter to the first run.
fn verify_completion(
    window: &WebviewWindow,
    session: &Session,
    target: &crate::windows::PlaybackCheckTarget,
) -> Result<(), String> {
    let state = session.snapshot()?;
    if state.message != crate::playback::COMPLETE {
        return Err(FINITE_FAILED.into());
    }
    target.require_focus()?;
    if window.is_minimized().map_err(|error| error.to_string())? {
        return Err(COMPLETION_MINIMIZED.into());
    }
    Ok(())
}

/// Exercises repeated minimize/restore before the benchmark, then normally closes only the owned application.
fn check(window: WebviewWindow, session: Arc<Session>) -> Result<(), String> {
    wait_for(|| ui_ready(window.as_ref(), MAIN_READY))?;
    for _ in 0..RESTORE_CYCLES {
        reproduce(&window, &session)?;
    }
    benchmark(&window, &session)?;
    wait_for(|| ui_ready(window.as_ref(), IDLE_READY))?;
    window.close().map_err(|error| error.to_string())
}

/// Runs the real desktop loop; an independent watchdog terminates only this check if native dispatch wedges.
pub fn run() {
    crate::windows::enable_physical_dpi();
    let started = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let watchdog = finished.clone();
    std::thread::spawn(move || {
        std::thread::sleep(TIMEOUT);
        if !watchdog.load(Ordering::Acquire) {
            cancel_check();
            eprintln!("FAIL: ML-60 native minimize/restore watchdog expired");
            std::process::exit(FAILURE);
        }
    });
    let observed = started.clone();
    let (service, _library) = library().expect("Isolated fixture library");
    let app = crate::desktop_builder_with_library(true, service)
        .on_page_load(move |webview, payload| {
            if payload.event() != tauri::webview::PageLoadEvent::Finished
                || observed.swap(true, Ordering::AcqRel)
            {
                return;
            }
            let app = webview.app_handle().clone();
            std::thread::spawn(move || {
                let window = app
                    .get_webview_window(crate::MAIN_WINDOW_LABEL)
                    .expect("Owned main window");
                let session = app.state::<Arc<Session>>().inner().clone();
                // Page readiness follows Tauri setup; build() itself does not guarantee that managed session state exists.
                assert!(CHECK_SESSION.set(session.clone()).is_ok());
                if let Err(error) = check(window, session) {
                    cancel_check();
                    eprintln!("FAIL: {error}");
                    std::process::exit(FAILURE);
                }
            });
        })
        .build(tauri::generate_context!())
        .expect("Native minimize fixture app");
    let result = app.run_return(|_, _| {});
    finished.store(true, Ordering::Release);
    assert_eq!(result, SUCCESS, "Native fixture must exit normally");
    assert!(started.load(Ordering::Acquire), "Real main page must load");
    eprintln!(
        "PASS: real saved playback minimizes/restores, remains responsive, and stops normally"
    );
}
