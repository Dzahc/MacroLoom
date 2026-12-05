# ML-62 validation plan

Status: runtime implementation, automated verification and both review axes
passed on December 4, 2026. The owner verified playback continues when an unused
display disconnects and stops when a required display disconnects. Other Windows
acceptance checks below remain pending.
A [completed identity experiment](ML-62-monitor-identity.md) records the method
and owner observations; the disposable sample code was removed after testing.
The owner confirmed stable IDs for monitors remaining on and for
monitors switched off/back on. Restart and cable/dock checks remain unverified;
this identity evidence is not playback acceptance.
The owner approved reassignment, compatibility, failure
policies, test seams and review base on December 4, 2026; the
[specification](../specs/ML-62-playback-display-changes.md) defines pass/fail
requirements.

## Deterministic evidence

Focused checks passed during implementation for the saved-file/repository,
recording, playback/session, confirmation-owner and rendered assignment seams.
They cover local-reference validation, explicit multi-display conversion, metadata
preservation, exact original copies, backup failure, locked-destination failure and
retry, required-only matching/modes, per-event translation, cross-display drags,
repeat refresh, query failure/recovery and keyboard-only independence. Final gate
results are recorded below. Review regressions also cover stale overlapping
observations, confirmed incompatibility taking precedence over transient failure,
and schema-aware preservation of legacy extensions that conflict with new fields.

- Record/save/read positioned events with display references and monitor-local
  pixels. Validate references, metadata, versions, bounds, timestamps and drags;
  never reinterpret legacy coordinates without an approved conversion.
- Cover keyboard-only macros, clicks, wheel events, and drags using several
  displays, including an intermediate retained drag point on a third display.
- Remove/add/change an unused display at startup, during a hold/drag, an event
  wait, and a repeat interval. Playback continues without a display warning.
- Reorder enumeration and renumber displays without changing physical identity.
  Match the same required display rather than another same-model display.
- Move a required display between positive and negative desktop origins. Verify
  exact translated destinations, original local offsets, order and monotonic
  deadlines, with no interpolation, clamp, skip, pause or restart.
- Invalidate the map after startup and between repeat runs. Later events use
  refreshed geometry rather than desktop coordinates frozen at startup.
- Reject startup/stop for required resolution, DPI scale or landscape/portrait
  changes; allow origin/number/primary changes. Unused settings remain irrelevant.
- Missing/ambiguous required displays refuse startup or stop with cleanup and no
  automatic restart. No arbitrary same-model display is substituted.
- Recover a transient observation failure before the next mouse deadline without
  changing the schedule. An invalidated required map still unverifiable at
  dispatch stops with cleanup; startup requires a trustworthy map. Do not inject
  using known-stale geometry or introduce automatic recovery waits.
- Verify compact collisions against translated current targets, actual injection
  failures, keyboard-layout rejection, Stop/suspend/Close, and release/retry
  behavior. Failures never report successful completion.
- Verify run/countdown/elapsed status and actionable failures in both views.
  Allowed changes add no warning or banner row and take no focus.
- Exercise interactive reassignment per script: single-display confirmation,
  explicit multi-display mappings, no assignment for keyboard-only scripts,
  cancellation, incompatible choices and no automatic bulk assignment.
- Before conversion, preserve the original bytes in a retained backup excluded
  from library discovery; verify the copy survives successful conversion and
  later failures without replacement. Backup failure must prevent conversion.
  Cancel, invalid mappings and failed atomic writes leave the original intact.
  Successful conversion preserves ID/name, events/order/timing, playback settings
  and unrelated metadata; never silently reinterpret unassigned coordinates.

## Windows integration and owner observations

Use scratch applications and non-sensitive input. Do not interact with Google
Play Games. Keep automated native checks separate from owner observations.

Owner-reported playback evidence, December 4, 2026, following implementation
commit `afa026f`:

- Playback continued when an unrelated (unused) monitor was switched off and
  disconnected.
- Playback stopped when the script's associated (required) monitor was switched
  off and disconnected.

These observations confirm the two reported disconnect scenarios. They do not
establish the remaining scenarios, input cleanup details or transition race
behavior.

Read-only native adapter evidence, December 4, 2026:
`cargo test --manifest-path app/src-tauri/Cargo.toml --locked --offline --lib windows::native_monitor_identity_snapshot -- --ignored --nocapture`
passed. It read the same three candidate IDs as the disposable diagnostic, two
AW2726DM monitors at scale 1 and a 55R635 at scale 1.75, with signed physical
origins and landscape rotation. The check enabled physical DPI awareness before
observation and injected no input. This is not target-application playback
acceptance; the owner power-cycle evidence is recorded separately above.

1. Record on one display with two or three active. Switch each unused display
   off/on; verify continued input into the intended target application.
2. Exercise the owner's configured display combinations. Move the used display
   from above another to its left and change the primary display; verify local
   targeting despite changed origins/numbers and virtual bounds.
3. Record on several displays, including a cross-display drag. Verify every
   referenced display is required and each translated destination is correct.
4. Repeat with supported DPI scales, negative origins, holds, wheel input,
   repeat intervals and responsive F8. Record dispatch lateness separately from
   saved timestamp precision.
5. Verify identity and the restored arrangement after restart with each relevant
   display combination. When relevant, repeat after cable/dock changes. Record
   identity changes/ambiguity; do not assume permanently stable Windows numbers
   or device paths.
6. Exercise disappearing required displays, observation failures and setting
   changes under the approved policy. Verify cleanup and no overdue bursts or
   automatic restarts. Actual sleep/hibernation still cancels playback.
7. Observe the display-change/injection race. Verify actionable failure and
   cleanup where detectable; do not claim atomic targeting across a transition.

## Completion evidence

`npm.cmd --prefix app run verify` passed on December 4, 2026: formatting,
TypeScript, ESLint, production frontend build, rustfmt, Clippy, 132 frontend/tooling
tests, 191 Rust tests and 33 Python checks. Nine native/manual Rust checks were
ignored by the default suite; the read-only identity check above passed separately.
Complexity checked 2,406 functions across staged/worktree snapshots with zero
failures and no exceptions. The verification log is retained locally at
`.quality-output/ml-62-verify.log`.

`cargo check --manifest-path app/src-tauri/Cargo.toml --locked --offline --features native-checks --all-targets`
also passed, including the maintained native-check executables.

Parallel code review used the owner-approved base
`47c1dbc0a56f298f0fb07e9dbac257bcee01c5c9`. Standards review raised four findings
and specification review raised two; all were fixed and cleared on recheck.
Coordinate conversion remains in the Windows adapter, shared validation avoids
duplicate geometry logic, diagnostics use shared constants, stale observations
cannot regress newer maps, confirmed failures win over transient query errors,
and legacy field collisions retain their metadata without overwrites.

The automated and read-only native results are separate from the owner's playback
observations above. Beyond the two confirmed disconnect scenarios, the remaining
Windows playback scenarios, configuration-transition/injection race and
restart/cable/dock acceptance steps remain pending.
