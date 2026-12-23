# kdraft

Fabrication and assembly drawings for KiCad boards: a native desktop editor
and a command-line tool, written in Rust. kdraft reads a `.kicad_pcb`, lays
out a drawing set (fabrication view, assembly views, drill drawing, drill
table, layer stack, bill of materials, notes, dimensions, callouts) on
KiCad drawing sheets and exports it as PDF, SVG or PNG. The model is
Altium Draftsman; the target is KiCad 9 and 10.

> **Written entirely by AI agents.** Every line of code, every test and
> all documentation in this repository, this file included, was written by
> AI coding agents (Anthropic's Claude). No code was written by hand. A
> person specified the tool, made the decisions, ran it on real boards and
> reported what was wrong. See [How it was written](#how-it-was-written).

![Opening a board file creates the drawing set: fabrication, assembly top and bottom, drill drawing with tables, bill of materials](docs/img/drawing-set.gif)

## A short tour

Callouts and dimensions snap to pads, holes and outline points and stay
attached to the board:

![A view's name is dragged below the view, switched off and put back; three numbered callouts and a dimension are placed; the view is moved and they follow](docs/img/annotate.gif)

The bill of materials is yours to shape. Every part field a board
carries can fill a built-in column or become a column of its own under
a heading you choose, and the lines regroup with it:

![A BOM table built from the PCB has gaps in its VALUE column; the Value from dropdown is set to MPN and the column fills, with parts that differ in it on lines of their own; the Part Number field is added as a column and its heading renamed to PART NO](docs/img/bom-fields.gif)

A table can show part of the BOM, so two tables can carve the board
between them; the setup is saved as a template and applied to the next
table:

![One BOM table is filtered to SMD parts and the grouping gains the mount type, marked as the filter's doing; the setup is saved as a template named SMD; a second table takes the template and is switched to through-hole parts; both tables are shown, item numbers 1, 4, 5, 6, 7, 8 in the first and 2, 3 in the second](docs/img/bom-tables.gif)

Align, distribute, reorder pages:

![Three items are selected, aligned and distributed; a page is dragged to a new place](docs/img/arrange.gif)

Layer colours and themes:

![The assembly view switches from black to kdraft's layer colours and KiCad's default theme; the editor switches to its dark theme](docs/img/colours.gif)

Net groups, for example to show voltage groups: highlight them, overlay
them on the layer colour, and fill a group by clicking copper:

![Three net groups are highlighted, then overlaid on the layer colour; nets are added to a group by clicking copper; the bottom layer page shows the same groups](docs/img/net-groups.gif)

STEP models as line drawings with the hidden lines removed, from the
standard directions or turned and tilted freely, with hidden lines dashed
or shaded:

![A STEP file opens as front, top, right and isometric views; the isometric view becomes a dimetric and then a free view that is turned through a full circle and tilted; hidden lines are shown dashed, then the view is shaded](docs/img/step-views.gif)

Board layers side by side on one page, each view on its own (Insert >
Place layer views…), as an alternative to one page per layer:

![A page is added and Insert > Place layer views is chosen; the window lists the copper layers; eight layer views appear in a grid at one scale; a colour palette gives each layer its colour; one view is dragged to another place and zoomed to, its label reads LAYER B.Cu SCALE 2:1](docs/img/layer-views.gif)

Section views cut the model at a plane to show what other parts hide:
hatched cut faces, a plane that can be moved through the model, parts
left uncut:

![A cutting line is drawn across the front view of a STEP model and the section is placed below the top view; the plane offset is dragged and the cut moves down through the parts; two capacitors are set as not cut; the section is shaded](docs/img/section-views.gif)

The board in the two BOM animations is kdraft's own test board
(`fixtures/kicad9-bom.kicad_pcb`), whose eight BOM lines fit on screen
and whose parts carry the fields the feature is about. The board in the
other animations is the
[RoyalBlue54L Feather](https://www.crowdsupply.com/lords-boards/royalblue54l-feather)
by Lord's Boards, one of KiCad's demo projects (see [Credits](#credits));
the STEP model is kdraft's own (`fixtures/step/controller-module.step`,
simple solids made with the kernel).
They were recorded with the editor's headless mode on a machine without
KiCad, so the views are kdraft's own preview drawn from the board file;
with `kicad-cli` installed the views are KiCad's plots.
`scripts/readme-gifs/record.py` records them again.

An exported page (test board `fixtures/kicad10-minimal.kicad_pcb`, also
drawn without KiCad):

![Exported drill drawing with drill table and layer stack](docs/img/drill-page.png)

## Status

Version 0.1.1, early. It is used on one real four-layer board (350
footprints) with KiCad 10.0.8 on Windows; expect rough edges.

| | |
| --- | --- |
| Run by a person | Windows with KiCad 10.0.8: the editor, plotted views (they match the board to 0.0000 mm at the pads), schematic BOM, 3D renders |
| Builds and passes its tests, editor window not tried | Linux |
| Not tried | macOS; KiCad 9.0.x (`kicad-cli`); board files written by KiCad 9 are parsed and tested |
| STEP models | Read and drawn here (CLI, exports, headless editor) from six public models and two of kdraft's own; not yet opened by a person |
| Pictures | PNG, JPEG, GIF, WebP and SVG placed, dropped and pasted in the headless editor and exported here (tests, PNG/PDF/SVG exports looked at); clipboard paste never tried with a real clipboard; not yet used by a person |
| STEP section views | Full sections drawn and checked here (tests on kdraft's own fixtures, CLI exports, headless editor, timings on public models); not yet used by a person |
| ODB++ jobs | Read and drawn here from two public samples (Valor/PADS, Xpedition rigid-flex) and one KiCad export, compared with the KiCad board; not yet opened by a person in the editor |
| Units | millimetres only |

Not done yet: angular dimensions, ellipses, dragging table column widths,
a layer legend item, detail views, half sections and local break-outs,
DXF export, a KiCad IPC plugin (cross-probing), a size limit for the cache, UI languages other
than English. `docs/STATUS.md` lists what works and what has been checked
by a person; `docs/PLAN.md` holds the architecture and the roadmap.

## What it does

- **Pages and sheets.** Any number of pages, each on KiCad's default
  drawing sheet, the project's sheet, a sheet carried inside the board
  file (KiCad 9 and newer embed `.kicad_wks` files in a `.kicad_pcb`;
  a board handed over alone brings its sheet with it) or your own
  `.kicad_wks` (`docs/EMBEDDED.md`). Pages are reordered by dragging;
  items align, distribute and snap (0.5 mm grid, anchors of other items).
- **Views of the board.** Every view draws its name and scale under it
  ("ASSEMBLY TOP   SCALE 2:1"); the name can be dragged somewhere else or
  switched off per view. Fabrication, assembly top and bottom (reference
  designators placed without overlaps), drill drawing with one symbol per
  tool, single-layer views, and 3D views rendered by KiCad. With
  `kicad-cli` installed, views are KiCad's own plots; without it, kdraft
  draws a preview from the board file.
- **Tables.** Drill table (grouped like KiCad's drill files), layer stack,
  bill of materials from the schematic (`kicad-cli sch export bom`) or,
  without a schematic, from the board.
- **The BOM is yours to shape.** Every part field a board carries (a
  KiCad footprint's properties, an ODB++ job's PRP records) can fill the
  VALUE or FOOTPRINT column, become a column of its own under a heading
  you choose, or group the lines; a table can show a part of the BOM
  (`mount=smd`, `dnp=no`), so SMD and through-hole parts can sit in two
  tables on one page with one item number per part across both; and a
  whole setup can be saved as a named template and used in the next
  document. See `docs/BOM.md`.
- **Annotations.** Linear, ordinate, radius and diameter dimensions with
  tolerances, attached to board features, so they follow the view when it
  moves or the board changes;
  numbered notes; callouts (free numbers, note, BOM item, designator);
  lines, polylines, rectangles and multi-line text; colours and line
  styles for all of them.
- **Pictures.** PNG, JPEG, GIF and WebP pictures and SVG drawings on any
  page (a logo, a photo of the assembly, a screenshot): Insert > Image…,
  dropped from the file manager, or pasted from the clipboard (saved as
  a PNG next to the document). Linked, not embedded; a JPEG goes into
  the PDF as it is, SVG stays vector in PDF and SVG output (gradients,
  clip paths and the like as 300 dpi pictures, with a warning). See
  `docs/PICTURES.md`.
- **Layer colours.** Per view or per document: black, greyscale, KiCad's
  built-in themes (also adapted for white paper) or a colour theme
  imported from KiCad.
- **Net groups.** Named groups of nets (for example 230 V AC, 24 V,
  SELV), by name pattern or KiCad net class, or picked by clicking copper.
  Layer views colour them: over the layer's own colour, with the rest in
  grey, or all groups at once, with a net legend on the page; vector
  output in PDF and SVG.
- **STEP models.** Views of `.step`/`.stp` parts and assemblies:
  standard, isometric, dimetric and free orientations; visible lines,
  hidden lines dashed, shaded; parts of an assembly shown or hidden. A
  STEP file alone becomes a drawing set (front, top and right views as a
  projection group, isometric view, overall dimensions); model views can
  also sit next to board views. OpenCascade (compiled to WebAssembly)
  reads the files; hidden lines come from OpenCascade's exact removal or,
  for large models, kdraft's own mesh-based removal. Section views cut
  the model at a plane to show parts hidden behind bigger ones: hatched
  cut faces, a different hatch per part, parts left uncut on request, and
  the cutting line with arrows and letters in the parent view (drawn in
  the editor with the section tool, or `view.add_section`). See
  `docs/STEP.md`.
- **ODB++ jobs.** Instead of a `.kicad_pcb`, a drawing set can be made
  from an ODB++ job (folder, `.tgz`, `.tar`, `.zip`; File > Open,
  File > Open ODB++ job folder): outline, holes and drill table,
  components and BOM (also the job's own BOM files), layer stack, every
  layer's artwork with polarity, and net groups by the job's nets. A
  job with several possible board steps asks which one to draw. A step
  profile that cannot be the board, as some Altium jobs write, is
  noticed and the outline looked for on a rout or mechanical layer
  instead, said in the warnings, in `kdraft inspect` and in the editor;
  the layer can also be chosen by hand.
- **Placement links.** A view can follow another view's position, scale,
  rotation and colours across pages. "Layer pages" creates one page per
  copper layer, all at the same place; Insert > Place layer views… puts
  the layers side by side on one page instead, not linked.
- **Checks.** `kdraft check` and the editor report broken anchors, a
  board that changed since the drawing was made, overflowing tables,
  overlaps and designators that could not be placed.
- **One command table.** The editor's menus, the command palette (Ctrl+K)
  and `kdraft cmd run` use the same 100 or so commands, all undoable, so
  everything the editor does can be scripted.

kdraft never writes into your KiCad project: `kicad-cli` runs on a private
copy of the project files in a cache folder.

## Install

Installers are built by GitHub Actions and published on the
[Releases page](https://github.com/mgandler/kdraft/releases): numbered
releases for version tags, and a pre-release **Development build** that
is replaced with every push to `main`.

| System | Installer | Portable |
| --- | --- | --- |
| Windows 10/11, x64 | `kdraft-<version>-windows-x86_64-setup.exe`: installs for the current user, no administrator rights; `.kdraft` files open in the editor | `...-windows-x86_64.zip` |
| Linux, x86_64 | `...-linux-x86_64.deb` (puts `kdraft-gui` and `kdraft` into `/usr/bin`, with a menu entry) or `.AppImage` | `...-linux-x86_64.tar.gz` |
| macOS 11 or newer | `...-macos-arm64.dmg` (Apple Silicon) or `...-macos-x86_64.dmg` (Intel): drag kdraft into Applications | `...-macos-*.tar.gz` |

Each contains the editor (`kdraft-gui`) and the command-line tool
(`kdraft`); `SHA256SUMS.txt` holds the checksums. KiCad is not included,
see Requirements.

**Which build is this?** Help > About in the editor, or `kdraft
--version`. A release says its version (`0.2.0`); a development build
says the version, the commit it was built from and the day
(`0.1.1 dev 1a2b3c4 (2026-12-17)`), so a downloaded build can be traced
to a commit; a build made from the source says
`0.1.1 (built from source)`. Drawings carry the plain version and never
the commit.

The installers are not code-signed. Windows SmartScreen shows "Windows
protected your PC": choose More info, then Run anyway. macOS refuses the
first start: open System Settings > Privacy & Security and choose Open
Anyway, or run `xattr -dr com.apple.quarantine /Applications/kdraft.app`.
The macOS and Linux packages are built and smoke-tested by the pipeline
but have not been used by a person; opening a `.kdraft` file by
double-click is not wired up on macOS.

## Requirements

To build:

- **Rust** 1.95 or newer (occt-wasm needs it; 1.92 builds without the `step` feature), stable toolchain, from <https://rustup.rs>
  (developed with 1.97). On Windows this is the MSVC toolchain; rustup
  asks for the Visual Studio C++ Build Tools if they are missing.
- **Git**.
- A **C compiler**: wasmtime, which runs the STEP kernel, compiles a few
  C files. On Windows the Visual Studio C++ Build Tools that Rust needs
  anyway; on Linux gcc or clang; on macOS the Xcode command line tools.
  Building without STEP support (`--no-default-features`, plus `--features
  glow` for the editor) needs none.
- A few GB of free disk space for the build folder. No other libraries
  or SDKs: all dependencies are Rust crates that Cargo downloads.

To run:

- **Windows 10 or 11** (the target platform), with a graphics driver that
  provides OpenGL 2 or newer. For remote desktops and virtual machines
  without OpenGL there is a DirectX 12 / Vulkan build, see below.
- **KiCad 9 or 10**, optional but recommended. `kicad-cli` from the KiCad
  installation is needed for plot-exact views, the schematic BOM and 3D
  views. It is found on `PATH` or in `C:\Program Files\KiCad\<version>\bin`;
  another location can be set under File > Settings.

## Build

```
git clone https://github.com/mgandler/kdraft.git
cd kdraft
cargo build --release -p kdraft-ui -p kdraft-cli
```

This produces `target\release\kdraft-gui.exe` (the editor) and
`target\release\kdraft.exe` (the command-line tool). The first build
downloads and compiles a few hundred crates and takes several minutes.

Editor for machines without OpenGL (DirectX 12 / Vulkan through wgpu):

```
cargo build --release -p kdraft-ui --no-default-features --features wgpu
```

## Run

The editor, empty, with a board or with a drawing:

```
cargo run --release -p kdraft-ui --bin kdraft-gui
cargo run --release -p kdraft-ui --bin kdraft-gui -- path\to\board.kicad_pcb
cargo run --release -p kdraft-ui --bin kdraft-gui -- path\to\drawing.kdraft
```

Opening a `.kicad_pcb` creates a new drawing set; Save writes it next to
the board as `<board>.kdraft`. Layout, tools and shortcuts are described
in `docs/GUI.md`.

The same from the command line, with the test board in this repository:

```
cargo run --release -p kdraft-cli -- doc new fixtures/kicad10-minimal.kicad_pcb -o demo.kdraft
cargo run --release -p kdraft-cli -- check demo.kdraft
cargo run --release -p kdraft-cli -- export demo.kdraft -o demo.pdf
```

## Command line

```
kdraft inspect <board> [--json] [--step S] [--nets]
kdraft drill-table <board> [--json] [--step S]
kdraft diff <old> <new> [--json] [--step S]            # exit 1 if changed
kdraft sexpr-check <file>                              # byte-exact round trip
kdraft doc new <board> -o out.kdraft [--force] [--step S]
kdraft doc validate <file.kdraft>
kdraft export <file.kdraft> -o out.pdf [--format pdf|svg|png] [--dpi N]
              [--kicad-cli PATH | --no-kicad-cli] [--sheet-from-kicad-cli]
kdraft check <file.kdraft> [--json]                    # exit 0 clean, 1 warnings, 2 errors
kdraft cmd list [--json]                               # the commands the editor uses
kdraft cmd run <file.kdraft> --do NAME [--args JSON] [--do ...] [-o out.kdraft]
kdraft settings path|show|reset
kdraft settings set <kicad_cli|define_vars|cache_dir|documents.KEY> <value>
kdraft settings palettes list
kdraft settings palettes import-kicad <theme.json> [--name N] [--no-adapt]
kdraft kicad list                                      # installs found, the one in use
```

`<board>` is a `.kicad_pcb` or an ODB++ job: a folder, `.tgz`, `.tar` or
`.zip` (`--step` picks the step when the job has no obvious board step).
Documents made from a job are drawn from the job itself; kicad-cli plots,
3D views and the schematic BOM need a KiCad board and are not offered for
jobs. See `docs/ODB.md`.

Settings are shared by the editor and the command line and stored in
`%APPDATA%\kdraft\settings.json`; `--settings FILE` or `KDRAFT_SETTINGS`
select another file. `kicad-cli` is taken from `--kicad-cli`, else
`KDRAFT_KICAD_CLI`, else the setting, else the newest installation found.

Example: move page 1 to the end and left-align two items.

```
kdraft cmd run d.kdraft --do page.move --args "{\"from\": 0, \"to\": 2}" --do select.set --args "{\"ids\": [\"<id1>\", \"<id2>\"]}" --do layout.align --args "{\"mode\": \"left\"}"
```

## Development

```
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

GitHub Actions runs these on every push to `main` and on pull requests
(`.github/workflows/ci.yml`: Linux and Windows, macOS as information).
`.github/workflows/release.yml` builds the installers with
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager) from
`Packager.toml` and publishes them: every push to `main` replaces the
pre-release "Development build" (tag `dev`); a tag `vX.Y.Z` that matches
the version in `Cargo.toml` (and in `Packager.toml`) creates the release
for that version; "Run workflow" on the Actions page only builds the
files as artifacts. The text of a numbered release is the section of that
version in [CHANGELOG.md](CHANGELOG.md).

Locally, for the system you are on:

```
cargo install cargo-packager --locked
cargo build --release -p kdraft-ui -p kdraft-cli
cargo packager --release
```

The application icon is drawn by `scripts/make-icons.py`.

- `scripts/fetch-fixtures.sh` (bash or Git Bash) downloads KiCad's demo
  boards into `fixtures-ext/`; tests that use them skip themselves when
  the folder is absent.
- Tests that need a real `kicad-cli` are `#[ignore]`d and read
  `KDRAFT_KICAD_CLI`.
- Golden images of the renderer are regenerated with
  `KDRAFT_UPDATE_GOLDEN=1 cargo test -p kdraft-render`.
- `kdraft-gui --screenshot out.png [--script steps.json] file` renders
  the editor without a window. The animations above are made this way by
  `scripts/readme-gifs/record.py` (Python 3 with Pillow, ffmpeg);
  `scripts/readme-gifs/capture.cmd` captures the frames on Windows
  without Python.

| Crate | Purpose |
| --- | --- |
| `kdraft-sexpr` | Lossless S-expression reader and writer for KiCad files |
| `kdraft-board` | Board model: outline, footprints, holes, drill table, stackup, BOM |
| `kdraft-odb` | Reading ODB++ jobs (folders, `.tgz`, `.tar`, `.zip`; `.Z` members) |
| `kdraft-source` | Finding and running `kicad-cli`, cache, settings, KiCad colour themes |
| `kdraft-plot` | Reading KiCad's SVG plots and fitting them to board coordinates |
| `kdraft-sheet` | Drawing sheets (`.kicad_wks`) and project settings (`.kicad_pro`) |
| `kdraft-doc` | The `.kdraft` document: pages, views, tables, annotations, styles, links |
| `kdraft-layout` | Designator placement, dimension geometry, text layout |
| `kdraft-render` | Display list and output: PDF, SVG, PNG |
| `kdraft-engine` | Session, commands with undo, snapping, checks |
| `kdraft-ui` | The editor `kdraft-gui` (egui) |
| `kdraft-cli` | The command-line tool `kdraft` |
| `kdraft-version` | What this build calls itself (About, `--version`) |

## Licence

kdraft is free software under the **GNU General Public License, version 3
or later** (`LICENSE`). Copyright (C) the kdraft authors.

## Credits

### Code and data taken from other projects

These are part of this repository. `NOTICE` and the `NOTICE` files under
`assets/` carry the full notices and licence texts.

| From | What | Where in kdraft | Licence |
| --- | --- | --- | --- |
| [KiCad](https://www.kicad.org) ([source](https://gitlab.com/kicad/code/kicad), tags 9.0.9 and 10.0.8) | The default drawing sheet, copied verbatim from `common/drawing_sheet/drawing_sheet_default_description.cpp` | `assets/sheets/default.kicad_wks` | GPL-2.0-or-later |
| KiCad (tag 10.0.8) | Board layer colours of the built-in themes "KiCad Default" and "KiCad Classic", from `common/settings/builtin_color_themes.h` and `common/gal/color4d.cpp`; the colour theme file format follows `common/settings/color_settings.cpp` | `crates/kdraft-doc/src/palette.rs`, `crates/kdraft-source/src/kicad_theme.rs` | GPL-3.0-or-later |
| [FigCraft](https://github.com/storytold/figcraft) (commit c01d391) | Structure of the UI theme tokens, the pixel-hinting icon painter helper, and the widget set and its interaction model (number fields with scrub and nudge, segmented control, section headers, drag ghost, inline rename). Colours, icons and the rest of the code are kdraft's own. | `crates/kdraft-ui/src/theme.rs`, `icons.rs`, `widgets.rs` | MIT OR Apache-2.0, used under MIT |
| [IBM Plex Sans](https://github.com/IBM/plex) 3.006 | Regular and Bold font files, embedded in the program and in exported PDFs | `assets/fonts/` | SIL Open Font License 1.1 |

Recorded output of KiCad used by the tests: the `kicad-cli` 10.0.8 help
texts in `fixtures/kicad-cli/` and the SVG plots in
`fixtures/kicad-cli-svg/`, which `kicad-cli` produced from kdraft's own
test board. KiCad's demo boards are downloaded by
`scripts/fetch-fixtures.sh` and are not part of this repository.

The animations in this file show drawings of the **RoyalBlue54L Feather**
by Lord's Boards, licensed under the CERN Open Hardware Licence
Version 2 - Permissive (CERN-OHL-P v2). The design files are in KiCad's
source tree under `demos/royalblue54L_feather` (tag 10.0.8) and are not
part of this repository.

### Libraries

Linked as Cargo dependencies, not copied. The direct ones:

| Library | Used for | Licence |
| --- | --- | --- |
| [egui, eframe](https://github.com/emilk/egui) 0.37, with winit and glow (optionally wgpu) | The editor's user interface and window | MIT OR Apache-2.0 (winit: Apache-2.0; glow: MIT OR Apache-2.0 OR Zlib) |
| [krilla](https://github.com/LaurenzV/krilla) 0.8 | Writing PDF | MIT OR Apache-2.0 |
| [tiny-skia](https://github.com/linebender/tiny-skia) 0.12 | PNG output and the editor's page pictures | BSD-3-Clause |
| [ttf-parser](https://github.com/harfbuzz/ttf-parser) 0.25 | Font metrics and outlines | MIT OR Apache-2.0 |
| [usvg, resvg](https://github.com/linebender/resvg) 0.50, with fontdb | Reading SVG pictures (text as outlines with the system's fonts); rasterising the SVG parts that cannot stay vectors | Apache-2.0 OR MIT (fontdb: MIT) |
| [png](https://github.com/image-rs/image-png) 0.18, [zune-jpeg](https://github.com/etemesi254/zune-image) 0.5, [gif](https://github.com/image-rs/image-gif) 0.14, [image-webp](https://github.com/image-rs/image-webp) 0.2 | Decoding pictures for the screen and PNG output (also used by krilla) | MIT OR Apache-2.0 (zune-jpeg also Zlib) |
| [arboard](https://github.com/1Password/arboard) 3 and smithay-clipboard (through eframe's clipboard feature) | Clipboard: pasting pictures and text | MIT OR Apache-2.0 (smithay-clipboard: MIT) |
| [roxmltree](https://github.com/RazrFalcon/roxmltree) 0.21 | Reading KiCad's SVG plots | MIT OR Apache-2.0 |
| [ruzstd](https://github.com/KillingSpark/zstd-rs) 0.9 | Reading files embedded in a `.kicad_pcb` (zstd, decoding only) | MIT |
| [rfd](https://github.com/PolyMeilex/rfd) 0.18 | Native file dialogs | MIT |
| [clap](https://github.com/clap-rs/clap) 4 | Command-line parsing | MIT OR Apache-2.0 |
| [serde, serde_json](https://github.com/serde-rs/serde) 1 | Settings, command arguments | MIT OR Apache-2.0 |
| [blake3](https://github.com/BLAKE3-team/BLAKE3) 1 | Cache keys, board fingerprints | CC0-1.0 OR Apache-2.0 |
| [flate2](https://github.com/rust-lang/flate2-rs) 1 (Rust backend, miniz_oxide) | Reading `.tgz`, `.zip` and `.gz` ODB++ jobs | MIT OR Apache-2.0 |
| [occt-wasm](https://github.com/andymai/occt-wasm) 8.2.1 | STEP import, tessellation, exact hidden lines: Open CASCADE Technology compiled to WebAssembly (OCCT commit a9620f6, see NOTICE and `assets/licenses/`) | wrapper MIT OR Apache-2.0; OCCT LGPL-2.1-only WITH OCCT-exception-1.0; RapidJSON MIT |
| [wasmtime](https://github.com/bytecodealliance/wasmtime) 48 (Cranelift) | Runs the OpenCascade WebAssembly | Apache-2.0 WITH LLVM-exception |
| [brotli](https://github.com/dropbox/rust-brotli) 9 | Unpacks the embedded WebAssembly (through occt-wasm) | BSD-3-Clause AND MIT |
| [i_overlay](https://github.com/iShape-Rust/iOverlay) 9 | Polygon booleans and outline offsets for ODB++ symbols, negative features and layers | MIT OR Apache-2.0 |
| [uuid](https://github.com/uuid-rs/uuid), [thiserror](https://github.com/dtolnay/thiserror), [anyhow](https://github.com/dtolnay/anyhow) | Identifiers, error types | MIT OR Apache-2.0 |
| [proptest](https://github.com/proptest-rs/proptest), [tempfile](https://github.com/Stebalien/tempfile), egui_kittest | Tests only | MIT OR Apache-2.0 |

`Cargo.lock` pins the complete dependency tree; `cargo tree` prints it.
The installers are made with cargo-packager (MIT OR Apache-2.0), on
Windows with NSIS (zlib/libpng licence); neither becomes part of kdraft.

### Ideas, no code

- **Altium Draftsman**: the kind of document, its views, tables and
  annotations.
- [PdfCraft](https://github.com/storytold/pdfcraft): one engine behind
  editor and command line, a command table that describes its own
  arguments, a pages panel with undoable page moves.
- [CADCraft](https://github.com/storytold/cadcraft): dimensions that stay
  attached to geometry, object snaps.
- FigCraft: the look and feel of the editor, beyond the adapted files
  listed above.

### How it was written

This project was written completely by AI agents: Anthropic's Claude in
Claude Code, with Claude Opus 5.5 as the implementing agent and Claude
Fable 5.2 planning, reviewing and making small fixes. That covers the
architecture plan, all source code, the tests and the documentation.

The repository starts with a single commit: the 61 commits of the
development before publication were squashed into it. Commit hashes
mentioned in `docs/` refer to that earlier history.

The human part: the idea and the requirements, the decisions (licence,
platform, units, where the BOM comes from), building and running it on
Windows with KiCad 10.0.8 on a real board, and bug reports and feature
requests from that use. What a person has and has not checked is recorded
in `docs/STATUS.md`. Read the code and the output with that in mind.

## Disclaimer

kdraft is an independent project. It is not affiliated with or endorsed
by the KiCad project or Altium. KiCad, Altium and Draftsman are
trademarks of their respective owners.
There is no warranty; check every drawing before it goes to a
manufacturer.
