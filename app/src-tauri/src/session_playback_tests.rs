//! Saved-library playback through session commands and real repository reads, substituting only desktop effects.
use super::*;
use crate::input::{Event, MouseButton};
use crate::recording::test_support::{self, Folder};
use crate::shortcuts::Availability;
use std::sync::atomic::AtomicUsize;

const FAILURE: &str = "Simulated native rejection";
const END: Duration = Duration::from_millis(40);
const LONG_WAIT: Duration = Duration::from_secs(60);
const TIMEOUT: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(1);
const NONDEFAULT_SPEED: f64 = 2.0;
const NONDEFAULT_RUNS: u64 = 3;
const WHEEL: i32 = -30;
const PREPARATION_WAIT: Duration = Duration::from_millis(10);
const FIRST_INJECTION: usize = 1;
const REJECTED_BUTTON: usize = 2;
const THROUGH_MOVEMENT: usize = 4;
const MOVE_OFFSET: i32 = -50;
const FILE_CHANGE: &[u8] = b"external file modification";
const OTHER_MACRO_NAME: &str = "Selection changed before release";
const OUTSIDE_DISPLAY_X: i32 = 0;
const GAP_X: i32 = 50;
const SECOND_DISPLAY_X: i32 = 100;
const SECOND_DISPLAY_Y: i32 = -1080;
const LAST_SECOND_X: i32 = 2019;
const LAST_SECOND_Y: i32 = -1;
const LAST_FIRST_X: i32 = -1;
const LAST_FIRST_Y: i32 = 1079;
const DISPLAY_SCALES: [f64; 4] = [1.0, 1.25, 1.5, 1.75];
const RAPID_REPEAT_RUNS: usize = 128;
const HELD_RELEASE_COUNT: usize = 2;
const MONITOR_ID: &str = "windows-monitor-path-v1:session-test";
const MONITOR_NAME: &str = "Session test monitor";
const LANDSCAPE: u32 = 1;
const MOVED_ORIGIN_X: i32 = -3000;
const MOVED_ORIGIN_Y: i32 = -1080;
const MOVED_TARGET_X: i32 = -1100;
const MOVED_TARGET_Y: i32 = -980;
const UNUSED_MONITOR_ID: &str = "windows-monitor-path-v1:unused-session-test";
const CHANGED_SCALE: f64 = 2.0;
const PORTRAIT: u32 = 2;
const OBSERVATION_FAILED: &str = "Simulated display observation failure";
const THIRD_MONITOR_ID: &str = "windows-monitor-path-v1:third-session-test";
const SECOND_MONITOR_ORIGIN: i32 = 0;
const THIRD_MONITOR_ORIGIN: i32 = 1920;
const SECOND_MONITOR_POINT: i32 = 100;
const THIRD_MONITOR_POINT: i32 = 2000;
const THIRD_MONITOR_LOCAL_POINT: i32 = 80;
const SECOND_MONITOR_MOVED_POINT: i32 = -2900;
const MOVED_DRAG_POINT_X: i32 = -1150;
const MAP_REPEAT_RUNS: u64 = 2;
const MAP_REPEAT_INTERVAL_MS: u64 = 200;
type Callback = Box<dyn FnOnce() + Send>;

#[test]
/// A missing initial selection may be supplied while F10 is held; playback still begins only on release.
fn global_play_accepts_selection_created_while_held() {
    use crate::session_control::ControlRequest;
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    session.refresh().expect("Idle");
    ControlRequest::PlayPress
        .receive(&session)
        .expect("No selection on press");
    session
        .select_macro(Some(desktop.id.clone()))
        .expect("Selection before release");
    ControlRequest::PlayRelease
        .receive(&session)
        .expect("Release")
        .expect("Play")
        .execute(&session)
        .expect("Playback starts");
    completed(&session);
    assert_eq!(
        *desktop.events.lock().expect("Events"),
        repeated_kinds(&events())
    );
}

#[test]
/// Another physical hold still rejects global Play immediately; releasing that input cannot create a delayed run.
fn global_play_preserves_physical_hold_preconditions() {
    use crate::session_control::ControlRequest;
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    session.refresh().expect("Idle");
    session
        .select_macro(Some(desktop.id.clone()))
        .expect("Select");
    ControlRequest::PlayPress.receive(&session).expect("Press");
    desktop.physical_hold.store(true, Ordering::Release);
    let result = ControlRequest::PlayRelease
        .receive(&session)
        .expect("Release")
        .expect("Play request")
        .execute(&session);
    assert_eq!(result.err().as_deref(), Some(crate::playback::INPUT_HELD));
    desktop.physical_hold.store(false, Ordering::Release);
    session.refresh().expect("No automatic retry");
    assert!(desktop.events.lock().expect("No injections").is_empty());
}

#[test]
/// Global Play binds selection on release and uses the same saved playback workflow as GUI Play.
fn global_play_uses_selection_at_release() {
    use crate::session_control::ControlRequest;
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    session.refresh().expect("Idle shortcuts");
    session
        .select_macro(Some(desktop.id.clone()))
        .expect("Initial selection");
    let arm = ControlRequest::PlayPress
        .receive(&session)
        .expect("F10 down");
    assert_eq!(
        session.snapshot().expect("Before release").phase,
        Phase::Idle
    );
    if let Some(arm) = arm {
        arm.execute(&session).expect("Arm Stop");
    }
    let selected_id = desktop.another_macro();
    session
        .select_macro(Some(selected_id))
        .expect("Select before release");
    ControlRequest::PlayRelease
        .receive(&session)
        .expect("F10 release")
        .expect("Accepted Play")
        .execute(&session)
        .expect("Start playback");
    completed(&session);
    assert!(desktop
        .snapshots
        .lock()
        .expect("Played selection")
        .iter()
        .any(|snapshot| snapshot.macro_name.as_deref() == Some(OTHER_MACRO_NAME)));
    assert_eq!(
        *desktop.events.lock().expect("Dispatched events"),
        repeated_kinds(&events())
    );
}

#[test]
/// An intervening Configure operation cancels the held gesture even if idle returns before key-up.
fn global_play_does_not_survive_an_intervening_editor() {
    use crate::session_control::ControlRequest;
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    session.refresh().expect("Idle shortcuts");
    session
        .select_macro(Some(desktop.id.clone()))
        .expect("Select macro");
    ControlRequest::PlayPress
        .receive(&session)
        .expect("F10 down");
    session
        .editor_operation(|| Ok::<_, String>(()))
        .expect("Editor allowed")
        .expect("Editor opened");
    session.refresh().expect("Editor closed and idle restored");
    ControlRequest::PlayRelease
        .receive(&session)
        .expect("F10 up")
        .expect("Refresh feedback")
        .execute(&session)
        .expect("No playback");
    assert_eq!(session.snapshot().expect("Idle").phase, Phase::Idle);
    assert!(desktop.events.lock().expect("No injections").is_empty());
}

#[test]
/// Submitting a new Save while F10 is held invalidates the gesture, even if Save finishes before release.
fn global_play_new_name_save_invalidates_hold() {
    use crate::session_control::ControlRequest;
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    session.refresh().expect("Idle");
    session
        .select_macro(Some(desktop.id.clone()))
        .expect("Select");
    ControlRequest::PlayPress
        .receive(&session)
        .expect("Press before Save");
    let mut save = session.begin_rename().expect("Intervening Save");
    assert!(!save
        .finish(true)
        .expect("Save finishes without deferred playback"));
    ControlRequest::PlayRelease
        .receive(&session)
        .expect("Release after Save")
        .expect("Refresh")
        .execute(&session)
        .expect("No playback");
    assert_eq!(session.snapshot().expect("Idle").phase, Phase::Idle);
    assert!(desktop.events.lock().expect("No injections").is_empty());
}

