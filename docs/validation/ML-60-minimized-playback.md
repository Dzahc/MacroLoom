# ML-60 — Minimized playback validation

Specification: [issue #60](https://github.com/Dzahc/MacroLoom/issues/60) and
[owner-approved decisions](../specs/ML-60-minimized-playback.md).

## Diagnosis and regression

The original freeze was reproduced twice with real saved playback and no input
due for ten minutes:

```powershell
cargo run --manifest-path app/src-tauri/Cargo.toml --locked --offline --features native-checks --bin minimized-playback-check
```

Both baseline runs failed with `Native event loop froze after minimizing playback`.
A watchdog bounded the isolated check; ordinary user macros were never replayed.

Targeted, temporary instrumentation established the cause: minimization generated
a native move notification with the iconic rectangle
`(-32000, -32000, -31724, -31955)`. `presentation::window_event` called compact
`refresh`, and `DesktopWindow::fit` clamped that rectangle into the work area with
`SetWindowPos`. Windows kept the window iconic and emitted another move
notification with the same rectangle. Every observed callback returned through
both fitting and event emission, then repeated. This was event-loop starvation,
not an established WebView2 deadlock or a blocked input-injection call.

Changing only the minimized-window fitting guard made that same reproduction
pass. The final fix also excludes hidden frames, preserves the last non-iconic
physical rectangle for restoration/remembered placement, and excludes invisible
frames from input collision checks. The temporary trace was removed.

Status delivery now uses a dedicated worker with at most one pending complete
display state. Revision selection and native presentation preconditions remain
synchronous, short, and independent of external delivery. Progress may be
coalesced; subsequent idle snapshots retain the latest presentation and session
error state.

## Deterministic checks

The new delivery tests verify that a deliberately stalled external consumer
cannot block publication and that recovery receives the newest error state,
discarding intermediate progress and stale revisions. The blocked-publication
check was observed failing before the asynchronous delivery implementation.

```powershell
cargo test --manifest-path app/src-tauri/Cargo.toml --locked --offline delivery_tests -- --nocapture
```

Result: **PASS**, two tests. Existing session/playback coverage retains event tie
ordering, speed, repetitions, waits, release ownership, injection failure,
cancel/cleanup behavior, and persistent error semantics.

## Interactive native automation

These checks require an unlocked, quiet desktop and free F8/F9/F10. They run
outside the unattended verification gate and are not manual observations.

```powershell
cargo test --manifest-path app/src-tauri/Cargo.toml --locked --offline minimized_compact_bounds_preserve_visibility_and_restoration -- --ignored --test-threads=1 --nocapture
cargo test --manifest-path app/src-tauri/Cargo.toml --locked --offline native_compact_bounds_focus_and_maximized_restoration -- --ignored --test-threads=1 --nocapture
cargo clippy --manifest-path app/src-tauri/Cargo.toml --locked --offline --features native-checks --all-targets -- -D warnings
```

The new visibility/placement check was observed failing on the original collision
behavior and passes with the fix. It verifies repeated minimized refresh,
unchanged iconic bounds, hidden/minimized collision exclusion, full restoration,
external focus, and preservation of the next compact anchor.

The real Tauri check passes three repeated minimize/restore cycles, native Stop
during an event wait, an actual F24 hold, an actual left-button drag in a disposable
blank external target, and an infinite-repeat interval. It also observes the third
run of finite playback at 2x and successful natural completion/restoration.

Reference environment: Windows build 26200.9974, 25H2, x64; Intel Core i7-11700F;
WebView2 Runtime 158.0.4370.45. Latest debug and optimized release results:

| Minimized state | Samples per build |  Debug p95 | Release p95 |
| --------------- | ----------------: | ---------: | ----------: |
| Event wait      |                20 | 40.7801 ms |  20.6775 ms |
| Held F24        |                20 | 20.7430 ms |  20.7982 ms |
| Active drag     |                20 | 20.6718 ms |  20.7268 ms |
| Repeat interval |                20 | 28.1489 ms |  20.7772 ms |

F8 is supplied as a fresh non-injected callback to the production native handler,
including its real cancellation/control queue and cleanup. Timing ends at Idle,
after release, window restoration, and shortcut reconciliation; native held-state
and retained external focus are then checked. The 20 ms observation interval
makes this a conservative bound. It **does not measure physical-key-to-hook
transit** and is not a hard real-time guarantee. Each p95 is below the existing
100 ms usability target. A WebView2 class-unregistration message can appear
after successful normal check exit; it is not the baseline freeze signal.

The release check uses the embedded production frontend:

```powershell
cargo run --release --manifest-path app/src-tauri/Cargo.toml --locked --offline --features native-checks,tauri/custom-protocol --bin minimized-playback-check
```

Result: **PASS** in both build modes. The check requires actual rendered React
controls before playback and restored idle controls before success. An earlier
release attempt exposed a harness lifecycle assumption; observation registration
now happens after Tauri setup, when the managed session is available.

Local output: `app/.quality-output/ML-60-native-debug.log` and
`app/.quality-output/ML-60-native-release.log`.

## Completion checks and remaining desktop evidence

`npm.cmd --prefix app run verify` — **PASS** on reviewed code at `02a2ff5`:
origin fetch, pinned environments, formatting, TypeScript, ESLint, production
frontend build, 130 frontend/tooling tests, 149 Rust tests (8 interactive tests
separately ignored), 22 repository integration tests, 33 Python quality fixtures,
and zero complexity failures. The gate checked 962 function snapshots across the
index/worktree. No complexity exceptions were added. Local output:
`app/.quality-output/ML-60-verify.log`.

`cargo clippy --manifest-path app/src-tauri/Cargo.toml --locked --offline --features native-checks --all-targets -- -D warnings`
— **PASS**, including the corrected readiness/cleanup harness.

`npm.cmd --prefix app run package:portable` — **PASS**. The review ZIP is
`dist/portable/MacroLoom-0.1.0-windows-x64.zip`, with checksum and provenance
sidecars. It records clean source commit `02a2ff56ee2d0a5a3ec12400cc5d1bb1a217c0e3`.
The extracted executable's SHA-256 matched its manifest:
`4afd14d103546ef2fb745774279158223aa4f01151d999f4f64ee7a2284686e9`.
Clean-machine packaging acceptance remains separate from this regression.

`npm.cmd --prefix app run tauri -- build --no-bundle` — **PASS**. This also
refreshes `app/src-tauri/target/release/macroloom.exe`, the normal `run.sh` launch
path, rather than leaving the old local executable in place.

Agent-operated packaged-app observation: launched the ZIP's extracted executable
in `app/.quality-output/ML-60-packaged/MacroLoom/` with an isolated library. Started
the ten-minute waiting fixture, observed Run 1/1 at 00:09, clicked the actual native
title-bar minimize button, explicitly restored the window, and observed Run 1/1 at
00:37. Clicking Stop restored the full library with the selected fixture retained
and `Playback stopped; injected input released.` Normal close succeeded. No
fixture input was due during this observation. This is a GUI smoke observation,
not a dispatch-order or physical-F8 timing measurement.

The automated native minimize operation exercises the real Windows minimize
path. The packaged title-bar observation above supplements it. Taskbar clicking,
development smoke checks for all three minimize methods, and the full packaged
matrix with ordinary target applications and genuine failure behavior still need
separate observations. Acceptance remains open until those observations exist.

## Owner manual confirmation

After testing the rebuilt application, the owner reported: "I tested and verified
with Win D and F8 and it worked as expected." This confirms successful manual
Win+D minimization and F8 Stop behavior for the owner's reproduction. It is
separate from the automated callback timing measurements and does not assert an
unreported per-case test matrix or taskbar observation.

## Two-axis review

Reviewed against starting commit `f6723ee`.

- Standards: one harness ownership finding was fixed. Failure/watchdog cleanup
  now signals the actual backend session and allows owned input cleanup; it never
  guesses a key/button to release from an expected scenario. Narrow re-review
  reports **zero remaining actionable findings**.
- Spec: **zero confirmed production implementation defects**, with the manual
  acceptance evidence gap above still open.
- Scope note: starting a first session while the application is already minimized
  has no prior visible frame cached and may reject its geometry save. ML-60's
  reproduced scenario is minimization during an already active playback session;
  broader minimized-start support was not implemented or validated here.
