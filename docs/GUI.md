# kdraft-gui: the editor

Status (2026-11-25): the UI pass (light/dark theme, menus, palette, item
tree, inspector, tools, rulers) is built and looked at **only headless**
(software-rendered screenshots, see "Headless screenshots"); nobody has
run it on Windows yet. The previous editor (HEAD 3c8816e and the fixes up
to 2368774) was run by the user on Windows with a 350-footprint board.

## Start it on Windows

Needs stable Rust (1.95 or newer) and a GPU driver with OpenGL 2 or newer
(any normal Windows PC). In the kdraft folder:

```
cargo run --release -p kdraft-ui --bin kdraft-gui
cargo run --release -p kdraft-ui --bin kdraft-gui -- path\to\board.kicad_pcb
cargo run --release -p kdraft-ui --bin kdraft-gui -- path\to\drawing.kdraft
```

Opening a `.kicad_pcb` creates a new three-page document (as
`kdraft doc new`); it is saved next to the board as `<board>.kdraft` when
you press Save. The built program is `target\release\kdraft-gui.exe`.

Renderer: eframe's OpenGL back end (`glow`, the default feature). If the
window stays black or does not open (remote desktop, VM without OpenGL),
try the wgpu back end (DirectX 12 / Vulkan, with Windows' WARP software
fallback):

```
cargo run --release -p kdraft-ui --bin kdraft-gui --no-default-features --features wgpu
```

`kicad-cli` is found like in the CLI: `KDRAFT_KICAD_CLI`, `PATH`, then
`C:\Program Files\KiCad\<version>\bin`. The status bar shows the version or
"not found". Without it, views show the native preview from the board
model (marked "NATIVE PREVIEW").

## Layout

- **Top strip**: wordmark, menus (File, Edit, View, Insert, Arrange,
  Page, Help; generated from the action catalogue: engine commands with
  their metadata plus the editor's own actions; disabled entries are
  greyed by the same rule the commands use), undo/redo, the document name
  with a dot when modified and the board file, command palette and
  light/dark toggle.
- **Left**: Pages (thumbnails; a click anywhere selects; dragging past a
  few pixels reorders with an insertion line and a ghost, and holding the
  page at the upper or lower edge scrolls the list; double click renames;
  right click: rename, duplicate, delete, move up/down, drawing sheet,
  add). The line under the pages is a handle: drag it to give the pages
  more or less room (never more than they need), double-click for the
  automatic height; the height is kept in the settings (`pages_height`).
  Below it the **item tree** of the current page, top-most
  first: type icon, name (default names such as "Fabrication view",
  "Drill table", "Horizontal dimension"), eye and lock toggles (shown on
  hover, or when hidden/locked). Click selects, Ctrl+click toggles,
  Shift+click selects a range, double click or F2 renames, dragging a row
  changes the stacking order (one undo step), right click opens the item
  menu.