#[test]
/// A pending name Save retains the release-selected identity even when selection changes before the worker runs.
fn global_play_rename_wait_freezes_release_selection() {
    use crate::session_control::ControlRequest;
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    session.refresh().expect("Idle");
    let mut save = session.begin_rename().expect("Submitted Save");
    session
        .select_macro(Some(desktop.another_macro()))
        .expect("Release selection");
    ControlRequest::PlayPress.receive(&session).expect("Press");
    let job = ControlRequest::PlayRelease
        .receive(&session)
        .expect("Release")
        .expect("Deferred start");
    session
        .select_macro(Some(desktop.id.clone()))
        .expect("Later selection");
    assert!(session.snapshot().expect("Waiting").deferred_start);
    assert!(ControlRequest::PlayPress
        .receive(&session)
        .expect("Repeated start")
        .is_none());
    assert!(save.finish(false).expect("Failed Save yields to playback"));
    job.execute(&session).expect("Deferred playback");
    completed(&session);
    assert!(desktop
        .snapshots
        .lock()
        .expect("Published names")
        .iter()
        .any(|snapshot| snapshot.macro_name.as_deref() == Some(OTHER_MACRO_NAME)));
}

#[test]
/// F8 cancels the unfinished F10 gesture and a release-accepted rename wait without aborting the submitted Save.
fn global_play_stop_cancels_gesture_and_deferred_start() {
    use crate::session_control::ControlRequest;
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    session.refresh().expect("Idle");
    session
        .select_macro(Some(desktop.id.clone()))
        .expect("Selected macro");
    ControlRequest::PlayPress.receive(&session).expect("Press");
    session.stop().expect("Stop gesture");
    ControlRequest::PlayRelease
        .receive(&session)
        .expect("Release after Stop")
        .expect("Refresh")
        .execute(&session)
        .expect("No start");
    let mut save = session.begin_rename().expect("Submitted Save");
    ControlRequest::PlayPress
        .receive(&session)
        .expect("Fresh press");
    let job = ControlRequest::PlayRelease
        .receive(&session)
        .expect("Release")
        .expect("Deferred start");
    session.signal_stop(false).expect("Stop waiting playback");
    assert!(!save.finish(true).expect("Save still finishes"));
    job.execute(&session).expect("Cancelled request resolves");
    assert_eq!(session.snapshot().expect("Idle").phase, Phase::Idle);
    assert!(desktop.events.lock().expect("No injections").is_empty());
    assert!(session.snapshot().expect("No false toast").notice.is_none());
}

/// Desktop-effects substitute with an isolated real library; it never sends input to the owner's desktop.
struct Desktop {
    folder: Folder,
    id: String,
    events: Mutex<Vec<EventKind>>,
    releases: Mutex<Vec<Held>>,
    snapshots: Mutex<Vec<Snapshot>>,
    physical_hold: AtomicBool,
    environment_changed: AtomicBool,
    compact: AtomicBool,
    fail_injection: AtomicUsize,
    fail_release: AtomicBool,
    callback_at: AtomicUsize,
    on_entry: Mutex<Option<Callback>>,
    on_inject: Mutex<Option<Callback>>,
    on_rejection: Mutex<Option<Callback>>,
    live_displays: Mutex<Result<Vec<crate::macro_format::Display>, String>>,
    display_revision: std::sync::atomic::AtomicU64,
    display_queries: AtomicUsize,
    on_observe: Mutex<Option<Callback>>,
}
impl Desktop {
    /// Commits a second distinguishable saved macro for release-time and deferred selection tests.
    fn another_macro(&self) -> String {
        let mut recording = Recording::new(test_support::environment()).expect("Second recording");
        recording.document.name = OTHER_MACRO_NAME.into();
        let mut capture = Capture::default();
        capture.events = events();
        capture.duration = END;
        recording.freeze(&capture).expect("Recording must freeze");
        recording.document.playback.speed = NONDEFAULT_SPEED;
        recording.document.playback.repeat_mode = crate::macro_format::RepeatMode::Fixed;
        recording.document.playback.total_runs = NONDEFAULT_RUNS;
        self.folder
            .repository
            .save_recording(&mut recording)
            .expect("Second commit");
        recording.document.id
    }
    /// Persists a known stream with nondefault speed/repeat properties for the real selected-ID command boundary.
    fn new(events: Vec<Event>, duration: Duration) -> Arc<Self> {
        Self::with_environment(events, duration, test_support::environment())
    }
    /// Saves fixture events against explicit original monitor surfaces, without observing the user's current desktop.
    fn with_environment(
        events: Vec<Event>,
        duration: Duration,
        environment: RecordingEnvironment,
    ) -> Arc<Self> {
        let folder = Folder::new();
        let live_displays = environment.displays.clone();
        let mut recording = Recording::new(environment).expect("Fixture recording");
        let mut capture = Capture::default();
        capture.events = events;
        capture.duration = duration;
        recording.freeze(&capture).expect("Recording must freeze");
        recording.document.playback.speed = NONDEFAULT_SPEED;
        recording.document.playback.repeat_mode = crate::macro_format::RepeatMode::Fixed;
        recording.document.playback.total_runs = NONDEFAULT_RUNS;
        folder
            .repository
            .save_recording(&mut recording)
            .expect("Fixture commit");
        Arc::new(Self {
            folder,
            id: recording.document.id,
            events: Mutex::new(Vec::new()),
            releases: Mutex::new(Vec::new()),
            snapshots: Mutex::new(Vec::new()),
            physical_hold: AtomicBool::new(false),
            environment_changed: AtomicBool::new(false),
            compact: AtomicBool::new(false),
            fail_injection: AtomicUsize::new(usize::MAX),
            fail_release: AtomicBool::new(false),
            callback_at: AtomicUsize::new(FIRST_INJECTION),
            on_entry: Mutex::new(None),
            on_inject: Mutex::new(None),
            on_rejection: Mutex::new(None),
            live_displays: Mutex::new(Ok(live_displays)),
            display_revision: std::sync::atomic::AtomicU64::new(0),
            display_queries: AtomicUsize::new(0),
            on_observe: Mutex::new(None),
        })
    }
    /// Starts the same selected-ID, arrival-bound workflow invoked by real Play and double click.
    fn play(&self, session: &Arc<Session>) -> Result<Snapshot, String> {
        session.play_macro_requested(session.start_request()?.ok_or(ACTIVE_SESSION)?, &self.id)
    }
    /// Commits fixture properties through the repository's real validation and atomic property-save interface.
    fn configure(&self, change: impl FnOnce(&mut crate::macro_format::PlaybackProperties)) {
        let mut document = self
            .folder
            .repository
            .read(&self.id)
            .expect("Saved fixture");
        change(&mut document.playback);
        self.folder
            .repository
            .save_properties(&self.id, &document.name, &document.playback)
            .expect("Configured fixture");
    }
}
impl Platform for Desktop {
    /// Substitutes OS display observation while exercising the real session mapping and validation.
    fn playback_displays(&self) -> Result<Vec<crate::macro_format::Display>, String> {
        self.display_queries.fetch_add(1, Ordering::AcqRel);
        let observed = self.live_displays.lock().unwrap().clone();
        let callback = self.on_observe.lock().unwrap().take();
        if let Some(callback) = callback {
            callback();
        }
        observed
    }
    /// Exposes an external topology invalidation without enumerating hardware during event dispatch.
    fn display_revision(&self) -> u64 {
        self.display_revision.load(Ordering::Acquire)
    }
    /// Uses the real bounded decoder, ID association and external-change fingerprint guard.
    fn playback(&self, id: &str) -> Result<MacroDocument, String> {
        self.folder.repository.read(id)
    }
    /// Models a physical-held startup snapshot without changing the desktop.
    fn playback_ready(&self) -> Result<(), String> {
        if self.physical_hold.load(Ordering::Acquire) {
            Err(crate::playback::INPUT_HELD.into())
        } else {
            Ok(())
        }
    }
    /// Changes only when the fixture explicitly changes semantic layout; screen power is irrelevant.
    fn check_playback_environment(&self, _: &RecordingEnvironment) -> Result<(), String> {
        if self.environment_changed.load(Ordering::Acquire) {
            Err(crate::playback::ENVIRONMENT_CHANGED.into())
        } else {
            Ok(())
        }
    }
    /// Supplies external operation ownership; session phase/generation still enforce all session exclusion.
    fn reserve(&self) -> Result<Box<dyn Send>, String> {
        Ok(Box::new(()))
    }
    /// Library discovery is complete and no editor is open in this fixture.
    fn available(&self) -> bool {
        true
    }
    /// Makes both global shortcuts available without registering anything on Windows.
    fn shortcuts(&self, _: bool, _: bool) -> Result<Availability, String> {
        Ok(Availability {
            record: true,
            play: true,
            stop: true,
        })
    }
    /// Tracks placement and optionally exercises a real Stop/suspend while compact entry is still pending.
    fn view(&self, compact: bool) -> Result<(), String> {
        self.compact.store(compact, Ordering::Release);
        if compact {
            let callback = self.on_entry.lock().expect("Entry callback").take();
            if let Some(callback) = callback {
                callback();
            }
        }
        Ok(())
    }
    /// Uses fixture coordinates without reading the shared cursor.
    fn cursor(&self) -> (i32, i32) {
        (test_support::TEST_X, test_support::TEST_Y)
    }
    /// Records successful transitions and can reject a selected event without granting ownership of that transition.
    fn inject(&self, kind: &EventKind) -> Result<(), String> {
        let mut events = self.events.lock().expect("Injected events");
        if events.len() == self.fail_injection.load(Ordering::Acquire) {
            drop(events);
            let callback = self
                .on_rejection
                .lock()
                .expect("Injection rejection callback")
                .take();
            if let Some(callback) = callback {
                callback();
            }
            return Err(FAILURE.into());
        }
        events.push(kind.clone());
        let count = events.len();
        drop(events);
        if count == self.callback_at.load(Ordering::Acquire) {
            let callback = self.on_inject.lock().expect("Injection callback").take();
            if let Some(callback) = callback {
                callback();
            }
        }
        Ok(())
    }
    /// Retains failed releases for Retry and records only successful session-owned releases.
    fn release(&self, held: Held) -> Result<(), String> {
        if self.fail_release.load(Ordering::Acquire) {
            return Err(FAILURE.into());
        }
        self.releases.lock().expect("Owned releases").push(held);
        Ok(())
    }
    /// Observes only the public backend snapshot, including elapsed time and selected macro name.
    fn publish(&self, snapshot: Snapshot) {
        self.snapshots.lock().expect("Snapshots").push(snapshot);
    }
}

