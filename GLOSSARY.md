# MacroLoom

MacroLoom records and replays local mouse and keyboard actions. These terms
distinguish a physical display from its position in the desktop.

## Language

**Display identity**:
The identity of a physical monitor, independent of its current desktop position
or the number Windows assigns it.
_Avoid_: Display number, monitor index

**Desktop coordinates**:
Signed physical pixel coordinates across the combined Windows desktop, including
negative positions to the left of or above its origin.
_Avoid_: Screen coordinates without a stated coordinate space

**Monitor-local coordinates**:
Physical pixel coordinates measured from the top-left corner of one display.
_Avoid_: Relative mouse motion, window-relative coordinates

**Positioned event**:
A mouse action with a destination, including a button press/release, retained
drag movement, or wheel action.

**Required display**:
A display containing at least one positioned event in a macro's recording.
_Avoid_: Target window, every connected monitor

**Display layout**:
The arrangement of active displays and their origins within the combined desktop.
_Avoid_: Display identity

**Display orientation**:
The landscape/portrait rotation of one display, distinct from its position
relative to other displays.
_Avoid_: Display layout, monitor location