- **Centre**: the sheet as white paper on a neutral pasteboard, mm rulers
  along the top and left edge (follow zoom and pan; the cursor is marked),
  optional snap grid (View > Show grid, Shift+G). Views, tables, note
  lists and the drawing sheet are cached rasters; dimensions, callouts
  and free graphics are drawn live as vectors from their current geometry
  (they follow a dragged view frame by frame). The selected item gets a
  thin accent outline, its name above it and a value pill below
  ("2:1 · 201 / 141.5" for a view, "W x H" otherwise); a selected
  dimension highlights its lines with handles on the dimension line and
  the text. Hover highlights the item under the pointer (also from the
  item tree). Items reaching outside the drawing area get a red outline.
  Snap guides: orange to other items, green to page and drawing area,
  violet for equal spacing. **Alt** while hovering shows the gaps in mm
  between the selection and the hovered item, or to the drawing-area
  edges. **Shift** while dragging the selection locks the move to one
  axis: whichever of horizontal and vertical the pointer has gone
  further along, said in the status bar ("locked to horizontal
  (Shift)"). The axis follows the pointer, so swinging round changes it
  without releasing, and letting Shift go frees the move again. A
  dimension's offset is not locked: it already follows the kind of
  dimension it is, and neither is an ordinate's leader, which reads its
  axis from the direction the pointer went.
- A **section view's inspector** has a "Cutting line" colour beside the
  letter and the plane offset: it colours the whole mark that view draws
  on its parent (line, ends, arrows, letters), and "Document" puts it
  back to the document's colour, which the page inspector sets under
  "Cutting lines". Black is the default. Floating tool bar at the bottom: Select, Hand, then groups with a
  caret for the variants (views, tables, dimensions, callout/notes/text,
  line/rectangle), snap and grid toggles.
- **Right**: inspector. Header with the selection's name and the zoom
  menu; arrange bar (align x6, distribute x2); sections: Page (title,
  paper, orientation, sheet with "Choose…"), Document (snap grid, board
  reload, BOM source and Renumber), Position (X/Y fields), Scale and
  rotation, View (kind, side, render, drill marks, frame), Layers
  (preset chips from the board's layer table, filter, checked layers
  first, the rest collapsed), Assembly (fab texts; native: pads, holes,
  pin-1, DNP style, designator filter, text heights), Table, Dimension
  (kind, value, anchors by name, offset, tolerance, decimals and text
  height for all dimensions), Notes (edit, remove, add), Callout,
  Geometry, Item (duplicate, forward, backward, delete; name; hidden;
  locked). Several items: match and centre, common scale.
- **Number fields**: lead letter or icon, unit; click to type (numbers or
  expressions such as `100+5`, comma accepted), Enter or focus loss
  commits, Escape cancels, arrow keys nudge (Shift x10); drag the lead to
  scrub (Shift x10), one undo step.
- **Bottom**: status bar (cursor mm, zoom, tool hint, board and hash,
  kicad-cli state, background jobs with a spinner, issue count, log
  toggle). The dock (Ctrl+Shift+I / Ctrl+Shift+M) shows the drawing checks
  by severity (they run in the background 0.6 s after a change; clicking
  one selects the page and item and zooms to it) or the message log.
  Warnings and errors also appear as toasts (bottom right, a few seconds).
- **Start screen** (no document): Open…, New from board…, recent files.
  Open and New from board take `.kicad_pcb` files and ODB++ jobs
  (`.tgz`, `.tar`, `.zip`; job folders by drag and drop); a job opens as a
  new document like a board does.

## Tools

Press the key or pick the tool in the floating bar or the Insert menu;
Escape steps back, a second Escape returns to Select. Free points snap to
the grid (snap on); anchor tools snap to pads, holes, outline vertices,
outline arc centres and footprint origins within 10 px (marker and name,
for example "pad U7.3"). Each placement is one undo step; the tool then
returns to Select (ordinate keeps its datum for the next one).

Missing input is asked for or defaulted, not refused:

- Dimension and callout tools on a page without a board view switch to
  "Place fabrication view" first (a message says so); after the view is
  placed the chosen tool continues.
- Callout on a part without a BOM line and no note on the page: a note
  list with "Note for R5" is started at the top left of the drawing area
  and the balloon points at it (edit the text).
- Insert > Board size dimensions on a page without a view adds a
  fabrication view (centred, scale leaving room for the dimensions) first.
- Text, line, rectangle, polyline and circle work without a board.
- Arrange > Link placement to… with nothing selected asks for the item to
  link first, then the reference.

| Tool | Clicks |
| --- | --- |
| Fabrication / assembly / drill view | place at the click |
| Drill / layer stack / BOM table | top-left at the click |
| Horizontal / vertical / aligned dimension | first anchor, second anchor (same view), then the offset (rubber band with the value) |
| Radius / diameter | a hole, arc or circle, then the leader direction (Shift: horizontal or vertical) |
| Ordinate | datum anchor, measured anchor, then the leader (mostly vertical: x value) |
| Callout (number) | a pad or footprint origin, then the balloon (Shift: straight across or straight down from the part); the next number is shown at the pointer and the tool stays on for the next one |
| Callout (BOM item), Callout (note) | as above; the balloon shows the part's BOM item number, or a note's number (the first note, else a new note list) |
| Note list, text | place at the click |
| Line, rectangle | two corners; a line with Shift held is horizontal or vertical, whichever the pointer is nearer |
| Polyline (P) | click the points (Shift: the next point straight across or straight down from the one before); double-click or Enter finishes |
| Circle (C) | the centre, then a point on the circle |
| Section view | on a model view: the cutting line's start, its end (snaps to horizontal or vertical within 3 degrees; Shift: always), then move the pointer to the side to look at and click to place; **Shift at that third click puts the section on the perpendicular through the middle of the cutting line**, so the arrow is square to the cut and the view lines up with it (which side it is seen from is still the side the pointer is on) |
| Image (Insert > Image…) | choose the file, then click where its centre goes (an outline of its size follows the pointer) |

## Editing shapes, text and dimensions

Select one item to get its handles (one undo step per drag; points snap
to board anchors and the grid; Shift keeps line segments at 0/45/90
degrees, and locks a whole cutting line being dragged to one axis of
the sheet):

- Lines, polylines, polygons, arcs: drag a point. Double-click a polyline
  segment to add a point; click a point and press Delete to remove it.
- Rectangles: corner and edge handles; corner radius and size in the
  inspector. Circles: the radius handle.
- Text: drag to move; the round handle above the right end rotates (15
  degree steps, Alt for free rotation); the square on the right edge sets
  a wrap width. Double-click a text, or press Enter with it selected, to
  edit it on the canvas: Enter starts a new line, Ctrl+Enter or a click
  outside keeps it, Escape cancels. `${TITLE}`, `${BOARD_WIDTH}` and the
  other note variables work in texts too.
- Dimensions: drag an end marker onto another pad, hole or outline point
  of the same view (the anchor under the pointer is marked and named);
  drag the text handle along the dimension line.
- Callouts: drag the balloon; drag the anchored end onto another anchor.
- Views: the name under a view ("ASSEMBLY TOP   SCALE 2:1", "SECTION A-A
  SCALE 1:1", "LAYER F.Cu   SCALE 2:1") has a handle of its own. Drag it
  to put the name somewhere else; the view itself stays where it is, and
  the drag is one undo step. The inspector's Name row (in Scale and
  rotation, Scale, or the 3D view's size section) has a "Show" tick and
  "Reset position", which is enabled once the name was moved. A hidden
  name leaves no gap: nothing else moves up into its place, and the
  view's own box is unchanged either way, because the name has never been
  part of it (alignment, distribution and links measure the view's
  content). A name dragged out of the drawing area is reported in Issues
  ("the view's name was moved outside the drawing area"). The text
  itself comes from the view's kind and scale and cannot be changed, and
  the document style decides its size and font.

## Styles and colours

The inspector's Style section shows what applies to the selection: line
colour, width, pattern (solid, dashed, dotted, dash-dot), fill of closed
shapes, arrows and arrow size of lines, text colour, height, bold,
italic, alignment and line spacing, dimension decimals, table header
fill, opacity. With several items selected, differing values show as
mixed; a change applies to every item it fits. A swatch opens the colour
picker: fixed palette, recent colours, hex entry (#RRGGBB or #RRGGBBAA),
hue/saturation/value/alpha sliders (one undo step per slider drag).
"Reset to document style" drops the item's own settings; Copy / Paste
(Edit > Copy style Ctrl+Alt+C, Paste style Ctrl+Alt+V) transfer a style
between items. Edit > Document styles… sets the defaults per item kind;
items without their own settings follow. Italic text is shown upright on
the canvas (exports are italic).

## Layer colours

The Layers section of a view lists its layers topmost first (drawn last);
drag a row to change the order, untick to hide. "Palette" shows what the
view draws with: Document (the document palette; fabrication and drill
views stay black with it) or a palette of the view's own. Each row has
its colour swatch and opacity; a row with its own colour shows a reset
button ("Reset to palette"), and "Reset all to palette" clears every
row. Changing colours never runs kicad-cli again (plots are cached
uncoloured). In plotted views drill knock-outs are drawn once above all
layers, as in a combined plot.

Every colour a view draws resolves in one order: the view's own colour for
that layer (or native role: pads, holes, outline, bodies, designators,
DNP), then the view's palette, then the document palette, then black. A
native role without its own colour takes its layer's colour (pads: F.Cu
or B.Cu, designators and leaders: the silkscreen, bodies and values: the
fab layer, DNP marks: the courtyard, outline: Edge.Cuts); pad fills are a
light tint of the pad colour (light grey for black), holes and drill
symbols grey. So Black, for a view or for the document, makes everything
it draws black or grey. Older files with `(layer_preset ...)` or a view
`(preset ...)` load as the matching built-in palette and are written in
the new form.

### Palettes

A palette maps layers to colour and opacity: copper by position (front,
inner 1..n, back), technical and user layers by KiCad name (F.SilkS,
Edge.Cuts, User.1 ...), and optionally the native views' roles (outline,
bodies, designators, pads, holes, DNP). Built-in: Black (factory
default), kdraft layer colours, Greyscale, "KiCad Default (paper)" and
"KiCad Classic (paper)" (KiCad's colours adapted for white paper, every
layer at least 3:1 contrast), and KiCad Default and KiCad Classic with
KiCad 10.0.8's own board colours (see NOTICE), listed as "(screen
colours)": several of them, such as Edge.Cuts #D0D2CD and the silkscreen,
are nearly invisible on paper. Own palettes are
made in Settings > Layer colours (duplicate, rename, edit, delete,
export/import as JSON to share between PCs) or imported from KiCad colour
themes.

