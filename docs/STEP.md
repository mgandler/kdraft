# STEP models in kdraft

kdraft draws views of STEP models (`.step`, `.stp`): single parts and
assemblies, with or without a board in the same document. Decided by the
project owner (2026-12): the kernel is OpenCascade compiled to
WebAssembly (crate `occt-wasm`, run by `wasmtime`) behind a `ModelKernel`
trait in the crate `kdraft-step`, so that a native OpenCascade build can
replace it later; the cargo feature `step` is on by default.

## What is read

- The assembly tree (OpenCascade's XCAF document): node names (a
  component's own name, else its part's), colours (the node's, else its
  part's, else an ancestor's), placements. The tree is walked next to
  the shape that the plain STEP import gives; when a node's components do
  not match its shape's children, the node is drawn as one part and a
  warning says so.
- Per part (in the model's frame, placements applied, in mm: OpenCascade
  converts the file's unit to mm on reading; tested with a fixture
  written in inches): a triangle mesh (linear deflection 0.1 % of the
  part's diagonal, at least 5 um, angular 0.35 rad), the B-rep edges as
  polylines with their exact curve where it is a line or a circle,
  vertices and the bounding box. Seam edges of closed faces are left
  out. A part OpenCascade cannot read (no geometry, a bad face) becomes a
  warning and an empty part; the import goes on.
- `kdraft inspect part.step [--json]` prints the tree, sizes, counts and
  the time.

## Where the kernel runs

Imports and exact views run in a **child process**: the editor starts
itself with `--kdraft-step-worker` (the command line runs them in its own
process). Reasons:

- a time limit must be able to stop an import (600 s by default):
  occt-wasm keeps its wasmtime store private, so epoch interruption or
  fuel cannot be used, and a thread cannot be stopped;
- a kernel failure must not take the editor down: OpenCascade's aborts
  are WebAssembly traps and come back as errors, but a fault in wasmtime
  itself or the compiler would end the process;
- the kernel's memory (up to its limit) is returned when the child ends;
  a WebAssembly memory cannot shrink.

The child writes the model to the cache and the parent reads it from
there; progress lines go over its standard output. Kernel memory is
capped through wasmtime's resource limiter (3072 MB by default; a refused
growth ends the import with an error that names the file).

### Stopping work that is no longer wanted

Deleting a section view used to leave its cut running to the end: the
background worker dropped only the jobs still waiting.

A running WebAssembly call cannot be interrupted from outside here.
wasmtime offers epoch interruption and fuel, but both are set on the
*store*, and `occt-wasm` keeps its store private
(`OcctKernel::engine_config()` turns on SIMD, tail calls and exceptions
and nothing else); building the engine with `epoch_interruption(true)`
without being able to call `set_epoch_deadline` would trap every call at
once. So nothing short of a change upstream (an exposed store, or a
cancel token in `occt-wasm`) can stop a call that has started.

A cut does not need that, because it is **many** kernel calls from Rust:
`side_of` per part, a boolean per part that straddles the plane, then one
hidden-line pass. A `Cancel` flag (`Arc<AtomicBool>`, set by the editor
when the item is deleted) is asked between parts and before the
hidden-line pass, so the wait is one part or one hidden-line pass rather
than the whole cut, and the call returns `StepError::Cancelled`. A
cancelled run writes nothing to the cache. In the child backend the flag
kills the worker process at the next poll (30 ms).

The same flag is in the editor's worker threads, one per running job:
`Worker::cancel_where` now sets it on running jobs as well as dropping
waiting ones, `busy()` stops counting a flagged job so the status line
tells the truth, and a cancelled raster result comes back marked `gone`
and is dropped in silence. A job that cannot stop early (anything but a
cut) simply finishes and its result is dropped, as before.

## The compiled module and the one `unsafe` block

