# Pictures in kdraft

A picture is a free graphic on a page that shows a picture file: a logo,
a photo of the assembled board, a screenshot, a diagram made elsewhere.
How to place, paste and resize them in the editor: `docs/GUI.md`,
section Pictures. Code: `crates/kdraft-render/src/picture.rs` (reading,
drawing), `crates/kdraft-engine/src/commands_image.rs` (commands, paths,
pasted pictures), `crates/kdraft-ui/src/ui_image.rs` (editor).

## Linked, not embedded

The document stores the file's path, relative to the document's folder
with `/` separators (`art/logo.svg`, `../shared/photo.jpg`), or absolute
when there is no relative way (another drive, a document never saved).
The file is not copied into the `.kdraft` file: keep the pictures with
the document when moving it. Save as to another folder rewrites the
links so they still point at the same files; it does not copy them.

In the file:

```
(graphic (id "...") (image "art/logo.png" (at 20 30) (size 40 20)))
(graphic (id "...") (image "art/photo.jpg" (at 80 30) (size 60 45) (aspect free)))
```

`at` is the top-left corner and `size` the size on the sheet (mm).
`(aspect free)` is written only when the aspect ratio is not locked;
files without it (all files written before) read as locked.

A missing or unreadable file never stops a drawing: the picture draws as
a red frame with a cross and the file name, the export prints a warning,
and `kdraft check` reports `image-file` (an error). A file that changes
on disk (size or modification time) is read again: the editor polls the
files once a second; exports read the current file.

## Formats

| Format | Read with | On screen and in PNG | In PDF | In SVG |
| --- | --- | --- | --- | --- |
| PNG (8 and 16 bit, grey, RGB, palette, alpha; reduced to 8 bit for drawing) | png | decoded | the PNG's pixels, lossless (Flate) | the PNG file as is |
| JPEG (RGB baseline tried; progressive, grey and CMYK are decoded by zune-jpeg but not tried) | zune-jpeg | decoded | the JPEG file as is (DCT, not re-encoded) | the JPEG file as is |
| GIF | gif | the first frame | the first frame, lossless | the GIF file as is (a browser may animate it) |
| WebP (lossy and lossless) | image-webp | decoded | the pixels, lossless | the WebP file as is |
| SVG, SVGZ | usvg (+ resvg) | vectors | vectors | vectors |

Not supported: BMP, TIFF, HEIC, AVIF, PDF and EPS as pictures (convert
them to PNG, JPEG or SVG). EXIF orientation is not applied (a photo
rotated only by its EXIF tag shows as stored, in every output alike);
colour profiles are passed to PDF for JPEG by krilla, otherwise
ignored.

Size: the picture's own size is its pixels at the density the file
states (PNG `pHYs`, JPEG JFIF), else 96 pixels per inch; an SVG's
`width`/`height` (or `viewBox`) at 96 user units per inch, so
`width="40mm"` is 40 mm. A new picture gets that size, reduced (aspect
kept) to fit the page's drawing area; several placed together are
reduced as a row.

Large raster files: the file goes into PDF and SVG output unchanged; for
the screen and PNG export it is decoded once and reduced to at most 4096
pixels a side, and the editor draws pictures on its worker threads like
views. Placing a picture reads only its header (a 24 megapixel JPEG is
placed at once; the picture appears when a worker has decoded it). Files
above 256 MB are refused.

## SVG: what stays vector

usvg reads the SVG (CSS, `use`, `symbol`, markers, nested transforms and
units are resolved there). kdraft turns the result into its own drawing
primitives, which every output draws the same way:

- Vectors: paths, shapes and lines with solid fill and stroke colours
  (with fill and stroke opacity), even-odd and non-zero fill, line caps
  and joins, dash patterns, any transform (rotation, skew, non-uniform
  scale), markers, text (converted to outlines with the fonts installed
  on the computer), embedded PNG/JPEG/GIF/WebP pictures (as pictures).
- Drawn as a picture at 300 dpi of the size on paper (at most 4096 pixels
  a side), in its place in the drawing order: elements with gradients,
  patterns, clip paths, masks, filters, group opacity, blend modes, a
  dash offset, and SVG files embedded in the SVG. The view or export
  warns once per picture, naming which of these occurred ("SVG parts
  drawn as pictures at 300 dpi (not vectors): gradients"). Nothing is
  left out silently.
- Text: each font family is looked up among the fonts of the computer
  (fontconfig on Linux, the system font folders on Windows and macOS).
  A family that is not found is replaced by IBM Plex Sans (bundled), and
  the export warns ("SVG font not found: Foo; drawn with IBM Plex
  Sans"). The generic families (`sans-serif`, `serif`, `monospace`, ...)
  are IBM Plex Sans, so the same SVG looks the same on every computer;
  IBM Plex Sans is bundled in regular and bold only, so italic text in
  a generic family is drawn upright. Because system fonts differ, an SVG
  with named fonts can look different on another computer: convert text
  to paths in the drawing program for logos.
- The SVG's outer `width`/`height` box clips the picture, as in a
  browser.
- The miter limit is kdraft's (10) for every line, not the SVG's
  (default 4): sharp miter corners may extend slightly further.

Tried: kdraft's test pictures in `fixtures/images` (made by
`scripts/make-test-images.py`: halves.png, plain.png, photo.jpg,
frame.gif, tile.webp, shapes.svg, gradient.svg, missing-font.svg) and a
hand-written SVG with CSS, rotation, skew, dashes, a marker, `use`, a
clip path, an embedded PNG, group opacity and bold italic text, exported
to PNG, PDF and SVG and compared by eye (PDF rendered with pdftoppm,
SVG with rsvg-convert): identical apart from the italic noted above. No
SVG from Inkscape, Illustrator, Figma or a browser has been tried yet.

## Pasted pictures

Edit > Paste (Ctrl+V) with a bitmap on the clipboard writes it as a PNG
into `<document name>_images/pasted-<16 hex digits of a hash of the
pixels>.png` next to the document, so pasting the same picture twice
makes one file, and links the new picture to it. A document that has
never been saved has no folder for it: kdraft says so and pastes
nothing (save first). The file stays when the paste is undone. Save as
to another folder keeps the links to the old `_images` folder (rewritten
relative to the new place); copy the folder along when moving a
document.

Clipboard access is egui's (arboard): text and bitmaps on Windows,
macOS and Linux (X11, and Wayland compositors with the data-control
protocol). Files copied in a file manager are not offered as files;
text naming picture files (paths or `file://` URIs, one per line) is
placed like a drop. Tried only through the editor's tests here (no real
clipboard on the build machine).

## Commands

`item.add_image` (path or paths, at = centre, width and/or height, page)
and `item.set_image` (path = replace the file, width, height,
keep_aspect, original, at = centre); both undoable, listed by
`kdraft cmd list`. Example:

```
kdraft cmd run d.kdraft --do item.add_image --args '{"path": "art/logo.svg", "at": [380, 270], "width": 30}' -o d.kdraft
```
