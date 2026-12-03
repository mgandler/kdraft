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
dimetric 1 : 1/2 : 1, free turn and tilt), style (visible lines, visible
and hidden lines dashed, shaded picture, shaded with edges), the hidden
line method (automatic, mesh, exact), the assembly nodes shown (paths;
none listed means all) and the line widths. The model axes are x right, y
back, z up; the front view looks along +y.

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
