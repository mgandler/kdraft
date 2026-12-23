# Changelog

## 0.1.1

**New**

- STEP views can be mirrored and rotated in the inspector, and there are
  isometric and dimetric views from below.
- Hold Shift to lock moving or drawing to horizontal or vertical. When
  placing a section view, Shift lines it up with its cutting line.
- The cutting line of a section can be coloured, for the whole document
  or for one section.

**Faster**

- Section cuts of larger STEP models take about half the time (0.55 s
  instead of 1.1 s for a model with 32 parts).
- No section is cut while its cutting line is still being dragged, and
  deleting a section view stops its cut.

**Fixed**

- The net group table can be selected and moved.
- Boards from ODB++ no longer show "Plotting with KiCad" while they are
  drawn.