- **The document palette** (page inspector > Document > Layer palette, or
  Settings > Documents > This document) is stored in the `.kdraft` with
  its colours, so the drawing looks the same on a PC without that
  palette. Every view without its own colours follows it, whichever way it
  was inserted (tool, Insert menu, `item.add_view`, `doc new`, layer
  pages, paste), and a layer added to a view gets its palette colour.
  Changing the palette recolours those views at once, without kicad-cli.
  New documents take the palette of Settings > Documents > Layer palette.
- **Fabrication and drill views stay black line drawings** unless they get
  their own colours; Black stays the factory default, so existing
  documents render exactly as before.
- **Per view**: the view's Layers section has "Palette": Document
  (default) or any palette, stored with the view by value (every layer and
  role, also layers added later); choosing a palette clears the view's
  per-layer colours, choosing Document again follows the document.
- **Importing a KiCad colour theme** (Settings > Layer colours): themes in
  KiCad's `colors` folders of every installed version are listed by name;
  "Browse…" takes any file. kdraft reads the `board` colours (format and
  key names from KiCad 10.0.8's `color_settings.cpp`; `rgb()`, `rgba()`
  and `#hex` colours); keys missing in the file come from KiCad Default.
  "Adapt for white paper" (on by default) darkens colours whose contrast
  against white is below 3:1 (WCAG for graphics), keeping their hue; the
  table then shows the theme's colour beside the one kdraft uses. kdraft
  copies the colours and never writes into KiCad's folders; re-importing
  updates the palette. UNVERIFIED: no theme file written by KiCad itself
  has been read yet (the tests use hand-written files in KiCad's format).

## 3D views

Insert > 3D view places a picture from `kicad-cli pcb render`. Inspector:
Top / Bottom / Isometric / Iso bottom, side, perspective, white or
transparent background, stackup colours, floor and shadows, kicad-cli's
appearance preset (follow plot settings or the PCB editor), quality and
resolution (dpi of the picture on paper, default 300, at most 4096 pixels
a side).

- **Trimmed to the board.** kicad-cli renders the board small inside a
  large empty picture. kdraft cuts the picture to what is drawn (pixels
  that are not transparent) plus 1 mm of paper; the frame, selection,
  snapping, alignment, the "outside the drawing area" check and the
  exports all use the trimmed picture. kdraft always asks for a
  transparent render to find the board; "White background" paints white
  under it. With "Floor and shadows" the floor fills the picture, so it is
  not trimmed.
- **To scale or not.** Top and Bottom without perspective, rotation or
  floor are placed so the board outline box lands exactly at the view's
  scale (label "3D VIEW (TOP)  SCALE 2:1"; the inspector shows the Scale
  section). kdraft finds the outline in the picture from the drawn content
  (the board is centred by kicad-cli and parts overhang it on at most some
  sides; UNVERIFIED with real renders of boards whose parts overhang on
  all four sides). Every other view has no scale: the inspector shows
  "Size" (width on paper) instead, the frame keeps the trimmed picture's
  aspect, and the label reads "3D VIEW (NOT TO SCALE)".
- **Two passes.** A small probe (480 px) finds how much of the picture
  the board uses; the final render zooms in (`--zoom`, fractional zoom
  UNVERIFIED) so the pixels go to the board. The placeholder says
  "Rendering 3D view, pass 1 of 2..." and "pass 2 of 2...". Both passes
  run in the background and are cached per board, view options and
  resolution step: moving a 3D view never renders again, resizing renders
  again only when the size crosses a power of two in pixels.
- Without kicad-cli the view says "3D view needs kicad-cli", also in
  exports and as a check warning (`kdraft check` looks for kicad-cli like
  an export does; `--no-kicad-cli` checks as for an export without it).
- 3D models from libraries resolve (verified on Windows); models
  referenced as `${KIPRJMOD}/...` should resolve too (kdraft passes the
  project folder; not yet confirmed).

## Model views (STEP)

File > Open (and the start screen, and drag and drop) takes `.step` and
`.stp` files: a new document with front, top and right views as a
projection group, an isometric view and overall dimensions, saved next
to the model (`part.step` gives `part.kdraft`). In any document, Insert >
Model view... asks for a STEP file, reads it on a worker and adds a view.
The first STEP model of an installation prepares the kernel (about half a
minute in a release build); the status bar shows what the import is
doing.

The inspector of a model view: Scale; Orientation (front, back, left,
right, top, bottom, isometric, dimetric, free with turn and tilt); Style
(Lines; Dashed: visible lines and hidden lines dashed; Shaded; Both: shaded with lines);
Hidden lines (auto, mesh, exact; the view's label says which one drew
it); Line widths (visible, hidden); Visible parts, a tree of the assembly
with a search field and a tick per node ("All" shows everything again).
Dimension tools snap to projected vertices and edge ends, and to centres
and quadrants of circles seen along their axis. When a STEP file changes
on disk the banner says so and the model is read again. See
`docs/STEP.md`.

Section views: Insert > Section view (or the tool in the floating bar's
view group, enabled when the page has a model view). Click the start and
the end of the cutting line on a model view (it snaps to horizontal or
vertical within 3 degrees, Shift forces it), move the pointer to the side
the section should look towards and click: the section is placed in
projection on that side (first angle; third angle places it on the other
side) and selected. Its inspector: Section (Letter; Flip side; Plane
offset, a number field that can be dragged; Hatch spacing) and Parts not
cut (a searchable tree; a ticked part is drawn whole; "Cut all").
Selecting the parent or the section shows three handles on the cutting
line in the parent: drag an end (snaps as when drawing) or the middle
(moves the whole line); each drag is one undo step. The items list names
it "Section A-A". The cut runs in the STEP worker; a large model can take
a while (see `docs/STEP.md` for measurements). A section view moves alone
when it is dragged or nudged with the arrow keys (its placement link's
offset changes); moving its parent moves both.

While an item's picture is being made (a KiCad plot, a model's hidden
lines, a section's cut), the last picture stays and, after 0.3 s, a
progress mark shows in the middle of the visible part of the item's
frame: a wheel and what is being done ("Section A-A: Cutting the model",
"Removing hidden lines (exact)", "Plotting with KiCad"), with the seconds
it has taken from 3 s on; the wheel alone when the text does not fit. It
goes when the picture is there. Moving an item needs no new picture, and
an item that gets pictures in quick succession while it is changed shows
no mark.

## Pictures

Insert > Image… (also in the command palette) asks for a
PNG, JPEG, GIF, WebP or SVG file; an outline of its size follows the
pointer and a click puts its centre there. Picture files dropped on the
canvas from the file manager are placed at the drop point, several side
by side; other files dropped (documents, boards, ODB++ jobs, STEP
models) are opened as before. Each placement is one undo step and the
pictures are selected afterwards.

Edit > Paste (Ctrl+V) with a bitmap on the clipboard (a screenshot, a
picture copied in an image editor or a browser) writes it as a PNG into
the folder `<document name>_images` next to the document, named after a
hash of its pixels (pasting the same picture twice makes one file), and
places it at the pointer when the pointer is over the canvas, else in
the middle of the visible canvas. A document that has never been saved
says "save the document first" and pastes nothing. Text on the clipboard
that names picture files (one absolute path or `file://` URI per line)
places those files like a drop. While a text field has the keyboard,
Ctrl+V pastes text into the field as before. Files copied in Explorer,
Finder or a file manager are not seen by the clipboard access egui uses
(it reads text and bitmaps only); some Linux file managers also put the
paths on the clipboard as text, which works.

Pictures are linked, not embedded: the document stores the file's path
relative to its own folder (absolute when that is not possible, for
example on another drive). Save as to another folder rewrites the links
so they still point at the same files; the files themselves, pasted ones
included, are not copied. A missing or unreadable file draws as a red
frame with a cross and the file name, the export lists a warning and
Issues shows it. A changed file is read again (the editor polls the
files once a second).

Selected picture: the four corner handles resize it; the opposite
corner stays. With the aspect ratio locked (the default) the size keeps
the picture's proportions and Shift frees it for that drag; unlocked,
Shift keeps it. Drag the picture to move it; snapping, alignment,
z-order and placement links work as for other items. Inspector section
Image: the file name (full path on hover), Replace… (another file; the
width stays), Original size, width and height with the lock button, and
a line saying what the file is ("JPEG, 4000 x 3000 px, 300 dpi" or "SVG
(vector)"). The items list calls it "Image <file name>". Formats and
limits: `docs/PICTURES.md`.

## Callouts

A callout is a balloon with a leader to a pad or part origin. What the
balloon shows ("Shows" in the inspector):

- **Number** (default): a label typed by you, normally a number; any
  text works ("12", "A3", "3a").
- **Note**: the number of a note (pick it from the page's notes, or "New
  note…" appends one).
- **BOM item**: the item number of the anchored part's BOM line
  (read-only; only for callouts on a part).
- **Designator**: the reference of the anchored part (R5).

Numbering:

- The callout tool (B) numbers automatically: the next label is one more
  than the highest number among the page's callouts with the same prefix
  as the most recently placed one (1, 2, 3 → 4; A1, A2 → A3). The next
  number is shown at the pointer; the tool stays on until Escape. Page >
  Document "Callouts: Per page | Document" numbers across the whole
  document instead.
- Change a number afterwards: the inspector's Label field (with several
  callouts selected, typing sets all; − and + shift each), double-click or
  Enter on a balloon to edit it in place (Enter commits, Escape cancels),
  or the + and − keys with balloons selected.
- Duplicate (Ctrl+D) keeps the label (several balloons may point at parts
  of the same kind); Edit > Duplicate with next number (Ctrl+Alt+D)
  continues the sequence.
- Arrange > Renumber callouts… (also in the context menu): the selected
  numbered callouts, or all of the page, in rows (top to bottom, then left
  to right), columns, or selection order; start, step and an optional
  prefix; one undo step.
- Switching from Note, BOM item or Designator back to Number keeps the
  number shown.
- "Strict callout numbering" (page inspector, Document) reports gaps in a
  page's sequence as info issues; duplicates are never reported.

Balloon shape (Style section): circle (default), square, hexagon or none
(text only); the balloon grows with the label. Canvas, PDF, SVG and PNG
draw callouts with the same code.

File format: `(callout ... (label "12"))` for numbers, `(target
"note:N1")`, `(target "bom:<key>")` or `(target "refdes")` for derived
content; older files with only `target` read as before. Document options:
`(styles ... (callout_numbering document) (strict_callout_numbering
yes))`; the shape is the style attribute `shape`.

## Net groups

Page > Net groups… (also Settings > Documents, and the Nets section of a
view) opens the Net groups window: the groups on the left (colour swatch,
name with the number of nets, move up and down, delete; Add group, One
group per net class, Import… from another .kdraft), the selected group's
name, description, net patterns and net classes below; on the right a
searchable list of all nets with class, pad and track counts and the
group a net is in. Tick nets and "Add n to <group>". The first group in
the list wins for a net that matches several.

The search field looks for each word in the net names and in the net
class names; `class:NAME` looks in the classes only (nets without a class
are in Default), so `class:mains` followed by "Tick shown" and "Add n to
<group>" fills a group from a class without tying it to the class.
"Untick all" clears the ticks.

"Pick on canvas" in the window is the quick way to fill a group: the
window shrinks to a small bar above the canvas, the pick tool is active
and every click on copper in a view puts that net into the group named
in the bar at once (the bar can switch to another group). The group's
copper is outlined while you pick, and takes the group colour if the view
has net colours on. "Done", Esc or another tool brings the window back.

A view that shows copper has a Nets section in the inspector: Net colours
Off / Overlay / Highlight / All, and the groups with a tick for Overlay
and Highlight. Overlay paints the ticked groups in their colours and
leaves all other copper in the colour of its layer; Highlight paints the
ticked groups and puts all other copper into one colour (grey by default,
or Hide); All paints every group. Hovering a group (here or in the window)
outlines its copper on the canvas. "Pick net" (also a tool) shows the net
under the pointer in the status bar; click ticks it in the Net groups
window, Shift+click adds it to the group being edited (with "Pick on
canvas" on, a plain click does).

Pages whose views get net colours get a net legend (top left of the
drawing area); Insert > Net legend adds one by hand. A legend lists the
groups the page's views show, or all groups (`scope all`).

## Placement links

Items on different pages can share one placement: link an item to a
reference and it keeps the same position (and, between views, scale and
rotation) as the reference, wherever either is moved.

- Link: right-click the item(s) > Link placement to > pick the reference
  from the list grouped by page, or "Pick on canvas or in the item tree…"
  then click the reference (on any page; Escape cancels). Arrange > Link
  placement to… does the same. The items stay where they are: the offset is
  their current distance to the reference.
- A link group moves as one: dragging, nudging, aligning or typing a
  position for any member moves the reference and all followers; scale and
  rotation likewise when followed. To move one member alone, change its
  offset in the inspector, hold Alt while dragging it (this edits its
  offset), or unlink it.
- Inspector "Placement link": the reference (click to go there), the
  followed properties as chips, the offset, Unlink; on a reference, the
  list of its followers. Linked items show a chain icon in the item tree and
  "linked" in the selection label.
- Right-click > Select reference / Select linked items; Copy to page,
  linked puts copies at the same place on another page, linked to the
  originals.
- Deleting a reference keeps its followers where they are; the first one
  becomes the reference of the others.
- Views can also follow their reference's **colours** (follow chip
  "colours"): the reference's palette choice and its own colours for the
  layers both views draw, live. On for views made by Layer pages, off for
  links made by hand. Unlinking keeps the colours a view had.
- In the Layers section a linked view whose colours differ from its
  reference says so ("Colours differ from the reference view: Edge.Cuts")
  with "Match reference"; a reference lists layers its linked views draw
  otherwise, with "Match linked views to this one". Arrange (and the
  context menu) > Match layer colours to reference does the same for the
  selection, and `kdraft check` reports such groups (info). A view whose
  own colours are exactly KiCad's screen colours (documents saved before
  palettes were fixed) gets a hint with "Reset to palette"; documents are
  never rewritten on their own.

Layer pages (Insert > Layer pages…) works from any page, with or without
views. The window asks for:

- **Placement reference**: "New placement (centred, scale fitted to the
  sheet)", or any board view, listed by page with name, page and scale.
  Preselected: the selected view, else the only view on the current page,
  else New placement. With a view, the layer views link to it and take its
  page's paper and sheet; with New placement, the first layer view is
  centred in the drawing area at the largest standard scale that fits (as
  `doc new` does) and the other layer views link to it.
