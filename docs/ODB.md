# ODB++ in kdraft

Status: O1 (reader), O2 (board model, board sources), O3 (drawing from
features, net groups, palettes) and O4 (editor) done. Not yet opened by a
person in the editor.

## What O1 reads (verified)

- Containers: job folders, `.tgz`/`.tar.gz`, `.tar`, `.zip` (stored and
  deflated, no zip64 or encryption), with the job either in one folder or
  at the top of the archive; members compressed with `.Z` (own LZW decoder,
  checked against `gzip -d`) or `.gz`. Archives are read into memory;
  `..`, absolute paths, links and devices are refused; 1 GiB per file,
  4 GiB per archive and 500000 entries at most. Look-ups are
  case-insensitive; two names that differ only in case are refused.
- misc/info, matrix (steps, layers with context, type, polarity, span,
  add type, dielectric data), stephdr with step-and-repeat, step and layer
  profiles, attrlists, drill tools, fonts/standard, eda/data (LYR, NET with
  FID references, PKG and PIN with all outline records), component files
  (CMP, PRP, TOP, BOM DATA, attribute tables), features files with L, P
  (orientations 0..9, user symbols with resize), A, T, B and S records,
  symbol tables with I/M units, attribute tables; user-defined symbols.
- All standard symbols of Appendix A as shapes, each with a unit test.
- Board step choice: the only step, else the step that repeats nothing and
  is repeated by another, else ask (`--step NAME`).
- Bad input: unreadable records become warnings with file and line; broken
  surfaces are errors naming file and line; property tests feed random,
  truncated and shuffled input to every parser; nothing panics.
- Samples: the hand-written fixture (fixtures/odb/minimal, a folder; the
  tests also pack it as tgz, tar and zip with upper-case folders, one `.Z`
  and one `.gz` member); sample_design.tgz (813 components, 1972 holes and slots,
  26 matrix rows, read in 0.4 s in a debug build) and
  designodb_rigidflex.tgz (692 components, 9395 holes, 43 rows, 3.1 s);
  user board B (254 components, matching its 254 footprints; 684 holes;
  38 rows; 0.1 s).
the reader is step O1, the board model O2, drawing from features O3, the
editor O4 (see PLAN.md, "Board and model sources").

## Specification used

ODB++Design Format Specification, Release 8.1 Update 4 (Siemens EDA,
August 2024), the full text and figures (supplied by the user, kept outside
the repository). References below give the section title and the printed
page number. Nothing here is copied from the specification; it states what
kdraft does, in its own words. Marks: **(spec)** settled by the cited
section; **(sample)** seen in a real job; **(open)** not settled by the
specification and to be decided from sample jobs (listed at the end).

## What kdraft reads

Product model tree (paths are matched case-insensitively, see "Names"):

| Entity | Read for |
| --- | --- |
| `misc/info` | UNITS (default units of the job), ODB_VERSION_MAJOR/MINOR, PRODUCT_MODEL_NAME or JOB_NAME, ODB_SOURCE, SAVE_APP |
| `matrix/matrix` | STEP {COL, NAME}; LAYER {ROW, CONTEXT, TYPE, NAME, POLARITY, START_NAME, END_NAME, ADD_TYPE, DIELECTRIC_TYPE, DIELECTRIC_NAME, FORM, REF, CU_TOP, CU_BOTTOM}; layer order = ROW order |
| `matrix/stackup.xml` | optional; only as a fallback for thicknesses and materials, the matrix wins (spec) |
| `fonts/standard` | stroke font for `T` records |
| `symbols/<name>/features` | user-defined symbols |
| `steps/<step>/stephdr` | X/Y_DATUM, X/Y_ORIGIN, STEP-REPEAT {NAME X Y DX DY NX NY ANGLE FLIP MIRROR} |
| `steps/<step>/profile` | board outline (one surface: one island, any number of holes) |
| `steps/<step>/attrlist` | `.board_thickness` and other step attributes |
| `steps/<step>/eda/data` | LYR, NET (names), PKG with outline, PIN with outline, PRP, FGR ignored |
| `steps/<step>/layers/<layer>/features` | all graphics of the layer |
| `steps/<step>/layers/<layer>/attrlist` | `.copper_weight`, `.layer_dielectric`, `.dielectric_constant` etc. for the stack-up |
| `steps/<step>/layers/<layer>/tools` | drill tools (NUM, TYPE, TYPE2, FINISH_SIZE, DRILL_SIZE) |
| `steps/<step>/layers/comp_+_top|comp_+_bot/components` | CMP, PRP, TOP, BOM DATA |
| `steps/<step>/boms/<bom>/bom` | when present (the first by name), BOM data in place of the component BOM DATA (see Board model) |
| `steps/<step>/netlists/cadnet/netlist` | not needed while eda/data has nets; read only if eda/data is missing |