/// Builds monitor-local metadata while leaving raw fixture input in desktop pixels for real recording conversion.
fn monitor_environment() -> RecordingEnvironment {
    let mut environment = test_support::environment();
    environment.coordinate_space = crate::macro_format::MONITOR_COORDINATES.into();
    environment.displays[0].identity = Some(crate::macro_format::DisplayIdentity {
        id: MONITOR_ID.into(),
        name: MONITOR_NAME.into(),
        orientation: LANDSCAPE,
        extra: Default::default(),
    });
    environment
}

#[test]
/// Moving a required monitor during a hold translates later input to its new origin and preserves cleanup ownership.
fn monitor_local_playback_follows_current_origin_during_a_hold() {
    let transitions = vec![
        Event {
            at: Duration::ZERO,
            kind: EventKind::Mouse {
                button: MouseButton::Left,
                down: true,
                x: test_support::TEST_X,
                y: test_support::TEST_Y,
            },
        },
        Event {
            at: Duration::ZERO,
            kind: EventKind::Mouse {
                button: MouseButton::Left,
                down: false,
                x: test_support::TEST_X,
                y: test_support::TEST_Y,
            },
        },
    ];
    let desktop = Desktop::with_environment(transitions.clone(), END, monitor_environment());
    desktop.configure(|settings| settings.repeat_mode = crate::macro_format::RepeatMode::Once);
    let session = Session::new(desktop.clone());
    let weak = Arc::downgrade(&session);
    let changed = desktop.clone();
    *desktop.on_inject.lock().unwrap() = Some(Box::new(move || {
        let mut displays = monitor_environment().displays;
        displays[0].x = MOVED_ORIGIN_X;
        displays[0].y = MOVED_ORIGIN_Y;
        *changed.live_displays.lock().unwrap() = Ok(displays);
        changed.display_revision.fetch_add(1, Ordering::AcqRel);
        weak.upgrade().unwrap().refresh().unwrap();
    }));
    desktop.play(&session).expect("Compatible local playback");
    let result = completed(&session);
    assert_eq!(result.message, crate::playback::COMPLETE);
    assert_eq!(
        *desktop.events.lock().unwrap(),
        [
            transitions[0].kind.clone(),
            EventKind::Mouse {
                button: MouseButton::Left,
                down: false,
                x: MOVED_TARGET_X,
                y: MOVED_TARGET_Y
            }
        ]
    );
    assert!(desktop.releases.lock().unwrap().is_empty());
}

#[test]
/// A transient per-display identity read failure can recover before mouse dispatch without cancelling keys or restarting playback.
fn temporary_identity_observation_recovers_before_mouse_deadline() {
    let desktop = Desktop::with_environment(events(), END, monitor_environment());
    let session = Session::new(desktop.clone());
    let weak = Arc::downgrade(&session);
    let changed = desktop.clone();
    *desktop.on_inject.lock().unwrap() = Some(Box::new(move || {
        let mut unreadable = monitor_environment().displays;
        unreadable[0].identity = None;
        *changed.live_displays.lock().unwrap() = Ok(unreadable);
        let session = weak.upgrade().unwrap();
        session.refresh().unwrap();
        *changed.live_displays.lock().unwrap() = Ok(monitor_environment().displays);
        session.refresh().unwrap();
    }));
    desktop.play(&session).expect("Initial required map");
    let result = completed(&session);
    assert_eq!(result.message, crate::playback::COMPLETE);
    assert_eq!(*desktop.events.lock().unwrap(), repeated_kinds(&events()));
}

#[test]
/// Removing or changing an unused same-model monitor and reversing enumeration never interrupts required-display playback.
fn unused_monitor_changes_and_enumeration_order_do_not_interrupt_playback() {
    let mut recorded = monitor_environment();
    let mut unused = recorded.displays[0].clone();
    unused.x = 0;
    unused.identity.as_mut().unwrap().id = UNUSED_MONITOR_ID.into();
    recorded.displays.push(unused.clone());
    unused.scale_factor = CHANGED_SCALE;
    unused.identity.as_mut().unwrap().orientation = PORTRAIT;
    let required = recorded.displays[0].clone();
    for current in [vec![required.clone()], vec![unused, required]] {
        let desktop = Desktop::with_environment(events(), END, recorded.clone());
        let session = Session::new(desktop.clone());
        let weak = Arc::downgrade(&session);
        let changed = desktop.clone();
        *desktop.on_inject.lock().unwrap() = Some(Box::new(move || {
            *changed.live_displays.lock().unwrap() = Ok(current);
            changed.display_revision.fetch_add(1, Ordering::AcqRel);
            weak.upgrade().unwrap().refresh().unwrap();
        }));
        desktop.play(&session).unwrap();
        assert_eq!(completed(&session).message, crate::playback::COMPLETE);
        assert_eq!(*desktop.events.lock().unwrap(), repeated_kinds(&events()));
    }
}

