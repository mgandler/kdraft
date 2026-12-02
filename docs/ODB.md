# ODB++ in kdraft

Status: **research notes (step O0)**. Nothing of this is implemented yet;
the reader is step O1, the board model O2, drawing from features O3, the
editor O4 (see PLAN.md, "Board and model sources").

## Specification used

ODB++Design Format Specification, Release 8.1 Update 4 (Siemens EDA,
August 2024), `odb_spec_user.pdf` from odbplusplus.com.

How it was read, so that the notes below can be weighed: the PDF host
refuses direct downloads from this workspace (HTTP 403 at the proxy), so
the specification was read through a web fetcher that returns summaries
and short quotes per 100 000-character window, not the full text. Facts
below marked **(spec)** come from those extracts; **(sample)** means seen
in a real job; **(interp)** is kdraft's own interpretation where the
extracts were silent or ambiguous; **(v7, memory)** is from general
knowledge of older jobs and still has to be confirmed on a v7 job. Before
O1 is called done, every **(interp)** point is either confirmed by a
sample job or listed in "Interpretations" at the end.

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
| `steps/<step>/boms/<bom>/bom` | when present, BOM data in place of the component BOM DATA |
| `steps/<step>/netlists/cadnet/netlist` | not needed while eda/data has nets; read only if eda/data is missing |

Ignored: `input/`, `output/`, `user/`, `ext/`, `wheels/` (dcodes are
ignored, the spec defines geometry by symbols), `*.sum` checksum files,
`misc/sysattr*`, `misc/userattr` beyond attribute names, `zones`,
`impedance.xml`, `shortf`, `hdi_netlist`, layer `notes` and `dimensions`
(could become kdraft notes later), `metadata.xml`, step `layers` lists of
the matrix that have no layer folder.

## Files and syntax (spec)

- All files are ASCII. `#` starts a comment. Decimal separator is `.`.
  Lines may be up to 1400 characters (longer ones: read whole, warn).
- Structured text files: `NAME=VALUE` and arrays `NAME { ... }`.
- Line record files: the first token names the record; order matters.
- Large files may be stored UNIX-compressed (`.Z`), "readers should expect
  some files to be compressed and some not" (spec). `.gz` per file is not
  in the spec (interp: accepted anyway, some tools write it). Whole jobs
  come as a directory, `.tgz`/`.tar.gz`, `.tar` or `.zip`.
- A job archive either has one top-level folder (the job name) or the job's
  folders at its top level (sample: user board B, a KiCad export, has
  `fonts/ matrix/ misc/ steps/ ...` at the top of the zip). Both are
  accepted: the job root is the shallowest folder that has `matrix/matrix`.

### Names

Entity names are lower case letters, digits and `_+-.#` (spec). In
practice the matrix writes names upper case while the folders are lower
case (sample: user board B, `F.CU` in the matrix, `steps/pcb/layers/f.cu/`).
kdraft looks names up case-insensitively everywhere (folders, files,
`features` vs `Features`, `features.Z`), keeps the matrix spelling for
display, and refuses a job in which two entries differ only in case
(interp).

## Units (spec, with interpretation)

- `misc/info` UNITS = `MM` or `INCH` sets the job default; missing means
  imperial.
- From v8.0 every file with coordinates carries its own UNITS directive,
  placed before the first value, at most once. In v7 the directive could be
  missing and then meant inch (spec, v7 note); kdraft falls back to the job
  default and then to inch for such files (interp: the spec says v7
  assumed inch, but jobs written by metric tools without a directive exist,
  so the job default is tried first only when the file has none AND the
  job is v8+; for v7 jobs, inch).
- Coordinates: inch or mm per the file's UNITS.
- Symbol sizes (standard symbol parameters, resize factors, tool sizes) are
  in **mils** for an imperial file and **microns** for a metric file. A
  `$n <symbol> I` or `M` suffix in a features file overrides that for one
  symbol: `I` = mils, `M` = microns (spec example: `$1 rect20x60 M` is
  20 x 60 um).
- Tools file: FINISH_SIZE/DRILL_SIZE in mils or microns by the file's UNITS
  (interp, spec example pairs UNITS=INCH with FINISH_SIZE=11.5).
- Text `width_factor`: 1 = 12 mils line width (spec).
- Font file units are irrelevant: glyphs are scaled to the text size.
- Everything is converted to mm on reading; nothing in kdraft stores mils.