Ignored: `input/`, `output/`, `user/`, `ext/`, `wheels/` (dcodes are
ignored, the spec defines geometry by symbols), `*.sum` checksum files,
`misc/sysattr*`, `misc/userattr` beyond attribute names, `zones`,
`impedance.xml`, `shortf`, `hdi_netlist`, layer `notes` and `dimensions`
(could become kdraft notes later), `metadata.xml`, step `layers` lists of
the matrix that have no layer folder.

## Files and syntax (spec)

- All files are ASCII. A line that starts with `#` is a comment (spec,
  "Format Definition", p. 30); a `#` later in a line is data (KiCad writes
  net names with `#`). The decimal separator is `.`
  and no exponent notation is allowed (spec, "Coordinates", p. 34).
- Structured text files: `NAME=VALUE` and arrays `NAME { ... }`.
- Line record files: the first token names the record; order matters.
- Large files may be stored UNIX-compressed (`.Z`); a reader must accept
  compressed and plain files side by side (spec, "File System", p. 21).
  `.gz` per file is not part of the specification; kdraft accepts it too.
  Whole jobs come as a directory, `.tgz`/`.tar.gz`, `.tar` or `.zip`.
- Lines are limited to 1400 characters with exceptions; the specification
  says overlong lines are read with the rest ignored (spec, FAQ p. 515).
  kdraft reads lines whole and warns.
- A job archive either has one top-level folder (the job name) or the job's
  folders at its top level (sample: user board B, a KiCad export, has
  `fonts/ matrix/ misc/ steps/ ...` at the top of the zip). Both are
  accepted: the job root is the shallowest folder that has `matrix/matrix`.

### Names

Entity names are lower case letters, digits and a few punctuation
characters, not ending in a dot ("Legal Entity Names", p. 22). In
practice the matrix writes names upper case while the folders are lower
case (sample: user board B, `F.CU` in the matrix, `steps/pcb/layers/f.cu/`).
kdraft looks names up case-insensitively everywhere (folders, files,
`features` vs `Features`, `features.Z`), keeps the matrix spelling for
display, and refuses a job in which two entries differ only in case (a
kdraft rule; such a job could not exist on Windows anyway).

## Units (spec)

- `misc/info` UNITS = `MM` or `INCH` sets the product model default; when
  info has none, the default is imperial ("Units of Measurement", p. 23,
  table on p. 25).
- A file with coordinates carries at most one UNITS directive before its
  first value. A file without one uses the product model default, and
  imperial when that is missing too (features file rules, p. 166; same
  table p. 25). For v7 jobs the specification adds that a missing directive
  meant inch ("Coordinates", p. 34); since such v7 jobs normally have no
  info UNITS either, both rules give inch. kdraft applies the product model
  default first, as the v8 text says.
- Coordinates and distances: inch or mm by the file's units.
- Sizes of standard symbols, resize factors of user-defined symbols and
  drill tool sizes (FINISH_SIZE, DRILL_SIZE, MIN_TOL, MAX_TOL): mils for an
  imperial file, microns for a metric file ("Symbols", p. 36; features
  file, p. 166; "tools", p. 184). A `$n <symbol> I` or `M` suffix overrides
  the file's units for that symbol: I = mils, M = microns (p. 167).
- Text: `xsize` is a character's width including the following space and
  `ysize` the height of a capital, in file units; `width_factor` is the
  stroke width in units of 12 mils (T record, p. 174).
- Copper weight in attributes: thickness in microns (metric) or ounces per
  square foot (imperial) ("How Measurements Are Stored", p. 24).
- The usable coordinate range is +-100 inch; resolution 1/400 micron (p. 23).
- Everything is converted to mm on reading.

## Geometry conventions (spec)

- Angles 0..360; rotation of pads, text and components is clockwise;
  mirroring flips x; rotation first, then mirror ("Rotation and Mirroring",
  p. 35; "Rotated Standard Symbols", p. 203).
- Pad, text and barcode `orient_def`: 0..3 = 0/90/180/270 without mirror,
  4..7 the same mirrored (legacy), `8 <deg>` any angle, `9 <deg>` any angle
  mirrored (P record p. 172, T p. 174, B p. 177).