- **Layers**: set chips (All copper, Silkscreen, Fab, Mask, Courtyard) and
  single layers; "Add Edge.Cuts to every page".
- **Where**: after the current page (default) or at the end. If the
  current page is empty and untitled ("Page N"), "Use the empty page N as
  the first layer page" (on by default).

A line above Create says what will happen, for example "Page 2 becomes
the F.Cu page, 3 more page(s) after it (In1.Cu, In2.Cu, B.Cu); new
placement: the F.Cu view is centred at 2:1, the others link to it". Run
again with the same reference: only missing layers are added. Every view
of a set takes the reference's colours (palette choice and its own colours
for the common layers such as Edge.Cuts) and keeps following them; each
page's own layer takes the palette's colour. Views of an older set that
keep colours of their own are left alone and counted in the summary.

Example: four copper layers, one per page, always in the same place. Add
a page, Insert > Layer pages…, keep New placement, "All copper" and "Add
Edge.Cuts", Create: pages F.Cu, In1.Cu, In2.Cu and B.Cu, each with a view
of that layer at the same place. Drag or rescale the view on any of these
pages and all move together. From the command line:
`kdraft doc new board.kicad_pcb -o out.kdraft --layer-pages copper`, or
`kdraft cmd run out.kdraft --do view.pages_per_layer --args '{"set":"copper","reference":"new"}'`.