#[test]
/// Missing/ambiguous identities and incompatible required modes refuse startup before even the keyboard prefix.
fn required_display_identity_and_modes_are_checked_before_input() {
    let original = monitor_environment().displays[0].clone();
    let mut scale = original.clone();
    scale.scale_factor = CHANGED_SCALE;
    let mut resolution = original.clone();
    resolution.width += 1;
    let mut rotation = original.clone();
    rotation.identity.as_mut().unwrap().orientation = PORTRAIT;
    let mut other_identity = original.clone();
    other_identity.identity.as_mut().unwrap().id = UNUSED_MONITOR_ID.into();
    for current in [
        Vec::new(),
        vec![original.clone(), original],
        vec![scale],
        vec![resolution],
        vec![rotation],
        vec![other_identity],
    ] {
        let desktop = Desktop::with_environment(events(), END, monitor_environment());
        *desktop.live_displays.lock().unwrap() = Ok(current);
        let session = Session::new(desktop.clone());
        assert!(desktop.play(&session).is_err());
        assert!(desktop.events.lock().unwrap().is_empty());
    }
}

#[test]
/// Known invalidation and unrecovered observation failures stop before mouse input, retaining and releasing only accepted keys.
fn unverifiable_map_stops_at_mouse_dispatch_without_stale_input() {
    for failed_query in [false, true] {
        let desktop = Desktop::with_environment(events(), END, monitor_environment());
        let session = Session::new(desktop.clone());
        let weak = Arc::downgrade(&session);
        let changed = desktop.clone();
        *desktop.on_inject.lock().unwrap() = Some(Box::new(move || {
            changed.display_revision.fetch_add(1, Ordering::AcqRel);
            if failed_query {
                *changed.live_displays.lock().unwrap() = Err(OBSERVATION_FAILED.into());
                weak.upgrade().unwrap().refresh().unwrap();
            }
        }));
        desktop.play(&session).unwrap();
        assert!(completed(&session)
            .message
            .contains(crate::playback_displays::UNVERIFIABLE));
        assert_eq!(desktop.events.lock().unwrap().len(), REJECTED_BUTTON);
        assert_eq!(
            *desktop.releases.lock().unwrap(),
            [Held::Key(
                test_support::TEST_KEY,
                test_support::TEST_SCAN,
                false
            )]
        );
    }
}

#[test]
/// Keyboard-only files neither query displays nor fail because display discovery is unavailable.
fn keyboard_only_playback_has_no_display_prerequisite() {
    let keys = vec![
        Event {
            at: Duration::ZERO,
            kind: test_support::key(true),
        },
        Event {
            at: Duration::ZERO,
            kind: test_support::key(false),
        },
    ];
    let desktop = Desktop::with_environment(keys.clone(), END, monitor_environment());
    *desktop.live_displays.lock().unwrap() = Err(OBSERVATION_FAILED.into());
    let session = Session::new(desktop.clone());
    desktop.play(&session).unwrap();
    assert_eq!(completed(&session).message, crate::playback::COMPLETE);
    assert_eq!(*desktop.events.lock().unwrap(), repeated_kinds(&keys));
    assert_eq!(desktop.display_queries.load(Ordering::Acquire), 0);
}

#[test]
/// Removing a required display during a long event wait cancels promptly and releases accepted held input.
fn required_display_loss_during_wait_releases_owned_keys() {
    let mut source = events();
    for event in &mut source[FIRST_INJECTION..] {
        event.at = LONG_WAIT;
    }
    let desktop = Desktop::with_environment(source, LONG_WAIT, monitor_environment());
    let session = Session::new(desktop.clone());
    let weak = Arc::downgrade(&session);
    let changed = desktop.clone();
    *desktop.on_inject.lock().unwrap() = Some(Box::new(move || {
        *changed.live_displays.lock().unwrap() = Ok(Vec::new());
        changed.display_revision.fetch_add(1, Ordering::AcqRel);
        weak.upgrade().unwrap().refresh().unwrap();
    }));
    desktop.play(&session).unwrap();
    let result = completed(&session);
    assert!(result
        .message
        .contains(crate::display_binding::REQUIRED_UNAVAILABLE));
    assert_eq!(desktop.events.lock().unwrap().len(), FIRST_INJECTION);
    assert_eq!(
        *desktop.releases.lock().unwrap(),
        [Held::Key(
            test_support::TEST_KEY,
            test_support::TEST_SCAN,
            false
        )]
    );
}

#[test]
/// Intermediate retained drag samples impose display requirements and each point translates independently across monitors.
fn cross_display_drag_requires_and_translates_every_retained_display() {
    let mut metadata = monitor_environment();
    let mut second = metadata.displays[0].clone();
    second.x = SECOND_MONITOR_ORIGIN;
    second.identity.as_mut().unwrap().id = UNUSED_MONITOR_ID.into();
    let mut third = second.clone();
    third.x = THIRD_MONITOR_ORIGIN;
    third.identity.as_mut().unwrap().id = THIRD_MONITOR_ID.into();
    metadata.displays.extend([second, third]);
    let source = vec![
        Event {
            at: Duration::ZERO,
            kind: EventKind::Mouse {
                button: MouseButton::Left,
                down: true,
                x: test_support::TEST_X,
                y: test_support::TEST_Y,
            },
        },
        Event {
            at: Duration::ZERO,
            kind: EventKind::Move {
                x: THIRD_MONITOR_POINT,
                y: test_support::TEST_Y,
            },
        },
        Event {
            at: Duration::ZERO,
            kind: EventKind::Move {
                x: SECOND_MONITOR_POINT,
                y: test_support::TEST_Y,
            },
        },
        Event {
            at: Duration::ZERO,
            kind: EventKind::Mouse {
                button: MouseButton::Left,
                down: false,
                x: test_support::TEST_X,
                y: test_support::TEST_Y,
            },
        },
    ];
    let desktop = Desktop::with_environment(source.clone(), END, metadata.clone());
    desktop.configure(|settings| settings.repeat_mode = crate::macro_format::RepeatMode::Once);
    let session = Session::new(desktop.clone());
    *desktop.live_displays.lock().unwrap() = Ok(metadata.displays[..REJECTED_BUTTON].to_vec());
    assert!(desktop.play(&session).is_err());
    assert!(desktop.events.lock().unwrap().is_empty());
    metadata.displays[1].x = MOVED_ORIGIN_X;
    metadata.displays[2].x = SECOND_MONITOR_ORIGIN;
    metadata.displays[2].y = MOVED_ORIGIN_Y;
    metadata.displays.reverse();
    *desktop.live_displays.lock().unwrap() = Ok(metadata.displays);
    desktop.play(&session).unwrap();
    assert_eq!(completed(&session).message, crate::playback::COMPLETE);
    assert_eq!(
        *desktop.events.lock().unwrap(),
        [
            source[0].kind.clone(),
            EventKind::Move {
                x: THIRD_MONITOR_LOCAL_POINT,
                y: MOVED_TARGET_Y
            },
            EventKind::Move {
                x: SECOND_MONITOR_MOVED_POINT,
                y: test_support::TEST_Y
            },
            source[3].kind.clone()
        ]
    );
}