- Arc `A xs ys xe ye xc yc sym pol dcode cw`: start equal to end is a full
  circle; there are no single-point arcs ("Geometric Entities", p. 40).
  Arcs may only be drawn with round symbols ("Lines and Arcs Drawn with
  Symbols", p. 38).
- Lines: a round symbol gives round ends, a square symbol square ends, the
  width is the diameter or side. Lines drawn with other symbols are the
  sweep of the symbol; kdraft draws that sweep for rectangles and ovals
  exactly (union of the start shape, end shape and the hull between) and
  for other symbols approximates it by the swept bounding box (p. 38).
- Surfaces: islands clockwise, holes counter-clockwise, holes inside
  islands, outermost island first and containment order kept, no
  self-intersection, every polygon closed with the last point equal to the
  first ("Surfaces", p. 38; "Self-Intersecting Polygons", p. 40; FAQ
  p. 513). kdraft fills each surface even-odd over its polygons and does
  not depend on the orientation, so a writer that gets the direction wrong
  still draws correctly.
- Polarity: positive features cover what was drawn before on the layer,
  negative features erase it, in file order ("Geometric Entities", p. 39).
- Standard symbols are positive filled shapes; holes in a symbol are see
  through ("Standard Symbols", p. 37). `r0` is legal with zero area.
- Text: `version` 0 puts the lower left of the text box at the insertion
  point, 1 the lower left of the widest character (p. 174). The standard
  font is a stroke font of LINE records with round or square ends, scaled
  to the text size ("fonts/standard", p. 48 and Appendix C).
- Barcodes (`B`, only UPC39 defined, p. 176): drawn as their box with the
  human-readable text, not as bars.

## Board model (O2)

`kdraft_odb::board::board(job, step)` builds the same `Board` that a
`.kicad_pcb` gives, so drill tables, anchors, BOM, checks and layouts work
unchanged. `Board::origin` records the source (kind `odb`, step, units,
version, program and the layer name map).

- **Coordinates:** ODB++ y points up, kdraft's y down: y is negated.
  Placement angles are clockwise in ODB++; with y negated a part at `rot`
  has the KiCad angle `-rot` (normalised to -180..180).
- **Layer names:** copper layers in matrix order become `F.Cu`,
  `In1.Cu`... `B.Cu`; solder mask, paste and silk layers above the first
  copper layer are `F.*`, below the last `B.*`; document layers keep
  KiCad's name when the job came from KiCad (`F.Fab`, `F.Courtyard`,
  `User.3`...). Layers that cannot take a KiCad name are numbered per
  kind: other document layers `Doc.n`, generic mask layers (stiffener,
  bend and flex areas) and solder masks between copper layers (coverlays)
  or a second one on a side `Mask.n`, likewise `Silk.n` and `Paste.n`,
  rout layers `Rout.n`. The ODB++ name stays as the layer's user name and
  the layer kind (`signal`, `power`, `mixed`, `mask`, `paste`, `silk`,
  `document`, `rout`) is kept.
- **Palettes:** a palette colours `Doc.n` like `Dwgs.User`, `Mask.n` like
  `F.Mask`, `Silk.n` like `F.SilkS`, `Paste.n` like `F.Paste` and
  `Rout.n` like `Edge.Cuts` unless it has an entry for the layer itself
  (`kdraft_doc::palette::kin_of`); copper goes by position as for KiCad
  boards. Layer sets of `view.pages_per_layer` take the kinds into
  account (document layers are user layers). Tested on the public
  samples: the rigid-flex job's stiffener, coverlays, documents and rout
  layer, sample_design's outline document and rout layer.
- **Outline:** the step profile, arcs kept as arcs, holes in the profile
  as cutouts. The profile is first judged by the job's own content, see
  "When the profile is not the board".
- **Holes:** pads on drill layers are holes (round symbols) or slots
  (oval and rectangle symbols, size from the name); lines on drill layers
  are slots as long as the line plus the width. Plating comes from the
  `.drill` attribute, else the tool type, else the layer name (`_np`,
  `non-plated`); the size from the tool's finished size when a tool
  matches the feature (within 1.5 um of its finished or drill size). The
  span of the drill layer (matrix START/END) becomes the hole's copper
  span, so blind and buried holes get their own drill table rows; the
  tool number is kept for the TOOL column.
- **Holes and pads:** ODB++ keeps holes on drill layers, kdraft (like
  KiCad) with the pad. A hole that `eda/data` lists under a toeprint
  subnet (`SNT TOP`) goes to that pad; when several toeprints list it
  (a pad on each side plus a through-hole pad with one number) the one
  with copper on most layers gets it. Holes no net lists go to a
  through-hole pad at the same point. A non-plated hole makes its pad an
  NPTH pad. Other holes (vias, mechanical holes) stay board holes.