## Geometry conventions (spec)

- Angles 0..360, rotation always **clockwise**. Mirroring is in X (x
  becomes -x). Rotate first, then mirror.
- Pad `orient_def`: 0..3 = 0/90/180/270 no mirror; 4..7 = same, mirrored;
  `8 <deg>` any angle; `9 <deg>` any angle mirrored.
- Arcs `A xs ys xe ye xc yc sym pol dcode cw`; start = end means a full
  circle.
- Surfaces: `S <pol> <dcode>`, polygons `OB x y I|H`, `OS x y`,
  `OC xe ye xc yc Y|N`, `OE`, then `SE`. Islands clockwise, holes
  counter-clockwise, holes inside islands, no self-intersection. kdraft
  does not trust the direction: it uses the I/H flag and fills with
  even-odd per surface (interp, robust against writers that get the
  direction wrong).
- Lines use the symbol as the pen: `r` gives round ends, `s` square ends
  (interp: other symbols on lines are drawn with their bounding square,
  noted as approximated).
- Features are drawn in file order; polarity N removes from what is
  already drawn on that layer (spec, "Polarity"). See O3 for how kdraft
  renders this.

## Components (spec, with the bottom-side interpretation)

- `CMP pkg_ref x y rot mirror comp_name part_name;attrs;ID=`; `pkg_ref`
  indexes the PKG records of eda/data from 0. `rot` is clockwise degrees,
  `mirror` is `N` or `M`.
- Followed by `PRP name 'value' ...` and `TOP pin x y rot mirror net_num
  subnet_num toeprint_name` per pin. Toeprints carry the absolute board
  position of each pin, so pad positions never depend on the rotation
  convention; kdraft uses them as the ground truth.
- BOM DATA: CPN, PKG, IPN, DSC, VPL_VND, VPL_MPN, VND, MPN.
- Bottom side: the spec extracts say nothing about how bottom components
  are expressed. Interpretation, to be confirmed on user board B and the
  samples in O2: coordinates are in the top view (seen from above), the
  bottom component has `mirror = M`, and `rot` is clockwise as seen from
  above, applied before the mirror. The O2 test derives the rotation from
  the toeprints (pin 1 relative to the package outline) and fails if the
  interpretation is wrong. This is the classic mistake and gets its own
  test on both samples.

## Drill and rout layers (spec)

- TYPE `DRILL` / `ROUT`, span `START_NAME`..`END_NAME` in matrix order
  (top to bottom regardless of drilling direction); empty means the whole
  board. Real direction in `.drill_layer_direction` (`top2bottom`,
  `bottom2top`; backdrills use `ADD_TYPE=BACKDRILL`).
- Holes are pads with a round (or `hole...`) symbol on a drill layer;
  slots are lines on a drill layer or features on a rout layer.
- Tools file: `TOOLS { NUM TYPE=PLATED|NON_PLATED|VIA TYPE2 MIN_TOL MAX_TOL
  BIT FINISH_SIZE DRILL_SIZE }`. The `.drill` feature attribute
  (`plated|non_plated|via`) overrides per hole.
- KiCad's exporter (sample: user board B) writes one drill layer per
  plating and span, named like `DRILL_PLATED_F.CU-B.CU`.

## Standard symbols (spec, Appendix A)

All of these get geometry and a unit test against hand-computed outlines
in O1: `r`, `s`, `rect`, `rect..xr..` (rounded), `rect..xc..` (chamfered),
`oval`, `di`, `oct`, `donut_r`, `donut_s`, `donut_sr`, rounded `donut_s`,
`donut_rc`, rounded `donut_rc`, `donut_o`, `hex_l`, `hex_s`, `bfr`, `bfs`,
`tri`, `oval_h`, `thr`, `ths`, `s_ths`, `s_tho`, `s_thr`, `sr_ths`,
`rc_ths`, `rc_tho`, rounded `s_ths`/`rc_ths`, `o_ths`, `oblong_ths`, `el`,
`moire`, `hole`, `null`; and the home-plate family (`hplate`, `rhplate`,
`fhplate`, `radhplate`, `dshape`), `cross`, `dogbone`, `dpack`, which are
drawn where their parameters are unambiguous and otherwise as their
bounding box with a note.

