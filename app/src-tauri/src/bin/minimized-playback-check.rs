//! Bounded real-desktop reproduction of playback minimize/restore responsiveness.

/// Runs only the isolated native-check application and its own macro library.
fn main() {
    macroloom_lib::check_minimized_playback();
}