**Place layer views** (Insert > Place layer views…, the same window
without the options for pages; also the second button of the Layer pages
window, "Place N layer views"): the chosen layers as views on the current page
instead of on pages of their own, side by side and linked to nothing, so
each can be moved, scaled and turned on its own. They share one scale,
the largest standard scale at which all fit the drawing area as a grid
(the line above the button says which, for example "8 layer views on page 2
at 2:1, not linked (3 x 3)"), stand in the middle of the grid's cells and
are selected afterwards. "Add Edge.Cuts" applies as for pages; the
placement reference and the page options do not. From the command line:
`kdraft cmd run out.kdraft --do view.place_layers --args '{"set":"copper"}'`
(also `layers`, `common`, `scale`, `columns`, `page`).

A layer view's label names its layers as the board does: "LAYER F.Cu
SCALE 2:1" (Edge.Cuts is not named next to other layers; more than three
are counted, "LAYERS F.Cu, In1.Cu, In2.Cu +5").

## Keyboard shortcuts

Generated from the catalogue (`kdraft-gui --shortcuts-md`):

| Menu | Action | Shortcut |
| --- | --- | --- |
| File | Open… | Ctrl+O |
| File | New from board… | Ctrl+N |
| File | Save | Ctrl+S |
| File | Save as… | Ctrl+Shift+S |
| File | Export PDF… | Ctrl+E |
| File | Reload board | F5 |
| File | Close document | Ctrl+W |
| File | Settings… | Ctrl+Comma |
| Edit | Undo | Ctrl+Z |
| Edit | Redo | Ctrl+Y, Ctrl+Shift+Z |
| Edit | Rename | F2 |
| Edit | Show / hide | Ctrl+Shift+H |
| Edit | Lock / unlock | Ctrl+Shift+L |
| Edit | Paste | Ctrl+V |
| Edit | Copy style | Ctrl+Alt+C |
| Edit | Paste style | Ctrl+Alt+V |
| Edit | Duplicate with next number | Ctrl+Alt+D |
| Edit | Delete | Delete, Backspace |
| Edit | Duplicate | Ctrl+D |
| Edit | Clear selection | Escape |
| Edit | Select all | Ctrl+A |
| View | Zoom in | Ctrl+Equals, Ctrl+Plus |
| View | Zoom out | Ctrl+Minus |
| View | Zoom to 100 % | Ctrl+0 |
| View | Fit page | Home, Shift+1 |
| View | Fit selection | Shift+2 |
| View | Show grid | Shift+G |
| View | Show rulers | Shift+R |
| View | Snap | Shift+S |
| View | Issues | Ctrl+Shift+I |
| View | Message log | Ctrl+Shift+M |
| View | Command palette… | Ctrl+K, Ctrl+Shift+P |
| View | Check drawing | F7 |
| Insert | Select | V |
| Insert | Hand (pan) | H |
| Insert | Horizontal dimension | D |
| Insert | Vertical dimension | Shift+D |
| Insert | Aligned dimension | Alt+Shift+D |
| Insert | Ordinate dimension | O |
| Insert | Callout (number) | B |
| Insert | Note list | N |
| Insert | Text | T |
| Insert | Line | L |
| Insert | Rectangle | R |
| Insert | Polyline | P |
| Insert | Circle | C |
| Arrange | Bring forward | Ctrl+CloseBracket |
| Arrange | Bring to front | Ctrl+Shift+CloseBracket |
| Arrange | Send backward | Ctrl+OpenBracket |
| Arrange | Send to back | Ctrl+Shift+OpenBracket |
| Arrange | Align left | Alt+A |
| Arrange | Align horizontal centres | Alt+H |
| Arrange | Align right | Alt+D |
| Arrange | Align top | Alt+W |
| Arrange | Align vertical centres | Alt+V |
| Arrange | Align bottom | Alt+S |
| Arrange | Distribute horizontally | Alt+Shift+H |
| Arrange | Distribute vertically | Alt+Shift+V |
| Page | Previous page | PageUp |
| Page | Next page | PageDown |
| Page | Move page up | Alt+Up |
| Page | Move page down | Alt+Down |
| Page | Add page | Ctrl+Shift+N |
| Help | Keyboard shortcuts | Ctrl+Slash |

