# ML-58 — Persistent manual ordering validation

Specification: [issue #58](https://github.com/Dzahc/MacroLoom/issues/58).
Implementation and prior automated/native evidence:
[validation record](https://github.com/Dzahc/MacroLoom/issues/58#issuecomment-7465726444),
covering implementation commits `b897423` and `52f25c0`.

## Owner-reported manual findings

On 2026-12-06, the owner reported the following results in the implementation
conversation. These are owner observations, distinct from the agent-operated
native checks and deterministic tests recorded below.

| Check                              | Result | Observed behavior                                                                                                                                        |
| ---------------------------------- | ------ | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reordering and restart persistence | PASS   | Reordering works, saves, and loads the changed order across app restarts.                                                                                |
| Escape during a reorder drag       | PASS   | Escape restores the original list order from before the drag.                                                                                            |
| Handle-only interaction            | PASS   | Dragging can start only from the handle icon. Clicking or dragging the handle does not focus the macro item.                                             |
| Keyboard Up/Down                   | PASS   | Up/Down reorder the focused macro and retain focus on it.                                                                                                |
| Release below the list             | PASS   | Dropping outside the bottom of the list restores the original order. This is the intended outside-drop cancellation behavior, and the owner accepted it. |
| Bottom-edge auto-scroll            | PASS   | Holding the dragged item near the bottom edge inside the list auto-scrolls.                                                                              |
| Recording/playback transition      | PASS   | Starting recording or playback cancels an active reorder drag.                                                                                           |

The distinction between the last two pointer behaviors is intentional: holding
near the bottom edge **inside** the list auto-scrolls; releasing **outside** the
list cancels without saving. Releasing inside the list commits the move.

## Automated checks and agent-operated native evidence

At code commit `52f25c0e0d8a488093a33d6bfeca595d03b3bd74`,
`npm.cmd --prefix app run verify` passed, including formatting, TypeScript,
ESLint, the production frontend build, Clippy, all maintained test suites, and
the changed-file complexity gate. The ordinary gate explicitly ignored its nine
existing interactive Windows tests. The linked validation record contains the
command/result, suite counts, and review outcomes.

Deterministic repository/session and browser tests cover migration,
reconciliation, malformed order metadata and recovery copies, partial storage
failures, write exclusion, close coordination, keyboard moves, drag
commit/cancellation, final release coordinates, focus ownership, and cleanup.
The browser probe controls synthetic pointer capture and animation-frame timing;
it is not a substitute for native pointer evidence.

Separately, an agent-operated native GUI check used an isolated executable copy
and 20 disposable sample macros. It observed keyboard Down/Home/End, focus and
selection retention, real pointer reordering and outside-drop cancellation,
bottom-edge scrolling, compact recording/toolbar-Stop restoration, accessibility
names and position status text, and persistence after relaunch. The user's
saved library was not used.

## Evidence limits

The owner findings above do not claim additional unreported checks. Full
screen-reader speech and physical global-F8 input were not established by the
agent-operated native check; its synthesized F8 was excluded by the existing
injected-control guard, and toolbar Stop was used. The owner's recording/playback
drag-cancellation result adds manual session-transition evidence without making
a separate claim about screen-reader speech or physical-F8 timing.

This update records test findings only; it does not change application behavior.
