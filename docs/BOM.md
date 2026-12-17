# The bill of materials

kdraft builds one BOM per document and draws it in BOM tables. What goes
in it, how it is grouped, which columns are shown and which lines each
table shows are the user's to set, in the editor, by command or in the
`.kdraft` file. A whole setup can be saved under a name and used again
in another document.

## Where the lines come from

Two sources, in this order:

1. **The schematic**, through `kicad-cli sch export bom` (a KiCad project
   with a schematic). The export decides the grouping; kdraft shows it.
2. **The board itself** ("from PCB"), when there is no schematic BOM:
   kdraft groups the footprints itself. Every ODB++ job and every KiCad
   board without a schematic lands here.

Parts marked `exclude_from_bom` or `board_only` are left out; parts
marked DNP stay in, marked.

### Part fields

Everything a part carries besides its reference, value, footprint and
datasheet is a **field**: KiCad's `(property "Manufacturer" "...")`
entries (KiCad 7 and later), an ODB++ job's `PRP` records and its BOM
DATA. Each field is offered as a column `field:<label>`, can fill a
built-in column and can group the lines. `kdraft inspect` lists the
fields a board has. KiCad's own bookkeeping is not a field: `ki_*`
(such as `ki_fp_filters`) and the simulation model's `Sim.*` are left
out, as are Reference, Value, Footprint and Datasheet, which are
columns of their own.

Until kdraft 0.1 the fields of a `.kicad_pcb` were thrown away and only
an ODB++ job's survived; they now reach the BOM from both.

Fields are offered in the order a BOM is usually read: part number, MPN,
manufacturer, supplier (and `Supplier 1`, `Supplier Part Number 2` and
the like, matched by prefix), package, case, description, comment, then
the rest by name. A board that carries sixty parametric fields therefore
still shows the useful ones first in every list.

### Fields and the schematic BOM

`kicad-cli sch export bom` exports five columns and nothing else unless
it is asked, so kdraft asks it for every field the board's parts carry.
Two limits: a field whose name holds a comma or a double quote is left
out (the flag is comma-joined and the CSV is quoted), and at most
**64 fields** (`MAX_BOM_FIELDS`) are asked for, which is far inside any
command line limit and well past what a board of sixty fields needs;
the fields that matter sort first, so a cap keeps them.

A field that lives on the **footprint** but not on the symbol cannot
come back from kicad-cli whatever is asked. kdraft fills those in from
the board afterwards, by reference, as it does the mount type and the
side. **Where both carry a field of the same name, the schematic
wins**: it is the authority on parts, and only empty cells are filled.
A column that is empty on every line after that is dropped rather than
drawn blank (kicad-cli writes one for a field no symbol carries).

This is why a board with a schematic beside it used to show five
columns and none of its fields: the schematic BOM is preferred whenever
there is one, and it was asked for nothing.

## Which field fills a built-in column

`value` and `footprint` are built-in columns, and the board does not
always fill them: Altium writes ODB++ jobs with no `VALUE` at all, and a
KiCad board without a schematic may carry its part numbers in a field of
its own. Both columns can therefore be mapped:

- **automatic** (the default): the column's own text. When the column is
  empty on *every* part and a field reads like it, that field fills the
  column and a note says so. kdraft prefers a field every part carries,
  because a field only some parts have would leave the column with gaps.
- **own**: the column's own text, whatever it holds; no guessing.
- **a field, by name**, matched loosely, so `Part Number` finds
  `PART_NUMBER` and `part-number`.

Names that read like a value, best first: `comment`, `value`,
`part_number`, `mpn`, `manufacturer_part_number`, `part`,
`description`. Like a footprint: `footprint`, `package`, `pattern`,
`geometry`, `case`, `case_package`.

**kdraft never overrides text the board does give.** When some parts
have a value and some do not, nothing is filled in; if more than a
quarter of the parts (`EMPTY_SHARE`) lack one and a field could fill
them, a note says which field, and the user decides. The note is in the
board's BOM notes, in `kdraft inspect`, in the editor's Table section
and in `kdraft check` as `bom-field`.

A field named in a mapping that the board does not have fills nothing
and is reported, with the fields the board does have.

## Grouping

The grouping is a list of keys, in order. Any of `value`, `footprint`,
`dnp`, `mount`, `side` and `field:<label>`.

- **kdraft's own grouping** (nothing set) is `dnp`, `value`,
  `footprint`: parts of the same value and footprint are one line,
  fitted and not-fitted apart. Its group keys are written exactly as
  documents have always written them, so item numbers stored before any
  of this still fit.
- **An empty list** means no grouping at all: one line per part.
- **A part whose grouping *field* is empty stays on a line of its own.**
  Merging by what the board does not say would be a silent wrong
  quantity; the built-in keys (`value`, `footprint`, `dnp`, `mount`,
  `side`) group as given, empty or not, because an empty value is the
  board saying "no value".
- A grouping field the board does not have at all is reported.

