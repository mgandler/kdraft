//! Every user-visible string of the editor that is not a command title
//! (those come from the engine registry). English; a German table can be
//! added later by turning these constants into lookups.

pub const APP: &str = "kdraft";
pub const UNTITLED: &str = "Untitled";
pub const MIXED: &str = "Mixed";

// Theme
pub const THEME_LIGHT: &str = "Switch to light theme";
pub const THEME_DARK: &str = "Switch to dark theme";
pub const THEME_SYSTEM: &str = "Follow system theme";

// Top strip and start screen
pub const MODIFIED: &str = "Modified (not saved)";
pub const START_TITLE: &str = "Fabrication and assembly drawings for KiCad";
pub const START_SUB: &str = "Open a drawing set, or start a new one from a board.";
pub const OPEN_DOTS: &str = "Open…";
pub const NEW_FROM_BOARD: &str = "New from board…";
pub const OPEN_ODB_FOLDER: &str = "ODB++ folder…";
pub const NO_3D_ODB: &str =
    "3D views need a KiCad board: kicad-cli renders them, and an ODB++ job has none";
pub const PLOT_ODB_SHORT: &str = "From the job's features";
pub const PLOT_ODB: &str = "Drawn from the job's features (plotting needs a KiCad board)";
pub const SECTION_NO_VIEW: &str = "Start the cutting line on a model view";

// ODB++ jobs
pub const ODB_OUTLINE: &str = "Outline";
pub const ODB_OUTLINE_AUTO: &str = "automatic";
pub const ODB_OUTLINE_FROM: &str = "Taken from";
pub const ODB_OUTLINE_REPLACED: &str =
    "The step profile does not hold this board, so the outline was taken from a layer";

// A view's name
pub const VIEW_NAME: &str = "Name";
pub const VIEW_NAME_SHOW: &str = "Show";
pub const VIEW_NAME_HINT: &str =
    "The name under the view (\"ASSEMBLY TOP   SCALE 2:1\"); drag it on the page to move it";
pub const VIEW_NAME_RESET: &str = "Reset position";
pub const VIEW_NAME_RESET_HINT: &str = "Put the name back under the middle of the view";

// Pictures
pub const IMAGE_PLACE: &str = "Click on the page to place the picture (its centre)";
pub const IMAGE_SECTION: &str = "Image";
pub const IMAGE_REPLACE: &str = "Replace…";
pub const IMAGE_ORIGINAL: &str = "Original size";
pub const IMAGE_ASPECT_LOCKED: &str =
    "Aspect ratio locked (Shift while dragging a corner frees it)";
pub const IMAGE_ASPECT_FREE: &str = "Aspect ratio free (Shift while dragging a corner keeps it)";
pub const IMAGE_UNREADABLE: &str = "Not readable";
pub const PASTE_NOTHING: &str =
    "Nothing to paste: the clipboard holds no picture and no picture file paths";
pub const PASTE_FAILED: &str = "Paste";
pub const STEP_TITLE: &str = "Choose the board step";
pub const STEP_TEXT: &str = "This ODB++ job has several steps that could be the board. \
Choose the one to draw; the document remembers it.";
pub const RECENT: &str = "Recent";
pub const NO_RECENT: &str = "No recent files.";
pub const OPENING: &str = "Opening…";
pub const PATH_PROMPT: &str =
    "Path (native dialogs are off; you can also drop a file onto the window):";
pub const ABOUT: &str = "Fabrication and assembly drawing sets for KiCad boards. GPL-3.0-or-later.";

// Panels
pub const PAGES: &str = "Pages";
pub const ITEMS: &str = "Items";
pub const ADD_PAGE: &str = "Add page";
pub const PAGES_SPLIT_TIP: &str =
    "Drag to give the pages more or less room; double-click for the automatic height";
pub const NO_ITEMS: &str = "No items on this page.";

// Progress mark in an item's frame while its picture is made
pub const PROGRESS_DRAWING: &str = "Drawing";
pub const PROGRESS_KICAD: &str = "Plotting with KiCad";
pub const PROGRESS_3D: &str = "Rendering with KiCad";
pub const PROGRESS_MODEL: &str = "Working out the lines";
pub const HIDE: &str = "Hide";
pub const SHOW: &str = "Show";
pub const LOCK: &str = "Lock";
pub const UNLOCK: &str = "Unlock";

/// Accessible name of the status bar's kicad-cli entry.
pub const KICAD_STATUS: &str = "kicad-cli status";

// --- BOM setup (columns, headings, mapping, grouping, filter, templates)
pub const BOM_TEMPLATE: &str = "Template";
pub const BOM_TEMPLATE_NONE: &str = "(this document)";
pub const BOM_TEMPLATE_SAVE: &str = "Save as";
pub const BOM_TEMPLATE_HINT: &str = "name, then Enter";
pub const BOM_TEMPLATE_DELETE: &str = "Delete this template";
pub const BOM_COLUMNS: &str = "Columns";
pub const BOM_COLUMNS_RESET: &str = "Follow document";
pub const BOM_COLUMNS_FROM_DOC: &str = "the document's columns";
pub const BOM_COLUMNS_DEFAULT: &str = "kdraft's own columns";
pub const BOM_COLUMN_HEADING: &str = "Heading";
pub const BOM_COLUMNS_MORE: &str = "Add a column";
pub const BOM_COLUMNS_FEWER: &str = "Fewer";
pub const BOM_GROUP_MORE: &str = "Group by more";
pub const BOM_ROWS_LABEL: &str = "Rows";
pub const BOM_ROWS: &str = "rows";
pub const BOM_ROWS_REST: &str = "to the end";
pub const BOM_ROWS_ALL: &str = "Show every row";
pub const BOM_SPLIT: &str = "Split across pages";
pub const BOM_SEARCH: &str = "Search fields";
pub const BOM_SEARCH_CLEAR: &str = "Clear the search";
pub const BOM_SEARCH_NONE: &str = "no field of that name";
pub const BOM_COLUMN_UP: &str = "Move the column up";
pub const BOM_COLUMN_DOWN: &str = "Move the column down";
pub const BOM_FILTER: &str = "Shows";
pub const BOM_FILTER_CLEAR: &str = "Every line";
pub const BOM_FILTER_MORE: &str = "Conditions";
pub const BOM_FILTER_HINT: &str = "value~100n, field:MPN!=";
pub const BOM_FILTER_SHOWS: &str = "lines shown:";
pub const BOM_FILTER_FROM_DOC: &str = "the document's filter; lines shown:";
pub const BOM_VALUE_FROM: &str = "Value from";
pub const BOM_FOOTPRINT_FROM: &str = "Footprint from";
pub const BOM_GROUP: &str = "Grouped by";
pub const BOM_GROUP_RESET: &str = "kdraft's own";
pub const BOM_GROUP_NONE: &str = "no grouping: one line per part";
pub const BOM_GROUP_BY_FILTER: &str = "by filter";
pub const BOM_GROUP_FILTER_NOTE: &str = "added by the filter of table";

// --- STEP model views
pub const MIRROR: &str = "Mirror";
pub const MIRROR_OFF: &str = "Normal";
pub const MIRROR_ON: &str = "Mirrored";
pub const MIRROR_HINT: &str =
    "flips the drawing left to right; to see the model from underneath, choose an orientation ending in _below";