- **Pads:** one per toeprint, at the toeprint's position, with the size of
  the pin's first outline record (circle, square, rectangle, or the box of
  a contour). SMD pads go on the outer layer their toeprint subnet has
  features on; pins typed through-hole (`T`) that get no hole become SMD
  pads the same way (KiCad's exporter writes `T` for those).
- **Footprints:** reference, part, side from the component layer
  (`comp_+_top`, `comp_+_bot`), properties from `PRP` (VALUE is the value,
  others keep their name) and BOM DATA (MPN, VND as Manufacturer, DSC as
  Description), DNP from `.no_pop`, mount type from `.comp_mount_type` or
  the pins. The package outline, placed like the pins, is the part's
  fab outline and body box.
- **Stack-up:** copper, dielectric, mask, paste and silk layers in matrix
  order; copper thickness from `.copper_weight` (microns in metric jobs,
  ounces in imperial ones), dielectric and mask thickness from
  `.layer_dielectric`, material from DIELECTRIC_NAME, Er from
  `.dielectric_constant`. Missing values stay unknown and the stack-up
  table says "not specified".
- **Board thickness** from `.board_thickness`. The specification
  disagrees with itself: the system attribute table lists it with
  UNITS=MIL_MICRON and a range of 0.0 to 10.0 (p. 210), the attrlist
  example writes 50 in a metric file (p. 97), and the public Valor
  samples write inches (0.09 and 0.0547). Decided: read as listed (mils
  or microns); when that is not a plausible board thickness (0.1 to
  12 mm) but the file's main unit (inch or mm) is, read in the main unit.
  The samples give 2.286 mm and 1.390 mm; 62 in an imperial file is
  1.575 mm, 1600 in a metric one 1.6 mm (unit test).
- **BOM:** from the components, grouped by value and package as for
  KiCad boards; their properties (Part, MPN, Manufacturer, Description,
  then the others by name) become extra columns, a field whose parts
  disagree lists the distinct values.
- **Step BOM** (`boms/<bom>/bom`, pp. 99-103): when a step has one (the
  first by name), the parts its RD_CPN section lists get CPN, IPN, the
  chosen manufacturer part (CHS 1, else the first of CPN_MPN) with its
  vendor, and the CP descriptions joined with "; ", in place of the
  component's BOM DATA. Parts it does not list keep theirs. LNFILE
  lines, aliases, QLF, QNT and ITEM are not used; the specification
  names the CPN_MPN end marker `CPN_MN_END` in its table and
  `CPN_MPN_END` in its example, kdraft ends a section at any `*_END`.
  No sample job has a BOM: the fixture `fixtures/odb/minimal/steps/pcb/
  boms/main/bom` is hand-written from the specification (unit tests of
  the parser and of the part data on the board).
- **Title block:** job name as title, "ODB++ step NAME" as comment 1,
  SAVE_DATE as date.

## Layer artwork and polarity (O3)

Every mapped layer (copper, mask, paste, silk, documents) is read into
`Board::art` as drawable items with the net eda/data gives each feature
(FID records), so layer views, net colours and net legends work as for
KiCad boards. Views draw a layer's artwork in the layer's colour (or by
net group on copper); fabrication and assembly views draw the artwork of
the layers they list under their native content.

- Round lines are strokes with round ends, square lines rectangles with
  the ends extended, lines with other symbols the convex hull of the
  symbol at both ends (exact for rectangles and ovals), arcs arcs, round
  pads discs, other pads their symbol placed (clockwise rotation, then
  mirror), surfaces their contours with arcs kept, text strokes of the
  job's `fonts/standard` scaled to the text size.
- **Polarity, decided:** a positive layer whose features are all
  positive is drawn one item per feature (exact; overlaps do not matter
  for a fill). Otherwise the layer is cut in file order with polygon
  booleans (i_overlay, arcs flattened to 0.5 um): the features of each
  positive run are united per net, and the union of all negative features
  of later runs is subtracted. This gives the image the specification
  defines (negative features erase what was drawn before, p. 39) while
  keeping nets, and draws without knock-out groups, so PDF, SVG, PNG and
  the editor agree and white never paints over other layers.
- **Negative layers** (matrix POLARITY NEGATIVE, planes): the profile is
  the copper, the layer's positive features clear it and its negative
  features put copper back, in order. The plane gets no net (the job
  does not name one). Test: a plane with two clearances and a thermal
  (fixture GND layer): area = profile - clearances - thermal, within
  0.01 mm2.
- Arcs whose start and end are not at the same distance from the centre
  (rounding in a file) are drawn through start, end and the mid point at
  the start's radius.

## In the editor (O4)

- File > Open (and drag and drop) takes job archives; File > Open ODB++
  job folder... (and the start screen's "ODB++ folder..." button) picks a
  job folder with the system's folder dialog. A new document is saved
  next to the job (`job.tgz` gives `job.kdraft`).
- The inspector's Document section shows the source (ODB++ job), the
  step, the job's units (inch jobs are shown in mm), the ODB++ version and
  the program that wrote the job. The BOM row says "from the job's
  parts".
- KiCad-only features are disabled with a reason: Insert > 3D view is
  greyed with a tooltip, a view's Render row says "From the job's
  features" instead of Default / Plot / Native, Settings > KiCad says
  kicad-cli is not used for the open document; the status bar says
  "ODB++ job: drawn from the job".
- Tested headless (`crates/kdraft-ui/tests/odb.rs`): opening the fixture
  job folder, the default set, the board rows of the inspector, the 3D
  entry disabled, a copper layer page drawing the job's features (texture
  and display list), a dimension drawn with the tool from a pad to a hole
  (both snapped), the change banner after a component moved in the job,
  and the step dialog. CLI: every board subcommand and `doc new`,
  `check`, `export` (PDF, SVG, PNG), `doc validate`, `sexpr-check`, `cmd
  run` and `inspect --nets` with a job (`crates/kdraft-cli/tests/cli.rs`).
- Screenshots of sample_design in the editor (fabrication, assembly top,
  F.Cu and In1.Cu with three net groups and the legend) were made headless
  and looked at; they are not in the repository.

## Board sources in kdraft (O2)

- The document records the source: `(source (board "x.kicad_pcb"))` for
  KiCad, `(source (odb "job.tgz" (step "PCB")))` for a job (folder or
  archive, path relative to the document). Documents without `odb` read
  as before. `doc new` records the step it read.
- `kdraft_source::detect_format`, `load_board`, `fingerprint` and
  `Capabilities` are the only places that know the formats. Capabilities
  of a job: no kicad-cli (plotted views, KiCad-drawn sheets, 3D pictures),
  no schematic BOM, no project file (sheet, text variables, net classes).
  Engine, CLI and editor ask the capabilities; nothing tests the format.
- What is not available is absent, not warned about: exports of a job
  print no kicad-cli notes and views carry no "native preview" note. Asked
  for explicitly, it fails with a reason: adding a 3D view or setting a
  view to plot mode says "not available for ODB++ jobs"; a 3D view already
  in a document shows that text as its placeholder; a net group by net
  class is reported by `check` ("ODB++ jobs carry no net classes").
- Change detection: an archive by its bytes, a folder by its paths and
  files (blake3, the board hash); the editor polls a folder by its files'
  count, total size and newest time and reloads like a board file, so the
  change banner works the same.
- Board thickness in notes and the stack-up table: the sum of the
  stack-up when every copper and dielectric layer has a thickness, else
  the board's own thickness, else "not specified".

## Components (spec; bottom side verified)

- `CMP pkg_ref x y rot mirror comp_name part_name;attrs;ID=` (p. 152):
  `pkg_ref` counts the PKG records of eda/data from 0; `rot` is clockwise
  degrees; `mirror` is `N` or `M`; `comp_name` is case-sensitive.
- `PRP name 'value' n1 n2 ...` (p. 153). There is no list of predefined
  properties; they are EDA-specific (FAQ p. 514). kdraft maps the common
  ones (VALUE, PART_NUMBER and MPN-like names) to its BOM columns and keeps
  the rest as extra columns.
- `TOP pin x y rot mirror net_num subnet_num toeprint_name` (p. 153): the
  board position of each pin; kdraft uses toeprints as the ground truth for
  pads, so pad positions never depend on the rotation convention.
- BOM DATA records CPN, PKG, IPN, DSC, VPL_VND, VPL_MPN, VND, MPN (p. 154).
- Attribute lookup tables `@n name` / `&n text` precede the first CMP; a
  CMP assigns `n` (boolean), `n=m` (option), `n=i`, `n=f`, `n=s` (text
  index) (p. 151). `.no_pop` marks a part not populated (System
  Attributes); kdraft reads it as DNP.
- **Bottom side (verified on samples):** the specification does not say
  how bottom components are written (CMP fields p. 152, rotation rules
  p. 35, nothing in the FAQ). What the files show: package coordinates
  are rotated clockwise by `rot`, then mirrored in x when the part is on
  the bottom component layer, whether or not it is flagged `M` (the
  Valor samples write `N` there, KiCad writes `M`). With this rule every
  pin of the public samples lands on its toeprint (sample_design 813
  parts, rigid-flex 692; tested), and user board B's parts match its
  `.kicad_pcb` in position, angle and side.

## Drill and rout layers (spec)

- TYPE `DRILL` / `ROUT`, span `START_NAME`..`END_NAME` in matrix order
  (top to bottom regardless of drilling direction); empty means the whole
  board. Real direction in `.drill_layer_direction` (`top2bottom`,
  `bottom2top`; backdrills use `ADD_TYPE=BACKDRILL`).
- Holes are pads with a round (or `hole...`) symbol on a drill layer;
  slots are lines on a drill layer or features on a rout layer.
- Tools file (p. 184): `TOOLS { NUM TYPE=PLATED|NON_PLATED|VIA TYPE2
  MIN_TOL MAX_TOL BIT FINISH_SIZE DRILL_SIZE }`, sizes in mils or microns
  by the file's units, FINISH_SIZE -1 when unset; THICKNESS in the header
  is obsolete. The `.drill` feature attribute (`plated|non_plated|via`)
  overrides per hole.
- A rout layer holds the outlines of the shapes to cut, as lines, arcs and
  round pads (FAQ p. 514).
- KiCad's exporter (sample: user board B) writes one drill layer per
  plating and span, named like `DRILL_PLATED_F.CU-B.CU`.

## Standard symbols (spec, Appendix A, pp. 187-205)

All get geometry and a unit test against hand-computed outlines in O1:
`r`, `s`, `rect`, rounded `rect..xr<rad>[x<corners>]`, chamfered
`rect..xc<rad>[x<corners>]`, `oval`, `di`, `oct`, `donut_r`, `donut_s`,
`donut_sr`, rounded `donut_s..xr..`, `donut_rc`, rounded `donut_rc..xr..`,
`donut_o`, `hex_l`, `hex_s`, `bfr`, `bfs`, `tri`, `oval_h`, `thr`, `ths`,
`s_ths` (also rounded), `s_tho`, `s_thr`, `sr_ths`, `rc_ths` (also rounded),
`rc_tho`, `o_ths`, `oblong_ths`, `el`, `moire`, `hole`, `null`, and the
stencil symbols `hplate`, `rhplate`, `fhplate`, `radhplate`, `dshape`,
`cross`, `dogbone`, `dpack` (pp. 197-200).

Settled by the figures:
- Corners of rounded and chamfered rectangles, donuts and thermals are
  numbered counter-clockwise from the top right: 1 top right, 2 top left,
  3 bottom left, 4 bottom right; no corner list means all four (p. 187,
  "Rounded/Chamfered Rectangles", p. 203).
- `oct<w>x<h>x<r>`: r is the distance from the bounding box corner to the
  next vertex along each side (p. 204).
- `hex_l` has its points left and right (flat top and bottom), r measured
  along x; `hex_s` has them top and bottom, r along y (p. 191).
- `tri<base>x<h>`: base at the bottom, apex up, centred on the bounding
  box (p. 192). `oval_h`: flat on the left, half round on the right (p. 192).
- `bfr`: quarter discs in the upper left and lower right quadrants; `bfs`:
  squares in the same quadrants (p. 191).
- Thermals: `angle` is the direction of the first gap from the +x axis
  (counter-clockwise as drawn in the figures, the usual y-up view), gaps
  repeat every 360/num_spokes degrees, each gap has parallel sides `gap`
  apart; `thr` has round spoke ends, `ths` square ones; `s_tho`/`rc_tho`
  leave the corners open; `s_thr` is drawn as four lines with round ends of
  diameter (os-is)/2 (pp. 192-196).
- `moire`: rings of width rw with ring gap rg measured centre to edge of
  the next ring, nr rings, plus two crossing lines of width lw and length
  ll at angle la (p. 200).
- `dpack`: pad sides hs = (w - hg (hn-1))/hn and vs = (h - vg (vn-1))/vn
  (p. 200).

Still drawn as their bounding box with a note in O1 (their parameters are
defined but corner rounding and indentations need more work): `cross`,
`dogbone`, the home plates with corner radii.

## When the profile is not the board

ODB++ keeps the board shape in `steps/<step>/profile`, and that is what
kdraft uses. Some writers put something else there. A job written by
Altium Designer 26 carried a 54-segment circle of 10 mm diameter as the
profile of a 213 x 137 mm board, with the real outline on the mechanical
layer `BOARD_OUTLINE_M8` (matrix CONTEXT=MISC TYPE=DOCUMENT, four `L`
records): everything kdraft built on the profile - board box, view
scale, dimensions, the drawing set - came out wrong.

So the profile is judged before it is used, by the components the job
itself lists:

- Fewer than **8 components**: the job says too little, the profile is
  used whatever it looks like.
- A component counts as **on the board** when its origin is inside the
  profile, or within **1 mm** of the profile's bounding box (parts
  overhang the edge, and the box keeps a notched or U-shaped board from
  being condemned).