Corner numbering for rounded/chamfered corners: ascending,
counter-clockwise, starting at the top-right corner (spec, with the
example `rect100x50xc8x12` = top-right and top-left chamfered); corners 3
and 4 by continuation (interp: 3 = bottom-left, 4 = bottom-right).
Orientation of `hex_l`/`hex_s`, `tri` and `oval_h` is not stated in the
extracts (interp: `hex_l` has its points left and right, `hex_s` top and
bottom, `tri` has its base at the bottom and apex up, `oval_h` is round on
the right). These get checked against a sample that uses them, or stay
marked unverified.

## Step choice

A job can hold a board step and panel steps that repeat it. Default
choice: the one step if there is one; otherwise a step that is repeated by
another step and repeats nothing itself; if that is still ambiguous, the
user chooses (`--step NAME`, a dialog in the editor), and the choice is
stored in the document. Sample: designodb_rigidflex has one step,
`cellular_flip-phone`; sample_design has `step`; user board B has `pcb`.

## v7 jobs (v7, memory; to confirm)

- `misc/info` uses `JOB_NAME` (also seen in the v8.1 samples, sample) in
  place of PRODUCT_MODEL_NAME; both are read.
- Files without UNITS are inch (spec).
- `.Z` compression of features and eda/data is common.
- No stackup.xml, no START_NAME/END_NAME on some old drill layers: span is
  then the whole board.

## Net groups (planned, see PLAN.md N1)

Net groups must work for ODB++ sources as well: net names come from the
NET records of eda/data, and features belong to a net through the `SNT`
subnets and `FID` records (layer number, feature number). O3 draws copper
per net from these references, so the per-net colouring of a layer view
uses the same feature index as the plain drawing.

## Sample data

| Sample | Source | Licence / use | Use in tests |
| --- | --- | --- | --- |
| `fixtures/odb/*` (O1) | hand-written from the spec | GPL with kdraft | committed, always run |
| `sample_design.tgz` | OdbDesignTestData (github.com/nam20485/OdbDesignTestData, commit b58ab88), a Valor NPI sample from a PADS design, ODB++ 8.1, inch, 12 MB | no licence file in the repository; the OdbDesign project calls its sample data public-domain in COMMERCIAL-LICENSE.md. Fetched for local tests only, never committed or redistributed | `scripts/fetch-fixtures.sh` into `fixtures-ext/odb/`; tests skip when absent |
| `designodb_rigidflex.tgz` | same repository; Siemens' public rigid-flex demo job (Xpedition), ODB++ 8.1, inch, 59 MB unpacked, 839 files | as above | as above |
| user board B | the user's KiCad ODB++ export, 8.1, mm, 38 matrix rows | private, never in the repository | `#[ignore]`d tests, path from `KDRAFT_ODB_SAMPLE` |

Neither public sample uses `.Z` compression; the `.Z` decoder is tested
with hand-made files.

### Comparison with KiCad (needs the user's PC)

The ignored test `odb_matches_kicad_pcb` (written in O2, when there is a
board model to compare) loads a `.kicad_pcb` and its ODB++ export and
compares the outline (bounding box and length within 0.02 mm), hole count
and sizes per tool, component count, reference designators, side,
position (0.02 mm) and rotation (0.1 deg). It needs a matching pair.
Requested from the user: one board with parts on both sides and at least
one rotated bottom part (user board B's `.kicad_pcb` would be ideal),
exported with KiCad 9 or 10 as

    kicad-cli pcb export odb --precision 4 --compression zip -o board-odb.zip board.kicad_pcb

(`--precision` defaults to 2 digits, i.e. 0.01 mm, which is too coarse for
a tight comparison; units stay at the default mm), and the test is run as

    set KDRAFT_ODB_PAIR_PCB=C:\path\board.kicad_pcb
    set KDRAFT_ODB_PAIR_ODB=C:\path\board-odb.zip
    cargo test -p kdraft-engine --test odb_kicad_pair -- --ignored

## Interpretations (to resolve)

1. Bottom-side component convention (see Components).
2. Orientation of `hex_l`, `hex_s`, `tri`, `oval_h`; corners 3 and 4.
3. Units of tool sizes under UNITS=MM (microns assumed).
4. Lines drawn with non-round, non-square symbols.
5. v7 files without UNITS in a metric job.
6. `.gz` per-file compression (not in the spec, accepted).