#[test]
/// A refreshed map during a repeat interval supplies the next run's targets while preserving run counts and held-input cleanup.
fn repeat_interval_refresh_uses_new_monitor_geometry_for_next_run() {
    let desktop = Desktop::with_environment(events(), END, monitor_environment());
    desktop.configure(|settings| {
        settings.total_runs = MAP_REPEAT_RUNS;
        settings.interval_ms = MAP_REPEAT_INTERVAL_MS;
    });
    let session = Session::new(desktop.clone());
    desktop.play(&session).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    while session.snapshot().unwrap().phase != Phase::Interval {
        assert!(Instant::now() < deadline, "Expected repeat interval");
        std::thread::sleep(POLL);
    }
    let mut current = monitor_environment().displays;
    current[0].x = MOVED_ORIGIN_X;
    current[0].y = MOVED_ORIGIN_Y;
    *desktop.live_displays.lock().unwrap() = Ok(current);
    desktop.display_revision.fetch_add(1, Ordering::AcqRel);
    session.refresh().unwrap();
    assert_eq!(completed(&session).message, crate::playback::COMPLETE);
    let observed = desktop.events.lock().unwrap();
    let split = events().len();
    assert_eq!(observed[..split], repeated_kinds(&events())[..split]);
    assert_eq!(
        observed[split..],
        [
            test_support::key(true),
            test_support::key(true),
            EventKind::Mouse {
                button: MouseButton::Left,
                down: true,
                x: MOVED_TARGET_X,
                y: MOVED_TARGET_Y
            },
            EventKind::Move {
                x: MOVED_DRAG_POINT_X,
                y: MOVED_TARGET_Y
            },
            EventKind::Wheel {
                delta: WHEEL,
                x: MOVED_TARGET_X,
                y: MOVED_TARGET_Y
            },
            test_support::key(false)
        ]
    );
    assert_eq!(
        desktop.releases.lock().unwrap().len(),
        MAP_REPEAT_RUNS as usize
    );
}

#[test]
/// A delayed older native query cannot replace a newer compatible map or stop the current run.
fn late_display_observation_cannot_regress_a_newer_map() {
    for notified in [false, true] {
        let desktop = Desktop::with_environment(events(), END, monitor_environment());
        let session = Session::new(desktop.clone());
        let weak = Arc::downgrade(&session);
        let changed = desktop.clone();
        *desktop.on_inject.lock().unwrap() = Some(Box::new(move || {
            let (started, observed) = std::sync::mpsc::sync_channel(1);
            let (release, resume) = std::sync::mpsc::sync_channel(1);
            *changed.on_observe.lock().unwrap() = Some(Box::new(move || {
                started.send(()).unwrap();
                resume.recv_timeout(TIMEOUT).unwrap();
            }));
            let session = weak.upgrade().unwrap();
            let old_session = session.clone();
            let old = std::thread::spawn(move || old_session.refresh());
            observed.recv_timeout(TIMEOUT).unwrap();
            let mut current = monitor_environment().displays;
            current[0].x = MOVED_ORIGIN_X;
            current[0].y = MOVED_ORIGIN_Y;
            *changed.live_displays.lock().unwrap() = Ok(current);
            if notified {
                changed.display_revision.fetch_add(1, Ordering::AcqRel);
            }
            session.refresh().unwrap();
            release.send(()).unwrap();
            old.join().unwrap().unwrap();
        }));
        desktop.play(&session).unwrap();
        assert_eq!(completed(&session).message, crate::playback::COMPLETE);
        assert!(desktop.events.lock().unwrap().contains(&EventKind::Move {
            x: MOVED_DRAG_POINT_X,
            y: MOVED_TARGET_Y
        }));
    }
}

#[test]
/// A confirmed missing required monitor stops a held-key wait even when another required monitor is temporarily unreadable.
fn confirmed_display_loss_takes_precedence_over_transient_observation_failure() {
    let mut metadata = monitor_environment();
    let mut second = metadata.displays[0].clone();
    second.x = SECOND_MONITOR_ORIGIN;
    second.identity.as_mut().unwrap().id = UNUSED_MONITOR_ID.into();
    metadata.displays.push(second);
    let mut source = events();
    for event in &mut source[FIRST_INJECTION..] {
        event.at = LONG_WAIT;
    }
    source.push(Event {
        at: LONG_WAIT,
        kind: EventKind::Wheel {
            delta: WHEEL,
            x: SECOND_MONITOR_POINT,
            y: test_support::TEST_Y,
        },
    });
    let desktop = Desktop::with_environment(source, LONG_WAIT, metadata);
    let session = Session::new(desktop.clone());
    let weak = Arc::downgrade(&session);
    let changed = desktop.clone();
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    *desktop.on_inject.lock().unwrap() = Some(Box::new(move || {
        let mut current = monitor_environment().displays;
        current[0].scale_factor = 0.0;
        *changed.live_displays.lock().unwrap() = Ok(current);
        send.send(weak.upgrade().unwrap().refresh().unwrap())
            .unwrap();
    }));
    desktop.play(&session).unwrap();
    let observed = receive.recv_timeout(TIMEOUT).unwrap();
    session.stop().unwrap();
    let finished = completed(&session);
    assert_eq!(observed.phase, Phase::Stopping);
    assert!(finished
        .message
        .contains(crate::display_binding::REQUIRED_UNAVAILABLE));
    assert_eq!(desktop.releases.lock().unwrap().len(), FIRST_INJECTION);
}
/// Waits through the public status boundary for worker cleanup, without inspecting session internals.
fn completed(session: &Session) -> Snapshot {
    wait_snapshot(session, |snapshot| {
        snapshot.phase == Phase::Idle || snapshot.cleanup_failed
    })
}
/// Polls the public command snapshot for an expected lifecycle observation without relying on progress-event frequency.
fn wait_snapshot(session: &Session, expected: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let snapshot = session.snapshot().expect("Session snapshot");
        if expected(&snapshot) {
            return snapshot;
        }
        assert!(Instant::now() < deadline, "Playback cleanup timed out");
        std::thread::sleep(POLL);
    }
}
/// Returns a representative ordered held-drag/wheel stream, including repeated keys and equal timestamps.
fn events() -> Vec<Event> {
    [
        test_support::key(true),
        test_support::key(true),
        EventKind::Mouse {
            button: MouseButton::Left,
            down: true,
            x: test_support::TEST_X,
            y: test_support::TEST_Y,
        },
        EventKind::Move {
            x: test_support::TEST_X + MOVE_OFFSET,
            y: test_support::TEST_Y,
        },
        EventKind::Wheel {
            delta: WHEEL,
            x: test_support::TEST_X,
            y: test_support::TEST_Y,
        },
        test_support::key(false),
    ]
    .into_iter()
    .map(|kind| Event {
        at: Duration::ZERO,
        kind,
    })
    .collect()
}

/// Returns the expected verbatim stream for the fixture's fixed total, independently of scheduling implementation.
fn repeated_kinds(source: &[Event]) -> Vec<EventKind> {
    source
        .iter()
        .cycle()
        .take(source.len() * NONDEFAULT_RUNS as usize)
        .map(|event| event.kind.clone())
        .collect()
}

#[test]
/// Saved fixed-count playback repeats its stable stream and releases each end-held drag without changing properties.
fn saved_playback_repeats_and_releases_each_run_held_input() {
    let source = events();
    let desktop = Desktop::new(source.clone(), END);
    let session = Session::new(desktop.clone());
    desktop.play(&session).expect("Selected playback starts");
    let final_state = completed(&session);
    assert_eq!(final_state.message, crate::playback::COMPLETE);
    assert!(!final_state.unsaved);
    assert_eq!(final_state.run, crate::playback::FIRST_RUN);
    assert_eq!(final_state.total_runs, Some(crate::playback::FIRST_RUN));
    assert!(desktop
        .snapshots
        .lock()
        .expect("Snapshots")
        .iter()
        .any(|snapshot| snapshot.phase == Phase::Playing
            && snapshot.macro_name.is_some()
            && !snapshot.unsaved));
    assert_eq!(
        *desktop.events.lock().expect("Events"),
        repeated_kinds(&source)
    );
    assert_eq!(
        *desktop.releases.lock().expect("Releases"),
        (0..NONDEFAULT_RUNS)
            .map(|_| Held::Button(MouseButton::Left))
            .collect::<Vec<_>>()
    );
    assert!(!desktop.compact.load(Ordering::Acquire));
    let persisted = desktop
        .folder
        .repository
        .read(&desktop.id)
        .expect("Original file");
    assert_eq!(persisted.playback.speed, NONDEFAULT_SPEED);
    assert_eq!(persisted.playback.total_runs, NONDEFAULT_RUNS);
}