- When **more than half** of them are off the board, the profile is not
  this board and kdraft looks elsewhere.

The outline is then looked for on a layer, in this order:

1. a layer the matrix calls `ROUT`,
2. a `DOCUMENT` (or unknown-type) layer whose **name reads like an
   outline**: one of the words `board_outline`, `outline`, `profile`,
   `contour`, `rout`, `edge`, with Altium's `_m<N>` mechanical-layer
   suffix stripped (`BOARD_OUTLINE_M8`, `Outline`, `MECH-ROUT`); a name
   holding `keep` or `keepout` never qualifies, however the rest reads.

A layer qualifies when its lines, arcs and surfaces chain (ends within
0.02 mm) into at least one **closed loop** that holds at least **90 %**
of the components. Arcs are kept as arcs, as the profile path does. The
first layer that qualifies is used.

Nothing is invented: when no layer qualifies, the profile is used as it
is, and the warning says so. kdraft never falls back to a rectangle
around the features.

What a genuinely small board sees: nothing. A 20 x 15 mm board with a
part on a panel rail or two parts off it keeps its profile, because a
majority must be off the board before anything happens, and because a
replacement must hold nearly all the components. A board whose
components mostly sit off it and where no layer draws a loop around them
also keeps its profile, with a warning naming the share.