The mapping and the grouping shape the lines, so changing either
regroups the BOM and the command says how many lines there are now.

### One BOM per document

The mapping and the grouping belong to the **document**; the columns and
the filter belong to each **table**. A document refers to one board, so
it has one BOM, and two BOM tables are two views of the same lines. That
is what lets a part keep one item number wherever it appears, and what
the overflow check rests on. The user put it plainly: *"one bom is ok.
since in this stage its one pcb per doc."*

If kdraft ever lets one document carry more than one board, this is the
decision to reopen: a per-table grouping would then be the way, and the
item numbering would have to be rethought with it. Until then, do not
spread the assumption further into the renderer or the editor than the
document's single source.

## Item numbers

Item numbers are stored in the document by group key (`bom_items`), for
the BOM source they belong to, and they are **shared across tables**: a
part is item 7 whether it shows in the SMD table, the THT table or both.
Callouts of kind `bom` point at a line by its group key and draw its
number.

When the mapping, the grouping or a filter changes the group keys, the
numbers are carried over: a line whose key did not change keeps its
number, and a line whose key did change inherits the number of the old
line it shares the most references with, as long as that number is still
free. What nothing matches gets the next free number. Nothing is ever
numbered twice. `bom.renumber` (Renumber BOM in the editor) starts again
from 1 in table order.

A document written before custom grouping keeps its numbers as long as
the grouping is kdraft's own, because the keys are the same text.

## Columns

Column keys: `item`, `qty`, `refs`, `value`, `footprint`, `dnp`,
`mount`, `side`, and `field:<label>` for a part field. A column may
carry a heading of its own; without one it uses kdraft's
(`VALUE`, `REFERENCES`, ...).

A table shows its own columns; a table with none follows the document's;
with none there either, kdraft's starting set: item, qty, refs, value,
footprint, and dnp when any part is not fitted. Part fields are offered
but not shown until chosen, so a board with ninety fields does not grow
a ninety-column table by itself.

A column the board cannot fill is left out rather than drawn empty. The
total row counts the fitted parts the table shows and sits beside the
quantity column wherever that column ends up; without a quantity column
the label still has a place.

## Filters

A filter is a list of conditions that must **all** hold:

```
key=value     equal (case, spaces, dashes and underscores ignored)
key!=value    not equal
key~value     contains
key!~value    does not contain
key=          the cell is empty
key!=         the cell holds something
```

`key` is `dnp` (`yes`/`no`), `mount` (`smd`, `through_hole`,
`unspecified`), `side` (`front`, `back`), `value`, `footprint`, or
`field:<label>`. `item`, `qty` and `refs` cannot be filtered on: they
belong to a group of parts, not to a part, so a filter on them would
give a wrong quantity. Such a condition is refused, not ignored.

There is **no `or`**, and no comparison of numbers or ranges: for
"SMD or through hole" use two tables, which is the case this exists for.
The editor offers the common conditions as controls (Fitted only, DNP
only, SMD, Through hole, Front, Back) and takes the rest as text.

Mount type and side come from the parts: KiCad's `(attr smd)` /
`(attr through_hole)`, an ODB++ job's `.comp_mount_type` (falling back
to the pads). For a BOM exported from the schematic, which knows nothing
of either, kdraft fills them in from the board by reference.

A filtered table says what it holds in its title
(`BILL OF MATERIALS - SMD`), on continuation chunks too, and its total
says `TOTAL (shown, fitted)`.

### A filter can change the grouping

A filter that tests something the lines are not grouped by would show a
group's whole quantity in two tables at once and count the board twice.
So the key a filter tests is **added to the document's grouping**. This
is never silent:

- the command's result says it, at the moment it happens;
- the editor marks the key in the Grouped by list with "by filter" and
  names the table whose filter added it, and the key cannot be removed
  while that filter stands;
- `kdraft check` reports it as `bom-grouping` (informational), so it is
  in the printed report too.

Because the group keys change, the item numbers are carried over as
described above.

## Splitting a table across pages

A BOM that outgrows its page is split into chunks: each table shows a
range of the lines **it** would show, so a filtered table counts its own
rows, not the whole BOM's.

- `kdraft doc new` splits automatically, as many rows per page as fit
  and as many columns of tables as the drawing area takes.
- In the editor, **Split across pages** in the Table section (the
  command `table.split`) keeps the rows that fit on this page and puts
  the rest in a new table on the next page, adding a page when there is
  none. The continuation takes the columns, the filter and the style
  with it, and titles itself "(CONT.)" — with what it holds, for a
  filtered table ("BILL OF MATERIALS - SMD (CONT.)").
- `table.set_rows` sets a range by hand: `start` and `count`, or
  `count` null for "to the end". Both null shows every line again
  (**Show every row**).
- Item numbers are shared across chunks, as across filtered tables, so
  a part keeps its number wherever it shows.

