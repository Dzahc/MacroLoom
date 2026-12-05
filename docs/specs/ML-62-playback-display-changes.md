# ML-62 — Follow required displays across layout changes

Source: [ML-62](https://github.com/Dzahc/MacroLoom/issues/62).
Design revised with the owner: December 4, 2026.
Status: targeting, reassignment, failure policies, test seams and review base
approved by the owner on December 4, 2026. Runtime implementation is complete;
automated verification and both review axes passed. Owner playback acceptance
was extended on December 5, 2026; the validation record distinguishes confirmed
scenarios, including restart playback, from remaining manual checks such as
cable/port/dock stability.

## Agreed behavior

Bind positioned mouse events to physical display identities and monitor-local
physical pixel coordinates. Save display identity/settings once in recording
metadata; each mouse press, release, retained drag movement, and wheel event
references its recorded display. Keyboard events have no display reference.
Coordinate-space/schema changes and exact field names must be coordinated with
backend validation and the approved legacy-recording conversion below.

A required display is any display referenced by a positioned event in the macro.
Only required displays impose display prerequisites. A keyboard-only macro has no
display prerequisite. Turning an unused display off/on, adding/removing it, or
changing its settings must not block or stop playback or show a display warning.
Include every referenced display, including intermediate retained drag points.

Match required displays independently of enumeration order, Windows display
numbers, primary-display selection, and desktop position. A required display may
move from above another display to its left while retaining the same local event
positions. Successful matching/translation does not warn merely because the
desktop layout changed.

Windows input injection has no target-monitor-ID parameter. Resolve each event
against the current mapping, then translate immediately before dispatch:

```text
desktopX = currentDisplay.left + event.localX
desktopY = currentDisplay.top  + event.localY
```

The Windows adapter converts that signed desktop point into normalized
virtual-desktop input coordinates using compatible DPI handling and current
virtual-desktop bounds. Do not proportionally scale, clamp, guess another display,
or skip input. This translation deliberately replaces unchanged absolute points.

Build the identity/geometry map at startup. Observe native display notifications
and periodic checks; refresh the map away from callbacks. Each positioned event
uses the current map rather than desktop points frozen for the whole run. Full
hardware enumeration need not run per event. Detect invalidated mappings before
dispatch and follow the approved observation policy below. Observation and
injection are not atomic across a Windows layout transition; test that race and
do not claim otherwise.

Preserve monotonic deadlines, equal-timestamp ordering, holds, drag samples,
trailing duration, repeat runs/intervals, and responsive Stop. Allowed layout
changes do not restart or automatically pause playback. Recovery waits beyond
event deadlines require a separately approved timing policy; never create overdue
bursts. Retain the mapping across repeats and future pause/resume integration,
revalidating before resumed mouse input.

Keep file/schema/range/drag validation, keyboard-layout, platform and native-hook
checks, physical-held startup checks, actual compact-window collision protection,
input-injection failure handling, owned-input cleanup, and sleep/hibernation
cancellation. Check collisions at the translated desktop destination. Cleanup
releases holds at the current position without moving to an unexecuted target.

Recording still stops on display changes; it additionally retains display identity
and local positions. No target-window discovery or automatic window movement is
included. Target controls must remain at their expected positions within the
matched display. Read the actual current desktop arrangement rather than relying
on Windows restoring a particular saved arrangement after restart.

## Approved reassignment and compatibility policies

### Implemented format and observation

New recordings use schema version 2 and coordinate space
`monitor_local_physical_pixels`. Each positioned event has `display` plus local
`x`/`y`. Each referenced recording display has `identity: { id, name, orientation }`;
orientation uses Win32 rotation values 1–4, including flipped orientations.
Schema version 1 retains its absolute-coordinate meaning. Legacy keyboard-only
scripts can play directly without assignment or display observation.

New monitor fields are decoded only under their schema's meaning. Version-one
extensions named `display` or `identity` remain unrelated metadata when reading
or editing legacy files. Conversion retains collisions under `legacy_display`
or `legacy_identity`, adding `_2`, `_3`, etc. when those keys already exist;
no existing extension value is overwritten. The exact original bytes are also
retained in the backup.

The full library shows **Assign monitors** for a selected legacy mouse script.
Choices start unassigned, include current placement to distinguish same-model
monitors, and require compatible resolution/scale. Conversion binds every required
recorded surface to its confirmed identity; it captures the confirmed current
rotation because legacy files did not retain rotation metadata. Original copies
are content-addressed under `macros/.originals/` and excluded from discovery.
The dialog retains backend exclusion until its result is acknowledged, including
failed writes, transition-lock contention and lost success replies; it never
automatically starts playback. Submission acquires transition ownership before
transferring the modal reservation and marks mutation ownership in the same state
transaction. Rejected submissions leave the dialog's reservation intact.

Session maps resolve required identities once per observation and use a direct
lookup at mouse dispatch. Native display/settings/DPI notifications invalidate
the epoch and wake the status worker. Periodic observation runs at 100 ms, with
10 ms background retries for unverifiable required observations. Queries that
straddle an invalidation are rejected. Dispatch checks freshness again before
injection; the documented final observation/injection race still applies.

### Interactive reassignment for existing recordings

Provide an interactive reassignment for each existing script. Show its required
recorded displays and let the user explicitly confirm the current physical monitor
for each. A single-display script needs one assignment; a multi-display script
needs an explicit mapping for each required recorded display. Do not silently
assign all scripts in bulk. Recorded rectangles determine each event's original
display and local offset, but cannot prove which physical display it is today.
Keyboard-only scripts do not need a monitor assignment.

Preserve a byte-for-byte copy of the original file before conversion, outside
normal macro discovery so its duplicate macro ID is not loaded. Keep that copy
after successful conversion and never overwrite an earlier retained original.
If backup creation fails, do not modify the original. Cancel or failed assignment
leaves the original unchanged. After explicit confirmation, validate the mapping
and converted document, then persist conversion atomically, retaining the original
and its backup on failure. Preserve macro identity, name, input order/timing,
playback properties and unrelated metadata. Unassigned legacy coordinates must
never be silently interpreted as monitor-local values.

### Required display settings

Require the recorded resolution, DPI scale and landscape/portrait orientation on
required displays. Orientation means a display's landscape/portrait rotation,
not its location relative to other displays. Desktop origin, numbering and primary
status may change freely. Incompatible required settings reject startup or stop
active playback with a specific explanation and owned-input cleanup. Unused
display settings remain irrelevant.

### Missing or ambiguous required displays

Refuse startup or stop playback and release owned input when a required display
is unavailable or cannot be identified unambiguously. Do not automatically wait
or restart when it returns. Never choose an arbitrary same-model monitor.

### Temporary observation failure

Retry observation in the background before the next mouse deadline. If an
invalidated required mapping still cannot be verified at dispatch, stop with a
specific error and owned-input cleanup. Startup without a trustworthy required
mapping fails with retry guidance. Do not inject using known-stale geometry or
add an automatic recovery pause. This replaces the earlier unconditional
continuation on display-enumeration failure. Keyboard-only scripts remain free
of display prerequisites.

Identity acquisition is an implementation/validation responsibility. Use Windows
monitor device information rather than display numbers or transient handles.
Verify behavior on the owner's hardware across power-off/on, restart, and relevant
cable/dock changes. Do not promise a universally immutable hardware ID; fallbacks
must be unambiguous and consistent with the approved binding/failure policy.

The [completed identity experiment](../validation/ML-62-monitor-identity.md)
tested `monitorDevicePath` from `DisplayConfigGetDeviceInfo`, normalized to
lowercase and hashed with SHA-256 under the `windows-monitor-path-v1:` prefix.
The owner observed stable IDs for displays left on and those powered off/back on.
Restart playback was subsequently confirmed by the owner on December 5, 2026;
cable/port/dock stability remains unverified. The disposable diagnostic code was
removed after testing.

## Supersession and presentation

This replaces ML-62's earlier unchanged-absolute-coordinate/once-per-session-warning
proposal. The generic amber warning and its earlier text are no longer required
for successfully handled changes. Any later nonfatal warning must use the existing
shared two-line message banner, preserve run/countdown/elapsed status and banner
dimensions, and never take focus or require acknowledgement. Compact truncation
exposes the full text on hover. Failures and cleanup recovery take priority.

The PRD and ML-17/ML-18 playback display policies are superseded prospectively;
completed validation records remain historical. Window-relative targeting and a
playback-window selector remain deferred. Coordinate with ML-60 and ML-61 when
available without making either a prerequisite.

## Validation plan

Owner-approved implementation test seams: saved
recording/file boundaries, playback/session commands and snapshots, the Windows
display/injection adapter, and rendered status in both views. Substitute system
effects such as desktop input, filesystem failure and time; exercise real
validation/session behavior. Owner-approved final review base: starting commit
`47c1dbc0a56f298f0fb07e9dbac257bcee01c5c9`. Test/review confirmation is settled;
do not request it again for these seams.

See [the ML-62 checklist](../validation/ML-62-playback-display-changes.md). Cover
identity matching, required-display filtering, translation, map invalidation during
input/waits/repeats, unchanged scheduling, genuine failures/cleanup, and status in
both views deterministically. Separate Windows integration and owner observations,
including restart checks. Record `npm --prefix app run verify` and its result in
the issue or PR on implementation completion. Owner-reported runtime acceptance
and its remaining gaps are recorded in the validation checklist.

## Windows API references

- [Monitor device paths and EDID information](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_target_device_name).
- [Monitor manufacturer, product and serial information](https://learn.microsoft.com/en-us/windows/win32/wmicoreprov/wmimonitorid).
- [Absolute and virtual-desktop mouse input](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-mouseinput).
- [Saved configurations for connected monitors](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setdisplayconfig).