Where it is said:

- a warning when the board is read ("the step profile is not this board
  (86% of the 14 components lie outside it); the outline was taken from
  the layer BOARD_OUTLINE_M8"),
- `kdraft inspect`: the size line names the source ("size: 213.00 x
  137.00 mm (step PCB, from the layer BOARD_OUTLINE_M8)"), in the JSON
  as `board.outline`,
- `kdraft check`: `odb-outline` (a warning),
- the editor: the Document section of the inspector has an **Outline**
  row with the source under it, in the warning colour when the profile
  was passed over.

The choice is the user's in the end. The Outline row offers `automatic`
(kdraft's rule), `profile` (the step profile, whatever it holds) and
every layer of the job; the same is reachable from the command line and
stored in the document:

```
kdraft cmd run d.kdraft --do document.set_odb_outline \
    --args '{"outline": "BOARD_OUTLINE_M8"}' -o d.kdraft
```

```
(source (odb "job" (step "PCB") (outline "BOARD_OUTLINE_M8")))
```

`null` (or no `outline` at all) means kdraft decides. The board is read
again when it changes.

Fixture: `fixtures/odb/altium-profile` is kdraft's own job of the same
shape - a 6 mm circle as the profile of a 60 x 40 mm board, the outline
on `BOARD_OUTLINE_M8`, and a keep-out layer that also draws a closed
loop and must not be taken for the outline.

## Step choice

A job can hold a board step and panel steps that repeat it. Default
choice: the one step if there is one; otherwise a step that is repeated by
another step and repeats nothing itself; if that is still ambiguous, the
user chooses (`--step NAME`; in the editor a dialog lists the candidates
when the job is opened), and the choice is stored in the document
(`(odb "job" (step "S"))`), so reopening never asks again. Tested: CLI
(`doc new` without `--step` names the candidates) and editor (kittest
`step_dialog_for_an_ambiguous_job`). Sample: designodb_rigidflex has one step,
`cellular_flip-phone`; sample_design has `step`; user board B has `pcb`.

## v7 jobs

- A file without UNITS was inch in v7 ("Coordinates", p. 34); with no info
  UNITS either, kdraft's rule above gives the same.
- Before v7, pads and text turned only in 90 degree steps (p. 203); orient
  values 0..7 are still read.
- `misc/info` may name the job with JOB_NAME (also in the v8.1 samples and
  in the specification's own info example, p. 25) or PRODUCT_MODEL_NAME;
  kdraft reads both.
- No stackup.xml (it is optional in v8 too, and the matrix wins, p. 52).

## Net groups (O3, done)

Net names come from the NET records of eda/data, and features belong to
a net through the `SNT` subnets and `FID` records (layer number, feature
number); the per-net colouring of a layer view uses the same feature
index as the plain drawing. Group commands, the four colour modes (off,
overlay, highlight, all) on a job's copper layer pages and the net
legend's content are tested on the fixture job
(`tests_odb::net_groups_colour_a_job_in_all_modes`). Jobs carry no net
classes, so groups match by net name only.

## Pad resize factors (decided)

`P x y -1 <sym> <resize>` resizes the symbol by "thousandths of the
units" (mils or microns; features file, P record, p. 170), and the
example says "resized by 0.02 mil" (p. 172). A length cannot be a scale
factor, so kdraft reads it as a change of size: the symbol's outline
moves out by half the value on every side (corners round, a negative
value shrinks it). No sample job uses it; unit test on a rectangle.

## Sample data

| Sample | Source | Licence / use | Use in tests |
| --- | --- | --- | --- |
| `fixtures/odb/*` (O1) | hand-written from the spec | GPL with kdraft | committed, always run |
| `sample_design.tgz` | OdbDesignTestData (github.com/nam20485/OdbDesignTestData, commit b58ab88), a Valor NPI sample from a PADS design, ODB++ 8.1, inch, 12 MB | no licence file in the repository; the OdbDesign project calls its sample data public-domain in COMMERCIAL-LICENSE.md. Fetched for local tests only, never committed or redistributed | `scripts/fetch-fixtures.sh` into `fixtures-ext/odb/`; tests skip when absent |
| `designodb_rigidflex.tgz` | same repository; Siemens' public rigid-flex demo job (Xpedition), ODB++ 8.1, inch, 59 MB unpacked, 839 files | as above | as above |
| user board B | the user's KiCad ODB++ export, 8.1, mm, 38 matrix rows | private, never in the repository | `#[ignore]`d tests, path from `KDRAFT_ODB_SAMPLE` |

Neither public sample uses `.Z` compression; the `.Z` decoder is tested
with hand-made files.

### Comparison with KiCad (user board B)

The ignored test `tests_compare::private_odb_matches_kicad` (crate
kdraft-odb) reads user board B's ODB++ job (`KDRAFT_ODB_SAMPLE`) and its
`.kicad_pcb` (`KDRAFT_ODB_SAMPLE_PCB`, KiCad 9 export) and compares:

| What | Result |
| --- | --- |
| Board model | 0.05 s from the job, 0.05 s from the KiCad file (debug build) |
| Outline | same contours and box (difference 0); the job has 4 lines where KiCad has one rectangle (format difference) |
| Holes | 684 each; same positions; same counts per size, plating and pad/via; the 4 slots point the same way |
| Components | 254 each, same references; position and pad differences 0; no angle, side or DNP difference |
| Pads | all copper pads found; 15 pads KiCad leaves unnamed are `NPTH<n>`/`PAD<n>` in the job (format difference, matched by position) |
| Pad nets | 57 differ only because the exporter writes `/` and spaces as `_` (format difference); none otherwise |
| Copper (4 layers) | features drawn as shapes vs KiCad's tracks, vias, pads and fills: equal areas; at most 0.0035 mm2 per layer in either image alone (arc flattening) |
| Stack-up | same layer order; the job carries no thicknesses (format difference), so the table says "not specified" where KiCad gives 1.6062 mm |

Bugs this found and fixed: a `#` inside a line was taken as a comment
(8 pads lost part of their net name; only whole lines starting with `#`
are comments); round drill symbols were read as tiny slots after
flattening; a via in a pad was given to the wrong pad of three sharing a
point; slot angles had the wrong sign.

## Open points

1. Bottom-side components: settled from the files (see Components); the
   specification is still silent.
2. Lines drawn with symbols other than round, square, rectangle and oval:
   the specification asks for the sweep and leaves the implementation to
   the reader (p. 38); kdraft approximates.
3. `cross`, `dogbone` and rounded home plates: drawn as boxes until done.
4. `.gz` per-file compression: not in the specification, accepted.
5. Resize factors of pads: decided as a change of size (see above); no
   sample job uses them.
6. `.board_thickness` units: decided by plausibility (see Board model);
   the specification contradicts itself.
7. `boms/`: read from a hand-written fixture only; no real job with a
   BOM has been seen.