**What a split does when the lines change underneath.** A chunk is a
range of row numbers, so lines added or removed before it shift what it
holds. Two things keep that from going wrong quietly: the last chunk of
a split is stored as `(rows 12 rest)` — to the end, however long the
BOM gets — so nothing falls off the end; and `kdraft check` reports a
table that then runs off its page (`table-overflow`, naming the split)
and lines no table shows at all (`bom-overflow`). Splitting again after
a board changes is one click; kdraft does not re-split by itself,
because that would move rows under a drawing that may already be
issued.

## Templates

A **BOM template** is a named setup: the columns with their headings,
the field mapping, the grouping and the filter. Templates are kept in
the shared settings file next to the layer palettes, so they outlive the
document they were made in, and `kdraft`, the built-in starting setup,
is one of them (it cannot be overwritten, but it can be applied and
saved under another name).

Saving takes the document's setup and, when a table is named, that
table's columns and filter. Applying gives the document the template's
mapping and grouping and the named tables (by default every BOM table)
its columns and filter. So "SMD BOM" and "THT BOM" are two templates
applied to two tables.

## Commands

```
table.split            id, rows, page
table.set_rows         ids, start, count
table.set_columns      ids, columns: ["item", "qty", "field:MPN=PART NO"]
table.set_filter       ids, filter: ["mount=smd", "dnp=no"]
document.set_bom_field column: value|footprint, field: name | own | null
document.set_bom_group group: ["value", "field:MPN"] | [] | null
document.set_bom_columns columns
document.set_bom_filter  filter
bom.save_template      name, table
bom.apply_template     name, ids
bom.rename_template    name, to
bom.delete_template    name
bom.renumber
```

Everything is undoable and in `kdraft cmd list`. From the command line:

```
kdraft cmd run board.kdraft \
  --do table.set_columns --args '{"ids":["<table>"],
       "columns":["item","qty","refs","value","field:MPN=PART NO","mount"]}' \
  --do table.set_filter  --args '{"ids":["<table>"],"filter":["mount=smd"]}' \
  --do bom.save_template --args '{"name":"SMD","table":"<table>"}'
```

## In the file

```
(kdraft (version 1)
  (source (board "board.kicad_pcb"))
  (bom (name "SMD")
       (value (field "Part_Number"))
       (footprint own)
       (group "value" "field:MPN")
       (columns "item" "qty" ("field:MPN" "PART NO"))
       (filter "mount=smd"))
  (page (id "p1") (size A3 420 297)
    (table (id "t1") (kind bom) (at 10 10)
      (columns "item" "qty" "refs" ("value" "PART"))
      (filter "mount=through_hole"))))
```

`(value ...)` and `(footprint ...)` hold `own` or `(field "<name>")`;
nothing written means automatic. `(group)` with nothing in it means one
line per part; no `(group ...)` at all means kdraft's own grouping. A
column is a key, or `("key" "HEADING")` when it was renamed. A document
written before any of this reads unchanged: nothing set, everything as
kdraft decides.

## In the editor

The Table section of the inspector holds the whole setup. The lists of
columns and grouping keys show what is chosen; what can be added sits
behind "Add a column (n)" / "Group by more (n)" with a **search box**
over it, matched the same loose way as everything else, so `part` finds
`Part Number` and `Supplier Part Number 1`. The search belongs to the
list that is open and is forgotten when it closes.

The BOM is built once per change, not once per frame or once per table.
The session keeps the last one with the inputs it was built from -- the
board (by content), the schematic BOM, and the mapping and grouping,
which follow the document's BOM setup and its tables' filters -- and
hands that same `BomSnapshot` to the renderer and to the bounds
machinery in their contexts. Whoever uses one checks that it still
fits and builds its own if it does not, so a renderer without a session
(the command-line tool, the tests) works unchanged and a snapshot that
has gone stale is never drawn.

On a board of 420 parts with 40 fields (release build): grouping took
3.7 ms, and it happened in the sidebar several times a frame, in the
bounds of every BOM table the canvas measured, and once per BOM table
per page render. Now the sidebar's frame costs 0.15 ms instead of 26 ms,
a BOM page renders in 0.83 ms instead of 8.8 ms, and measuring a BOM
table costs 0.34 ms instead of 4.1 ms.

## Checks

| code | severity | what |
| --- | --- | --- |
| `bom-field` | warning | a built-in column was filled from a field, left empty, or a named field is missing |
| `bom-grouping` | info | a table's filter added a key to the grouping |
| `bom-filtered-out` | warning | lines that the filters of every BOM table leave out: nothing on the drawing shows them |
| `bom-callout-hidden` | warning | a BOM callout points at a line no table shows |
| `bom-overflow` | error | lines that no table has room for: add a continuation table or page |

## Fixture

`fixtures/kicad9-bom.kicad_pcb` is kdraft's own board for this: eleven
parts with `MPN`, `Manufacturer` and `Part Number` fields (not all parts
carry all three), SMD and through-hole parts, one DNP part, one part on
the back, one mounting hole excluded from the BOM, and two parts with no
value of their own.
