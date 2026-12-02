# ML-60 — Minimized playback

Owner-approved decisions from the design interview supplement [issue #60](https://github.com/Dzahc/MacroLoom/issues/60).

- Minimizing leaves playback running with its original event ordering, speed,
  run count, and timing semantics. Scheduling and cancellation do not depend on
  frontend rendering, progress delivery, or visibility.
- Completion, Stop, and failure restore the full library window and bring it
  forward without activating it. Restore the prior full geometry and normal
  non-topmost state after input cleanup; preserve external keyboard focus.
- Explicit user restoration follows normal Windows activation behavior.
- Intermediate display updates may be coalesced. Retain authoritative session
  state and actionable errors; restoration must not replay stale progress.
- Collision protection excludes minimized and hidden windows. Normally displayed
  compact windows retain rectangular collision protection; obstruction detection
  is outside this fix.
- Preserve F8 cancellation and release of session-owned held input within the
  existing 100 ms p95 usability target under normal desktop conditions. Measure
  native response during event waits, key holds, drags, and repeat intervals,
  recording sample counts and results separately from deterministic coverage.
- Run the full acceptance matrix against the packaged executable and development
  smoke checks for title-bar minimization, taskbar minimization, and Win+D. Cover
  repeated minimize/restore, multiple macros, finite/infinite repetition, terminal
  outcomes, focus, and cleanup. Distinguish automated measurements from manual
  target-application observations.
- Diagnose and document the actual freeze cause before selecting the fix. The
  earlier preview-window deadlock and synchronous status publication are leads,
  not established causes of this issue.

The main ticket remains the acceptance source. These decisions do not introduce
pause/resume or target-window activation.