#[test]
/// Held physical input and changed environments refuse startup before ordinary dispatch; rejection never retries automatically.
fn saved_playback_rejects_interfering_startup_state() {
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    desktop.physical_hold.store(true, Ordering::Release);
    assert_eq!(
        desktop.play(&session).err().as_deref(),
        Some(crate::playback::INPUT_HELD)
    );
    desktop.physical_hold.store(false, Ordering::Release);
    desktop.environment_changed.store(true, Ordering::Release);
    assert_eq!(
        desktop.play(&session).err().as_deref(),
        Some(crate::playback::ENVIRONMENT_CHANGED)
    );
    assert!(desktop.events.lock().expect("Events").is_empty());
    assert_eq!(session.snapshot().expect("Snapshot").phase, Phase::Idle);
}

#[test]
/// An unreachable later mouse target refuses the whole run before an earlier key can dispatch, preserving the valid file.
fn invalid_saved_target_prevents_even_the_keyboard_prefix() {
    let source = vec![
        Event {
            at: Duration::ZERO,
            kind: test_support::key(true),
        },
        Event {
            at: END,
            kind: EventKind::Mouse {
                button: MouseButton::Left,
                down: true,
                x: OUTSIDE_DISPLAY_X,
                y: test_support::TEST_Y,
            },
        },
    ];
    let desktop = Desktop::new(source, END);
    let original = desktop
        .folder
        .repository
        .read(&desktop.id)
        .expect("Valid saved macro");
    let session = Session::new(desktop.clone());
    assert!(desktop.play(&session).is_err());
    assert!(desktop.events.lock().expect("Events").is_empty());
    assert!(!desktop.compact.load(Ordering::Acquire));
    assert_eq!(session.snapshot().expect("Snapshot").phase, Phase::Idle);
    let retained = desktop
        .folder
        .repository
        .read(&desktop.id)
        .expect("Preserved macro");
    assert_eq!(
        serde_json::to_value(original).expect("Original document"),
        serde_json::to_value(retained).expect("Retained document")
    );
}

/// Creates two offset monitor surfaces with a real gap inside their shared virtual-desktop rectangle.
fn offset_displays(scale: f64) -> RecordingEnvironment {
    let mut environment = test_support::environment();
    environment.displays.push(crate::macro_format::Display {
        identity: None,
        x: SECOND_DISPLAY_X,
        y: SECOND_DISPLAY_Y,
        width: test_support::TEST_WIDTH,
        height: test_support::TEST_HEIGHT,
        scale_factor: scale,
        extra: Default::default(),
    });
    environment
}

/// Builds a valid held-button prefix followed by one positioned action, retaining a keyboard event before the target.
fn positioned_source(kind: EventKind) -> Vec<Event> {
    [
        test_support::key(true),
        EventKind::Mouse {
            button: MouseButton::Left,
            down: true,
            x: test_support::TEST_X,
            y: test_support::TEST_Y,
        },
        kind,
    ]
    .into_iter()
    .map(|kind| Event {
        at: Duration::ZERO,
        kind,
    })
    .collect()
}

/// Provides all positioned v1 variants so no release, drag point or wheel can bypass whole-run targeting validation.
fn positioned_kinds(x: i32, y: i32) -> [EventKind; 4] {
    [
        EventKind::Mouse {
            button: MouseButton::Left,
            down: true,
            x,
            y,
        },
        EventKind::Mouse {
            button: MouseButton::Left,
            down: false,
            x,
            y,
        },
        EventKind::Move { x, y },
        EventKind::Wheel { delta: WHEEL, x, y },
    ]
}

#[test]
/// Every positioned event rejects gaps, exclusive monitor edges and extreme signed coordinates before any keyboard or button dispatch.
fn all_mouse_targets_reject_unreachable_recorded_pixels() {
    for (x, y) in [
        (GAP_X, test_support::TEST_Y),
        (OUTSIDE_DISPLAY_X, test_support::TEST_Y),
        (SECOND_DISPLAY_X, 0),
        (i32::MIN, test_support::TEST_Y),
        (test_support::TEST_X, i32::MAX),
    ] {
        for kind in positioned_kinds(x, y) {
            let desktop = Desktop::with_environment(
                positioned_source(kind),
                END,
                offset_displays(test_support::TEST_SCALE),
            );
            let session = Session::new(desktop.clone());
            let error = desktop
                .play(&session)
                .err()
                .expect("Unreachable target blocks startup");
            assert!(error.contains(crate::playback::INVALID_TARGET));
            assert!(desktop.events.lock().expect("Events").is_empty());
            assert!(desktop.releases.lock().expect("Releases").is_empty());
        }
    }
}

#[test]
/// Inclusive origins and last physical pixels replay verbatim on negative/offset monitors at supported scale factors.
fn valid_monitor_pixels_replay_without_dpi_remapping() {
    for scale in DISPLAY_SCALES {
        for (x, y) in [
            (test_support::TEST_DISPLAY_X, 0),
            (LAST_FIRST_X, LAST_FIRST_Y),
            (SECOND_DISPLAY_X, SECOND_DISPLAY_Y),
            (LAST_SECOND_X, LAST_SECOND_Y),
        ] {
            let source = positioned_source(EventKind::Wheel { delta: WHEEL, x, y });
            let desktop =
                Desktop::with_environment(source.clone(), Duration::ZERO, offset_displays(scale));
            let session = Session::new(desktop.clone());
            desktop
                .play(&session)
                .expect("Valid physical targets start");
            assert_eq!(completed(&session).message, crate::playback::COMPLETE);
            assert_eq!(
                *desktop.events.lock().expect("Events"),
                repeated_kinds(&source)
            );
        }
    }
}

#[test]
/// A partial positioned-action rejection stops later actions and retains prior holds until cleanup succeeds.
fn injection_failure_retains_owned_cleanup_for_retry() {
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    desktop
        .fail_injection
        .store(REJECTED_BUTTON, Ordering::Release);
    desktop.fail_release.store(true, Ordering::Release);
    desktop.play(&session).expect("Start");
    let failed = completed(&session);
    assert_eq!(failed.phase, Phase::Stopping);
    assert!(failed.cleanup_failed);
    assert!(desktop.play(&session).is_err());
    desktop.fail_release.store(false, Ordering::Release);
    let stopped = session.stop().expect("Retry cleanup");
    assert!(stopped.message.contains(FAILURE));
    assert_eq!(
        desktop.events.lock().expect("Events").len(),
        REJECTED_BUTTON
    );
    assert_eq!(
        *desktop.releases.lock().expect("Releases"),
        [Held::Key(
            test_support::TEST_KEY,
            test_support::TEST_SCAN,
            false
        )]
    );
}