Canvas gestures: wheel zooms at the cursor; middle drag or Space+drag
pans; Shift+click adds or removes; drag on empty paper makes a marquee
(items wholly inside); arrows nudge by the snap grid (Shift 10x); Alt
while dragging a view's corner handle scales freely (else the standard
scales); double click zooms to an item.

## Files

ODB++ jobs open like boards: File > Open takes `.tgz`, `.tar` and `.zip`
jobs, File > Open ODB++ job folder... (also on the start screen) a job
stored as a folder. When a job has several steps that could be the board,
a dialog lists them; the choice is stored in the document. The
inspector's Document section shows the source, step, units, ODB++ version
and writing program; KiCad-only controls (3D views, the Render row of
views, kicad-cli) are disabled or replaced by a note saying why
(`docs/ODB.md`, "In the editor").

A board file can carry its drawing sheet inside it (KiCad 9 and newer).
The page inspector's Sheet row says where the sheet comes from
("frame.kicad_wks (in the board)"), and when the board carries sheets its
"Choose…" button opens a short menu with them, "From a file…" and
KiCad's default sheet instead of going straight to the file dialog. A
board opened on its own with exactly one embedded sheet uses it without
being asked. See `docs/EMBEDDED.md`.

Open, Save as, Export PDF/PNG/SVG and the drawing sheet use native file
dialogs through `rfd` 0.18 on their own thread (the UI keeps running):
the Windows common item dialog (windows-sys, no extra setup) and the XDG
desktop portal on Linux. With `KDRAFT_TYPED_PATHS=1` (and in tests) a
typed-path prompt is used instead. Files can also be dropped onto the
window. Recent files (10) are in the File menu and on the start screen.
The theme follows the Windows app setting until changed (see Settings).

