# ML-18 — Safe playback targeting

Source: [ML-18](https://github.com/Dzahc/MacroLoom/issues/18).
Owner-reviewed decisions: October 23, 2026.

The playback display policy is superseded prospectively by
[ML-62](ML-62-playback-display-changes.md): use physical display identity and
monitor-local coordinates translated to the current desktop. Unused display
changes and successfully matched origin/number changes neither interrupt playback
nor warn. Required resolution/scale/landscape-portrait orientation must match;
missing/ambiguous required displays and invalidated maps still unverifiable at
dispatch fail with cleanup. Existing recordings use interactive per-script
assignment with a preserved original copy. Those policies are implemented through
ML-62; see its separate validation evidence.
Keyboard-layout, platform and coordinate-space checks remain mandatory. The
completed ML-18 validation record remains historical.

Retain positioned-event validity checks. Existing absolute-coordinate recordings
validate against recorded monitor surfaces; negative desktop pixels are valid,
but gaps/outside points are not. Monitor-aware recordings validate the event's
display reference and local pixel bounds. Include presses, releases, retained drag
movement and wheel targets. Reject invalid destinations with actionable feedback,
preserving the file and structurally valid library entry. Never clamp, skip or
guess a replacement destination. Approved monitor-origin translation is distinct
from correcting an invalid recorded destination.

Keep collision checks immediately before each mouse action against the compact
window's current actual physical bounds at the translated desktop destination.
Do not scan future compact collisions,
reserve the hidden library's former bounds, or reposition the toolbar
automatically. Collision failure prevents that action, cancels subsequent input,
cleans session-owned holds at the current position, and restores the library after
cleanup. The user moves MacroLoom and deliberately starts playback again.

Manual compact title-bar dragging preserves the external target's keyboard focus
during both recording and playback. This supersedes ML-10's allowance for native
title-bar dragging to activate MacroLoom. Ordinary toolbar controls retain their
normal interaction. Moving the toolbar does not stop, pause or reschedule playback;
shared-cursor interference remains possible. Control-origin recording gestures
remain excluded. Remember compact position until process exit and restore the
independent full-window placement as specified by ML-10.

Keep signed physical-pixel conversion in the Windows adapter, with compatible
capture/replay DPI handling and virtual-desktop injection. No target-window
selection or automatic focus restoration is introduced. ML-62 adds monitor-local
translation; window-relative targeting remains deferred. Preserve cancellation,
held-input ownership and recoverable cleanup; coordinate pause/resume separately
with ML-61.

Validate through the saved-library session boundary and the native compact-window
adapter. Separate deterministic checks from native Windows observations and
ordinary-application evidence. Record physical targeting at 100%, 125% and 150%,
negative-coordinate monitors, layout changes, moved-toolbar collisions, hidden
library bounds, and manual title-bar focus preservation. Unexercised environments
remain explicitly pending. Do not test or interact with Google Play Games.