#[test]
/// Suspend received inside a native injection must remain visible when that injection later rejects and cleanup finishes.
fn suspend_during_rejected_injection_preserves_interruption_context() {
    for failed_cleanup in [false, true] {
        let desktop = Desktop::new(events(), END);
        let session = Session::new(desktop.clone());
        desktop
            .fail_injection
            .store(FIRST_INJECTION, Ordering::Release);
        desktop
            .fail_release
            .store(failed_cleanup, Ordering::Release);
        let weak = Arc::downgrade(&session);
        *desktop.on_rejection.lock().expect("Suspension fixture") = Some(Box::new(
            // Signals cancellation during the real platform injection call, before its failure reaches the playback worker.
            move || {
                let session = weak.upgrade().expect("Playback owner");
                session.signal_stop(true).expect("Suspend during injection");
                assert!(session
                    .snapshot()
                    .expect("Suspend received")
                    .message
                    .contains(SUSPEND_INTERRUPTED));
            },
        ));
        desktop.play(&session).expect("Start playback");
        let mut stopped = completed(&session);
        if failed_cleanup {
            assert!(stopped.cleanup_failed);
            assert!(stopped.message.contains(SUSPEND_INTERRUPTED));
            desktop.fail_release.store(false, Ordering::Release);
            stopped = session.stop().expect("Retry owned-input cleanup");
        }
        assert_eq!(stopped.phase, Phase::Idle);
        assert!(stopped.message.contains(FAILURE));
        assert!(
            stopped.message.contains(REPLAY_INTERRUPTED),
            "Suspension context lost: {}",
            stopped.message
        );
        assert_eq!(
            session.refresh().expect("Wake refresh").message,
            stopped.message
        );
        assert_eq!(
            desktop.events.lock().expect("Accepted events").len(),
            FIRST_INJECTION
        );
        assert_eq!(
            *desktop.releases.lock().expect("Owned releases"),
            [Held::Key(
                test_support::TEST_KEY,
                test_support::TEST_SCAN,
                false
            )]
        );
    }
}

#[test]
/// Preparation contributes to session elapsed time, but Stop/sleep still prevents every recorded event from starting.
fn cancelled_compact_entry_counts_preparation_without_dispatching_input() {
    for interrupted in [false, true] {
        let desktop = Desktop::new(events(), END);
        let session = Session::new(desktop.clone());
        session.record().expect("Previous temporary recording");
        session.capture(test_support::key(true));
        session.capture(test_support::key(false));
        let retained = session.stop().expect("Retain previous capture");
        let weak = Arc::downgrade(&session);
        *desktop.on_entry.lock().expect("Entry") = Some(Box::new(move || {
            let session = weak.upgrade().expect("Session owner");
            std::thread::sleep(PREPARATION_WAIT);
            let preparing = session.snapshot().expect("Preparing snapshot");
            assert!(preparing.elapsed_ms >= PREPARATION_WAIT.as_millis() as u64);
            assert_eq!(preparing.playback_stage, PlaybackStage::Starting);
            session.signal_stop(interrupted).expect("Cancel startup");
        }));
        desktop.play(&session).expect("Cancelled start completes");
        let stopped = completed(&session);
        assert_eq!(stopped.phase, Phase::Idle);
        assert_eq!(stopped.event_count, retained.event_count);
        assert!(stopped.unsaved);
        assert!(desktop.events.lock().expect("Events").is_empty());
    }
}

#[test]
/// Stop and an actual layout change cancel a long trailing hold, preserving the last replayed position for cleanup.
fn active_drag_stops_on_stop_or_detected_environment_change() {
    for changed in [false, true] {
        let desktop = Desktop::new(events(), LONG_WAIT);
        let session = Session::new(desktop.clone());
        let weak = Arc::downgrade(&session);
        let effects = desktop.clone();
        desktop
            .callback_at
            .store(THROUGH_MOVEMENT, Ordering::Release);
        *desktop.on_inject.lock().expect("Injection") = Some(Box::new(move || {
            let session = weak.upgrade().expect("Session owner");
            if changed {
                effects.environment_changed.store(true, Ordering::Release);
                session.refresh().expect("Detect changed layout");
            } else {
                session.signal_stop(false).expect("Global Stop");
            }
        }));
        desktop.play(&session).expect("Start");
        let stopped = completed(&session);
        assert_eq!(
            desktop.events.lock().expect("Events").len(),
            THROUGH_MOVEMENT
        );
        assert!(!stopped.message.contains(crate::playback::COMPLETE));
        assert_eq!(
            *desktop.releases.lock().expect("Releases"),
            [
                Held::Button(MouseButton::Left),
                Held::Key(test_support::TEST_KEY, test_support::TEST_SCAN, false)
            ]
        );
    }
}

#[test]
/// A file changed after startup cannot alter the owned run; a later start rejects the changed backing file.
fn session_snapshot_is_stable_and_next_start_checks_file_fingerprint() {
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    let path = std::fs::read_dir(&desktop.folder.path)
        .expect("Fixture folder")
        .find(|entry| {
            entry
                .as_ref()
                .is_ok_and(|entry| entry.file_name() != crate::repository::manual_order::ORDER_FILE)
        })
        .expect("Saved file")
        .expect("File entry")
        .path();
    *desktop.on_inject.lock().expect("Injection") = Some(Box::new(move || {
        std::fs::write(path, FILE_CHANGE).expect("External edit after snapshot");
    }));
    desktop.play(&session).expect("Start");
    assert_eq!(completed(&session).message, crate::playback::COMPLETE);
    assert_eq!(
        desktop.events.lock().expect("Events").len(),
        events().len() * NONDEFAULT_RUNS as usize
    );
    assert!(desktop.play(&session).is_err());
}

#[test]
/// Stop and simulated suspend cancel an initial wait without dispatch; interruption remains identifiable after refresh.
fn stop_and_sleep_cancel_saved_initial_wait() {
    for interrupted in [false, true] {
        let mut source = events();
        for event in &mut source {
            event.at = LONG_WAIT;
        }
        let desktop = Desktop::new(source, LONG_WAIT);
        let session = Session::new(desktop.clone());
        desktop.play(&session).expect("Begin initial wait");
        if interrupted {
            session.suspend().expect("System sleep");
        } else {
            session.stop().expect("Stop");
        }
        let stopped = completed(&session);
        assert_eq!(stopped.phase, Phase::Idle);
        if interrupted {
            assert_eq!(stopped.message, REPLAY_INTERRUPTED);
            assert_eq!(
                session.refresh().expect("Wake refresh").message,
                stopped.message
            );
        } else {
            assert_eq!(stopped.message, REPLAY_CANCELLED);
        }
        assert!(desktop.events.lock().expect("Events").is_empty());
        assert!(desktop.releases.lock().expect("Releases").is_empty());
    }
}

#[test]
/// Close during held key/drag playback retains exit and failed holds until explicit Retry, even across refresh/repeated Close/suspend.
fn close_during_held_playback_waits_for_explicit_cleanup_retry() {
    let desktop = Desktop::new(events(), LONG_WAIT);
    desktop.fail_release.store(true, Ordering::Release);
    desktop
        .callback_at
        .store(THROUGH_MOVEMENT, Ordering::Release);
    let session = Session::new(desktop.clone());
    let weak = Arc::downgrade(&session);
    *desktop.on_inject.lock().expect("Close fixture") = Some(Box::new(move || {
        weak.upgrade()
            .expect("Playback owner")
            .request_close()
            .expect("Close during drag");
    }));
    desktop.play(&session).expect("Playback starts");
    let failed = completed(&session);
    assert!(failed.cleanup_failed && failed.close_requested);
    desktop.fail_release.store(false, Ordering::Release);
    assert!(
        session
            .refresh()
            .expect("Refresh is not Retry")
            .cleanup_failed
    );
    session
        .request_close()
        .expect("Repeated Close is not Retry");
    assert!(
        session
            .suspend()
            .expect("Sleep is not Retry")
            .cleanup_failed
    );
    assert!(!session.finish_exit().expect("No exit before release"));
    let stopped = session.stop().expect("Explicit cleanup Retry");
    assert!(stopped.close_requested && !stopped.unsaved && !stopped.cleanup_failed);
    assert_eq!(
        desktop.events.lock().expect("Ordinary events").len(),
        THROUGH_MOVEMENT
    );
    assert_eq!(
        desktop.releases.lock().expect("Released owned holds").len(),
        HELD_RELEASE_COUNT
    );
    assert!(session.finish_exit().expect("Exit after cleanup"));
}