## Settings

File > Settings… (Ctrl+Comma), the gear in the top strip, the kicad-cli
entry in the status bar or the start screen open the settings page in
place of the drawing; Close or Escape goes back. Sections:

- **General**: theme, rulers, grid, snap (language: later).
- **KiCad**: the kicad-cli in use and where it came from; every install
  found (PATH and `C:\Program Files\KiCad\<version>`) with its version,
  "Auto (newest)", or a custom path (Browse… or typed); Test runs
  `kicad-cli version`. Extra variables: `NAME=VALUE` pairs passed as
  `--define-var` to `pcb export svg` and `pcb render` (both accept it per
  their 10.0.8 help texts), for custom library path variables. Changing
  the install refreshes plots in the background (cache keys include the
  kicad-cli version and arguments).
- **Documents**: defaults for new documents and pages: paper and
  orientation, drawing sheet (used when the project sets none), layer
  palette, 3D resolution and quality, callout numbering, snap grid; and
  the open document's palette.
- **Layer colours**: palettes and KiCad theme import (see Layer colours).
- **Cache**: `.kdraft-cache` next to each document (default) or one folder
  for all, its size, Clear cache. No size limit (no eviction).

Changes apply at once and are saved.

**Where things are stored.** User settings live in one file shared by the
editor and the `kdraft` CLI: `%APPDATA%\kdraft\settings.json` on Windows,
`$XDG_CONFIG_HOME/kdraft/settings.json` or `~/.config/kdraft/settings.json`
elsewhere; `--settings FILE` (CLI and editor) or `KDRAFT_SETTINGS` choose
another file. Sections: `kicad`, `documents`, `palettes` (shared) and `ui`
(the editor's: theme, recent files, window size/position/maximised, panel
widths, dock height and tab, last tool variants per group, and per
document its last page and zoom/pan per page, keyed by the document's
path and pruned with the recent files). The `.kdraft` file holds only the
drawing (plus its own palette colours), never view state, so drawings stay
clean in version control. Unknown keys are kept; writes are atomic; a
broken file is kept as `settings.json.bad` and the defaults are used
(one warning). The window is restored where it was; if that place is on
no monitor any more it opens at the default size, centred. eframe's own
persistence is not used (it is not enabled and would add a second file).