`occt-wasm` embeds the WebAssembly (about 5 MB compressed, 22 MB
uncompressed); wasmtime compiles it to machine code. That takes about
30-55 s and up to 1.6 GB of memory, so it runs once, in the worker, the
first time a STEP model is needed (never at program start), with a
progress note, and the result is kept in the user's cache folder
(`%LOCALAPPDATA%\kdraft\cache\step` on Windows,
`~/Library/Caches/kdraft/step` on macOS, `$XDG_CACHE_HOME/kdraft/step` or
`~/.cache/kdraft/step` elsewhere; the shared cache folder from the
settings when one is set).

Loading that file needs `wasmtime::Module::deserialize`, which is
`unsafe`: wasmtime trusts the bytes as machine code. This is the **only**
exception to `forbid(unsafe_code)` in kdraft, reviewed and accepted by
the project owner: `kdraft-step` denies unsafe code, and the module
`crates/kdraft-step/src/cwasm.rs` allows it for one call only. The real
risk: whoever can replace the cache file can run code with the user's
rights. What limits it:

- the file is in the user's own cache folder; anyone who can write there
  can already run code as that user;
- its name is made from the pinned `occt-wasm` version (which fixes the
  embedded WebAssembly), the target and wasmtime's engine compatibility
  hash (wasmtime's version and compiler settings), so a module of another
  build is never loaded;
- the blake3 hash of the bytes is recorded when the module is written and
  checked on the bytes in memory right before they are loaded (no gap
  between check and load); a missing or different hash, or any error,
  means compiling again and overwriting the file.

The hash finds truncation, disk errors and stale files; it does not stop
a deliberate attacker who can write to the user's cache folder.

## Views

A model view is a view of kind `model`. Options, stored in the view:
orientation (front, back, left, right, top, bottom, isometric, ISO
dimetric 1 : 1/2 : 1, the same two from below, free turn and tilt),
style (visible lines, visible and hidden lines dashed, shaded picture,
shaded with edges), the hidden line method (automatic, mesh, exact), the
assembly nodes shown (paths; none listed means all) and the line widths.
The model axes are x right, y back, z up; the front view looks along +y.

### From below, and mirrored

Two different things, which a drawing must not confuse:

- **`isometric_below` and `dimetric_below`** are *cameras*: the same
  azimuth as their counterparts, the elevation below the horizon. You
  see the faces that point down, and hidden-line removal gives a
  genuinely different drawing -- in `fixtures/step/assembly.step` the
  pins stand behind the plate instead of in front of it. World up is
  still up on the sheet: the model is not turned over.
- **Mirroring** (`item.set_side ... "back"`, Mirror in the inspector)
  is a 2-D flip of the finished projection, left to right. The drawing
  shows the same faces as before, the other way round, which is the
  drafting convention for a view meant to be read from the other side.
  A mirrored model view says `MIRRORED` in its name, because a drawing
  that is not what the camera saw has to say so.

**Turning** a view (`item.set_rotation`, or the 0/90/180/270 buttons)
rotates the whole drawing on the sheet, which is what to reach for when
a front view comes out upside down.

Why new orientation names rather than a `from_below` flag beside the
orientation: a flag would be meaningless for six of the eight named
orientations (there is no `front` from below -- that is `back`, and
`top` from below is `bottom`), so it would have to be explained
wherever an orientation is shown, and the view's name prints the
orientation as it stands (`ISOMETRIC BELOW  SCALE 1:1`). Documents
written before this read unchanged: the orientation is a name in the
file, and nothing already written uses the two new ones.

All of this applies to a model view exactly as to a board view, and all
of it is reachable in the Scale and rotation section of the inspector:
scale, rotation, mirror and the view's name.

Lines are vector paths in PDF, SVG and PNG; circles seen along their axis
stay circular arcs (Bezier arcs, as PDF draws circles). The shaded styles
are a picture (flat shading with the parts' colours, a depth buffer, about
10 pixels per sheet mm, at most 3000 pixels a side) under the lines.

The view keeps the box of its drawing plane as its crop, so placement,
scale, rotation, frames, placement links and dimensions work as for board
views.

### Two hidden-line paths

- **Exact** (OpenCascade's hidden-line removal, `project_edges`): exact
  visible and hidden edges and outlines; circles in the view plane stay
  circles. Slow on large assemblies: an earlier measurement took 317 s
  for one isometric view of a 905-part assembly, and one view of a 30 MB
  KiCad board export had not finished after an hour when it was stopped;
  that run and the build time of a native OpenCascade were never
  completed.
- **Mesh** (kdraft's own): the B-rep edges as polylines and the
  silhouettes of the mesh (mesh edges between a triangle facing the
  viewer and one facing away, on smooth surfaces) are sampled along their
  length and each sample tested against the triangles of the shown parts
  (a bounding volume hierarchy over their projections); visibility
  changes are found by bisection. The depth margin is 0.2 % of the shown
  parts' diagonal (the mesh lies within its deflection of the surface).
  Lines lying on the outline of a face may come out visible where the
  exact path calls them hidden; a hidden line that coincides with a
  visible one is not seen either way.

Automatic choice: exact up to 40 parts and 4000 edges in the view, mesh
above. The view's label says which was used ("exact hidden lines" or
"hidden lines from the mesh"). A test (`crates/kdraft-step/tests/
kernel.rs`) draws both fixtures in front, top, right and isometric views
both ways and compares them on a 0.25 mm grid.

### Section views

A section view shows a model view's parts cut at a plane, to show parts
that a bigger one hides. It belongs to a parent model view:

- The cutting line is two points in the parent's drawing plane (model mm,
  x right, y up). The plane holds that line and the parent's viewing
  direction; the section is seen along the plane's normal, to the left of
  from -> to, or to the right with flip. An offset moves the plane along
  its normal. The letter (A, B, ... skipping I, O and Q; editable, one to
  three letters or digits) appears at both ends of the cutting line and in
  the label "SECTION A-A  SCALE 2:1".
- The section is a projection of the parent: its sheet direction keeps
  the cutting line's direction, like an adjacent orthographic view. It is
  placed along the viewing direction (first angle) or against it (third
  angle), further out if another item is in the way, or at the nearest
  free place on the sheet when there is no room in projection. A
  placement link makes it follow the parent's position and scale.
- Geometry (worker process, exact path only): parts wholly in front of
  the plane are left out, parts wholly behind it are drawn whole, parts
  that cross it are intersected with the half space behind the plane
  (`common` with a half-space solid). What remains goes through the exact
  hidden-line removal. The faces of the cut lying in the plane become
  closed outlines per part. Parts listed as not cut are drawn whole. A
  part whose cut fails or gives an invalid solid is drawn uncut; the view
  shows a warning naming it and `kdraft check` reports
  `section-cut-failed`. The result is cached on disk with the plane, the
  parts and the excluded parts in the key.
- Drawing (ISO 128): cut faces get a wide outline and thin hatching;
  neighbouring parts alternate 45 and 135 degrees and three spacings
  (from the part index, so the same part always looks the same); the
  spacing (default 2.5 mm on paper) is a view option. The shaded styles
  also fill the cut faces with the part's colour, over a picture of the
  kept side. The parent shows the cutting line: a thin long-dash dotted
  line, wide at both ends, arrows in the viewing direction and the letter
  at both ends. Screen, PDF, SVG and PNG draw the same display list.
- Colour of the mark: black by default, as ISO 128-44 draws it in the
  drawing's ink, and a colour is a highlight rather than the normal case.
  `document.set_section_color` sets one for the whole document and
  `view.set_section --color` for one section, which wins; `null` on
  either goes back. **The colour covers the whole mark** -- line, wide
  ends, arrows and letters -- because a black arrow or letter beside a
  coloured line reads as a fault, not as a choice. It touches nothing
  else: the parent's own lines stay in its own ink, and a layer palette
  does not come into it, since a palette colours board layers and a
  model view has none; neither overrides the other.
- Commands: `view.add_section` (parent, from, to, letter, flip, at) and
  `view.set_section` (cutting line, offset, flip, letter, parts not cut,
  hatch spacing, colour); see `kdraft cmd list`. Removing the parent removes its
  sections; duplicating a view does not copy its sections. A section
  whose parent is missing (hand-edited file) is reported by `kdraft
  check` (`section-parent`).
- In the file: the section view is a model view with orientation
  `section` and `(section (parent "id") (from x y) (to x y) (letter "A")
  (flip yes) (offset d) (exclude "path" ...) (hatch 2.5) (color
  "#C62828"))`, and the document's default is `(styles ... (section_color
  "#2E7D32"))`, written only when it is not black; files without sections
  or colours read as before.

Measured (one section through the middle of the model along x, kernel in
process, optimised test build, one machine; the editor and exports run it
in the worker process with a limit of 600 s):

| Model | Parts | Edges | Section |
|---|---|---|---|
| plate.step (fixture) | 1 | 14 | 0.31 s |
| assembly.step (fixture) | 3 | 16 | 0.32 s |
| controller-module.step (fixture) | 32 | 637 | 1.2 s (4 parts cut) |
| 11752.stp (public) | 1 | 1741 | 7.6 s |
| ESP32-PoE-ISO_Rev_G1.step (public) | 124 | 18981 | 26 s (11 parts cut) |
| KR600_R2830-4.stp (public) | 1 | 9327 | 63 s |
| RC_Buggy_2_front_suspension.stp (public) | | | not finished after about 45 min, stopped |
| Ventilator.stp (public) | 1 | 790 | 5.8 s |
| as1-oc-214.stp (public) | 18 | 354 | 1.6 s (2 parts cut) |

No cut failed on these models. Section views always take the exact path:
there is no mesh-based cut. When the worker's time limit runs out the
view says "section views need the exact path; this model is too large".

### Where the time of a cut goes

Measured with `KDRAFT_SECTION_PROFILE=1` (set the variable and the
kernel prints the phases; `cargo test -p kdraft-step --features kernel
--test kernel profile_a_section -- --ignored --nocapture` makes grids of
16, 48 and 144 parts and cuts them). One machine, the kernel in process,
optimised test build:

| Phase | 16 parts | 48 | 144 | controller-module (32 parts, 637 edges) |
|---|---|---|---|---|
| Kernel module ready (deserialize the compiled wasm) | 237 ms | 243 ms | 252 ms | 258 ms |
| Model read into the kernel (STEP parse and walk) | 29 ms | 51 ms | 113 ms | 591 ms |
| Cut and draw | 17 ms | 51 ms | 151 ms | 279 ms |
| **Whole section call** | **289 ms** | **352 ms** | **524 ms** | **1.14 s** |

Inside "cut and draw", on every one of those models:

| | side test | half space | boolean | validity | cut faces | hidden lines |
|---|---|---|---|---|---|---|
| share | 1.4 % | 0.3 % | 34 % | 0.1 % | 0.2 % | **64 %** |

So the arithmetic of the cut is not where the time goes: **the fixed
cost of starting is**, 74 % of a cut of the demo model, and within the
cut itself the exact hidden-line pass is twice the booleans. Skipping
the parts that do not straddle the plane (which the cut already does)
has taken what there was to take from the booleans.

What follows from it:

- The result is cached on disk and in memory with the plane, the parts
  and the excluded parts in the key -- **not** the view's place on the
  sheet, its scale or its colours -- so moving or restyling a section
  view costs nothing. Only a changed plane, a changed set of parts or a
  changed model asks for a new cut.
- A cut is never asked for while the cutting line is being dragged: the
  plane would change every frame and each cut would be stale before it
  finished. The picture that is there stays, and one cut is made when
  the gesture ends.
- A cut whose plane has moved is cancelled while it runs
  (`Worker::supersede`). Only then: a picture that is already on its way
  is never asked for twice, and no other picture is cancelled by a newer
  request. Cancelling on every request left any page that takes longer
  than one frame to draw empty for ever.
- **The leaf shapes are cached as BRep** beside the model
  (`<key>.leaves`, written by the import, and by the first cut when an
  older cache has none). A cut then reads the shapes back instead of
  parsing the STEP text: 12 ms instead of 591 ms for the demo model, and
  the whole cut 560 ms instead of 1.14 s. The file holds the model key
  and each leaf's BRep in part order; a file that does not match the key
  or is damaged is ignored and the STEP text read as before.

| Model | Section before | Section now |
|---|---|---|
| plate.step | 274 ms | 271 ms |
| assembly.step | 276 ms | 263 ms |
| controller-module.step (32 parts, 637 edges) | **1.14 s** | **560 ms** |

- Still to take: the STEP text is parsed twice per import
  (`import_step` and `xcaf_import_step`, 169 ms and 185 ms of the demo
  model's 591 ms), which now costs only the first import. The 250 ms of
  module deserialising is paid once per worker process and is most of
  what is left of a cut of a small model; a worker that stayed alive
  between cuts would pay it once in all. Of the cut itself, the exact
  hidden-line pass is the two thirds, and a coarser deflection for a
  preview is the obvious lever if it ever needs one.

## Documents

- Model sources: `(source (model (id "m1") (file "case.step") (hash
  "...")))`, next to the board source or alone (a document of models
  only has no `(board ...)`).
- `kdraft doc new part.step` and opening a STEP file in the editor
  create a drawing set on one page: front, top and right views as a
  projection group (top and right follow the front view's position along
  one axis and its scale through placement links), an isometric view,
  overall dimensions and the projection symbol. First-angle projection by
  default (top view below the front view, right view on its left);
  `(styles (projection third))` gives third angle.
- In a board document, Insert > Model view... (or `model.add` and
  `item.add_model_view`) adds a model and a view of it.
- Dimension tools snap in model views to projected vertices and edge
  ends, and for circles seen along their axis to the centre (radius and
  diameter dimensions) and the quadrant points. They measure in the
  drawing plane: true lengths for features parallel to the view.

## Demo model

`fixtures/step/controller-module.step` is kdraft's own model for the
README animation (`scripts/readme-gifs/record.py step-views`): a small
controller board as 23 named, coloured components (32 parts) made of boxes, cylinders, a
sphere and tori with the kernel (the ignored test `write_demo_model` in
`crates/kdraft-step/tests/kernel.rs` writes it). Its four views take the
exact hidden-line path.

## Limits

- Dimensions in model views are bound to drawing-plane points, not to
  model features: after the orientation changes they keep their old
  points.
- Not built yet: callouts that point at assembly nodes and a parts list
  from the assembly tree.
- Edges that are neither lines nor circles (ellipses, B-splines) are
  polylines.
- Rotated shaded views: the picture is not rotated.
- Section views: full sections only (no half sections, local break-outs,
  offset or aligned cutting lines yet); no mesh-based cut for models too
  large for the exact path; the section is oriented as a projection of
  the parent, so a section of a top view of a flat board shows the board
  standing on edge, turned as the projection turns it (no "upright"
  option yet); dimensions in a section view are not tied to the cut.

## Requirements

Building with the feature compiles wasmtime (Cranelift), which needs a C
compiler for a few files of wasmtime's on every platform (MSVC on
Windows, as for any Rust program there; cc/gcc/clang on Linux; Xcode's
command line tools on macOS). Nothing else is needed at run time: the
WebAssembly is inside the program. Without the feature
(`--no-default-features`, plus `--features glow` for the editor), opening
a STEP file says that this build has no STEP support.

## Licences

OpenCascade Technology is under LGPL-2.1-only with the OCCT exception
1.0; the occt-wasm wrapper is MIT OR Apache-2.0; RapidJSON (inside the
WebAssembly) is MIT. The WebAssembly kdraft uses was built from
occt-wasm release tag `crate-v8.2.1`, OCCT commit
`a9620f61e167ebaef90a15d61d25ebe00a6a8720` (github.com/andymai/OCCT);
the crate's `SOURCE.txt`, shipped with kdraft as
`assets/licenses/occt-wasm-SOURCE.txt` (also among the installers' resources), says how to rebuild it, which is how
the LGPL component can be replaced. See NOTICE.
