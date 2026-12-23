# kdraft status

Last updated: 2026-11-25 (UI pass of the editor; fixes from the user's
first real M3 run: dimension selection, BOM numbering, dense pad
fields, dimensions following a dragged view).

M1 gate ("real board to PDF from the CLI"): reached for the native path and,
on kicad-cli 10.0.8, for the plotted path on two boards (see "Spike S1
results"). KiCad 9.0.x has not been run.

M2 gate ("drawing set laid out in the GUI"): the editor builds and runs on
the user's Windows PC (HEAD 936c6cb, glow renderer, kicad-cli 10.0.8). The
user exercised selection, drag-move, corner scaling with undo, scale
buttons, layer toggling with background plots, zoom/pan, page reorder by
drag, table dragging with snap guides, marquee selection, align, and the
distribute error message (`docs/GUI.md`). One real bug (thumbnail press
never selected the page) is fixed in this increment. Not exercised: Export
PDF from the GUI, Save, the reload banner, most shortcuts.

M3 gate ("first usable release": drill table and drawing, stackup, BOM,
notes, dimensions, callouts): all parts are implemented and verified
headless on demo boards (rendered PNGs looked at); none of the M3 output
has been seen on the user's PC, with kicad-cli, or in the GUI by a person.
The M2 and M3 code has not been built on Windows (M2 build status there:
it was built from 936c6cb and runs; M3 unknown).

## Decisions (2026-11-24)

See `docs/PLAN.md`, section Decisions: GPL-3.0-or-later (`LICENSE` from the
KiCad source mirror tag 10.0.8, `license` in `workspace.package`), Windows
as target platform, BOM from the schematic (`sch export bom`, no work yet),
drawing-sheet selection order page > document > project > default, mm only,
0.5 mm snap grid (stored as `(styles (snap_grid 0.5))`).

## Implemented

### kdraft-sexpr

- `Tree`: lossless, read-only tree over the source text. Flat node arena with
  byte offsets only (about 20 bytes per node); atoms decoded on demand.
  `Tree::parse(x)?.to_text() == x` for every input that parses: whitespace,
  CRLF/LF, quoting and number spelling are kept. Single linear pass with an
  explicit stack; nesting limited by `ParseOptions::max_depth` (default 512),
  so deep input gives an error instead of a stack overflow.
- Queries on `Node`: `head`, `find`, `require`, `find_all`, `lists`,
  `has_symbol`, `str_at`, `f64_at`, `i64_at`, `to_value`. Errors carry byte
  offset and 1-based line:column (column in characters).
- `Value`: owned tree with builders (`sym`, `str`, `num`, `int`, `node`) and
  the canonical printer (2-space indent; atom-only lists on one line; lists
  with list children one child per line and `)` on its own line; numbers as
  shortest round-trip decimal, no exponent, no trailing zeros, `-0` as `0`;
  atoms quoted only when needed unless created with `Atom::string`).
- Escapes: `\"`, `\\`, `\n`, `\r`, `\t`; others kept verbatim.
- Tests: unit tests, error cases (unbalanced, unterminated, stray `)`, depth
  limit, 200k-node file), proptests: canonical print/parse round trip and
  fixed point, byte-exact raw-text round trip on generated KiCad-like text,
  round trip of arbitrary parsable strings, lossless vs canonical agreement.

### kdraft-board

- `Board::load` / `from_bytes` / `from_tree`: file `version`, `generator`,
  `generator_version`, `general (thickness)`, `paper`, layer table (ordinal,
  name, type, user name), title block (title, date, rev, company, comments).
- Stackup: ordered layers (name, type, thickness, material, epsilon_r,
  loss_tangent, color); dielectric sublayers (`addsublayer`) become separate
  entries with `sublayer` 0, 1, ...; copper finish, dielectric constraints,
  edge connector, castellated pads, edge plating.
- Footprints (`footprint`, legacy head `module` accepted): lib id, layer and
  side, position, rotation, locked, uuid (or legacy `tstamp`), reference and
  value from `(property ...)` with fallback to `fp_text reference/value`,
  attributes (smd/through_hole, exclude_from_pos_files, exclude_from_bom,
  dnp, board_only), all properties as a map, courtyard and fab bounding
  boxes (lines, rects, circles, exact arcs, polygons; centre lines, stroke
  width not included).
- Pads: number, type, shape, relative and absolute position and rotation,
  size, drill (round, oval, offset), layers, net (KiCad 9 `(net N "name")`,
  KiCad 10 `(net "name")`, id-only `(net N)` via the net table), uuid.
- Vias: position, size, drill, layers, type (through, blind/buried, micro),
  net, uuid.
- Outline: Edge.Cuts `gr_line/arc/circle/rect/poly/curve` and footprint
  `fp_*` on Edge.Cuts (transformed to board coordinates), exact bounding box
  (curves: control-point box). Chaining into closed contours with a 0.01 mm
  end-point tolerance (grid hash, linear in practice); vertex list per
  contour; unclosed chains reported in `open_chains`, never an error.
  `Outline::outer()` is the contour with the largest box.
- Holes (`thru_hole` and `np_thru_hole` pads with non-zero drill, then vias,
  stable indices) and drill table grouped by size (1 nm), plated/non-plated
  and via/pad; ovals normalised to width <= height; ordering: plated first,
  tool diameter, round before slot, slot length, via before pad.
- `BoardHash` (blake3 of the file bytes) and `diff()`: footprints added /
  removed (matched by uuid, then reference), moved, rotated, flipped, value,
  reference, lib id and DNP changes; outline changed (order-independent
  fingerprint), hole set changed (counts added/removed), stackup and board
  thickness changed, title block field changes.
- `warnings` collects things read but not understood (legacy arcs without
  `mid`, curves without 4 points, vias without size).

kdraft-board additions in this increment: `geom::Affine` (SVG matrix order, compose,
invert, map boxes); pads keep `roundrect_rratio`.

### kdraft-source

- (as before) runner trait, discovery, job builders, cache, `BoardSource`.
- New: `SvgExport::drawing_sheet` (`--drawing-sheet`, cache key uses the
  sheet's content hash via `Arg::InputFile`, not its path); `stub` module:
  stub `.kicad_pcb` (paper incl. `User` size and portrait, title block) and
  `.kicad_pro` (text variables) for rendering a drawing sheet with
  kicad-cli.

### kdraft-plot (new)

Reading `kicad-cli` plot output without assuming its layout.

- `svg`: generic SVG reader on `roxmltree` (DTD allowed): root
  `width`/`height` with units (mm, cm, in, pt, pc, px, bare), `viewBox`,
  `preserveAspectRatio`, nested `transform`s (matrix, translate, scale,
  rotate with centre, skewX/Y), inherited presentation attributes and
  `style`, `path` (all commands incl. arcs, smooth curves, compact arc
  flags; parsing stops at the first error and keeps what was read), `rect`
  (rounded), `circle`, `ellipse`, `line`, `polyline`, `polygon`, `use`
  (also of `symbol`), nested `svg`. Hidden and zero-opacity elements are
  skipped, `text` counted only, white/transparent shapes treated as
  background. Geometry in root user units; exact cubic bounds; content box
  with and without half stroke widths; user unit to page mm mapping.
- `fit`: transform `u = sx*x + ox, v = sy*y + oy` (board mm to user units).
  Bounding-box estimate for all four sign combinations, refined by
  matching reference points (pad centres or outline vertices) against
  shape box centres with shrinking radii and per-axis least squares
  (spatial grid for nearest lookup); best combination by fraction within
  0.05 mm. Residuals (max, RMS, median, within 0.01/0.05 mm, per pad shape),
  6-parameter affine least squares for diagnosis, outline box deviation per
  side. `fit_board()` is what the exporter uses at runtime.
- `s1`: spike S1 runner (see below). `fake` (feature `test-support`, tests
  only): a synthetic kicad-cli stand-in whose SVGs deliberately differ per
  mode (1e-4/1e-3/1e-2 mm units, inch root size, nested transforms, Y-up
  mode, white background), with drill report, pos CSV and stats JSON.

### Spike S1 command

`kdraft spike s1 <board> [--out DIR] [--kicad-cli PATH] [--drawing-sheet
WKS]`, output in `DIR/<board>-kicad-<version>/`: `--help` probes with flag
presence, single-layer SVG exports (Edge.Cuts, F.Cu, B.Cu, F.Fab,
F.Courtyard falling back to F.CrtYd) for page size modes 0, 1, 2 plus a
mirrored F.Cu export; on the first failure, retries without each optional
flag and drops the ones whose removal helps; per mode fit and validation
on F.Cu and B.Cu pads; Edge.Cuts box check (exact or uniform inflation);
content boxes of all layers in board mm; overlay SVGs; drill (with report,
tolerant parse), pos CSV (row count, per-axis fit of positions) and stats
JSON (width/height fields, key names not assumed) cross-checks; two
drawing-sheet exports from a stub board (without and with
`--drawing-sheet`) with size, content margins, marker texts and `${`
count. `report.json`, `report.md` with PASS/FAIL per layer and mode and a
`VERDICT:` line. Exit 0 PASS, 1 FAIL, 2 could not run. Tested end to end
with the synthetic runner (transforms recovered to 1e-6, mirror detected,
rejected flag identified, layer-name fallback, cross-checks).

### kdraft-sheet (new)

A separate crate because both `kdraft-doc` (drawing area for layout) and
`kdraft-render` (sheet drawing) need it, and it reads `.kicad_pro` JSON,
which does not belong in the document model.

- `.kicad_wks` reader (also legacy `page_layout` root): `setup` (text size,
  line widths, margins), `line`, `rect`, `tbtext` (corner anchors, font
  size/bold/italic, justify, rotate, maxlen, maxheight, incrlabel,
  line breaks),
  `polygon`, `bitmap` (extent from the PNG header and ppi; content
  ignored), `repeat`/`incrx`/`incry`, `option page1only`/`notonpage1`,
  `name`, `comment`. Item-level problems become warnings.
- Resolution to absolute page geometry for a paper size and page number;
  repeated copies dropped when they leave the margin area; label
  increment for numbers and single letters.
- Text variables: `${TITLE}`, `${REVISION}`, `${ISSUE_DATE}`,
  `${COMPANY}`, `${COMMENT1..9}`, `${SHEETNAME}`, `${SHEETPATH}`, `${#}`,
  `${##}`, `${PAPER}`, `${KICAD_VERSION}`, `${FILENAME}`,
  `${PROJECTNAME}`, then project variables; recursive; unknown stay
  verbatim. Legacy `%` codes converted for files older than 20210606.
- `.kicad_pro`: `text_variables`, `pcbnew.page_layout_descr_file` (the
  schematic one is read for information only); path resolution with
  `${KIPRJMOD}`, relative paths, `\` separators. `select_sheet()`: page,
  document, project, the board's own embedded sheet, default.
- Built-in default: KiCad's own default drawing sheet, extracted verbatim
  from `common/drawing_sheet/drawing_sheet_default_description.cpp`
  (identical in 9.0.9 and 10.0.8), GPL-2.0-or-later, attribution in
  `assets/sheets/NOTICE`.
- Heuristics: frame (smallest rectangle spanning more than half the page),
  title block box (non-frame items in the frame's bottom-right quarter,
  grid ticks under 5 mm excluded), drawing area (larger of "above" or
  "left of" the title block).

### kdraft-doc

- (as before) model, reader, canonical writer, operations, anchors.
- New: document-level `(sheet "...")` override, `default` selects KiCad's
  default sheet; `styles.snap_grid` (0.5 mm default); drawing area from the
  sheet (replaces the 20 mm / 40 mm placeholder constants);
  `new_for_board(board, path, sheet)` creates three pages: Fabrication,
  Assembly top, Drill and stackup (drill view plus drill and stackup
  tables, placed beside or below the view, whichever allows the larger
  standard scale). No sheet override is written, so rendering picks the
  project sheet or the default.

### kdraft-render (new)

- Display list: paths (move/line/cubic/close; arcs and circles as cubics)
  with stroke (width, cap, join, dash) and/or fill (non-zero/even-odd),
  text runs (string, position, cap height, horizontal/vertical alignment,
  rotation, bold, italic, colour, invisible-but-searchable), groups with
  affine transform and clip rectangle. mm, Y down, origin top-left.
- View placement: `ViewMap` (centre of crop or outline box on `view.at`,
  back views mirrored about the vertical axis, rotation counter-clockwise,
  scale), frame box, clip to the frame, label under the view
  (`ASSEMBLY TOP   SCALE 5:1`).
- Native board rendering (schematic, not a plot): outline primitives with
  true arcs, holes (plated: circle; non-plated: circle with cross; slots
  as stadiums at pad rotation), pads (rect, roundrect with rratio, circle,
  oval; others as their size box) filtered by copper side, fab or
  courtyard boxes, reference designators centred and fitted (horizontal
  or 90 degrees, 0.35 to 2.5 mm cap height, omitted below). Text upright
  in back views. Views drawn natively get a frame and the note
  "NATIVE PREVIEW (board model, not kicad-cli plot output)" above it.
  Drill views are always native.
- SVG import: plot shapes to paths through `fit⁻¹` then the view map (the
  fit comes from `kdraft_plot::fit`, never hard-coded).
- Tables: layout with column widths from measured text, title row, header
  row, bold footer, borders; drill table (symbol letter placeholder, size,
  PTH/NPTH, via/pad/slot, count, total) and layer stack table (layer,
  type, material, thickness, total and copper finish). Document column
  selection by key. BOM and custom tables are reported as not rendered.
- Drawing sheet: native from the resolved `.kicad_wks` (maxlen/maxheight
  shrink with measured text), or from a kicad-cli stub-sheet SVG placed by
  fitting it against the native line/rectangle geometry; then the native
  texts are added invisibly for search. Falls back to native when the fit
  is not good.
- Fonts: IBM Plex Sans Regular and Bold 3.006 (OFL-1.1) embedded;
  measurement with `ttf-parser` (sum of advances, no kerning); cap height
  from the OS/2 table; italic as synthetic oblique (slant 0.2).
- PDF back end (krilla 0.8.2): one page per document page at its size,
  vector paths, text as glyph runs with the embedded (subset) font, one
  bookmark per page, metadata title and creator, no creation date.
  Deterministic (test compares two runs byte for byte).
- SVG back end: one SVG per page in mm, numbers with at most 4 decimals,
  deterministic; text as `<text>` in the font family (viewers without the
  font substitute).
- Also rendered: `Graphic` items (except images) and `NoteList` as plain
  numbered lines. Dimensions, callouts and images are reported as not
  rendered.

### kdraft-cli (`kdraft`)

- (as before) `inspect`, `drill-table`, `diff`, `sexpr-check`, `doc new`,
  `doc validate`.
- `doc new` now writes three pages and reports the chosen sheet.
- `export <file.kdraft> -o out.pdf [--format pdf|svg] [--kicad-cli PATH]
  [--no-kicad-cli] [--sheet-from-kicad-cli]`: loads document and board,
  resolves sheets per page, with kicad-cli exports Edge.Cuts and F.Cu
  (page size mode 2) through `FileBoardSource` and its cache
  (`<doc dir>/.kdraft-cache`), fits the transform, and uses plotted
  layers for views if the fit passes (else native, with a note).
  Without kicad-cli (absent or `--no-kicad-cli`) everything is native.
  `--sheet-from-kicad-cli` draws sheets with KiCad from stub boards.
  `${KICAD_VERSION}` becomes `KiCad <version>` or `kdraft <version>`.
- `spike s1` as above.
- M2: `doc new` and `export` run through `kdraft-engine` (`document.new`,
  `pipeline::export`); layer exports use page-size mode 0 and per-view
  drill marks. `export --format png --dpi N` (10..1200) writes one PNG per
  page with the raster back end. `cmd list [--json]` prints the command
  table; `cmd run <file> --do NAME [--args JSON] ... [-o out]` runs
  commands headless (each `--args` belongs to the preceding `--do`; saves
  to `-o`, else in place if anything changed; one JSON line per command
  with outcome and selection).

### kdraft-engine (new, M2)

No GUI dependency. Modules:

- `session`: `Session` holds the document (`Arc`, copy on write), the
  board (`Arc<Board>`, load errors kept, not fatal), project, resolved
  drawing sheets (cached per choice, default on load failure with a
  message), selection (page plus ordered item ids; first = reference),
  paths, revision and dirty flag (saved revision; undo back to it is
  clean), undo/redo log of document snapshots with the selection before
  and after (limit 500), and gestures (`begin_gesture`, previews via
  `Registry::preview` that each restart from the gesture's base,
  `commit_gesture` = one undo step, `cancel_gesture`). `new_for_board`,
  `open`, `save` / `prepare_save` + `mark_saved` (for writing on another
  thread; board reference re-relativised for a new folder; Windows `\\?\`
  prefixes stripped), `reload_board` / `replace_board` returning the
  `BoardDiff`, `drawing_area`, `item_bounds`.
- `registry`: named commands with serde-deserialised typed arguments
  (`deny_unknown_fields`), title, description, kind (edit / selection /
  file) and a hand-written argument description (`ArgSpec`: name, type,
  required, description; JSON via `cmd list --json`). A test checks every
  spec against its argument type (all args, required only, each required
  arg missing, unknown arg). Edit commands become one undo step when the
  document changed; on error the session is restored; selection commands
  may not change the document. 44 commands:
  `document.new/open/save/set_snap_grid/set_sheet`;
  `page.add/remove/duplicate/move/rename/set_sheet/set_paper/select`;
  `item.add_view/add_table/add_text/add_line/add_rect/remove/duplicate/
  move/set_position/set_scale/set_rotation/set_side/set_layers/set_kind/
  set_drill_marks/set_frame/set_geometry/move_to_page/copy_to_page/raise/
  lower`; `select.set/add/toggle/clear/all`;
  `layout.align/distribute/match/center/nudge`. Align: reference is the
  first selected item, or the page's drawing area when one item is
  selected. Distribute: equal gaps or equal centres, outer items fixed.
  Match: width/height (views by scale, rectangles, lines, circles) or view
  scale. Centre on the drawing area or page, per axis. Nudge in grid steps.
- `bounds`: one function for item boxes in sheet mm: views = outline box
  (or crop) through scale and rotation (option: full frame), tables from
  the renderer's table layout (anchor point for BOM/custom or without a
  board), graphics from geometry (text measured with the bundled font),
  note lists from their lines, callouts as a point.
- `snap`: pure snapping. Per axis the nearest object target within the
  tolerance wins (edges and centres of other items, page and drawing-area
  edges and centres, centred between neighbours, continuing a
  neighbour pair's gap), else the moving box's top-left snaps to the grid
  if within the tolerance. Returns the correction and guide segments.
- `pipeline` (moved from the CLI's export): layer requests (mode 0,
  `--drill-shape-opt` from the view), `fetch_plots`, `needed_layers`,
  stub-board sheets, sheet context, `RenderInputs` (owned `Arc` inputs
  that can go to a worker; render all pages, one page, one sheet, one
  item), `export` and `export_inputs` (PDF, SVG, PNG).
- Tests: command spec consistency; align with reference and with the
  drawing area plus undo of selection; reorder then undo restores the
  exact document; gestures (ten previews, one step; cancel); errors leave
  the session unchanged; add/distribute (gaps and centres)/match/centre/
  nudge/view properties/copy to page/z-order; save/open round trip with a
  relative board path and the dirty flag; proptests: snapping never
  exceeds the tolerance, grid-only snapping lands on the grid, and a
  random sequence of up to 25 commands (pages, items, selection, move,
  align, distribute, remove, duplicate, z-order, nudge, scale, rename,
  interleaved undo/redo) followed by full undo returns the original
  document and full redo the history tip. Align idempotence and
  distribute keeping outer items fixed are proptests in `kdraft-doc`.

### kdraft-render additions (M2)

- `raster` on tiny-skia 0.12: display list or a sheet region to an RGBA
  pixmap at a given px/mm; non-zero and even-odd fills, strokes with caps,
  joins and dashes, group transforms, clip rectangles as masks (nested and
  rotated clips work), text as glyph outlines from the bundled font
  (ttf-parser, glyph path cache), invisible text skipped. Strokes thinner
  than one device pixel are drawn one pixel wide (as PDF viewers do).
  Limit 100 Mpx per image. `page_png`, `encode_png_rgba`.
- `page::render_sheet` and `page::render_item` (the page render is now
  sheet plus items), `dl::items_bbox` (paths and measured text).
- Plotted views clip to frame united with plotted content plus 1 mm.
- Tests: fill rules, clip, dash, text placement, bad targets; golden PNGs
  of the three fixture pages at 3 px/mm with a tolerance (mean channel
  difference < 0.5, under 0.2 % of channels off by more than 48).

### kdraft-ui (new, M2; binary `kdraft-gui`)

eframe/egui 0.37, renderer `glow` (OpenGL) by default, `wgpu` as a cargo
feature. Plain modules with unit tests: `camera` (sheet mm to screen,
zoom at cursor, fit, half-octave zoom buckets, texture resolution capped
at 4096 px per side), `hit` (top-most hit with nested small items winning,
marquee, handles), `drag` (state machine: click select, shift toggle,
drag-move, corner-handle view scaling, marquee, cancel), `movectx`
(snapping during a drag), `pages` (drop position to `page.move`), `worker`
(threads with latest-wins slots and a repaint waker), `watch` (polling
size and mtime, debounced), `jobs` (raster jobs for thumbnails, sheets and
items with content keys independent of position; file IO; kicad-cli
discovery and plots), `summary` (board change banner text). `ui` is the
egui layer; `app` routes every button and key to engine commands. See
`docs/GUI.md` for layout, shortcuts and limits.

Headless tests (`crates/kdraft-ui/tests/gui.rs`, egui_kittest without a
renderer): toolbar "Align right" on a selected view plus toolbar Undo;
a canvas drag of a view (moves, stays within the snap tolerance of the
raw delta, one undo step); page Down/Add buttons plus Ctrl+Z twice; an
error message instead of a panic for Align with nothing selected; board
file changed then "Reload board" shows "1 footprint moved". The egui text
in these frames uses only glyphs present in IBM Plex Sans (the test
harness panics on missing glyphs).

## M3 increment (this session)

### New and changed, per crate

- **kdraft-sexpr**: `edit` module (byte-range replace/insert with inverse
  edits; proptest: an edit followed by its inverse returns the original
  bytes), `Node::span()`.
- **kdraft-board**: footprint graphics (`FpGraphic`: `fp_line/rect/
  circle/arc/poly/curve` on Fab, CrtYd/Courtyard and SilkS/Silkscreen of
  both sides, board and footprint-local shapes, stroke width, fill) and
  texts (`FpText`: `property` fields with a position and `fp_text`; local
  and board position, absolute angle, size, hidden, keep-upright from
  `unlocked`, mirror, justify). Text semantics taken from the KiCad
  10.0.8 parser source (`pcb_io_kicad_sexpr_parser.cpp`): the position is
  footprint-local, the angle is absolute, `unlocked` means "not keep
  upright", `hide` may be bare, `(hide yes)` on the text or inside
  `effects`. `Footprint::body()` (fab box, else courtyard, else pads) and
  `has_copper_pads()`. `edit::hide_fab_texts` (see below). `bom` module
  (CSV parser, PCB fallback, reference ranges and wrapping, stable item
  numbers). `drill_row_index()`.
- **kdraft-layout (new crate)**: uniform-grid spatial index for boxes and
  segments; designator declutter (`declutter`); dimension geometry
  (`dimension`). Pure, no fonts.
- **kdraft-source**: private copies of project files for every kicad-cli
  job (`private_copy`, `private_copy_edited`: board plus `.kicad_pro`, or a
  schematic with its sheet hierarchy, copied to `<cache>/inputs/<hash>/`;
  the hash is the cache input key). `FileBoardSource`, spike S1 and the BOM
  export all run on such copies. `SvgExport`: `--sketch-pads-on-fab-layers`,
  `--hdnp/--sdnp/--cdnp`, `--define-var`. `BomExport::kdraft`, `run_bom`,
  `schematic_for`. `layer_svg_fab` (plot from a copy with fab texts hidden).
- **kdraft-plot**: drill report parser reads plated/unplated sections, tool
  names and `(with N slots)`; S1 probes `sch export bom --help`; S1 compares
  plating and slot counts too.
- **kdraft-doc**: views: `(render plot|native)` (default native for
  assembly and drill views, plot otherwise) and `(assembly ...)` options
  (values, references, fab_other, pads, holes, pin1, dnp
  none|crossed|greyed|hidden, refs placed|pos_files|all, text_min,
  text_max). Dimensions: kinds horizontal/vertical/aligned/linear/radius/
  diameter/ordinate, axis, angle, tolerance, `(last ...)` positions;
  anchor `(outline-edge N)`; anchor parse/print. Dimension style in
  `(styles (dimension ...))` (written only where not default). Source
  `board_hash`. Note lists with title and wrap width, stable note ids.
  Tables: `(rows start count)` chunks and `(items ...)` BOM numbers.
  `doc new` builds the default set (see below).
- **kdraft-render**: `assembly` (native assembly views), `dims`
  (dimensions, broken style), `notes` (note lists with variables,
  callouts), `symbols` (drill symbols), BOM table, multi-line table cells.
  `render_item` takes the sheet context (variables, schematic BOM).
- **kdraft-engine**: `check` (drawing checks), `enable` (which commands can
  run on the selection), BOM fetch in the export pipeline, plot layer keys
  include the fab-text switches. 21 new commands: `item.set_render`,
  `item.set_assembly`, `dimension.add_linear/add_radius/add_ordinate/
  set_offset/set_tolerance/set_style/board_size`, `document.check`,
  `item.add_notes`, `notes.add/edit/remove/move`, `item.add_callout`.
  Saving stores the board hash and the current dimension anchor positions.
- **kdraft-cli**: `kdraft check <file.kdraft> [--json]` (exit 0 clean, 1
  warnings, 2 errors).
- **kdraft-ui**: page entry click/drag fix, cursor readout repaint,
  explicit canvas cursors, greyed-out toolbar actions (engine rule),
  alignment reference outline, scale snapping (Alt: free), red outline for
  items outside the drawing area, new view settings in the properties
  panel, texture keys for dimensions/callouts. No new tools.

### Native assembly views and designator declutter

Per footprint on the view's side: fab graphics (fallback courtyard
graphics, then the pad box, the latter only for parts that get a
designator), pad outlines (default on, light grey), holes (default off),
pin-1 dot for polarised parts (three or more pads, D/LED/CR/ZD/BT
prefixes, or library ids with LED/diode/polarized/tantal/CP_), DNP style
(default crossed). Designators for parts that are not `board_only` and have
copper pads (`refs placed`; `pos_files` also drops parts excluded from
position files; `all`).

Placement (`kdraft_layout::declutter`), all in paper mm: inside the body at
the largest height in [text_min, text_max] (defaults 0.9 and 2.5 mm) that
fits in 90 % of the body, rotated 90 degrees when that is more than 15 %
larger; shrunk (not below the minimum) to clear pin-1 dots and other
labels. Otherwise outside at the minimum height: rings of 10 candidate
positions around the body (above, right, below, left, corners) out to
1.6 x min height, then 16 directions with a leader out to 12 x min height,
each candidate free of labels, bodies, pin-1 marks and the outline
(segments) and inside the frame grown by 6 x min height; then the same
allowing other bodies (flagged "over other parts"); else unplaced
(reported by render warnings and `kdraft check` as an error). Labels never
overlap (proptest on random layouts); text is horizontal or reads bottom
to top, never mirrored; deterministic order (inside: larger bodies
first; outside: smaller bodies first; ties by input order).

`doc new` assembly scale: the standard scale that fits, unless fewer than
half of the designators fit inside their part at the minimum height; then
the largest of 1.5, 2.5, 3 (and the standard scales) that still fits the
drawing area. Never below the minimum text height.

Declutter metrics (`kdraft check`, `doc new` defaults, A3, 10.0.8 demos):

| Board | view, scale | designators | inside | outside | leader | over other parts | unplaced |
| --- | --- | --- | --- | --- | --- | --- | --- |
| pic_programmer | top 2:1 | 56 | 56 | 0 | 0 | 0 | 0 |
| video | top 1:1 | 86 | 82 | 4 | 0 | 0 | 0 |
| video | bottom 1:1 | 103 | 101 | 2 | 0 | 0 | 0 |
| CM5_MINIMA_3 | top 3:1 (dense rule) | 69 | 38 | 31 | 0 | 0 | 0 |
| CM5_MINIMA_3 | bottom 3:1 | 15 | 4 | 11 | 0 | 0 | 0 |
| tinytapeout-demo | top 2.5:1 (dense rule) | 147 | 70 | 73 | 4 | 3 | 0 |
| jetson-agx-thor | top 2:1 | 600 | 107 | 484 | 9 | 0 | 0 |
| jetson-agx-thor | bottom 2:1 | 520 | 62 | 450 | 8 | 0 | 0 |

### Fab-layer texts in plotted views

kicad-cli 10.0.8 has no option to hide reference or value texts on fab
layers (confirmed from its real `--help`). kdraft hides them in its private
copy of the board: `(hide yes)` inserted after the text's `(layer ...)`
(the form KiCad 9 and 10 format files use for `property` and `fp_text`,
checked on the demo boards: `20241229` and `20260206`), or `(hide no)`
flipped; every other byte unchanged. "Values" = the `Value` property /
`fp_text value` on F.Fab/B.Fab; "references" = `Reference` / `fp_text
reference` and `fp_text user "${REFERENCE}"` there; "other" = the remaining
fab-layer texts. The plot cache key is the edited copy's hash. Tested on
the fixture, a hand-written mix of hide forms and all KiCad 10 demo boards
(1046 value texts hidden; the board model reads them as hidden; editing
twice changes nothing). **UNVERIFIED: that kicad-cli then leaves the hidden
texts out of the plot** (expected; how to check: `docs/S1.md`).

### Dimensions, notes, callouts, BOM, checks

- Dimensions resolve their anchors through the view transform; the value
  is the board distance (sheet distance / scale; proptest: independent of
  the view scale, text never overlaps the dimension line). Radius and
  diameter on holes (tool diameter) and outline arcs/circles; ordinate
  values are board mm relative to the datum with Y up. Broken anchors:
  drawn at the stored last position, red, dashed, value with `?`; check
  reports `broken-anchor`. Diameter text uses `Ø` (U+00D8).
- Notes resolve `${BOARD_THICKNESS}` (stackup total, else general
  thickness), `${LAYER_COUNT}`, `${COPPER_FINISH}` ("not specified" when
  absent or "None"), `${BOARD_WIDTH}`, `${BOARD_HEIGHT}` (outline box),
  `${MIN_DRILL}` (smallest tool diameter), `${HOLE_COUNT}`, plus title block
  and project variables; unknown ones stay and are reported
  (`unknown-variable`). Callout targets `note:ID` (own page first) or
  `bom:KEY`.
- BOM: `sch export bom` on a private copy of `<board stem>.kicad_sch` and
  its sheets, with `--fields Reference,Value,Footprint,${QUANTITY},${DNP}
  --labels Refs,Value,Footprint,Qty,DNP --group-by Value,Footprint
  --string-delimiter '"' --ref-range-delimiter ""`. **UNVERIFIED**: these
  flags come from the KiCad 10 CLI reference (docs.kicad.org, read
  2026-11-24), not from a real help text or run; spike S1 now records
  `sch export bom --help`. The CSV parser is tolerant (quotes, `,`/`;`/tab,
  loose column names, ranges). Without kicad-cli or schematic: BOM from the
  PCB footprints (value + footprint id groups, exclude-from-BOM and
  board-only left out, DNP apart), titled "BILL OF MATERIALS (FROM PCB)".
  Item numbers are stored by group key (`value|footprint[|DNP]`) in the
  first BOM table; new groups get the next numbers. `doc new` splits the
  PCB-derived BOM into chunks that fit the drawing area (side by side when
  the estimated width allows, then continuation pages). If the exported
  BOM is longer, `check` reports the lines not shown (`bom-overflow`).
- `kdraft check`: `broken-anchor`, `stale` (board hash), `outside-area`,
  `overlap`, `table-overflow`, `small-text` (< 0.8 mm), `unplaced-designator`,
  `unknown-variable`, `bom-overflow`, `bom-callout`, info `designators`.

### doc new default set

Fabrication (plot when kicad-cli is available, else native with the note;
board-size dimensions above and right; five neutral fab notes left of the
title block, or in a band below the view when the sheet has no room
there), Assembly top (native), Assembly bottom (native, mirrored; only with
placeable parts on the back), Drill and stackup (drill symbols; a layer
stack too tall for the column gets its own "Layer stack" page), Bill of
materials page(s). Golden files were updated deliberately in each commit
that changed the default set or rendering.

### Looked at (PNG, raster back end)

Samples in `/home/claude/kdraft-samples/m3/`: pic_programmer, video,
CM5_MINIMA_3, tinytapeout-demo and jetson-agx-thor (all 10.0.8 demo
files), each as `.kdraft`, PDF, 100 dpi PNG per page and the `kdraft check`
output; looked at: every page type of each, plus 300 dpi crops of dense
areas (CM5, tinytapeout, jetson assembly; pic_programmer fabrication
dimensions).

## UI pass (2026-11-25)

Built and verified headless only (software-rendered screenshots, looked
at; kittests); not run on Windows. Commits 7c83831..HEAD.

- **Headless screenshots** (`kdraft-ui::shot`): egui runs without a window;
  its tessellated meshes are rasterised in software (barycentric
  triangles, top-left fill rule, bilinear texture sampling, clip rects,
  premultiplied blending in gamma space). `egui_kittest`'s snapshot
  feature needs wgpu and a GPU, so it was not used. Dev command
  `kdraft-gui --screenshot ... [--script]`, `--gallery`, `--bench`,
  `--shortcuts-md`. Screenshots: `kdraft-samples/ui/before`, `/after`.
- **Theme** (`theme`): token struct for light and dark (contrast targets
  tested), follows the OS until toggled; settings file (`settings`) with
  theme, recent files, grid, rulers, snap; IBM Plex Sans with a bold
  family and named text styles.
- **Icons** (`icons`): 78 icons drawn in code on a 16-unit grid with pixel
  hinting; gallery screenshot.
- **Widget kit** (`widgets`): number field (lead, unit, scrub, nudge,
  expressions, mixed), segmented control, dropdown, icon button with
  tooltip and shortcut, section header, disclosure, text field with
  elision, inline rename, insertion line, drag ghost, chips, pills.
- **Strings** (`strings`): UI text in one module (English).
- **Command metadata** (engine `meta`): category, icon id, default
  shortcut, menu flag and named variants for every command (data only);
  the UI catalogue (`actions`) adds the editor's own actions and builds
  menus, context menus, tooltips, the palette (fuzzy search), shortcut
  dispatch and the shortcut list.
- **Layout**: top strip with menus, left pages + item tree (`tree`),
  canvas with rulers/grid/labels/selection pill/hover/Alt measurements
  (`measure`, `rulers`) and floating tool bar, inspector sections, dock
  with issues and log, toasts, start screen. See `docs/GUI.md`.
- **Engine**: `item.rename`, `item.set_hidden`, `item.set_locked`,
  `item.reorder`, `bom.renumber`; items store `(name ...)`, `(hidden yes)`,
  `(locked yes)`; hidden items are not rendered; `Session::fork` for
  background checks; a new revision per gesture preview.
- **Tools** (`tools`, `anchors`): placement state machines with unit
  tests; anchor index per view (pads, holes, outline vertices, arc
  centres, footprint origins) in a grid; view, table, notes, text, line,
  rectangle, linear (H/V/aligned), radius/diameter, ordinate, callout.
- **Files** (`dialogs`): rfd dialogs on a thread; recent files.
- **Background**: drawing checks 0.6 s after a change on a forked
  session; schematic BOM fetched through kicad-cli when the document has
  BOM tables or callouts; textures limited to the renderer's maximum
  texture side.
- **Frame times** (release build, headless, egui run plus tessellation,
  1400 x 900, pointer sweeping over every page; GPU upload and background
  rasterising excluded): tinytapeout-demo (309 footprints, 4 layers):
  mean 0.83 ms, p95 1.83 ms, max 4.5 ms; dragging a view: mean 1.20 ms,
  p95 1.62 ms. jetson-agx-thor (1125 footprints, 10 layers): mean
  1.30 ms, p95 3.40 ms, max 4.9 ms; dragging a view: mean 2.33 ms, p95
  3.47 ms.
- **Not done**: no drag-to-place rubber band for views/tables (click
  places); no "Drill only" layer preset (it would need layers and drill
  marks in one undo step); no document tabs or window controls (single
  document, native title bar); German strings not yet added.

## Styles, editing, links, layer colours, 3D (2026-11-25)

Built and verified headless only (kittests, software screenshots and
exports, looked at); not run on Windows; no real kicad-cli. Commits
f8eba1b, 4eafa3d, 2ebc57e, 338600d, 41f57ce, 893b772 and the docs commit.
Screenshots: `kdraft-samples/ui2/` (both themes); exports of a page with
all of it: `kdraft-samples/m4/` (PDF, PNG and SVG pages, made with the
fixture runner, so plots and the 3D picture are recorded/stand-in data).

- **Styles** (kdraft-doc `style`, render `graphic`, engine
  `commands_style`, UI `ui_style`): per-item `(appearance ...)` overrides
  on document category defaults (graphic, text, dimension, callout, notes,
  table); colour, width, pattern, fill, opacity, arrows, text colour,
  height, bold, italic, alignment, line spacing, dimension decimals, table
  header fill. Display lists carry alpha (PDF, SVG, PNG, canvas). Copy and
  paste style, reset, Document styles window, colour picker with palette,
  recent colours (settings), hex and HSV/alpha sliders.
- **Multi-line text** (kdraft-layout `text`): newline-aware greedy wrap
  (property-tested: no line wider than the wrap unless one word, no word
  lost), block alignment, rotation, `${...}` variables; in-place editor on
  the canvas. Bundled font: all of µ ° ± Ø × ÷ ≤ ≥ ≈ Ω € ² ³ ½ and German
  umlauts present; **∅ (U+2205) missing** (use Ø).
- **Geometry editing** (UI `handles`, `ui_handles`, engine
  `commands_geom`): handles for line/polyline/polygon vertices, arc
  points, rectangle corners and edges, circle radius, text rotation and
  wrap, dimension anchors (drop on another anchor) and text along the
  line, callout anchors; polyline and circle tools; vertex insert (double
  click) and delete; rectangle corner radius; hole wins a tie with a pad
  while the pointer is inside the hole.
- **Placement links** (kdraft-doc `link`, engine `links`,
  `commands_link`, UI `ui_link`): see `docs/GUI.md` "Placement links" and
  the model in `docs/PLAN.md`; `view.pages_per_layer`, `doc new
  --layer-pages`.
- **Layer colours** (kdraft-doc `layers`): presets black / layer / grey,
  per-layer colour and opacity, draw order = list order, drag reordering.
  Decision from the real kicad-cli 10.0.8 plots (now fixtures in
  `fixtures/kicad-cli-svg`): copper layers are black with white drill
  knock-outs (filled circles in pads, a stroked white slot); edge cuts,
  fab and courtyard have none. Black ink takes the layer colour; the
  knock-outs are collected from all layers of a coloured view and drawn
  once on top, as a combined plot does (so a hole shows through every
  layer, like the board). **Bug fixed on the way**: the SVG reader treated
  white shapes as page background and dropped the knock-outs, so plotted
  pads never showed their holes; now only page-sized blank shapes are
  background. Native views colour pads, outline, bodies, designators,
  values and DNP marks from the same layer colours.
- **3D views** (`render3d`): see `docs/GUI.md`; image primitive in all
  back ends; background job and placeholder.
- **Fixture runner** (kdraft-source `fixture`): answers `version`, `pcb
  export svg` and `pcb render` from recordings; `kdraft-gui --fake-kicad
  DIR` and hidden `kdraft export --fake-kicad DIR` use it.
- **Leftovers**: view name label above the view's dimensions; pages list
  whole rows and title tooltips.
- **Not done**: ellipses; table column widths by dragging; in-place
  editing of note lists on the canvas (the inspector edits notes); layer
  legend item; drag-to-place frames for views and tables; 3D view template
  option in `doc new`; a spinning indicator (the 3D placeholder says
  "Rendering 3D view..."); italic text on the canvas (egui has no slant;
  exports are italic); rotated texts are edited unrotated; 3D pictures
  are not rotated with the view's rotation; the native layer view draws
  the same content for every layer (only plots differ per layer).

## Verified on Windows by a person (user, 2026-11-25, later build)

- The GUI's background schematic BOM fetch works with real kicad-cli
  10.0.8: log "BOM from the schematic: 62 lines", inspector "BOM: from the
  schematic".
- Reported then and fixed in the following commit: "Layer pages" refused
  without a selected view ("why do I need a fabrication view to call add
  layer pages?"), and the log showed errors "render thumb:<page>: page
  gone" / "render sheet:<page>: page gone" after deleting a page.

## ODB++ board sources (2026-12-02, O2)

- `kdraft-odb::board` builds the board model from a step; the document
  records `(source (odb "job" (step "S")))`; `kdraft-source` decides
  format, loading, fingerprint and capabilities (see docs/ODB.md).
- CLI: `inspect`, `drill-table`, `diff`, `doc new` (with `--step`),
  `check`, `export` and `doc validate` work on jobs (CLI test over the
  fixture job). Editor: Open / New from board / drag and drop accept jobs,
  reload and the change banner work for archives and folders (polling a
  folder by its files).
- Measured (debug build): user board B job to board model 0.05 s, `doc
  new` 0.25 s, 7-page PNG export 0.5 s; sample_design 0.4 s / 0.7 s;
  rigid-flex 0.7 s / 1.3 s.
- Compared with user board B's `.kicad_pcb` (ignored test): outline,
  684 holes, 254 parts (positions, angles, sides, DNP), all pads and the
  copper of 4 layers agree; the differences are format differences (see
  docs/ODB.md, "Comparison with KiCad").
- O3 (in progress): every mapped layer of a job is read as artwork with
  nets (`Board::art`); layer views draw it in layer colours or by net
  group, negative features and negative (plane) layers are cut in file
  order (docs/ODB.md, "Layer artwork and polarity"). User board B, debug
  build: board model with artwork of 30 layers (45987 items) 0.22 s;
  display list of a copper layer view 1-3 ms; 11-page PNG export at
  80 dpi 2.0 s. sample_design: 14 pages 3.9 s.
- O3 rest (done): net groups over a job's nets in all four colour modes
  with legends (test on the fixture job); layers of other tools named by
  kind (`Doc.n`, `Mask.n`, `Silk.n`, `Paste.n`, `Rout.n`) and coloured
  by palettes like their KiCad kin (tested on both public samples); pad
  resize factors, `.board_thickness` units and step BOMs (`boms/`,
  hand-written fixture) decided and read (docs/ODB.md).
- Editor frame times with jobs, measured headless (`kdraft-gui
  --screenshot x.png --script page2.json --bench-panzoom 320 doc.kdraft`:
  40 frames each of wheel zoom in, middle-button pan, zoom out, pan back,
  16 ms apart, on the F.Cu layer page at 1400 x 900, texture limit 4096 as
  on a desktop GPU; debug build of kdraft with optimised dependencies, 2
  cores). Before: the frame in which a finished raster arrived took
  36-51 ms (conversion of the pixels to egui's image on the editor's
  thread). Now the render worker makes the image (`jobs::run_raster_image`)
  and the editor only hands it over:

  | Job | Frames | Mean | p95 | Max | Over 30 ms | Rasters arrived |
  | --- | --- | --- | --- | --- | --- | --- |
  | designodb_rigidflex (10 copper layers) | 320 | 2.0-2.3 ms | 3.3-3.7 ms | 8.2-9.2 ms | 0 | 14 in 6.7 s |
  | user board B (4 copper layers) | 320 | 1.9-2.0 ms | 3.1-3.3 ms | 6.2-9.2 ms | 0 | 14 in 7.0 s |
  | sample_design (8 copper layers) | 320 | 2.1-2.4 ms | 2.9-4.1 ms | 6.4-33.1 ms | 0 and 1 | 14 in 7.4 s |

  (two runs each; the one 33 ms frame had no raster arriving, most likely
  the second core busy rasterising). Not measured: the upload of a new
  texture to a real GPU (at most 4096 x 4096 pixels, 64 MB, once per
  finished raster) and a release build on Windows. Rasters of jobs take
  the same path as plotted and native views: one texture per item,
  rendered on the worker for the zoom bucket (half-octave steps) after the
  zoom settles, kept until the item or bucket changes, at most 4096
  pixels a side. Nothing is tiled (neither for plotted views): at high
  zoom a view's texture is limited to 4096 pixels and gets soft; tiling
  stays on the list (Next tasks, GUI).
- O4 (editor, done): File > Open ODB++ job folder... (rfd folder
  picker) and a start-screen button; the step dialog for jobs with
  several candidate board steps (choice stored in the document); the
  inspector's board rows (source, step, units, version, writer); 3D views,
  plot mode and kicad-cli disabled or replaced by a reason for jobs;
  `inspect --nets` works on jobs. Verified headless: kittests
  `tests/odb.rs` (open, default set, inspector, copper page features,
  dimension snapped to a pad and a hole, change banner, step dialog) and
  CLI tests over every subcommand. Screenshots of sample_design looked at
  (outside the repository). Needs the user's Windows: the native folder
  dialog, the editor with a real job. Known gap: `inspect --nets` counts
  only pads for jobs (tracks, vias and fills are not told apart in
  features), so those columns read 0.

## STEP models (2026-12-02)

Views of STEP parts and assemblies through OpenCascade compiled to
WebAssembly (`kdraft-step`, see docs/STEP.md): import with the assembly
tree, mesh-based and exact hidden lines, model views in documents with or
without a board, `kdraft doc new part.step`, `kdraft inspect part.step`,
editor support (Open, Insert > Model view, inspector, snapping, reload).

Measured here, release build of `kdraft` (Linux, 2 cores; one run each),
cache cleared first (`/home/claude/tools/step-bench.sh`, outside the
repository). "Views" is `kdraft export` of the four-view drawing set
(front, top, right, isometric) at 50 dpi, the method chosen
automatically:

| File | Size | Parts / triangles / edges | Import | 4 views, first | 4 views, from cache | Method |
| --- | --- | --- | --- | --- | --- | --- |
| first use: kernel compile + plate fixture | | | 27.6 s | | | |
| plate fixture, module cached | 19 KB | 1 | 0.35 s (process start included) | | | |
| as1-oc-214 | 0.4 MB | 18 / 6.6k / 354 | 0.7 s | 6.6 s | 0.02 s | exact |
| Ventilator | 2.2 MB | 1 / 19k / 790 | 3.5 s | 18.6 s | 0.02 s | exact |
| 11752 | 1.6 MB | 1 / 77k / 1741 | 4.5 s | 31.6 s | 0.03 s | exact |
| KR600_R2830-4 | 13 MB | 1 / 158k / 9327 | 19.3 s | 1.2 s | 0.06 s | mesh |
| RC_Buggy_2_front_suspension | 15 MB | 211 / 1.15M / 24614 | 54.5 s | 10.0 s | 0.2 s | mesh |
| ESP32-PoE-ISO (KiCad export, 30 MB) | 29 MB | 124 / 161k / 18981 | 19.0 s | 1.7 s | 0.11 s | mesh |

So the line views of the 30 MB KiCad board take well under the 20 s
target per view the first time and are immediate from the cache. The
905-part assembly of the earlier kernel study is not among the files
here; the largest assembly measured is the 211-part suspension (1.15
million triangles). Not measured: the editor's frame times with a model
view (the views are drawn on the render worker like any other view and
arrive as textures, see the ODB++ frame times above), the editor's child
process start on Windows, memory use (the kernel is capped at 3 GB).
The release build of `kdraft` alone took 12.5 min from a clean target
folder here; the binary is 43 MB.

Verified: kdraft-step's tests (import, tree, names, colours, inch
units, cache round trip, mesh versus exact removal on four orientations
of two fixtures), engine tests (drawing set, links, dimensions, SVG with
dashed hidden lines and arcs as curves, shaded picture, commands),
exports looked at (/home/claude/kdraft-samples/step/). Needs the user's
Windows: the editor with a real model, the worker process and the cache
folder under `%LOCALAPPDATA%`, the native file dialog.

## Net groups and coloured copper (2026-12-02)

Net groups belong to the document: name, colour, description, members by
net name pattern (`*`, `?`, whole name, case-sensitive) and by KiCad net
class (read from the `.kicad_pro` next to the board: classes, patterns and
assignments as KiCad 9 and 10 store them). The first group in list order
wins for a net that matches several; `kdraft check` reports overlaps,
groups that match nothing and classes the project does not define. Views
that show copper have a net colour mode (off, overlay, highlight, all;
overlay keeps other copper in its layer colour), a rest colour or "hide
the rest" for highlight and all; the `colours` link property carries the mode,
so layer pages switch together. Pages that get net colours get a net
legend (a table kind, `net_legend`). Commands: `netgroup.add`, `.update`,
`.delete`, `.move`, `.from_classes`, `.import`, `view.set_net_colors`,
`legend.add_nets`; `kdraft inspect --nets`.

How copper is coloured: the board file's own geometry (tracks and arcs
with round ends, vias, pads in their shapes, the stored zone fills) is
drawn for the coloured nets. In plotted views the kicad-cli plot of the
layer is drawn in the rest colour underneath, so copper without a net
(text, graphics) stays and nothing is refilled. The native preview draws
all copper from the board file now (it drew only pad outlines before).
This replaces the private-copy route (one plot per group): it needs no
extra plots and no edited boards, and is exact where the native geometry
is; see "Unverified" below for where it is not.

Verified here:
- native F.Cu copper of the KiCad 9 test board against kicad-cli's recorded
  plot of the same layer (`netcopper::tests`): copper area agrees within
  2 % (anti-aliased edges), drill marks excluded;
- shapes against hand-computed outlines: rect, oval, roundrect, chamfered
  corners, trapezoid (KiCad's corner formula), custom pads (anchor,
  polygon, line, ring), tracks, arcs, through and blind vias, zone fills,
  KiCad 9 net table and KiCad 10 net names on items, unused inner flashes;
- every fetched KiCad 9/10 demo board loads its copper; on the Feather demo
  every track end that lies on a pad has the pad's net (hundreds of ends);
  user board B (no project file): 4 copper layers, 6496 copper pieces in
  8 ms, 1051 track ends on pads all agree;
- net classes of the Feather and video demo projects; commands, checks,
  link following, legends, file round trip; SVG export with group colours
  as vector paths and no raster image; kittest of the whole flow;
- headless screenshots in /home/claude/kdraft-samples/nets/ (native
  preview, no kicad-cli here).

Needs the user's KiCad: `real_kicad_net_copper_equals_plot` (ignored)
plots every copper layer with kicad-cli and checks that the net copper
from the board file lies inside the plot (composite equals the plain
plot), printing the plot-only area per layer. On Windows:

    set KDRAFT_KICAD_CLI=C:\Program Files\KiCad\9.0\bin\kicad-cli.exe
    set KDRAFT_NETS_BOARD=C:\path\to\board.kicad_pcb
    cargo test -p kdraft-engine real_kicad_net_copper -- --ignored --nocapture

Unverified or approximated: pads with a KiCad 9 padstack use their default
shape on every layer; unconnected inner-layer flashes with
`remove_unused_layers` are dropped when no track, via or fill of their net
reaches them (KiCad decides by its connectivity); net names containing `*`
or `?` cannot be matched literally; black-and-white export keeps groups
apart by colour only (no hatching); the net list of the project is not
re-read when only the `.kicad_pro` changes (reload the board).

## Uniform layer pages (2026-11-25)

Reported on Windows: Edge.Cuts looked different on the F.Cu and In1.Cu
layer pages (the reference carried KiCad Default's raw colours as
overrides from before the palette fix, the other pages followed the
paper-adapted document palette). Now layer pages follow their reference's
colours (new link follow property `colours`), differences are shown with
Match buttons and a check finding, raw KiCad screen colours on a view get
a Reset hint, and the built-in KiCad palettes have paper variants.
Documents are not rewritten automatically.

## Settings, palettes (2026-11-25)

User request: settings stored (layout, kicad install path, ...), a
settings page, KiCad colour import, default layer colours on insertion.
Built: one settings file shared by the editor and the CLI (sections
kicad, documents, palettes, ui), kicad-cli precedence flag > env >
setting > newest install with all installs listed, extra `--define-var`
variables, a shared cache folder option with size and Clear, document
defaults used by `doc new` and the editor, window/panel/dock/tool layout
and per-document page and zoom remembered, a settings page (General,
KiCad, Documents, Layer colours, Cache), layer palettes with KiCad's
built-in themes and KiCad theme import (adapt for white paper), document
palettes stored resolved in `.kdraft` and applied on every insertion
path. CLI: `kdraft settings ...`, `kdraft kicad list`.

Verified headless only (unit, property and kittests; screenshots of every
settings section in both themes looked at). UNVERIFIED: KiCad theme files
written by KiCad itself (none were available; format taken from KiCad
10.0.8's source, tests use hand-written files), monitor checks of the
saved window position on a real multi-monitor Windows desktop, the
native file dialogs of the settings page. Not done: cache size limit with
eviction, UI language selection.

## Numbered callouts (2026-11-25)

Reported by the user on Windows (build 8d56f0b): "callout number cannot
be increased. should increase automatically on placement if the page
already has one or modified later by hand." Callouts only showed a
derived number (note or BOM item). Now a callout shows a label (default,
auto-numbered on placement per page or per document), a note number, a
BOM item number or the designator; labels are edited in the inspector,
in place on the canvas, with +/−, by "Duplicate with next number" and by
`callout.renumber`; balloon shapes circle/square/hexagon/none; optional
strict gap check. Commands: `item.add_callout` (label/kind), 
`callout.set_label`, `callout.bump`, `callout.set_kind`,
`callout.renumber`, `callout.set_shape`, `callout.duplicate_next`,
`document.set_callout_numbering`. Verified headless (engine property
tests, kittests, screenshots and PNG/PDF/SVG exports looked at); not yet
seen on Windows.

## Missing input: ask or default (2026-11-25)

Commands that miss an input now ask for it or take a default:

- Layer pages: works from any page; reference = selected view, the only
  view on the page, or a new placement (centred, fitted scale); pages
  after the current page or at the end; an empty untitled current page
  can be the first layer page; one-line summary before Create.
- Link placement to… without a selection: pick the item, then the
  reference.
- Dimension and callout tools on a page without a board view: place a
  fabrication view first, then the tool continues. Dimension commands
  ignore 3D views when choosing the default view and say what to do when
  there is none.
- `dimension.board_size` without a view on the page: adds a fabrication
  view first.
- `item.add_callout` without `target`: the part's BOM line, else the first
  note on the page, else a new note list with a note for the part.
- `notes.add` without a note list: the selected or first list on the page,
  else a new one; `item.add_notes` without `at`: top left of the drawing
  area.
- Text, line, rectangle, polyline and circle tools are enabled without a
  board.
- New pages are titled after their position ("Page 2"), not the page
  count.
- Kept as refusals (nothing sensible to default to): distribute with fewer
  than three items, match with fewer than two, align and arrange commands
  without a selection, removing the last page, style copy/paste without a
  selection, views/tables/dimensions without a board, renumbering a BOM
  without a BOM table (the message says to place one).
- Background renders of a page or item deleted while waiting are dropped
  quietly (waiting jobs are cancelled when the document changes); 3D
  renders use one worker slot per picture.

## Pages panel (2026-12-03)

- Reported by the user: a new page could not be moved between the BOM
  pages. Cause: the drop test ("is the pointer over the list?") used the
  rectangle of the scrolled content, not of the visible list, so drops
  were ignored once the list had scrolled by more than its visible
  height. The page list and the item tree now test the visible rectangle.
- A dragged page or item held at the upper or lower edge scrolls the list.
- The line between Pages and Items is a handle (drag; double-click for the
  automatic height); `pages_height` in the settings, never more than the
  pages need.
- Tests: `a_page_is_dropped_in_a_scrolled_list`,
  `dragging_a_page_to_the_edge_scrolls_the_list`,
  `the_pages_section_can_be_made_taller` (kittest); checked headless at
  1200 x 760 with user board B (7 pages). Not yet tried by a person.

## STEP animation, documents without a board (2026-12-03)

- README animation `step-views` (record.py): the drawing set of a STEP
  file, the isometric view made dimetric and free, a full turn and a tilt
  by dragging the angle fields, hidden lines dashed, shaded with edges.
  Model: kdraft's own `fixtures/step/controller-module.step`. Recorded
  here with a debug build (about 6 minutes, 205 frames, 2.7 MB); the
  scene takes 256 colours from all frames, the others keep 160 from the
  changes.
- Found while recording: `check` reported the error "no board loaded" for
  a document without a board source (a STEP file alone), shown as "1
  issue" in the status bar. Such a document is no longer reported; a
  board source that cannot be loaded still is. Other checks (links, items
  off the page) are still skipped without a board.

## STEP section views (2026-12-03)

Full section views of model views, to show parts hidden behind bigger
ones. Nobody has used them by hand yet; everything below was checked
here (tests, CLI exports, headless editor screenshots).

- Kernel (`kdraft-step`, worker process): parts crossing the plane are
  intersected with a half space, the rest goes through the exact
  hidden-line removal; cut faces come back as closed outlines per part.
  A failed or invalid cut draws the part uncut, with a warning on the
  view and a `section-cut-failed` finding in `check`. Disk cache keyed by
  plane, parts and excluded parts.
- Document: a section view is a model view with orientation `section` and
  a `(section ...)` block (parent, cutting line, letter, flip, offset,
  parts not cut, hatch spacing); old files read unchanged; round trip
  tested.
- Drawing: wide outline and thin hatch of the cut faces (45/135 degrees
  and three spacings by part index), fill with the part colour in the
  shaded styles, label "SECTION A-A  SCALE 2:1"; the parent's cutting
  line per ISO 128 (thin long-dash dotted, wide ends, arrows in the
  viewing direction, letters). Looked at in PNG exports of the assembly
  and controller-module fixtures and in headless editor screenshots.
- Commands `view.add_section`, `view.set_section` (undoable; in `kdraft
  cmd list`); removing a parent removes its sections; `check` reports a
  section without its parent (`section-parent`).
- Editor: Section view tool (Insert menu and floating bar), inspector
  sections Section and Parts not cut, three handles on the cutting line
  in the parent (ends, whole line). Placement avoids other items and
  stays on the sheet.
- Tests: kernel (plate through and beside the hole: loops and areas;
  assembly: which parts are cut, excluded part whole, simulated failed
  cut reported; controller module: the heat sink's five fin loops, 300
  mm²), document round trip and letters, engine (commands, drawing,
  cutting line, undo, round trip, missing parent, deleting the parent),
  kittest (tool, inspector flip and offset, undo, handle drag), hatch
  unit tests.
- Measured (one cut through the middle, see `docs/STEP.md`): fixtures
  0.3 to 1.2 s, public models 1.6 s (18 parts), 5.8 s and 7.6 s (1 part
  each), 26 s (124 parts), 63 s (1 part, 9327 edges); RC_Buggy_2_front_suspension did not finish within
  about 45 minutes (in the editor the worker stops at 600 s and the view
  says the model is too large). No cut failed on any of them.
- Found in review with two sections on the top view of the controller
  module and fixed: with no room in projection and none further out, the
  section was put on its own parent (the search for a free place did not
  count the parent); a shaded section also drew the whole model's picture
  under its own, so parts in front of the plane showed through. Tests:
  `a_section_without_room_in_projection_is_not_put_on_its_parent`.
- Reported by the user after trying it (2026-12-03) and fixed: the
  cutting line stayed in the parent after its section was deleted, and
  went "after some time". The parent's picture in the editor was keyed
  by the parent alone, so it was not drawn again when a section was
  added, changed or deleted (exports were right); the key now holds the
  parent's cutting lines, and a section's key its parent's orientation.
  The user also had to unlink a section to move it off another view: a
  section view now moves alone when dragged or nudged, its parent moves
  both. Tests: `item_key_of_a_model_view_follows_its_sections`,
  `the_parent_is_drawn_again_when_a_section_comes_and_goes`,
  `a_section_view_moves_alone_and_with_its_parent`.
- Progress mark (asked for by the user): a wheel and the status in an
  item's frame while its picture is made, see `docs/GUI.md`. Test:
  `a_view_shows_a_progress_mark_until_its_picture_is_there`; seen in a
  headless screenshot while a section was cut. Not yet seen by a person.
- README animation `section-views` (record.py).
- Open decisions taken (conventional choice): the section is a true
  projection of the parent (no "upright" option); letters skip I, O, Q;
  duplicating a view does not copy its sections; while the cutting line
  is dragged each step asks the worker for a new cut in the background
  (the picture follows when it is done; not measured for feel).

## Page delete crash, layer views on one page (2026-12-06)

- Reported by the user: deleting a page that is not the last crashed the
  editor. The page's context menu runs inside the loop over the page
  rows; after "Remove page" the loop went on with the old count and
  indexed past the end. The loop now stops when a page is gone (the rows
  are drawn in the next frame). Test:
  `a_page_before_the_last_is_deleted_from_its_menu` (it reproduced the
  panic before the fix). Deleting through the Page menu or the command
  was not affected.
- Found while recording the animation `layer-views` and fixed: after a
  change in the inspector (the document's palette), views whose render
  jobs had to wait kept the old picture for good (five of eight layer
  views stayed black). The inspector runs before the canvas in a frame;
  the canvas then submitted jobs with the new key but the document
  snapshot from the frame's start, and the old picture counted as up to
  date. `want_texture` now takes a fresh snapshot when the document has
  changed since. Test:
  `a_palette_change_in_the_inspector_reaches_every_view` (fails without
  the fix). This was in the editor since the render worker; it needed
  more views on a page than render threads (one) to show.
- Asked for by the user: Insert > Place layer views… (and "Place layer
  view" in the Layer pages window), command `view.place_layers`: the chosen layers as unlinked views on the
  current page, in a grid at one fitted scale. Tests:
  `layer_views_are_placed_on_one_page_and_not_linked`,
  `grid_takes_the_largest_scale`,
  `layer_pages_window_places_unlinked_views_on_the_page`; seen in a
  headless screenshot (8 copper layers of the demo board, 3 x 3 at 2:1).
  The grid ignores items already on the page.
- A layer view's label said "LAYER   SCALE 2:1" whatever it showed; it now
  names its layers ("LAYER F.Cu   SCALE 2:1"). This changes the label of
  existing layer views in exports.
- Not tried by a person.

## Pictures and clipboard paste (2026-12-06)

PNG, JPEG, GIF (first frame), WebP and SVG pictures as linked files on
any page. Nobody has used this by hand; everything below was checked
here with tests, CLI exports (PNG and PDF looked at, the PDF rendered
with pdftoppm, the SVG export with rsvg-convert) and headless editor
screenshots. Formats and limits: `docs/PICTURES.md`.

- Review with files of other origin (a 1600 x 1000 JPEG at 200 dpi, a
  PNG with transparency, a matplotlib plot as SVG, a hand-written SVG
  with a gradient, a clip path, dashes, rotated text and opacity), four
  in one `item.add_image`: PDF rendered with pdftoppm looks right, the
  JPEG is in the PDF as JPEG (pdfimages), the PNG with its soft mask. The
  matplotlib plot's curves are 300 dpi pictures, since matplotlib clips
  everything (rectangular clip paths as vectors would be the next step).
  Fixed in review: a row of several pictures stuck out of the drawing
  area by its gaps; the size fields' numbers ran into their unit.
- Not verified anywhere: the GitHub builds with eframe's clipboard
  feature (Windows, macOS, Linux); the next CI run will show.
- Document: the existing `(image "path" (at x y) (size w h))` node is
  read and written unchanged; `(aspect free)` is added only when the
  aspect ratio is unlocked. Paths are relative to the document's folder
  (absolute when not possible); Save as to another folder rewrites them.
- Drawing: raster files keep their bytes for PDF (a JPEG stays DCT, its
  bytes verbatim in the PDF) and SVG output (right MIME type), and are
  decoded once (at most 4096 px a side) for the screen and PNG. SVG via
  usvg into kdraft's display list: solid fills and strokes, dashes,
  transforms, markers, text (outlines, system fonts; missing families
  drawn in IBM Plex Sans with a warning) stay vectors; gradients,
  patterns, clip paths, masks, filters, group opacity, blend modes, dash
  offsets and nested SVG images are drawn with resvg at 300 dpi in place,
  with a warning naming them. Screen, PNG, PDF and SVG draw the same
  display list (compared by eye on a mixed SVG).
- Missing or unreadable file: red frame with a cross and the file name,
  warning on export, `check` finding `image-file`. Changed file: read
  again (stamp of size and time; the editor polls once a second).
- Commands `item.add_image` (path or paths side by side, at, width,
  height, page) and `item.set_image` (path, width, height, keep_aspect,
  original, at), undoable, in `kdraft cmd list`. Default size from the
  file's density (PNG pHYs, JPEG JFIF, else 96 dpi; SVG 96 units per
  inch), fitted to the drawing area. Only the file header is read for
  the size (a 24 MP JPEG is added in 0.01 s; decoding happens on the
  render workers).
- Editor: Insert > Image… (file dialog, outline at the pointer, click
  places the centre), files dropped on the canvas (pictures placed side
  by side as one undo step; other files opened as before), corner
  handles (aspect kept when locked, Shift toggles), inspector section
  Image (file, Replace…, Original size, W/H with lock, format line),
  items list "Image <file name>" with its own icon.
- Clipboard: eframe's `clipboard` feature is now on (it was off, so text
  fields had no system clipboard either). Ctrl+V and Edit > Paste: a
  bitmap is written to `<document>_images/pasted-<hash>.png` (once per
  picture) and placed at the pointer or the middle of the canvas, one
  undo step; text naming picture files places them; a text field with
  the keyboard keeps its paste. A never-saved document gets "save the
  document first" and nothing is written. kdraft has no copy/paste of
  its own items, so there is nothing for a picture paste to conflict
  with. Copied files from Explorer/Finder are not seen (egui reads text
  and bitmaps only). No real clipboard was available here: not tried on
  any platform.
- Tests: document round trip (old and new form); render tests (pixels
  of PNG, JPEG, GIF, WebP and SVG at known places, JPEG bytes in the
  PDF, SVG paths as paths and no image object in PDF/SVG, gradient
  fallback picture, missing font, changed and missing file, large
  picture reduced); engine (sizes from density, fit to the drawing area,
  set_image with undo, missing file placeholder/warning/finding, file
  back on disk, Save as relinking, pasted file once and unsaved refusal);
  kittest (Insert > Image with the dialog answered directly, drop of two
  files, corner drag with and without Shift, inspector lock and Original
  size, paste of a bitmap twice, undo, pasted path, unsaved document, a
  text field keeping its paste). Test pictures are kdraft's own
  (`fixtures/images`, `scripts/make-test-images.py`).
- Size: release `kdraft` (CLI, without STEP) 14.2 MB -> 19.2 MB,
  `kdraft-gui` (glow, without STEP) 27.2 MB -> 34.3 MB. Most of it is
  usvg's text support (font shaping and reading: harfrust, skrifa,
  read-fonts) and the clipboard crates; not measured one by one.
- Not done: BMP/TIFF/HEIC; EXIF orientation; italic for generic SVG
  families (IBM Plex Sans is bundled without italic); copying pictures
  or items to the clipboard; pasted pictures are not moved along on Save
  as (links are rewritten instead).

## Drawing sheets carried inside the board (2026-12-17)

A `.kicad_pcb` of KiCad 9 or newer can carry files (`embedded_files`):
worksheets, 3D models, fonts, datasheets. kdraft reads them and can draw
on an embedded sheet. Nobody has used this by hand; checked here with
tests, CLI exports and headless editor screenshots.

- Format (zstd level 15, base64 in 76-column lines between `|` markers,
  types worksheet/model/font/datasheet/other, `kicad-embed://<name>`
  links, 128-bit MurmurHash3 checksum) taken from KiCad's own source,
  `common/embedded_files.cpp` and `include/embedded_files.h` of the
  GitHub mirror (seed 0xABBA2345). **No KiCad was available here**, so
  no board written by KiCad was read: the fixtures in `fixtures/embedded`
  are written by `scripts/make-embedded-fixture.py` with the system's
  libzstd and that seed.
- Fixed in review (checked by hand with the CLI on the three fixtures):
  a sheet that cannot be loaded was reported once per page and named
  itself as a Rust value (`Embedded("bad-zstd.kicad_wks")`); it is now
  reported once per session, in plain words. `doc new` on a board that
  carries sheets none of which is chosen now lists their
  `kicad-embed://` names, which is what `document.set_sheet` takes.
- The checksum is stored and not checked (a wrong one should not cost a
  drawing). Damaged base64, damaged zstd, a file without data, a
  duplicate name or data that decompresses past 256 MB each give a
  message naming the file; the board stays usable.
- Payloads are decoded on demand and kept, so a board carrying a large
  model opens as fast as one without; `stated_size` reads the size from
  the zstd header without decoding.
- `select_sheet()` order is now page, document, project
  (`kicad-embed://name` understood), the board's only embedded worksheet,
  default. The last rule is kdraft's own, for a board handed over without
  a project file; with several worksheets and nothing choosing, the
  default sheet is used (no silent pick). Page and document settings also
  take `kicad-embed://<name>` and `embedded`.
- kicad-cli is given a real file: the sheet is written into the drawing
  cache, keyed by its contents, and passed as `--drawing-sheet`.
- `kdraft inspect` lists name, type, size and link per embedded file
  (text and JSON).
- Editor: the page inspector's Sheet row names the sheet and says when it
  is the board's; with embedded sheets the "Choose…" button opens a menu
  (From a file…, each sheet, KiCad's default).
- Tests: board parsing (one sheet, mixed types, damaged, limit), decoding
  against the file the fixture was made from, selection (board alone,
  project link, overrides, several), the sheet actually drawn, the
  `kicad-embed://` setting through the file, the extraction for kicad-cli
  with a fake runner (and that it is written once), CLI inspect text and
  JSON, `doc new` reporting the origin.
- Dependency: ruzstd 0.9 (MIT, pure Rust, decoding only).
- Not done: embedded 3D models are listed but not drawn (the natural
  next step for the STEP side), embedded fonts are listed but not used,
  and kdraft never writes embedded files. See `docs/EMBEDDED.md`.

## Moving and hiding a view's name (2026-12-17)

Every view draws its name and scale under it; that name can now be moved
or switched off, per view. Nobody has used it by hand; checked here with
tests, CLI exports and the headless editor.

- `(view ... (label (show no) (offset 4 -2.5)))`, written only when it is
  not the default (shown, in its usual place), so every existing file
  reads and writes unchanged. Unknown children of `(label ...)` are kept,
  leaving room for a text of one's own later.
- All four kinds of name obey it: board and layer views, 3D views, model
  views and section views (`page.rs` and `models.rs` go through
  `kdraft_render::view::label_at`).
- Command `view.set_label` (ids, show, offset, by, reset), undoable, in
  `kdraft cmd list`.
- Editor: the name has a handle of its own; dragging it moves the name
  alone, one undo step, snapping as elsewhere. The inspector's Name row
  has Show and Reset position (enabled once moved).
- Bounds: a view's box never included its name (alignment, distribution,
  links and the off-the-sheet check all measure the view's content), and
  that has not changed, so hiding a name leaves no gap and moving one
  does not drag the view's box along. Because the box does not follow it,
  a name moved out of the drawing area would go unnoticed, so `check`
  reports it (`view-name-outside`).
- `kdraft_engine::bounds::view_label` says where a name sits (for the
  editor's handle), worked out as the renderer does: centred under the
  view's frame plus the offset. For a plotted view whose layers reach
  past the frame (silkscreen outside the board) the drawn name sits a
  little lower, because that extent is only known after kicad-cli has
  plotted; the grab area is then a few millimetres off, which costs a
  second attempt at grabbing, not a wrong result (the drag applies a
  delta).
- Not done: the text itself cannot be changed, and its size and font come
  from the document style, as before.
- Tests: document round trip (old form, hidden, moved, unknown parts
  kept), drawing (name there, gone, moved by a known amount) for board,
  model and section views, the measured geometry against the drawn text,
  bounds unchanged when hidden or moved, the command with undo and its
  errors, the check finding, and a kittest (drag the name, the view stays,
  one undo step, Reset position, Show).

## Line breaks in sheet texts (2026-12-17)

- Reported by the user from their own board: a title-block text written
  in KiCad as `"TESTSSS...\n"` came out with a box at the end. The
  s-expression reader turns `\n` into a line break, as KiCad does, but
  the sheet drew the text as one run, so the break reached the font and
  was drawn as a missing glyph.
- A sheet text is now drawn line by line, baselines 1.5 text heights
  apart (KiCad's `INTERLINE_PITCH_RATIO`), the block placed where a
  single line would sit by the item's vertical justification, the widest
  line deciding how much `maxlen` shrinks it. A break at the end adds no
  line, as in KiCad. Test:
  `a_sheet_text_with_line_breaks_is_drawn_line_by_line`.
- Checked on the user's own board (not in the repo): the text draws as
  one line with nothing after it.

## Boards written by KiCad, read here (2026-12-17)

The user's own board (KiCad 9, `version 20241229`, 15 MB, 9 embedded 3D
models of 44 MB in all and one embedded worksheet) is the first board
written by KiCad that kdraft has read embedded files from: `inspect`
lists all ten with their sizes in 0.65 s, `doc new` picks the board's own
worksheet without a project file, and the page draws on it. So the format
notes above are confirmed from the other side for reading; writing is
still untested because kdraft never writes embedded files.

## The start screen's card holds its recent files (2026-12-17)

- Reported by the user ("overflow"): the card was a fixed 520 x 380, but
  up to seven recent files were drawn in it, so the last ones crossed its
  lower edge. The card now grows with its content and stops at the
  window, and only as many files as fit are listed (all ten in a tall
  window, three at 900 x 420). Test:
  `the_start_screen_card_holds_its_recent_files` asserts the content lies
  inside the card.

## A plot that gives nothing now shows (2026-12-17)

- Reported by the user: kicad-cli found and tested, and the views still
  drew the NATIVE PREVIEW note. A plot run that produces nothing (export
  failed, no transform fitted, fit too poor) has always warned, but the
  status bar read "kicad-cli 10.0.8 (settings)" as if all were well. It
  now reads ", plots failed (native preview)" and names the reason on
  hover. The reason for that board is not known yet.

## ODB++: a step profile that is not the board (2026-12-17)

Reported by a user with a job written by Altium Designer 26.10.1.5: the
drawing set was useless because the step profile held a 10 mm circle
while the board is 213 x 137 mm, its outline on a mechanical layer
(CONTEXT=MISC TYPE=DOCUMENT). kdraft now judges the profile by the job's
own components before using it, and looks for the outline on a layer
when the profile cannot be this board. Rule, thresholds and what a
genuinely small board sees: `docs/ODB.md`, "When the profile is not the
board".

- The rule: at least 8 components to judge at all; a component is on the
  board when its origin is inside the profile or within 1 mm of its box;
  more than half off the board means the profile is not the board. A
  replacement layer must chain into a closed loop (ends within 0.02 mm)
  holding at least 90 % of the components; rout layers first, then
  document layers whose name reads like an outline (Altium's `_m<N>`
  suffix stripped, `keep`/`keepout` never). Nothing is invented: with no
  layer qualifying the profile stands and the warning says so.
- Said in the board's warnings, in `kdraft inspect` (the size line names
  the source, `board.outline` in JSON), in `kdraft check` (`odb-outline`)
  and in the editor's Document section (an Outline row with the source
  under it, in the warning colour when the profile was passed over).
- The user decides: `document.set_odb_outline` (a layer name, `profile`,
  or null for kdraft's choice), stored as `(odb "job" (step "PCB")
  (outline "..."))`, reachable from the Outline row and `kdraft cmd run`.
- Verified on the user's job (read here, nothing of it in the repo): the
  size went from 10.00 x 10.00 mm to 213.00 x 137.00 mm, 4 copper
  layers, 502 components, 277 nets, 696 holes, 24 matrix rows, 57
  packages; `doc new` writes 7 pages in 0.5 s and `export --format png`
  takes 2.0 s; fabrication, assembly, drill drawing with its table, layer
  stack and BOM pages all come out right by eye.
- Fixture: `fixtures/odb/altium-profile`, kdraft's own job of the same
  shape (6 mm circle as the profile of a 60 x 40 mm board, the outline on
  BOARD_OUTLINE_M8, a keep-out loop that must not be taken for it).
- Tests: the name rule, the choice on the fixture (rout layer tried
  first and rejected for being open, keep-out not a candidate), forcing
  the profile and a layer by name, a small board with parts off it
  keeping its profile, too few components judging nothing, a component
  overhanging the edge still counting as on the board; engine round trip
  of the setting with reload, `check` finding and undo; kittest for the
  Outline row and choosing another source.
- Still wrong with Altium jobs, reported but not fixed here: the BOM's
  VALUE column stays empty because Altium writes no `PRP VALUE`,
  `Comment` or BOM DATA records (it writes its own property names such
  as Part_Number, Manufacturer, Case); a drill table can show the same
  tool name twice when two drill layers both number their tools from T1.

## A BOM the user shapes: fields, columns, grouping, filters, templates (2026-12-17)

Asked for by the user after the Altium ODB++ work ("make the bom
configurable. this would be also good for kicad if the part stores
'Part Number' or 'Manufacturer' column", then "allow custom grouping.
dont force default columns or allow them to be changed or saved as
templates for later use", then "maybe add filter feature as well. e.g.
to hide dnp parts, two tables for smd and tht parts"). Rules, thresholds
and the stored form: `docs/BOM.md`.

- **A KiCad board's part fields reach the BOM.** The `origin.is_some()`
  gate that threw away a `.kicad_pcb`'s `(property ...)` entries is
  gone: KiCad properties and an ODB++ job's PRP/BOM DATA records now
  become columns the same way. The schematic BOM is still the better
  source when it is there; this is about the PCB fallback.
- **Mapping.** `value` and `footprint` can be filled from any field, or
  pinned to their own text. Automatic fills a column only when it is
  empty on every part, preferring a field every part carries; when some
  parts have a value and some do not (more than a quarter missing), it
  says which field could fill the column instead of filling it.
- **Grouping.** Any ordered list of `value`, `footprint`, `dnp`,
  `mount`, `side`, `field:<label>`; empty means one line per part;
  unset is kdraft's own (`dnp`, `value`, `footprint`), whose keys are
  the text documents already store. A part whose grouping field is empty
  stays on a line of its own, so nothing merges by what the board does
  not say.
- **Columns** per table, with headings of the user's own, falling back
  to the document's and then kdraft's starting set; part fields are
  offered but never shown unasked (the user's own board carries 90 of
  them).
- **Filters** per table: AND-only conditions (`mount=smd`, `dnp=no`,
  `value~100n`, `field:MPN!=`), no `or` by design. A condition the lines
  are not grouped by adds its key to the grouping, which is said in the
  command result, marked "by filter" in the inspector and reported as
  the informational `bom-grouping` finding. Filtering by `item`, `qty`
  or `refs` is refused, because it would give a wrong quantity.
- **Item numbers** come from the whole BOM and are shared across
  filtered tables; when the keys change they are carried over by the
  references the lines share, never doubled.
- **Templates** (columns, headings, mapping, grouping, filter) live in
  the shared settings file beside the layer palettes, so they outlive
  the document; `kdraft` is the built-in one.
- One BOM per document, because a document refers to one board — the
  user confirmed the constraint ("one bom is ok. since in this stage its
  one pcb per doc"); `kdraft_doc::bom_mapping` carries the reasoning and
  what to reopen if that ever changes.
- Reachable three ways: ten new commands (`table.set_columns`,
  `table.set_filter`, `document.set_bom_field`, `document.set_bom_group`,
  `document.set_bom_columns`, `document.set_bom_filter`, `bom.*` for
  templates), the Table section of the inspector, and the `.kdraft`
  file; all undoable and round-trip tested.
- Checks: `bom-field`, `bom-grouping`, `bom-filtered-out`,
  `bom-callout-hidden`, and `bom-overflow` now counts a table's own
  filtered rows.
- Verified here on kdraft's own fixture `fixtures/kicad9-bom.kicad_pcb`
  (exported page: two tables, SMD and through hole, same item numbers,
  renamed PART NO column, MOUNT column, filtered titles and totals) and
  by eye in the editor (headless screenshot of the inspector). On the
  user's own files, counts only: their KiCad board now offers 92 part
  fields and gives 93 BOM lines from 369 parts; their Altium ODB++ job
  gives 98 lines and says "302 of 502 parts have no value of their own;
  the field Part_Number could fill the column", and mapping value to
  that field regroups it to 126 lines.
- Not verified: nothing was seen on the user's machine or in the GUI by
  a person; no schematic BOM was exercised with kicad-cli here (the
  mapping path for it substitutes cells but does not regroup, by
  design); page splitting still chunks the unfiltered BOM, so a filtered
  table that overflows is reported rather than split automatically.
- No new dependencies.

## Part fields reached the BOM only without a schematic (2026-12-17)

Reported by the user on his own board right after the BOM work: "i dont
see fields for the e.g. hp-controller-v2 board. footprints have fields
like 'Part Number', 'Manufacturer', 'Supplier 1', ...". He was right,
and the fields were not the problem.

- `pipeline::fetch_bom` asked kicad-cli for `BomExport::kdraft(&[])`:
  the five standard columns and nothing else, ever. A schematic next to
  the board is always preferred as the BOM source, so on any real KiCad
  project the whole of the part-field work was bypassed.
- Fixed: the board's own field names are gathered
  (`bom::board_fields`) and passed as `--fields`, at most 64
  (`MAX_BOM_FIELDS`), names holding a comma or a quote left out.
- A field that lives on the footprint but not on the symbol cannot come
  from kicad-cli at all, so after parsing, `bom::add_board_fields` fills
  in from the board by reference what the export does not have. The
  schematic wins where both have a field of the same name; a column
  empty on every line is dropped.
- The order fields are offered in was its own small version of the bug:
  `["Part", "MPN", "Manufacturer", "Description"]` left "Part Number"
  sorted alphabetically among 61. Now ranked by the loose name matching
  (`FIRST_FIELDS`): part number, MPN, manufacturer, supplier (by
  prefix, so `Supplier 1` and `Supplier Part Number 2` rank there),
  package, case, description, comment.
- `kdraft inspect` says `bom: N lines, M parts from the PCB` and, when
  a schematic sits beside the board, a line saying the drawing set
  takes its BOM from there instead.
- On the user's board (read here, counts only): 422 footprints, 61
  distinct part fields, 93 BOM lines from 369 parts; the fields now
  offered first are Part Number, Manufacturer, Supplier 1-3, Supplier
  Part Number 1-3, Package, Description. All 61 fit under the cap, so
  nothing of his is left out of the request.
- Not verified: no kicad-cli here, so the export itself was exercised
  with the recorded runner, not with KiCad. What kicad-cli does with a
  field no symbol carries is handled either way (an empty column is
  dropped).

## BOM sidebar: a search over the fields, and the stall fixed (2026-12-17)

From the user, on his own 422-footprint board with 61 part fields: "add
a filter to the additional fields to e.g. search for Part. there is a
performance problem with the sidebar for the table."

- **Search.** "Add a column (n)" and "Group by more (n)" have a search
  box, matched by `norm_field` containment (so `part` finds
  `Part Number` and `Supplier Part Number 1`, and `MPN` it does not).
  Cleared whenever the list closes, so it never hides what the next
  look is for.
- **The stall.** `Session::effective_bom` rebuilt the BOM on every
  call -- cloning it, filling in board fields and attributes over every
  footprint, and regrouping -- and the inspector asked several times a
  frame. The session now keeps the last BOM with the inputs it was
  built from (the board `Arc`, the schematic BOM `Arc`, and the mapping
  and grouping from `bom_mapping`); the `Arc`s are held, not just
  compared, so an address cannot be reused behind the cache. A fork
  starts with an empty cache. The Table section also builds the BOM and
  its field list once per frame instead of once per row.
- Measured on a synthetic board of the user's shape (420 footprints, 40
  fields, 80 BOM lines; kdraft's own, generated for the measurement and
  not in the repo), release build: `effective_bom` 3.74 ms -> 0.055 ms,
  one inspector frame 26.5 ms -> 0.15 ms. `Bom::fields()` was 0.05 ms
  and not the problem.

## Splitting a BOM table across pages (2026-12-17)

The user asked "how can i split tables accross pages?" and the answer
was that he could not: `Table.rows` existed, `doc new` used it and the
file format carried it, but no command or button set it, so a BOM that
outgrew its page in the editor could only be split by hand-editing the
`.kdraft`.

- `table.split` keeps the rows that fit under the table on its page (or
  `rows` of them) and puts the rest on the next page, adding one when
  there is none; the continuation keeps the columns, filter and style,
  and is selected afterwards. `table.set_rows` sets or clears a range.
- The chunks count the table's **own** rows, so a filtered table splits
  by what it shows. The continuation is stored as `(rows 12 rest)` --
  to the end, however long the BOM gets -- so lines added later land in
  it instead of falling off the end. `ROWS_REST` reads and writes as
  the symbol `rest`.
- The Table section shows the range with **Split across pages** and
  **Show every row**, and the `table-overflow` and `bom-overflow`
  findings name the action instead of describing it.
- Checked on a synthetic 420-footprint board (kdraft's own, generated
  for the measurement): one 80-line table overflowing its page, split
  twice, gives 33/28/rest -- the same chunks `doc new` computes -- and
  `kdraft check` goes from one `table-overflow` to none. The
  continuation page reads "BILL OF MATERIALS (FROM PCB) (CONT.)" with
  the item numbers carrying on.

## A build says which build it is (2026-12-17)

Asked for by the user ("change build job for github to use release tag
in about info in the app"). Every build so far said "version 0.1.0",
including the development build that is replaced on every push, so a
downloaded one could not be traced to a commit.

- New crate `kdraft-version` (one file and a `build.rs` that only sets
  `cargo:rerun-if-env-changed=` for the four variables). The string is
  composed in `lib.rs` from `option_env!`, so the rule is readable and
  tested: `0.2.0` from a tag, `0.1.0 dev 1a2b3c4 (2026-12-17)` for a
  development build, `0.1.0 (built from source)` otherwise. No git, no
  repository needed: a source tarball builds and says so.
- Read by the editor's About box and `kdraft --version` only, so the
  two cannot disagree. A test walks the manifests and fails if any
  other crate starts depending on it, because a per-build string in a
  title block would change every page on every push and make the golden
  page tests differ per build. Title blocks, the PDF creator field and
  the S1 report keep `CARGO_PKG_VERSION`.
- `release.yml` translates its own variables (`GITHUB_REF_NAME`,
  `GITHUB_SHA`, one date per run) into `KDRAFT_*` for the release build
  step, and the smoke test now asserts that `kdraft --version` is
  exactly what that build should say, so a broken string fails the run
  instead of shipping. The tag-matches-Cargo.toml check is unchanged;
  `ci.yml` is untouched.
- Verified here: built with the variables set and unset, `--version`
  gives the three shapes and changes when a variable changes (nothing
  stale is cached), and the About box was looked at in a headless
  screenshot for the development and the source build. **The workflow
  itself could not be run here**: GitHub Actions is not available, so
  the YAML change is unverified by inspection only.

## One BOM per change, not one per table (2026-12-17)

The user, after the sidebar fix: "performance on a page with a bom is
still not good". The sidebar cache only covered
`Session::effective_bom`; the render path and the bounds path each
built their own BOM, so a page with BOM tables grouped every part of
the board once per table per frame, and the canvas did it again for
every item's bounds.

- `kdraft_render::page::BomSnapshot` holds a BOM with the inputs it was
  built from: the board by content hash, the schematic BOM by identity,
  and the mapping and grouping. `SheetContext` and `BoundsCtx` carry
  one; `bom_for` and the bounds arm use it when it `fits` and build
  their own when it does not, so the renderer still works without a
  session and a stale snapshot is never drawn.
- The session's cache is now that snapshot, so the sidebar, the canvas
  and every page read one BOM. A board reload invalidates it (the hash
  changes), as does anything that changes the mapping, the grouping or
  a table's filter; the export path refreshes it when the schematic BOM
  arrives late.
- Measured on a synthetic 420-footprint, 40-field board (kdraft's own,
  release build): a BOM page renders in 0.83 ms instead of 8.79 ms,
  `item_bounds` on a BOM table costs 0.34 ms instead of 4.07 ms, and
  `effective_bom` is a lookup.
- What is left: `bom_table_for` (0.47 ms) and `table::layout`
  (about 0.5 ms) now dominate, and `Face::glyphs` allocates per
  character inside the latter. Not worth caching glyph advances yet --
  a whole page of items re-renders in 0.83 ms, which is 5 % of a frame
  -- and a font cache touches every text in the editor.
- The editor's live display list is still keyed on the document
  revision, so a drag re-renders every item of the page each frame.
  That is 0.83 ms now rather than 9 ms, so it was left alone: a
  per-item cache would have to know that a linked view's drawing
  depends on the item it follows, which is where that cache would go
  wrong quietly.

## STEP views: mirror, turn, and a camera from below (2026-12-21)

From the user: "on the step view allow the user to mirror or flip
position. e.g. isometric on shows top, allow the user to show the
bottom side in the same way. also for front view, if it is upside down,
allow the user to mirror or rotate it by 180 degrees."

- Two of the three already worked in the engine and were unreachable:
  the inspector returned early for a model view, so rotation and
  side/mirror had no control although `ViewMap` has always honoured
  them. A model view now gets the rows that apply to it (scale,
  rotation with the quarter-turn buttons, mirror, the view's name) and
  none of those that do not (kind, layers, plot).
- "Mirror / Normal / Mirrored" rather than "Top / Bottom": a STEP
  assembly has no top and bottom side, and mirroring is a flip of the
  projection, not another camera. Board views keep Top/Bottom, where it
  means the side of the board.
- A mirrored model view says `MIRRORED` in its name, as drafting
  practice requires of a view that is not what the camera saw.
- New orientations `isometric_below` and `dimetric_below`: the same
  azimuth, the elevation below the horizon. Names rather than a flag,
  because a flag means nothing for six of the eight named orientations
  and the name is what the view's label prints; reasoning in
  `docs/STEP.md`.
- Checked by eye on kdraft's own `fixtures/step/assembly.step`, five
  views exported to
  `/home/claude/kdraft-samples/step-orientation/views-p1.png`:
  isometric, isometric below (the pins stand behind the plate and only
  their tops show -- the faces seen really are the ones underneath),
  isometric mirrored (pins in front, plate the other way round, plainly
  not the same drawing as "below"), front, and front turned 180 degrees
  and mirrored (plate on top, pins hanging down).

## The net legend can be grabbed (2026-12-21)

From the user: "cant reposition net group table".

- The cause: `item_bounds` in `crates/kdraft-engine/src/bounds.rs` had an
  arm per table kind for drill, stackup and BOM, and a catch-all that
  returned a single point. `TableKind::NetLegend` fell into the catch-all,
  so the legend had a zero-size box: nothing on the canvas to hit, select,
  drag or snap to, although the page drew it.
- The fix lays the legend out exactly as the page does: the document's
  groups, the groups the table shows (`page::legend_groups`), the net
  classes of the board (new `BoundsCtx.net_classes`, filled in by the
  session) and `table::net_legend_table`. The same rows are measured as
  are drawn, so the box is the drawing.
- Affected kinds: only `net_legend`. `custom` keeps a point on purpose --
  nothing fills its rows yet -- and that is now said in the code and
  asserted in the test rather than left to the catch-all.
- Guard against the next kind: `every_table_kind_has_a_box_to_grab` in
  `crates/kdraft-engine/src/tests.rs` walks `TABLE_KINDS`, adds each kind
  to a page of a board document and requires a box over 1 mm in both
  directions and a hit at its middle; a kind added later with no arm fails
  it. `the_net_legend_can_be_selected_and_dragged` in
  `crates/kdraft-ui/tests/nets.rs` clicks the legend on the canvas and
  drags it. Both fail with the arm removed (the UI one reports the
  zero-size box).
- Checked by eye at `/home/claude/kdraft-samples/net-legend/`: the legend
  is picked by a click (`2-picked.png`) and dragged from 40,40 to
  141.5,118.5 (`3-moved.png`).

## Shift locks a drag or a drawn line to one axis (2026-12-21)

From the user: "add the feature to lock dragging or drawing to
horizontal or vertical lines by holding shift key."

- Moving items: `Drag::moved` now takes Shift as it is held *now*, not
  as it was at the press, and reports the axis with the preview
  (`Action::PreviewMove(delta, Option<Axis>)`). The axis is the one the
  pointer has gone further along, so it changes while the gesture runs
  and is dropped the moment Shift is let go.
- Order of lock and snap: the raw delta is locked, then the move's own
  snapping and alignment guides run on it, then the lock is applied
  again, so a guide across the axis cannot break it. For a drawing tool
  it is the other way round -- grid and anchor snapping first, then the
  pull onto the axis -- so the free coordinate stays on the grid and the
  locked one comes from the point the line starts at.
- Drawing: `Tool::line_anchor` says what a tool draws from (a line's
  first point, a polyline's point before, the section's first end, a
  callout's part), and `Tool::constrained` pulls the pointer onto its
  horizontal or vertical while Shift is held. A rectangle, a circle and
  a dimension have no such line: a rectangle's sides are axis-parallel
  already, a circle has no direction, and a dimension's offset follows
  the kind of dimension it is, so Shift leaves all three alone and
  cannot fight `LinearKind::Horizontal`/`Vertical`.
- The section line keeps the snap it always had (within 3 degrees
  without Shift, forced with it); vertex handles keep their 45-degree
  Shift constraint, and an image corner handle keeps Shift as the
  aspect-ratio switch. Shift at the press still adds to the selection
  and still makes a marquee additive -- press-time Shift and
  gesture-time Shift are read separately, so neither took the other's
  place.
- The status bar says "locked to horizontal (Shift)" or "locked to
  vertical (Shift)" while a lock holds, for a move and for a drawing
  tool alike.
- Tests: unit tests of the axis choice and of the live switch in
  `drag.rs`, of `line_anchor`/`constrained` in `tools.rs`, and four
  kittests in `crates/kdraft-ui/tests/shift_lock.rs` (a locked move, the
  axis following the pointer within one gesture, a drawn line, a
  polyline where only the middle segment is locked).
- The screenshot script can now hold modifiers (`{"mods":"shift"}`),
  which is what let the feature be seen headless. Checked by eye at
  `/home/claude/kdraft-samples/shift-lock/`: a drag that keeps Y at 150
  while X moves, the same gesture swung downward with X back at 60, and
  a line drawn horizontally while the pointer is 20 px above the first
  point.

## Shift reaches the section tool too (2026-12-22)

From the user, on the Shift lock: "positioning a section view, the
arrow cannot be locked by pressing shift".

- The gap: the section tool takes three clicks, and `Tool::line_anchor`
  gave an anchor only while the cutting line was being drawn
  (`poly.len() == 1`). At the third click -- the arrow that says which
  side the section is seen from and where the view lands -- it returned
  `None`, so `constrained` handed the point straight back and Shift did
  nothing, with nothing in the status bar to say so.
- The rule chosen, in one sentence: **with Shift the third click puts
  the section on the perpendicular through the middle of the cutting
  line** (`tools::constrain_square`), so the arrow is square to the cut
  and the section view lines up with it, as a drawing is usually laid
  out; the side it is seen from is still the side the pointer is on.
  Plain horizontal/vertical was the alternative and is the weaker one:
  a section is seen at a right angle to its cut by definition, and for
  a slanted cut an axis lock would square nothing. For a cut at any
  angle the anchor is the middle of the cut and the direction is its
  normal, so the rule needs no special case.
- The whole cutting line, dragged by its middle handle
  (`HandleKind::SectionLine`), now locks to one axis of the sheet with
  Shift, as a dragged item does. Its ends already did
  (`constrain_line`). Sheet axes, not the drawing plane's, because the
  user is aiming with the pointer.
- The hint says it at every stage now (the section hint was one string
  for all three clicks), and the status bar reports "square to the
  cutting line (Shift)" while the lock holds. `Tool::locked_axis` became
  `Tool::lock_label`, since not every lock is an axis.
- Audit of the other multi-click placements for the same hole: the
  **radius/diameter leader** had it too (`Stage::One` to the second
  click) and now locks to horizontal or vertical. Left alone on
  purpose: a linear dimension's offset (its kind already decides),
  an ordinate's leader (the pointer direction chooses which coordinate
  is measured, so a lock would fight the choice), a rectangle (sides
  are axis-parallel already), a circle (no direction) and the
  single-click placements (view, table, notes, text, image).
- Tests: `shift_squares_the_section_and_its_placement` and
  `a_slanted_cut_places_along_its_normal` in `tools.rs`, and
  `shift_squares_the_section_placement_and_locks_the_line_drag` in
  `crates/kdraft-ui/tests/step.rs`, which places a section with Shift on
  `fixtures/step/plate.step` and drags the cutting line; it fails with
  either fix removed.
- Checked by eye at `/home/claude/kdraft-samples/shift-lock-section/`:
  the arrow stays horizontal from the middle of a vertical cut while the
  pointer is 40 mm below it, the section lands level with the view it
  cuts, and the cutting line dragged with Shift moves sideways only.

## A cutting line can be recoloured (2026-12-22)

From the user: "allow recoloring the section line to highlight it".

- There was no hook at all: `cutting_lines` had `let ink =
  Color::BLACK`, and nothing in the styles mentioned sections.
- Now two levels, as the rest of kdraft styles: `styles.section_color`
  in the document (default black, written only when it is not) and
  `(color "#RRGGBB")` on one section, which wins. Commands
  `document.set_section_color` and `view.set_section --color` (null on
  either goes back), inspector rows in the Section group ("Cutting
  line", with a "Document" button) and in the page inspector ("Cutting
  lines"), both through the usual colour popup, so undo, the recent
  colours and the live preview come for free.
- **The colour covers the whole mark**: line, wide ends, arrows and
  letters. A black letter beside a coloured line reads as a fault. The
  letters needed `page::text` to be given a colour -- they were black by
  construction.
- Layer palettes do not come into it: a palette colours board layers,
  and a model view has none, so nothing overrides the cutting line's
  colour and it overrides nothing. Said so in `docs/STEP.md`.
- The colour is appearance only. `ResolvedSection` carries it, but
  `refresh_sections` compares with `same_cut`, which ignores it, so
  recolouring refits no crop and asks for no new cut; `item_key` does
  include it (and the document styles), so the parent's picture is drawn
  again -- the parent, not the section, draws the mark.
- Tests: `a_cutting_line_can_be_recoloured` in
  `crates/kdraft-engine/src/tests_step.rs` (black by default, document
  colour, per-section override, null, undo, a refused colour, round trip
  through the file), the key test in `jobs.rs` extended with both
  levels, and the inspector row in the editor kittest.
- Checked by eye at `/home/claude/kdraft-samples/section-color/`:
  black, the document's green and one section's red, with the view's own
  lines black throughout.

## A cut stops when its view is deleted (2026-12-22)

From the user: "deleting a section view doesnt stop the renderer from
creating the cut midway".

- The cause: `Worker::cancel_where` drained the waiting queue only
  (`q.jobs.retain`), so a job already picked up ran to the end. The
  result was handled correctly (`apply_rasters` drops results whose slot
  has gone), but the OCCT cut kept grinding and the job counter kept
  showing it.
- **Can a running wasm call be interrupted?** No, not from outside, and
  not without a change upstream. wasmtime's epoch interruption and fuel
  are set on the store, and `occt-wasm` keeps its store private; its
  `engine_config()` turns on SIMD, tail calls and exceptions only.
  Building the engine with `epoch_interruption(true)` and no way to call
  `set_epoch_deadline` would trap every call at once, so that door is
  shut until `occt-wasm` exposes the store or a cancel token. (The same
  reason is why imports run in a child process.)
- It is not needed for the cut: `cut_and_draw` is a loop of short kernel
  calls (`side_of` per part, a boolean per straddling part) and then one
  hidden-line pass. A `kdraft_step::Cancel` flag is asked between parts
  and before the hidden-line pass, so the longest wait is one part or
  one hidden-line pass; the call returns `StepError::Cancelled` and
  nothing is written to the cache. The child backend kills the worker
  process at its next 30 ms poll.
- The flag runs from the editor down: `Worker` keeps one per running
  job, `cancel_where` sets it (and `busy()` stops counting flagged
  jobs), the render thread puts it in a thread-local
  (`models::with_cancel`) that `models::step()` hands to `Step`, and a
  cancelled raster comes back `gone`, which the editor already drops in
  silence. Other long jobs can take the same flag now: the worker gives
  one to every job.
- Tests: `a_running_job_can_be_cancelled` (worker.rs),
  `a_cut_stops_when_it_is_cancelled` (kdraft-step, with the kernel: the
  cut gives up at once, nothing is cached, and the same request goes
  through once the flag is cleared) and `a_cancelled_raster_job_is_dropped`
  (jobs.rs, including that the thread-local reaches `Step`).

## Section cutting time: measured, and the waiting taken out (2026-12-22)

From the user: "after that you can improve the section cutting time".

- **Measured first** (`KDRAFT_SECTION_PROFILE=1`, new
  `profile_a_section` test; the table is in `docs/STEP.md`). For the
  demo model (32 parts, 637 edges) one section call is 1.14 s: 258 ms to
  deserialise the compiled kernel, 591 ms to parse the STEP text and
  walk it, 279 ms to cut and draw. Inside the cut: hidden lines 64 %,
  booleans 34 %, the side test 1.4 %. So **74 % of a cut is the fixed
  cost of starting**, and the cut arithmetic -- which is what I was
  asked to look at -- is the smaller half of the smaller quarter.
- What that changes: nothing in the kernel arithmetic was worth
  touching. The interactive waiting was, and that is what this does.
- A cut is no longer asked for while a gesture runs (dragging the
  cutting line or scrubbing the offset): the plane changes every frame
  and each cut would be stale before it finished, so the picture that is
  there stays and one cut is made when the gesture ends.
- "Latest wins" now holds for work that has started: submitting a newer
  job for a slot cancels the one running (on top of the cancel flag
  added for deleted views), so the kernel stops cutting a plane the user
  has already left instead of blocking the render thread for a second.
- The result cache was already keyed on the plane, the parts and the
  excluded parts and not on the view's place or style, so moving or
  recolouring a section has never asked for a new cut; said so in the
  docs with the rest.
- **The leaf shapes are now cached as BRep** beside the model, so a cut
  reads them back (12 ms) instead of parsing the STEP text (591 ms):
  the demo model's cut went from 1.14 s to 560 ms. The file carries the
  model key and the leaves in part order; one that does not match or is
  damaged is ignored, and a cut that had to read the STEP text writes
  the shapes for the next one, so an older cache heals itself. A cut
  from the cache is tested to draw the same lines and the same cut faces
  as one from the file.
- Not done, with numbers, so the next pass can start there: the 258 ms
  of module deserialising is paid per worker process -- most of what is
  left of a small model's cut -- which a worker that stayed alive would
  pay once in all; and the exact hidden-line pass is two thirds of the
  cut itself, where a coarser deflection for a preview would be the
  lever.
- Tests: `only_superseding_cancels_the_job_running` (worker.rs) and
  `no_cut_is_asked_for_while_the_cutting_line_is_dragged`
  (`crates/kdraft-ui/tests/step.rs`, which fails without the hold).

## Verified on Windows by a person (user, 2026-11-25, build f4d25ba)

- The new editor (styles, editing, links, layer colours, 3D) builds and
  runs (glow renderer); the UI-pass layout renders as in the headless
  screenshots.
- A real `kicad-cli pcb render` (10.0.8) works through kdraft: a 3D view
  was rendered in about 14 s ("2728 x 1524 px ... (cached)"), board with
  component 3D models, top, orthographic, transparent. Library 3D models
  resolve from the private copy of the board. Still open: models given
  as `${KIPRJMOD}/...`.
- Reported then and fixed in the following commit: the 3D picture had a
  wide empty border around the board (now trimmed, outline placed at the
  view's scale for top/bottom, two render passes), and a fresh 3D view
  showed "1 issue": the check rendered the page as if kicad-cli were
  missing ("3D view needs kicad-cli"); the GUI and `kdraft check` now
  tell the check that kicad-cli is there.

## First real M3 run on Windows (user, 2026-11-25)

HEAD 3c8816e built and ran on the user's PC (kicad-cli 10.0.8, user
board A); a 6-page PDF from `doc new` + `export` was inspected:

- Verified: Fabrication page (plotted view, board-size dimensions 225.00
  and 123.00, notes list), Assembly top and bottom (native, 1.5:1,
  readable), Drill and stackup, two BOM pages. The BOM came from the
  schematic through real kicad-cli (title "BILL OF MATERIALS", not the
  PCB fallback): `sch export bom` with the flags kdraft emits is
  **exercised on 10.0.8** (its `--help` text is still not recorded).
- Bug (fixed, ca28bd4): dimensions could not be selected in the editor
  (no item box). Now selectable by their lines and text, draggable
  (offset), deletable, with inspector; every M3 item kind audited.
- Bug (fixed, f802916): BOM item numbers out of sequence (1..22, 62 for
  J12, 23..): numbers stored from the PCB fallback at `doc new` were
  mixed with the schematic BOM at export. Numbers now carry their source;
  `doc new` fetches the schematic BOM like export; `bom.renumber`; DNP
  in its own column instead of a "(DNP)" value suffix.
- Bug (fixed, 8c23f89): a 2x7 1.27 mm header (J12) drew as a dark
  blob at 1.5:1 with its designator against J11's. Pads closer than
  0.5 mm on paper are drawn as one pad-field outline and the body counts
  as occupied (designator outside). Fixture `fixtures/dense-header.kicad_pcb`.
- Bug (fixed, 2368774): dragging a view left its dimensions behind, then
  they jumped. Dimensions, callouts and free graphics are now drawn live
  as vectors; previews get their own revision; callouts follow their
  view; deleting, duplicating or moving a view takes its dimensions and
  callouts along.

## Spike S1 results

**Verified on kicad-cli 10.0.8 (Windows), small sample: board
`fixtures/kicad9-minimal.kicad_pcb` (5 F.Cu pads, 4 B.Cu pads), board
outline at the origin.** Not generalised beyond this; KiCad 9.0.x has not
been run.

- All 5 layers (Edge.Cuts, F.Cu, B.Cu, F.Fab, F.Courtyard) exported in
  page-size modes 0, 1 and 2; no flag rejected; `svg`, `drill`, `pos`,
  `stats` `--help` probes all fine.
- Fitted transform in all three modes: sx = sy = 1.000000, ox = oy =
  0.0000, Y down, not mirrored; pad residuals 0.0000 mm. SVG user units
  are mm in board/page coordinates for modes 0 and 1. For mode 2 this
  fixture cannot tell (outline starts at 0,0). The mode-2 SVG had
  `width="49.9872mm" height="29.9974mm" viewBox="0.0000 0.0000 49.9872
  29.9974"` for a 50 x 30 mm outline: the page is the centre-line bbox,
  half the outline stroke is cut off at the page edge. Hence layer exports
  now use **page-size mode 0** (full page, nothing clipped); the transform
  is still fitted per export.
- Mirrored export (F.Cu, mode 0): sx = -1, ox = 297.0022 on an A4 page,
  same Y mapping: KiCad mirrors about the page width, not about the board.
- pos CSV vs board: x' = x, y' = -y (4 refs, 0 residual).
- Drill report: 3 tool lines, 5 holes; kdraft: 5 holes in 4 drill rows.
  Explanation from the fixture (raw report not available, so this is an
  inference): the board has PTH 0.3 mm (2 vias), PTH 1.0 mm round (1 pad),
  PTH 1.0 x 1.5 mm oval slot (1 pad) and NPTH 3.2 mm (1 pad). KiCad assigns
  drill tools by diameter, a slot taking its smaller dimension, so the
  slot shares the 1.0 mm tool: PTH tools 0.3 and 1.0 (2 holes, 1 of them
  a slot) plus NPTH 3.2 = 3 tool lines. kdraft keeps slots as separate
  rows (and separates vias from pads), giving 4 rows. S1's report parser
  counts holes per line and slots separately, which fits this reading;
  whether KiCad also splits tools by via/pad attribute is not decided by
  this board (no via and pad share a diameter). S1 now compares the report
  against `kicad_tool_groups()` (tool diameter = smaller oval dimension,
  plated and non-plated apart) on (diameter, hole count) pairs; kdraft's
  drawing table keeps its finer rows on purpose.
- `stats --format json` top-level keys: `board`, `components`,
  `drill_holes`, `metadata`, `pads`, `vias`.
- Stub-board sheet export (A3): SVG 419.989 x 297.002 mm, content margins
  l/t/r/b 10.000/10.000/10.011/9.998 mm, 41 `<text>` elements, title,
  rev, company and comment1 markers present, no `${` left. The project
  variable marker was not found in either sheet SVG: the stub defined the
  variable in `.kicad_pro` but no printed title-block field referenced
  it (the default sheet prints only TITLE, REVISION, COMPANY,
  COMMENT1..4 and built-ins). Fixed: the stub now puts
  `${KDRAFT_S1_VAR}` into COMMENT2; whether KiCad expands a project
  variable inside a title-block comment is for the next run.

### Second run: user board A (dense, real)

**Verified on kicad-cli 10.0.8 with one dense real board**, "user board A"
(4 layers, file version 20241229 / generator 9.0, outline 225 x 123 mm at
(45, 35)..(270, 158), 350 footprints, 1030 pads, 752 holes). KiCad 9.0.x
still not run.

- Modes 0 and 1: sx = sy = 1.000000, ox = oy = 0.0000, Y down; F.Cu 995
  pads and B.Cu 260 pads all within 0.05 mm, max and RMS residual
  0.0000 mm.
- Mode 2: sx = sy = 1, ox = -45.0000, oy = -35.0000: the page origin is
  the outline box origin (centre-line box), i.e. mode 2 is board-relative.
  Mode 0 stays the default.
- Mirrored F.Cu, mode 0: sx = -1, ox = 297.0022 (A4 page width), 100 % of
  pads within 0.05 mm.
- No flag rejected. Drill report: 11 tool lines, 752 holes; kdraft: 752
  holes in 11 rows. Pos: 304 rows = the 304 of 350 footprints without
  `exclude_from_pos_files`, x' = x, y' = -y, residual 0. Stats JSON
  parsed (32 numeric fields).
- Stub sheet: as in the first run (419.989 x 297.002 mm, margins
  10/10/10.011/9.998, variables resolved; project-variable marker not
  found, which the COMMENT2 fix above addresses; that run predates it).
- `doc new` + `export` gave a correct 3-page A3 PDF at 1:1 (plotted
  content placed correctly, drill page and tables fine). Defects:
  1. Drill table row "0.40 x 0.40 PTH slot x16" (fixed): an oval drill
     with equal sides is now read as a round hole (`(drill oval 0.4 0.4)`
     and `(drill oval 0.4)`), so it merges with round 0.40 rows and the
     native drill drawing draws a circle. Test
     `oval_drill_with_equal_sides_is_round_and_merges`.
  2. Stackup TOTAL row showed "finish None" (fixed): a finish of "None"
     or empty is left out.
  3. The 1:1 assembly view is hard to read: the F.Fab layer of a real
     board carries reference and value texts per footprint, which overlap
     at 1:1 on A3. No change now; see Next tasks. kdraft has no recorded
     real kicad-cli `--help` text in its tests, so no flag for hiding
     fab-layer value or reference texts is named here.
  4. Empty title-block fields render as bare labels ("Title:"), as KiCad
     does; no change.

### First real run of the plot path (`doc new` + `export`)

kicad-cli 10.0.8 on Windows, one tiny board
(`fixtures/kicad9-minimal.kicad_pcb`); PDF rasterised and inspected by the
main session. KiCad 9 not run.

- Works: kicad-cli layer SVGs imported and placed correctly at 5:1 on
  pages 1 and 2 (outline with rounded corner, Edge.Cuts circle, KiCad
  stroke-font fab texts incl. "LM358" at 45 degrees, connector fab
  outline); no NATIVE PREVIEW note on those views; drawing sheet and
  title block correct (`KiCad 10.0.8`, title, rev, date, sheet name,
  `Id: 2/3`); page 3 native drill drawing and both tables fine.
- Defect 1 (fixed): plotted views were clipped to the outline box plus
  3 mm, cutting off the "M" of an F.Fab text left of the outline. Plotted
  views now clip to the frame united with the plotted content box plus
  1 mm (`PLOT_CLIP_MARGIN`); align/distribute bounds stay the outline box.
  Test `plotted_view_clip_includes_content_past_the_outline`.
- Defect 2 (fixed): pads and holes were plotted as filled actual-size
  drill marks on fabrication and assembly views. Drill marks are now a
  per-view setting `(drill_marks none|small|actual)` in `.kdraft`
  (default: none for assembly, actual otherwise; new documents write it
  explicitly), passed as `--drill-shape-opt`; plots are cached per layer
  and drill-mark setting. Command `item.set_drill_marks`, properties panel.

Next run: see `docs/S1.md` ("Next run").

## Verified against real KiCad files

`scripts/fetch-fixtures.sh` fetches all `demos/**/*.kicad_pcb` from
`KiCad/kicad-source-mirror` at tags **9.0.9** (20 boards) and **10.0.8**
(19 boards) with a shallow, blobless, sparse clone (about 13 s). Most demo
boards in 10.0.8 are still saved in 9.0 format; files with KiCad 10 format
`version 20260206` / generator 10.0 are complex_hierarchy,
kit-dev-coldfire-xilinx_5213, pic_programmer and video (10.0.8 tag);
cm5_minima (20250513) and StickHub (20250907) are 9.99 development formats.

On every file (test `ext_round_trip_and_load`): byte-exact round trip,
model loads without error or warning, outline closes into exactly one
contour with no open chains, and `diff(b, b)` is empty. The 85 MB
jetson-agx-thor-baseboard parses, rebuilds and loads in about 0.5 s in a
release build (11.6 M nodes).

| Board (tag/demo/file) | version | footprints | pads | vias | holes | edge prims/contours/open | stackup layers | outline mm |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 9/complex_hierarchy | 20241229 | 68 | 165 | 0 | 165 | 4/1/0 | 9 | 100.69 x 80.03 |
| 9/custom_pads_test | 20241229 | 5 | 11 | 0 | 4 | 4/1/0 | 9 | 118.00 x 90.00 |
| 9/ecc83-pp | 20241229 | 15 | 33 | 0 | 33 | 4/1/0 | 9 | 52.07 x 46.36 |
| 9/ecc83-pp_v2 | 20241229 | 15 | 34 | 0 | 34 | 4/1/0 | 9 | 48.26 x 41.91 |
| 9/flat_hierarchy | 20241229 | 64 | 247 | 7 | 254 | 5/1/0 | 9 | 160.02 x 99.06 |
| 9/interf_u | 20241229 | 25 | 379 | 84 | 401 | 9/1/0 | 9 | 115.57 x 108.20 |
| 9/kit-dev-coldfire-xilinx_5213 | 20241229 | 160 | 825 | 253 | 526 | 4/1/0 | 13 | 157.48 x 91.44 |
| 9/microwave | 20241229 | 4 | 8 | 0 | 0 | 4/1/0 | - | 292.10 x 120.65 |
| 9/multichannel_mixer-unrouted | 20241030 | 114 | 327 | 19 | 154 | 4/1/0 | - | 110.00 x 111.00 |
| 9/multichannel_mixer | 20241229 | 114 | 327 | 29 | 164 | 4/1/0 | - | 110.00 x 111.00 |
| 9/pic_programmer | 20241229 | 63 | 247 | 6 | 251 | 5/1/0 | 9 | 160.02 x 99.06 |
| 9/RoyalBlue54L-Feather | malformed upstream file, see below | | | | | | | |
| 9/RoyalBlue54L-NFC-Antenna | 20241229 | 2 | 2 | 2 | 2 | 22/1/0 | - | 23.00 x 60.55 |
| 9/sonde xilinx | 20241229 | 25 | 108 | 3 | 77 | 4/1/0 | 9 | 80.40 x 43.18 |
| 9/StickHub | 20241229 | 94 | 278 | 87 | 88 | 20/1/0 | 9 | 16.50 x 40.00 |
| 9/test_pads_inside_pads | 20241229 | 4 | 14 | 0 | 13 | 1/1/0 | 9 | 57.18 x 47.86 |
| 9/carte_test (test_xil_95108) | 20241229 | 42 | 282 | 12 | 278 | 13/1/0 | 9 | 101.60 x 99.69 |
| 9/tinytapeout-demo | 20241229 | 309 | 757 | 405 | 692 | 20/1/0 | 15 | 104.50 x 81.00 |
| 9/video | 20241229 | 189 | 2118 | 808 | 1720 | 22/1/0 | 13 | 312.04 x 106.68 |
| 9/vme-wren | 20241229 | 1508 | 6883 | 4374 | 4904 | 29/1/0 | 29 | 160.13 x 233.47 |
| 10/CM5_MINIMA_3 | 20250513 | 112 | 633 | 444 | 482 | 30/1/0 | 17 | 61.20 x 64.20 |
| 10/complex_hierarchy | 20260206 | 68 | 165 | 0 | 165 | 4/1/0 | 9 | 100.69 x 80.03 |
| 10/ecc83-pp | 20241229 | 15 | 33 | 0 | 33 | 4/1/0 | 9 | 52.07 x 46.36 |
| 10/ecc83-pp_v2 | 20241229 | 15 | 34 | 0 | 34 | 4/1/0 | 9 | 48.26 x 41.91 |
| 10/interf_u | 20241229 | 25 | 379 | 84 | 401 | 9/1/0 | 9 | 115.57 x 108.20 |
| 10/jetson-agx-thor-baseboard | 20241229 | 1125 | 4862 | 3235 | 3348 | 6/1/0 | 28 | 180.00 x 100.00 |
| 10/kit-dev-coldfire-xilinx_5213 | 20260206 | 160 | 825 | 253 | 526 | 4/1/0 | 13 | 157.48 x 91.44 |
| 10/microwave | 20241229 | 4 | 8 | 0 | 0 | 4/1/0 | - | 292.10 x 120.65 |
| 10/multichannel_mixer-unrouted | 20241030 | 114 | 327 | 19 | 154 | 4/1/0 | - | 110.00 x 111.00 |
| 10/multichannel_mixer | 20241229 | 114 | 327 | 29 | 164 | 4/1/0 | - | 110.00 x 111.00 |
| 10/One-Air-Max | 20241229 | 210 | 655 | 410 | 445 | 58/1/0 | 13 | 99.45 x 72.00 |
| 10/pic_programmer | 20260206 | 63 | 247 | 6 | 251 | 5/1/0 | 9 | 160.02 x 99.06 |
| 10/RoyalBlue54L-Feather | 20241229 | 71 | 428 | 183 | 278 | 8/1/0 | 21 | 58.42 x 22.86 |
| 10/RoyalBlue54L-NFC-Antenna | 20241229 | 2 | 2 | 2 | 2 | 22/1/0 | - | 23.00 x 60.55 |
| 10/sonde xilinx | 20241229 | 25 | 108 | 3 | 77 | 4/1/0 | 9 | 80.40 x 43.18 |
| 10/StickHub | 20250907 | 94 | 278 | 87 | 88 | 20/1/0 | 9 | 16.50 x 40.00 |
| 10/tinytapeout-demo | 20241229 | 309 | 757 | 405 | 692 | 20/1/0 | 15 | 104.50 x 81.00 |
| 10/video | 20260206 | 189 | 2118 | 808 | 1720 | 22/1/0 | 13 | 312.04 x 106.68 |
| 10/vme-wren | 20241229 | 1508 | 6883 | 4374 | 4904 | 29/1/0 | 29 | 160.13 x 233.47 |

Notes:

- **9.0.9 `RoyalBlue54L-Feather.kicad_pcb` is malformed upstream**: 349
  corrupted teardrop blocks (`(curved_edges no)filter_ratio 0.9)`) close
  lists early; the file has 349 more `)` than `(`. kdraft reports
  `unexpected ')' at 640:1 (byte 14286)`. The 10.0.8 copy is clean and
  loads. The test lists it as a known-malformed file and fails if it ever
  parses.
- jetson-agx-thor: all 3235 vias have `(drill 0.1)` in the file; the drill
  table shows that as is.
- No counts were cross-checked against KiCad itself (no `kicad-cli` here);
  spike S1 compares them with the drill report, pos CSV and stats JSON.

Rotation convention (test `ext_pad_positions_match_track_ends`): on all
footprints whose rotation is not a multiple of 180 degrees, pad centres
computed as `origin + (x cos t + y sin t, -x sin t + y cos t)` (CCW on
screen, Y down) were compared with track and via end points of the same
net, against the opposite rotation sense. Pads that coincide (1e-4 mm) with
a track end under only one of the two: **8454 with kdraft's convention, 7
with the opposite** (front 6676 vs 5, back 1778 vs 2; 12547 pads checked,
both KiCad 9 and 10 format files). So back-side footprints need no extra
mirroring: their local coordinates are stored already flipped. Pad angles
in the file include the footprint angle: on those footprints 11809 pads
have file angle == footprint angle and 683 have file angle 0.

### This increment, on real files

- `.kicad_wks`: KiCad's default sheet (assets) plus all sheets fetched from
  the demos at 9.0.9 and 10.0.8 load without warnings and resolve on A3
  (test `ext_sheets_and_projects_load`): `interf_u/pagelayout_logo`
  (legacy `page_layout` root, `%` codes, 5 polygons) and
  `vme-wren/cern-ohl-left` (version 20231118), drawing area 386 x 231 mm
  for each. No demo sheet contains a bitmap, so the bitmap extent code is
  only exercised by construction.
- `.kicad_pro`: all 73 demo project files (37 + 36) load; none sets
  `pcbnew.page_layout_descr_file` (interf_u and vme-wren set only the
  schematic one), so project sheet selection is tested with a hand-written
  project only.
- Native export (`doc new` + `export --no-kicad-cli`) verified visually by
  rasterising the PDFs with `pdftoppm` (poppler, already installed) for
  both fixtures, 9.0.9 `ecc83-pp`, 10.0.8 `pic_programmer` (KiCad 10
  format, also with the assembly view switched to the back side) and
  10.0.8 `video` (KiCad 10 format, 189 footprints, 1720 holes). The
  integration test exports ecc83-pp, pic_programmer and video when
  `fixtures-ext/` is present.

### M2, on real files

- Raster back end looked at (Read tool on 100 dpi PNGs from
  `kdraft export --format png --no-kicad-cli`): both fixtures, 9.0.9
  `ecc83-pp` and 10.0.8 `video` (all three pages each). Sheet, title
  block, views, designators, tables and the native-preview note render as
  in the PDF. Compared with poppler's rendering of the same PDF page
  (video, page 2): before the fix, hairlines (pad outlines, fab boxes)
  faded out because tiny-skia anti-aliases sub-pixel strokes; now strokes
  are at least one device pixel, matching poppler visually (mean grey
  difference 4.2/255, mostly anti-aliasing). Samples in
  `/home/claude/kdraft-samples/m2/` (pages and 160 px thumbnails).
- No kicad-cli here: plotted content in the raster back end is tested
  only through the synthetic stand-in.

## Unverified or assumed

Marked `UNVERIFIED:` in the code where it applies.

- **kicad-cli 9.0.x has never been run.** On 10.0.8 two boards were run
  (the fixture and user board A, see "Spike S1 results"): transform per
  mode, mirroring, flags, layer spellings (Edge.Cuts, F.Cu, B.Cu, F.Fab,
  F.Courtyard/F.CrtYd, Dwgs.User), drill report path, pos and stats are
  verified there and only there. kdraft still fits the transform at
  runtime for every export; nothing assumes the 10.0.8 mapping.
- Mode 2 page origin = outline box origin: seen on one board away from
  the origin (user board A); mode 2 is not used by default.
- KiCad's drill tool grouping is **confirmed on 10.0.8** by a real report
  (user board A, `fixtures/kicad-cli/10.0.8/drill-report-board-a.rpt`):
  `T3  0.500mm  0.0197"  (4 holes)  (with 4 slots)` for four 0.50 x 1.40
  slots (a slot belongs to the tool of its smaller dimension), equal-sided
  ovals appear as plain round tools, NPTH holes are listed in a separate
  "unplated through holes" block, ordinary lines end in a doubled `))`.
  Whether vias and pads of one diameter share a tool is still not shown
  by a real report. Not checked on 9.0.x. Third S1 run (user board A,
  10.0.8, build 41f57ce): kdraft's tool grouping (`kicad_tool_groups`)
  **matches KiCad's report exactly**: 11 tools, counts, plating and slot
  counts (0.3 PTH x523, 0.4 x16, 0.5 x4 with 4 slots, 0.6 x36, 0.7 x10,
  1.1 x68, 1.2 x44, 1.3 x2, 1.4 x34, 3.2 x13, 1.6 NPTH x2); verified on
  this board.
- `pcb export svg` on 10.0.8 (real help text,
  `fixtures/kicad-cli/10.0.8/pcb_export_svg.txt`): has
  `--sp/--sketch-pads-on-fab-layers`, `--hdnp`, `--sdnp`, `--cdnp`,
  `-D/--define-var KEY=VALUE`, `--scale`, `--check-zones`, and no option
  to suppress reference or value texts on fab layers (confirmed). A test
  checks that every flag kdraft emits for svg/drill/pos/stats, `pcb
  render` and `sch export bom` is in the real help texts.
- `pcb render` and `sch export bom` on 10.0.8 (real help texts,
  `fixtures/kicad-cli/10.0.8/pcb_render.txt`, `sch_export_bom.txt`; third
  S1 run: exit 0, every flag kdraft uses mentioned, none rejected): all
  flags kdraft emits are **confirmed present** (render: `--width
  --height --side --background --quality --preset
  --use-board-stackup-colors --floor --perspective --zoom --rotate
  --define-var --variant`; the help's own isometric example is `-45,0,45`,
  kdraft's preset). Render quality also offers `user` and `job_settings`;
  `-h` is the height, kdraft always writes `--height`. The behaviour of
  `pcb render` itself (pictures, KIPRJMOD models) and of `sch export bom`
  output on real schematics is not yet exercised.
- `.kicad_prl` next to the board after a kdraft run (user's checkout): the
  cause is **inferred, not confirmed** (kicad-cli writing project-local
  settings next to the board it opens). kdraft now runs every kicad-cli job
  on a private copy inside the cache (`<cache>/inputs/<hash>/`); a fake
  runner test checks that the project folder is untouched.
- Fab texts hidden in the private copy are left out of kicad-cli plots:
  expected, UNVERIFIED (see "Fab-layer texts in plotted views").
- KiCad expands a project text variable referenced from a title-block
  comment of the stub sheet (`${KDRAFT_S1_VAR}` in COMMENT2): **confirmed**
  on 10.0.8 by the third S1 run (marker found in both sheet SVGs,
  "text_variable yes").
- kicad-cli sheets show KiCad's page number, so `${#}/${##}` reads 1/1 on
  every page; hence `--sheet-from-kicad-cli` is opt-in.
- `.kicad_wks` semantics from memory of KiCad's behaviour, checked only
  against the four real sheets above and KiCad's default sheet:
  increments in the corner frame, repeat clipping against the margin box,
  default justification left/centre, label increment rules, bitmap
  position as centre, `%` code cut-off version 20210606, `rotate` sense.
  Title block and drawing area detection are heuristics.
- Text sizes: KiCad's text height is taken as cap height of IBM Plex Sans;
  widths differ from KiCad's stroke font, so `maxlen` shrinking and title
  block fill differ slightly from KiCad.
- Built-in variables win over project variables of the same name
  (vme-wren defines `PROJECTNAME`); KiCad's precedence not checked.
- Drill table, pos and stats cross-checks in S1 use tolerant parsers; they
  read the 10.0.8 outputs of two boards, layouts on 9.0.x are unknown.
- Editor (`kdraft-ui`): built and run on Windows from 936c6cb; the M3
  changes (page entry fix, greyed buttons, reference outline, scale
  snapping, outside-area outline, new properties) have not been seen.
- Footprint text angle semantics (absolute angle, local position) are
  from the KiCad 10.0.8 parser source; kdraft draws designators upright
  and does not use the file angles of fab texts.
- Declutter thresholds (90 % body fill, 15 % rotation advantage, 1.6 x /
  12 x min height search radii, 0.8 mm small-text limit) are first guesses
  checked only visually on demo boards.
- `doc new` BOM chunk planning estimates column widths (0.8 cap heights
  per character); a real BOM with long values may overflow (check reports
  it).
- Snapping, zoom buckets, texture size cap and drag threshold values are
  first guesses, untested by a user.
- Earlier items still open: drill offset rotation, via types, string
  escapes, chaining tolerance, `kicad-cli version` output format on 9.0.x
  and non-Windows install paths.

## Dependencies

STEP support (feature `step`, 2026-12-02) adds occt-wasm 8.2.1
((MIT OR Apache-2.0) AND LGPL-2.1-only WITH OCCT-exception-1.0), wasmtime
48 and Cranelift (Apache-2.0 WITH LLVM-exception), brotli (BSD-3-Clause
AND MIT) and 81 further crates under MIT OR Apache-2.0, Apache-2.0,
BSD-3-Clause, `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`
(wasm-encoder, wasmparser ...), `GPL-2.0-only OR BSD-3-Clause` (ittapi,
used under BSD-3-Clause), mach2 on macOS (BSD-2-Clause OR MIT OR
Apache-2.0); all GPL-3.0 compatible. wasmtime compiles a few C files (a C
compiler is needed). OpenCascade's licence texts and the pointer to its
source are in assets/licenses/ and shipped with the installers.

Pictures (2026-12-06) add usvg and resvg 0.50 (Apache-2.0 OR MIT) with
fontdb, fontconfig-parser, harfrust (MIT), skrifa 0.49 and read-fonts
0.46 (MIT OR Apache-2.0), svgtypes, simplecss, data-url, imagesize,
pico-args, xmlwriter, base64, rgb, tinyvec, unicode-bidi/script/vo (MIT
and/or Apache-2.0, tinyvec also Zlib); png, zune-jpeg, gif and image-webp
were already in the tree through krilla and are now used directly. The
clipboard (eframe's `clipboard` feature) adds arboard, smithay-clipboard,
wl-clipboard-rs, calloop and two Wayland protocol crates (MIT and/or
Apache-2.0). MIT texts: assets/licenses/pictures-clipboard-MIT.txt.

All pure Rust and GPL-3.0-compatible.

New in the UI pass:

| Crate | Version | Licence | Used by |
| --- | --- | --- | --- |
| rfd | 0.18.0 (no default features; `xdg-portal`) | MIT | kdraft-ui (file dialogs) |
| windows-sys | 0.61 (via rfd, Windows only) | MIT OR Apache-2.0 | Windows common item dialog |
| pollster, percent-encoding, raw-window-handle | (via rfd) | MIT OR Apache-2.0 | |

rfd on Windows pulls only windows-sys and windows-link (no C toolchain,
no setup); on Linux the XDG portal path pulls pollster and
percent-encoding (no GTK). tiny-skia is now also a dev-dependency of
kdraft-ui (golden screenshots). Code adapted from FigCraft (MIT OR
Apache-2.0) is listed in `NOTICE`.

Earlier: **No new external dependencies in
M3** (new internal crate `kdraft-layout`, GPL-3.0-or-later like the rest).

New in M2:

| Crate | Version | Licence | Used by |
| --- | --- | --- | --- |
| tiny-skia | 0.12.0 (features std, simd, png-format) | BSD-3-Clause | kdraft-render (raster back end) |
| png | 0.18.1 (via tiny-skia) | MIT OR Apache-2.0 | PNG encoding |
| eframe / egui / epaint | 0.37.0 (eframe without default features; `x11`, `wayland`, plus `glow` or `wgpu`) | MIT OR Apache-2.0 | kdraft-ui |
| egui_kittest | 0.37.0 (dev, no default features) | MIT OR Apache-2.0 | kdraft-ui headless tests |

eframe brings about 200 crates on Linux (fewer on Windows), all with
GPL-3.0-compatible licences: mostly MIT and/or Apache-2.0, plus winit and
glutin (Apache-2.0), glow (MIT/Apache/Zlib), clipboard-win (BSL-1.0),
libloading (ISC), Zlib (foldhash, slotmap), Unicode-3.0, BSD-2/3-Clause
options, self_cell (Apache-2.0 OR GPL-2.0-only; used under Apache-2.0).
egui's bundled fonts (`default_fonts`, which include the Ubuntu Font
Licence) are switched off; the UI uses the bundled IBM Plex Sans. No
`notify`: board changes are detected by polling. Renderer choice: `glow`
(OpenGL through glutin/WGL on Windows) as default because it compiles
much faster and works on any Windows PC with a GPU driver; `wgpu`
(DirectX 12/Vulkan with the WARP software fallback) as a feature for
machines without OpenGL 2+. Both build without a C toolchain; `cargo
check -p kdraft-ui --no-default-features --features wgpu` passes on Linux.

M1:

| Crate | Version | Licence | Used by |
| --- | --- | --- | --- |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 | kdraft-plot (SVG reading) |
| krilla | 0.8.2 (no default features) | MIT OR Apache-2.0 | kdraft-render (PDF) |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 | kdraft-render (text measurement) |

krilla brings (all MIT/Apache-2.0 unless noted): pdf-writer, subsetter,
skrifa, read-fonts, write-fonts, font-types, kurbo, polycool, flate2,
miniz_oxide (MIT/Zlib/Apache), simd-adler32 (MIT), adler2, crc32fast,
xmp-writer, bumpalo, base64, float-cmp (MIT), siphasher, smallvec,
rustc-hash, tiny-skia-path (BSD-3-Clause), strict-num (MIT), arrayref
(BSD-2-Clause), yoke/zerofrom (Unicode-3.0). krilla 0.8.2 needs Rust 1.92,
so the workspace `rust-version` is now 1.92.

Existing: thiserror, blake3, uuid, serde, serde_json, clap, anyhow,
proptest and tempfile (dev).

Assets: IBM Plex Sans Regular and Bold 3.006 from github.com/IBM/plex
(`packages/plex-sans/fonts/complete/ttf/`, master at
ba3013d72a8419a22c758cc51c44e04ac7ea565b), SIL OFL 1.1, licence in
`assets/fonts/OFL-IBM-Plex.txt`; KiCad's default drawing sheet,
GPL-2.0-or-later (`assets/sheets/NOTICE`).

Spike S3 findings (krilla): builds without C toolchain; one page per
`start_page_with`, any page size; paths, fills, strokes, dashes, clip
paths, transforms; glyph runs with own positioning (`draw_glyphs`) and
font subsetting with ToUnicode, so text is searchable; document outline
(bookmarks) supported and used; deterministic output when no creation date
is set (file ID is a content hash). **Optional content (PDF layers) is not
supported**: krilla 0.8.2's own docs (`configure/PDF_A2.md`, `PDF_UA1.md`)
state "krilla does not support optional content". Per-layer toggling in
PDF would need another writer or a krilla extension.

New in this increment (krilla's `raster-images` feature, for PNG images
in PDFs):

| Crate | Version | Licence |
| --- | --- | --- |
| gif | 0.14.2 | MIT OR Apache-2.0 |
| image-webp | 0.2.4 | MIT OR Apache-2.0 |
| imagesize | 0.14.0 | MIT |
| weezl | 0.1.12 | MIT OR Apache-2.0 |
| color_quant | 1.1.0 | MIT |
| quick-error | 2.0.1 | MIT OR Apache-2.0 |
| zune-jpeg, zune-core (already in the lock file) | 0.5 | MIT OR Apache-2.0 OR Zlib |

All pure Rust, no build scripts.

## Known gaps

- STEP: dimensions in model views are bound to drawing-plane points, not
  model features; no callouts to assembly nodes and no parts list yet;
  shaded pictures of rotated views are not rotated; the exact hidden-line
  path takes 5-8 s per view on single parts with 1000-2000 edges.

- KiCad 9.0.x never run; kicad-cli 10.0.8 run on two boards only; nothing
  of M3 run with a real kicad-cli (fab-text hiding in plots, BOM export).
- M3 not built on Windows; GUI changes of M3 not seen.
- Declutter: outside labels sit at the minimum height while inside labels
  go up to 2.5 mm (visible size contrast); in dense clusters an outside
  label can be nearer to a neighbour than to its own part (no association
  check besides leaders); leaders may cross other labels or bodies; values
  are only placed inside parts (else omitted, counted in a warning); the
  pin-1 heuristic misses polarised parts with other prefixes and marks
  non-polarised 3+ pad parts too; no fab user texts in native views.
- Dimensions: no angular dimensions; no GUI tools to create dimensions,
  notes or callouts (commands only); dimension and callout items have no
  sheet bounds for align/snap (`item_bounds` returns none for dimensions);
  ordinate dimensions are drawn without a datum marker; unknown children
  of `(styles (dimension ...))` are not preserved on round trip.
- BOM: no command to renumber/store BOM numbers after a schematic change
  (numbers of new groups are assigned at render time and not written);
  variants not passed; extra fields only via `field:<label>` columns of a
  CSV that contains them (kdraft asks for no extra fields yet).
- Drill: no KiCad-tool column (the grouping difference is documented
  only); symbols on very dense via fields shrink to 0.6 mm and still touch.
- Unverified: fractional `--zoom` of `pcb render` and that it centres
  the board outline box (kdraft's to-scale placement of top/bottom 3D
  views relies on it); whether `--define-var KIPRJMOD=<project folder>` resolves
  `${KIPRJMOD}` 3D model paths on the private copy; coloured layers with
  real (non-recorded) plots of other boards; the whole increment on
  Windows.
- Earlier gaps remain: tracks/zones/silkscreen not drawn natively, no KiCad
  10 padstacks, no DXF, PDF without optional content, opacity dropped,
  `scripts/fetch-fixtures.sh` needs bash, the engine commit a494835 of M2
  does not build on its own (every M3 commit builds and passes its tests).

## Next tasks (in order)

0. On Windows: try styles, the picker, multi-line text in place, handles,
   placement links (Insert > Layer pages), layer colours and a 3D view
   with kicad-cli (models from the project folder must appear).
1. On Windows: build and run the UI pass; go through "What to test by
   hand" in `docs/GUI.md` (dialogs, theme, menus, tools, live
   dimensions, issues).
2. On Windows: `cargo build`, `cargo test --workspace`, then run
   `kdraft doc new` + `export` with kicad-cli on board A and a demo board;
   check the hidden fab texts in a plot-rendered assembly view
   (`docs/S1.md`), and run `spike s1` once to record `sch export bom
   --help`; fix the BOM flags if needed.
3. Declutter quality on board A at 1:1 and the dense-rule scale: tune
   outside label height, add an association check (label nearest to its
   own part), leader routing that avoids labels.
4. BOM: extra fields setup, variants (`--variant`).
5. GUI: German strings, drag-to-place for views and tables, resizing
   graphics on the canvas, tile-based view textures for high zoom.
6. Detail views, larger sheets or split views for very dense boards; a
   per-view plot style for black-and-white plots (inner planes render solid
   black, seen in the user's recording).
7. KiCad 9.0.x runs; KiCad 10 variants and padstacks.