**kicad-cli precedence**, everywhere: `--kicad-cli` on the command line,
then `KDRAFT_KICAD_CLI`, then the `kicad_cli` setting, then the newest
install found (`kdraft kicad list` shows them).

**Reset**: delete the file, or `kdraft settings reset`.

**Privacy**: the file contains local paths (recent files, kicad-cli, cache
folder); nothing is sent anywhere.

## Headless screenshots

`kdraft-gui --screenshot out.png [--size 1400x900] [--ppp 1]
[--theme dark|light] [--settings file] [--script steps.json] [file]`
runs the editor without a window and rasterises egui's meshes in software
(`crates/kdraft-ui/src/shot.rs`). Script steps: `{"click":[x,y]}`,
`{"right_click":[x,y]}`, `{"double_click":[x,y]}`, `{"move":[x,y]}`,
`{"drag":[[x0,y0],[x1,y1]],"hold":true}`, `{"press":[x,y]}`,
`{"release":[x,y]}` (a drag recorded frame by frame, with `move` and
`shot` steps in between), `{"key":"K","mods":"ctrl"}`,
`{"text":"..."}`, `{"cmd":"name","args":{}}`, `{"ui":"fit_page"}`,
`{"wait":ms}`, `{"settle":true}`, `{"shot":"name.png"}`.
`--fake-kicad DIR` answers kicad-cli from recorded outputs (the SVG
plots in `fixtures/kicad-cli-svg` and a stand-in 3D picture), for
screenshots of plotted, coloured and 3D views without KiCad.
`--gallery out.png` draws the icon set; `--bench N` prints frame times;
`--bench-panzoom N` zooms and pans the page the script left open for N
frames (16 ms apart, texture limit 4096) and prints frame times and the
slow frames;
`--shortcuts-md` prints the table above.

## What to test by hand on Windows

1. Start without arguments: start screen; theme follows Windows; the
   moon/sun button switches and is remembered after a restart.
2. File > Open… (native dialog), New from board…, Save as…, Export PDF…:
   the dialogs open in front of the window, the editor stays responsive
   while they are open, cancel does nothing.
3. Menus: every entry with an icon and shortcut; disabled entries greyed;
   Ctrl+K palette: type "exp pdf", Enter.
4. Pages: click selects, drag reorders (also in a scrolled list and past
   its edge), double click renames, right click menu; the line under the
   pages resizes the section. Item tree: click/Ctrl/Shift, F2 rename, eye and lock toggles,
   drag to restack.
5. Canvas: rulers and grid follow zoom/pan; hover highlight; Alt-hover
   gaps; dimensions follow a dragged view without lag; a dimension can be
   clicked on its line or text and dragged to change its offset.
6. Tools: D, click two board corners, click the offset; B for a callout;
   place an assembly view; Escape.
7. Inspector: type `100+5` in X, scrub the X letter, layer preset chips,
   filter, "Show all … layers".
8. Issues: move a view off the sheet; the status bar count changes after
   a moment; open the dock and click the issue.
9. With kicad-cli: BOM tables switch to the schematic BOM after it has
   been fetched in the background (status bar: jobs). Verified on Windows
   with kicad-cli 10.0.8: "BOM from the schematic: 62 lines", inspector
   "BOM: from the schematic".
10. Pictures: Insert > Image… a photo and an SVG logo; drop a PNG from
    Explorer; take a screenshot (Win+Shift+S) and press Ctrl+V on the
    canvas in a saved document; check the `_images` folder; drag a
    corner with and without Shift; export PDF and look at the photo.
11. Note anything that looks wrong: clipped text, wrong fonts (glyphs
    missing from IBM Plex Sans show as boxes), sluggish frames, controls
    that do nothing, contrast problems in either theme.

## Known limits

- Never run on Windows in this form; native dialogs and real pointer
  feel unverified.
- Views and tables are one texture each (at most 4096 px per side, or
  the GPU limit); very high zoom blurs them.
- Live annotation text uses egui's glyph atlas; above 600 px font size it
  is not drawn (extreme zoom into one label).
- No multi-page selection; no undo for page selection; free graphics
  other than pictures cannot be resized on the canvas (inspector only).
- Clipboard paste of pictures has not been tried with a real clipboard
  on any platform (the tests feed egui's paste events); copying kdraft
  items to the clipboard does not exist.
- File watching polls the board file once a second; project file and
  drawing sheets are not watched.