#[test]
/// A hold begun during compact entry rejects startup without destroying a previously retained temporary recording.
fn failed_final_preflight_preserves_previous_capture() {
    let desktop = Desktop::new(events(), END);
    let session = Session::new(desktop.clone());
    session.record().expect("Previous temporary recording");
    session.capture(test_support::key(true));
    let retained = session.stop().expect("Retain previous capture");
    let effects = desktop.clone();
    *desktop.on_entry.lock().expect("Entry") = Some(Box::new(move || {
        effects.physical_hold.store(true, Ordering::Release);
    }));
    assert_eq!(
        desktop.play(&session).err().as_deref(),
        Some(crate::playback::INPUT_HELD)
    );
    let stopped = completed(&session);
    assert_eq!(stopped.event_count, retained.event_count);
    assert!(stopped.unsaved);
    assert!(desktop.events.lock().expect("Events").is_empty());
}

#[test]
/// Once ignores inactive counts and intervals; a fixed total of one also completes without a final interval.
fn single_run_modes_ignore_the_final_interval() {
    use crate::macro_format::RepeatMode;
    for mode in [RepeatMode::Once, RepeatMode::Fixed] {
        let desktop = Desktop::new(events(), Duration::ZERO);
        desktop.configure(|properties| {
            properties.total_runs = crate::playback::FIRST_RUN;
            properties.repeat_mode = mode;
            properties.interval_ms = LONG_WAIT.as_millis() as u64;
        });
        let session = Session::new(desktop.clone());
        desktop.play(&session).expect("One run");
        assert_eq!(completed(&session).message, crate::playback::COMPLETE);
        assert_eq!(desktop.events.lock().expect("Events").len(), events().len());
        assert!(!desktop
            .snapshots
            .lock()
            .expect("Snapshots")
            .iter()
            .any(|state| state.phase == Phase::Interval));
    }
}

#[test]
/// Stop, suspend, Close and layout changes during an interval cancel the next run after the previous run has released its drag.
fn interval_cancellation_keeps_compact_ownership_until_cleanup() {
    const STOP: usize = 0;
    const SUSPEND: usize = 1;
    const ENVIRONMENT: usize = 2;
    const CLOSE: usize = 3;
    for reason in [STOP, SUSPEND, ENVIRONMENT, CLOSE] {
        let desktop = Desktop::new(events(), Duration::ZERO);
        desktop.configure(|properties| properties.interval_ms = LONG_WAIT.as_millis() as u64);
        let session = Session::new(desktop.clone());
        desktop.play(&session).expect("Repeated playback");
        let state = wait_snapshot(&session, |snapshot| snapshot.phase == Phase::Interval);
        assert_eq!(state.phase, Phase::Interval);
        assert_eq!(state.run, crate::playback::FIRST_RUN);
        assert_eq!(state.total_runs, Some(NONDEFAULT_RUNS));
        assert!(state.remaining_ms > 0);
        assert!(desktop.compact.load(Ordering::Acquire));
        assert_eq!(
            *desktop.releases.lock().expect("Released drag"),
            [Held::Button(MouseButton::Left)]
        );
        if reason == ENVIRONMENT {
            desktop.environment_changed.store(true, Ordering::Release);
            session.refresh().expect("Observe changed environment");
        } else if reason == CLOSE {
            session.request_close().expect("Close during interval");
        } else {
            session
                .signal_stop(reason == SUSPEND)
                .expect("Cancel interval");
        }
        let stopped = completed(&session);
        assert_eq!(stopped.phase, Phase::Idle);
        assert!(!stopped.message.contains(crate::playback::COMPLETE));
        assert_eq!(desktop.events.lock().expect("Events").len(), events().len());
        assert!(!desktop.compact.load(Ordering::Acquire));
    }
}

#[test]
/// Failed run-end release blocks every repeat and retains the same actionable terminal cleanup ownership.
fn failed_run_release_prevents_another_run_or_interval() {
    let desktop = Desktop::new(events(), Duration::ZERO);
    desktop.fail_release.store(true, Ordering::Release);
    let session = Session::new(desktop.clone());
    desktop.play(&session).expect("First run starts");
    let failed = completed(&session);
    assert_eq!(failed.phase, Phase::Stopping);
    assert!(failed.cleanup_failed);
    assert_eq!(desktop.events.lock().expect("Events").len(), events().len());
    desktop.fail_release.store(false, Ordering::Release);
    assert_eq!(session.stop().expect("Retry release").phase, Phase::Idle);
}

#[test]
/// Fixed safe-integer totals and infinity survive command snapshots without u32 truncation, and both remain stoppable.
fn large_and_indefinite_totals_are_exact_in_active_snapshots() {
    use crate::macro_format::{RepeatMode, MAX_SAFE_INTEGER};
    for (mode, expected) in [
        (RepeatMode::Fixed, Some(MAX_SAFE_INTEGER)),
        (RepeatMode::Indefinite, None),
    ] {
        let desktop = Desktop::new(events(), Duration::ZERO);
        desktop.configure(|properties| {
            properties.repeat_mode = mode;
            properties.total_runs = MAX_SAFE_INTEGER;
        });
        let session = Session::new(desktop.clone());
        let weak = Arc::downgrade(&session);
        *desktop.on_inject.lock().expect("Injection") = Some(Box::new(move || {
            let session = weak.upgrade().expect("Session owner");
            assert_eq!(
                session.snapshot().expect("Active snapshot").total_runs,
                expected
            );
            session.signal_stop(false).expect("Stop first run");
        }));
        desktop.play(&session).expect("Start saved plan");
        assert_eq!(completed(&session).phase, Phase::Idle);
        assert_eq!(
            desktop.events.lock().expect("Events").len(),
            FIRST_INJECTION
        );
    }
}

#[test]
/// Rapid repeats preserve backend cancellation without flooding the public progress stream between status ticks.
fn zero_duration_repeats_bound_progress_publication_without_delaying_input() {
    let source = vec![Event {
        at: Duration::ZERO,
        kind: test_support::key(true),
    }];
    let desktop = Desktop::new(source, Duration::ZERO);
    desktop.configure(|properties| {
        properties.repeat_mode = crate::macro_format::RepeatMode::Indefinite
    });
    desktop
        .callback_at
        .store(RAPID_REPEAT_RUNS, Ordering::Release);
    let session = Session::new(desktop.clone());
    let weak = Arc::downgrade(&session);
    *desktop.on_inject.lock().expect("Injection") = Some(Box::new(move || {
        weak.upgrade()
            .expect("Session owner")
            .signal_stop(false)
            .expect("Stop rapid repeats");
    }));
    desktop.play(&session).expect("Start rapid repeats");
    assert_eq!(completed(&session).phase, Phase::Idle);
    let snapshots = desktop.snapshots.lock().expect("Snapshots");
    let elapsed = snapshots
        .iter()
        .map(|snapshot| snapshot.elapsed_ms)
        .max()
        .unwrap_or_default();
    let progress = snapshots
        .iter()
        .filter(|snapshot| {
            snapshot.phase == Phase::Playing && snapshot.playback_stage != PlaybackStage::Starting
        })
        .count() as u64;
    let maximum = elapsed / STATUS_INTERVAL.as_millis() as u64 + crate::playback::FIRST_RUN;
    assert!(
        progress <= maximum,
        "Unbounded progress: {progress} updates in {elapsed} ms"
    );
    assert_eq!(
        desktop.events.lock().expect("Events").len(),
        RAPID_REPEAT_RUNS
    );
}
