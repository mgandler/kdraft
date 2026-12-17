# Files carried inside a board

Since KiCad 9 a `.kicad_pcb` can carry whole files inside it, so that a
board travels with its drawing sheet, its 3D models or its fonts:

```
(embedded_files
  (file
    (name "frame.kicad_wks")
    (type worksheet)
    (data
|KLUv/WB8ADUHAIJPLxlQeQN6spLACuSsAUl08er5c/jqD2LMzDAmQAVqRU7mkRzJFC5OV14NN6h/
...|
    )
    (checksum "30fde3ed3484bcf23a6df56ea4b05aec")
  )
)
```

The payload is the file zstd-compressed and then base64 encoded, the
base64 in 76-column lines between `|` markers. The types are `worksheet`,
`model`, `font`, `datasheet` and `other`. KiCad points at such a file with
`kicad-embed://<name>`; a project whose board uses an embedded sheet has
`pcbnew.page_layout_descr_file` set to that.

What kdraft does with them:

- Every `.kicad_pcb` it reads is scanned for `embedded_files`. The
  payload is kept as it was written and decoded when something asks for
  the file, so a board carrying a 20 MB model opens as fast as one
  without. A type kdraft does not know is kept as written and ignored.
- The checksum is **not** checked. KiCad writes a 128-bit MurmurHash3 of
  the decompressed bytes (older files a SHA-256); kdraft stores the value
  and reads the data regardless, because a wrong checksum should not cost
  you a drawing. Damaged data is caught where it matters: base64 that is
  not base64, data that is not zstd, a file without data, or one that
  decompresses past 256 MB each give a message naming the file, and the
  rest of the board is used as usual.
- `kdraft inspect <board>` lists what a board carries: name, type, size
  and the `kicad-embed://` name to use.

## Which sheet a page gets

In order, the first that applies:

1. the page's own sheet setting,
2. the document's sheet setting,
3. the project's `pcbnew.page_layout_descr_file`,
4. **the board's own embedded worksheet, when it carries exactly one**,
5. KiCad's built-in default sheet.

Rule 4 is kdraft's: a `.kicad_pcb` handed over on its own, with no
project file beside it, still draws on the sheet its author embedded. A
board carrying several worksheets with nothing choosing between them
falls back to the default sheet; name one to use it. (KiCad itself always
goes through the project file.)

The page and document settings take, beside a `.kicad_wks` path and
`default`:

- `kicad-embed://<name>` — that embedded worksheet,
- `embedded` — the board's only embedded worksheet (with none or several,
  the page says which there are and draws on the default sheet).

From the command line:

```
kdraft inspect board.kicad_pcb                      # what it carries
kdraft cmd run d.kdraft --do document.set_sheet \
    --args '{"sheet": "kicad-embed://frame.kicad_wks"}' -o d.kdraft
```

In the editor the page inspector's Sheet row says where the sheet comes
from ("frame.kicad_wks (in the board)"); its "Choose…" button offers the
board's embedded sheets beside a file and KiCad's default when the board
carries any.

Plotting with kicad-cli needs a path, so an embedded sheet is written
into the drawing cache (once per content, under its own name) and passed
as `--drawing-sheet`.

## Not done

- **Embedded 3D models.** KiCad 10 can carry STEP models in the board.
  kdraft reads and lists them but draws nothing from them; feeding them
  to the STEP side (`docs/STEP.md`) instead of a file on disk is the
  natural next step.
- **Embedded fonts.** Listed, not used: text is drawn in kdraft's own
  bundled font.
- **Writing embedded files.** kdraft never changes a board file, so it
  neither adds nor removes them.
- Verified against the format as KiCad's own source writes and reads it
  (`common/embedded_files.cpp`), not against a board written by KiCad:
  no KiCad was available where kdraft was built. The fixtures in
  `fixtures/embedded/` are made by `scripts/make-embedded-fixture.py`
  with the system's libzstd and the same MurmurHash3 seed KiCad uses.
