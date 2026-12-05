//! Deterministic serialization limits and millisecond ordering, independent of native capture.
use super::*;
use test_support::{environment, key};
const TEST_EVENT_COUNT: usize = 1;
const FIRST_OFFSET: Duration = Duration::from_micros(1200);
const SECOND_OFFSET: Duration = Duration::from_micros(1800);
const EXPECTED_OFFSET_MS: u64 = 1;
const TRAILING_DURATION: Duration = Duration::from_millis(30);
const EXPECTED_EVENT_COUNT: usize = 2;
const DISPLAY_ID: &str = "windows-monitor-path-v1:recording-test";
const DISPLAY_NAME: &str = "Recording display";
const LANDSCAPE: u32 = 1;
const LOCAL_X: i32 = 10;
const LOCAL_Y: i32 = 20;

#[test]
/// Saving observed desktop input records the physical identity and monitor-local pixels without shifting timing.
fn recording_saves_monitor_local_pixels_and_reference() {
    let mut metadata = environment();
    metadata.coordinate_space = macro_format::MONITOR_COORDINATES.into();
    metadata.displays[0].identity = Some(macro_format::DisplayIdentity {
        id: DISPLAY_ID.into(),
        name: DISPLAY_NAME.into(),
        orientation: LANDSCAPE,
        extra: Default::default(),
    });
    let mut capture = Capture::default();
    capture.append(
        FIRST_OFFSET,
        EventKind::Mouse {
            button: MouseButton::Left,
            down: true,
            x: metadata.displays[0].x + LOCAL_X,
            y: LOCAL_Y,
        },
    );
    capture.finish(TRAILING_DURATION, (0, 0));
    let mut recording = Recording::new(metadata).unwrap();
    recording.freeze(&capture).expect("Recording must freeze");
    assert_eq!(
        recording.document.schema_version,
        macro_format::MONITOR_SCHEMA_VERSION
    );
    let bytes = serde_json::to_vec(&recording.document).unwrap();
    let saved = macro_format::decode(&bytes).unwrap();
    assert_eq!(saved.events[0].display.as_deref(), Some(DISPLAY_ID));
    let EventData::MouseDown { x, y, .. } = saved.events[0].data else {
        panic!("Expected the recorded mouse press");
    };
    assert_eq!((x, y), (LOCAL_X, LOCAL_Y));
    assert_eq!(saved.events[0].at_ms, EXPECTED_OFFSET_MS);
}

#[test]
/// File-size exhaustion and event-count exhaustion both reject the next event without consuming budget.
fn bounds_reject_the_next_event_without_mutating_the_valid_prefix() {
    let mut recording = Recording::new(environment()).expect("Metadata");
    let bytes_before = recording.bytes;
    assert!(!recording.accept(Duration::ZERO, &key(true), macro_format::MAX_EVENTS));
    assert_eq!(recording.bytes, bytes_before);
    recording.bytes = macro_format::MAX_FILE_BYTES as usize;
    assert!(!recording.accept(Duration::ZERO, &key(true), TEST_EVENT_COUNT));
    assert_eq!(recording.bytes as u64, macro_format::MAX_FILE_BYTES);
}
#[test]
/// Quantization retains tie order, native metadata and trailing duration without adding releases.
fn quantized_offsets_preserve_observed_order_and_duration() {
    let mut capture = Capture::default();
    capture.append(FIRST_OFFSET, key(true));
    capture.append(SECOND_OFFSET, key(false));
    capture.finish(
        TRAILING_DURATION,
        (test_support::TEST_X, test_support::TEST_Y),
    );
    let mut recording = Recording::new(environment()).expect("Metadata");
    recording.freeze(&capture).expect("Recording must freeze");
    let bytes = serde_json::to_vec(&recording.document).expect("Serialize");
    let document = macro_format::decode(&bytes).expect("Valid boundary stream");
    assert_eq!(document.events.len(), EXPECTED_EVENT_COUNT);
    assert_eq!(document.events[0].at_ms, EXPECTED_OFFSET_MS);
    assert_eq!(document.events[1].at_ms, EXPECTED_OFFSET_MS);
    assert_eq!(document.duration_ms, milliseconds(TRAILING_DURATION));
    let EventData::KeyUp { native, .. } = &document.events[1].data else {
        panic!("Expected observed release");
    };
    assert_eq!(native.scan_code, test_support::TEST_SCAN);
}
