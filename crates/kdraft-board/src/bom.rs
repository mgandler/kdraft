//! Bill of materials: lines from `kicad-cli sch export bom` CSV, or a
//! fallback derived from the PCB's footprints.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::model::Board;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BomSource {
    /// `kicad-cli sch export bom`.
    Schematic,
    /// Footprints of the board (no kicad-cli or no schematic).
    Pcb,
}

impl BomSource {
    /// Tag stored with item numbers in documents.
    pub fn tag(self) -> &'static str {
        match self {
            BomSource::Schematic => "schematic",
            BomSource::Pcb => "pcb",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BomLine {
    /// References in natural order (`R2` before `R10`).
    pub refs: Vec<String>,
    pub qty: usize,
    pub value: String,
    pub footprint: String,
    pub dnp: bool,
    /// Other exported fields by column label.
    pub fields: BTreeMap<String, String>,
    /// Group key when the lines were grouped by something other than the
    /// default (value, footprint, DNP); `None`: the default key.
    pub key: Option<String>,
    /// Mount type of the line's parts (`smd`, `through_hole`,
    /// `unspecified`, or several joined when a group mixes them).
    pub mount: String,
    /// Board side of the line's parts (`front`, `back`, or both).
    pub side: String,
}

impl BomLine {
    /// Key identifying the group across updates. Built by the grouping in
    /// force ([`group_key`]); item numbers stored in documents are kept
    /// under it.
    pub fn key(&self) -> String {
        match &self.key {
            Some(k) => k.clone(),
            None => default_key(&self.value, &self.footprint, self.dnp),
        }
    }
}

impl BomLine {
    /// The text a filter sees for `key`: a built-in column or a field.
    pub fn cell(&self, key: &str) -> String {
        match key {
            "value" => self.value.clone(),
            "footprint" => self.footprint.clone(),
            "dnp" => if self.dnp { "yes" } else { "no" }.to_string(),
            "mount" => self.mount.clone(),
            "side" => self.side.clone(),
            "refs" => self.refs.join(", "),
            "qty" => self.qty.to_string(),
            k => {
                let name = k.strip_prefix(FIELD_PREFIX).unwrap_or(k);
                self.fields
                    .iter()
                    .find(|(n, _)| norm_field(n) == norm_field(name))
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default()
            }
        }
    }
}

/// The key of a line grouped the default way (value, footprint, DNP), as
/// documents written before custom grouping store it.
pub fn default_key(value: &str, footprint: &str, dnp: bool) -> String {
    format!("{}|{}{}", value, footprint, if dnp { "|DNP" } else { "" })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bom {
    pub source: BomSource,
    pub lines: Vec<BomLine>,
    /// Labels of extra columns, in export order.
    pub extra_columns: Vec<String>,
    /// What had to be decided while building this BOM: a built-in column
    /// filled from a field, or one that stayed empty. Shown by
    /// `kdraft inspect`, the editor and `kdraft check`.
    pub notes: Vec<String>,
}

impl Bom {
    /// An empty BOM of `source`.
    pub fn empty(source: BomSource) -> Bom {
        Bom {
            source,
            lines: Vec::new(),
            extra_columns: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Fields that can feed a built-in column: the extra columns, plus
    /// any field only some lines carry.
    pub fn fields(&self) -> Vec<String> {
        let mut out = self.extra_columns.clone();
        for l in &self.lines {
            for k in l.fields.keys() {
                if !out.contains(k) {
                    out.push(k.clone());
                }
            }
        }
        out
    }
}

/// Where a built-in BOM column (`value`, `footprint`) takes its text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub enum FieldSource {
    /// kdraft decides: the column's own text, or a field that reads like
    /// it when the column is empty on every line.
    #[default]
    Auto,
    /// The column's own text, whatever it holds.
    Own,
    /// A named field of the parts.
    Field(String),
}

/// Reserved names in the text form of a [`FieldSource`]: a field of the
/// board called `automatic` or `own` cannot be named this way.
pub const AUTO: &str = "automatic";
pub const OWN: &str = "own";

impl FieldSource {
    pub fn as_text(&self) -> &str {
        match self {
            FieldSource::Auto => AUTO,
            FieldSource::Own => OWN,
            FieldSource::Field(f) => f,
        }
    }

    /// `automatic` (or empty), `own`, or a field name.
    pub fn parse(s: &str) -> FieldSource {
        match s.trim() {
            "" | AUTO => FieldSource::Auto,
            OWN => FieldSource::Own,
            f => FieldSource::Field(f.to_string()),
        }
    }

    pub fn is_auto(&self) -> bool {
        matches!(self, FieldSource::Auto)
    }
}

/// Which field feeds each built-in BOM column, and what the lines are
/// grouped by. Default: kdraft decides both.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct BomMapping {
    pub value: FieldSource,
    pub footprint: FieldSource,
    /// Keys the parts are grouped by, in order: `value`, `footprint`,
    /// `dnp` or `field:<label>`. `None`: kdraft's own grouping
    /// ([`DEFAULT_GROUP`]). `Some([])`: no grouping, one line per part.
    pub group: Option<Vec<String>>,
}

/// What kdraft groups a PCB-derived BOM by when the user says nothing:
/// parts of the same value and footprint are one line, fitted and DNP
/// apart.
pub const DEFAULT_GROUP: [&str; 3] = ["dnp", "value", "footprint"];

/// Prefix of a grouping key or column key that names a part field.
pub const FIELD_PREFIX: &str = "field:";

impl BomMapping {
    pub fn is_default(&self) -> bool {
        self == &BomMapping::default()
    }

    /// The grouping in force.
    pub fn group_keys(&self) -> Vec<String> {
        match &self.group {
            Some(g) => g.clone(),
            None => DEFAULT_GROUP.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// True when the lines are grouped the way documents written before
    /// custom grouping assume (so their stored item numbers still fit).
    pub fn groups_by_default(&self) -> bool {
        self.group.is_none() || self.group_keys() == DEFAULT_GROUP
    }
}

/// Field names that read like a part value, best first. Compared loosely
/// (case, spaces, dashes and underscores ignored).
pub const VALUE_FIELDS: &[&str] = &[
    "comment",
    "value",
    "part_number",
    "mpn",
    "manufacturer_part_number",
    "part",
    "description",
];

/// Field names that read like a footprint, best first.
pub const FOOTPRINT_FIELDS: &[&str] = &[
    "footprint",
    "package",
    "pattern",
    "geometry",
    "case",
    "case_package",
];

/// Share of parts that may lack a built-in column's own text before
/// kdraft says a field could fill the gaps (it still never overrides
/// what the board does give).
pub const EMPTY_SHARE: f64 = 0.25;

/// A field name with case, spaces, dashes and dots folded away, so that
/// `Part Number`, `part-number` and `PART_NUMBER` are one name.
pub fn norm_field(s: &str) -> String {
    let mut out = String::new();
    let mut last_us = true;
    for c in s.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_us = false;
        } else if !last_us {
            out.push('_');
            last_us = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// Field names a BOM is usually read by, in the order they are offered
/// as columns. Matched loosely ([`norm_field`]), and by prefix, so
/// `Supplier 1`, `Supplier Part Number 1` and `SUPPLIER_2` all rank with
/// `supplier`.
pub const FIRST_FIELDS: &[&str] = &[
    "part_number",
    "mpn",
    "manufacturer_part_number",
    "part",
    "manufacturer",
    "supplier",
    "distributor",
    "package",
    "case",
    "description",
    "comment",
];

/// Where a field sorts among the columns: the lower the earlier.
pub fn field_rank(name: &str) -> usize {
    let n = norm_field(name);
    FIRST_FIELDS
        .iter()
        .position(|f| n == *f || n.starts_with(&format!("{f}_")))
        .unwrap_or(FIRST_FIELDS.len())
}

/// The field whose name reads most like `column`, of those `available`.
pub fn best_field(available: &[String], guesses: &[&str]) -> Option<String> {
    guesses.iter().find_map(|g| {
        available
            .iter()
            .find(|a| norm_field(a) == *g)
            .map(|a| a.to_string())
    })
}

/// The field that feeds a built-in column, and what to say about it.
///
/// `column` names the column for the note, `has_own` says whether the
/// column holds anything of its own, `available` are the part fields in
/// the order they were met, `complete` those every part carries, and
/// `guesses` the names that read like this column. A guess is only made for a column that is empty everywhere:
/// kdraft never overrides text the board does give.
pub fn pick_field(
    src: &FieldSource,
    column: &str,
    has_own: bool,
    available: &[String],
    complete: &[String],
    guesses: &[&str],
) -> (Option<String>, Option<String>) {
    match src {
        FieldSource::Own => (None, None),
        FieldSource::Field(f) => {
            let found = available
                .iter()
                .find(|a| norm_field(a) == norm_field(f))
                .cloned();
            match found {
                Some(f) => (Some(f), None),
                None => (
                    None,
                    Some(format!(
                        "the {column} column was set to the field \"{f}\", which this board does not have{}",
                        field_list(available)
                    )),
                ),
            }
        }
        FieldSource::Auto if has_own => (None, None),
        FieldSource::Auto => {
            // A field every part carries first: a column filled from a
            // field only some parts have would still have gaps.
            let best = best_field(complete, guesses).or_else(|| best_field(available, guesses));
            match best {
                Some(f) => (
                    Some(f.clone()),
                    Some(format!(
                        "this board gives no {column}; the column is filled from the field \"{f}\""
                    )),
                ),
                None => (
                    None,
                    Some(format!(
                        "this board gives no {column} and has no field that reads like one{}",
                        field_list(available)
                    )),
                ),
            }
        }
    }
}

/// ` (fields: a, b, c)`, or nothing when there are none.
fn field_list(available: &[String]) -> String {
    if available.is_empty() {
        " (the parts carry no fields at all)".to_string()
    } else {
        let mut v: Vec<&str> = available.iter().take(12).map(String::as_str).collect();
        if available.len() > v.len() {
            v.push("...");
        }
        format!(" (fields: {})", v.join(", "))
    }
}

/// Splits a reference into prefix and number for natural ordering.
fn ref_key(r: &str) -> (String, u64, String) {
    let p: String = r.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let rest = &r[p.len()..];
    let d: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let n = d.parse().unwrap_or(0);
    (p, n, rest[d.len()..].to_string())
}

pub fn sort_refs(refs: &mut [String]) {
    refs.sort_by_key(|r| ref_key(r));
}

/// `R1, R2, R3, R4, R7` -> `R1-R4, R7` (runs of three or more).
pub fn compress_refs(refs: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < refs.len() {
        let (p, n, s) = ref_key(&refs[i]);
        let mut j = i;
        while j + 1 < refs.len() {
            let (p2, n2, s2) = ref_key(&refs[j + 1]);
            if p2 == p && s2.is_empty() && s.is_empty() && n2 == n + (j + 1 - i) as u64 {
                j += 1;
            } else {
                break;
            }
        }
        if j - i >= 2 {
            out.push(format!("{}-{}", refs[i], refs[j]));
        } else {
            out.extend(refs[i..=j].iter().cloned());
        }
        i = j + 1;
    }
    out
}

/// Characters per line of a BOM reference cell.
pub const REF_WRAP_CHARS: usize = 36;

/// References compressed into ranges and wrapped at `max_chars` per line
/// (`, ` between entries; an entry is never split).
pub fn wrap_refs(refs: &[String], max_chars: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    let parts = compress_refs(refs);
    let n = parts.len();
    for (i, p) in parts.into_iter().enumerate() {
        let piece = if i + 1 < n { format!("{p},") } else { p };
        if !cur.is_empty() && cur.len() + 1 + piece.len() > max_chars {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&piece);
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Item numbers for `lines`: stored numbers by group key, new groups get
/// the next numbers after the largest stored one, in line order.
pub fn number_lines(lines: &[BomLine], stored: &BTreeMap<String, usize>) -> Vec<usize> {
    let mut next = stored.values().copied().max().unwrap_or(0) + 1;
    lines
        .iter()
        .map(|l| match stored.get(&l.key()) {
            Some(n) => *n,
            None => {
                let n = next;
                next += 1;
                n
            }
        })
        .collect()
}

/// The group key of one part. With the default grouping the key is the
/// one documents written before custom grouping store (`value|footprint`,
/// `|DNP` for parts left off), so their item numbers still fit.
#[allow(clippy::too_many_arguments)]
fn group_key(
    group: &[String],
    default_group: bool,
    value: &str,
    footprint: &str,
    dnp: bool,
    mount: &str,
    side: &str,
    field_of: &dyn Fn(&str) -> String,
    reference: &str,
) -> String {
    if default_group {
        return default_key(value, footprint, dnp);
    }
    if group.is_empty() {
        // No grouping at all: one line per part.
        return format!("ref={reference}");
    }
    let mut parts = Vec::new();
    let mut alone = false;
    for g in group {
        match g.as_str() {
            "value" => parts.push(format!("value={value}")),
            "footprint" => parts.push(format!("footprint={footprint}")),
            "dnp" => parts.push(format!("dnp={}", if dnp { "DNP" } else { "fitted" })),
            "mount" => parts.push(format!("mount={mount}")),
            "side" => parts.push(format!("side={side}")),
            k => {
                let name = k.strip_prefix(FIELD_PREFIX).unwrap_or(k);
                let v = field_of(name);
                alone |= v.trim().is_empty();
                parts.push(format!("{name}={v}"));
            }
        }
    }
    if alone {
        parts.push(format!("ref={reference}"));
    }
    parts.join("|")
}

// ------------------------------------------------------------- filters

/// How a filter condition compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CondOp {
    /// Equal, case and separators ignored.
    Is,
    /// The cell contains the text.
    Contains,
}

/// One condition of a BOM filter: `mount=smd`, `dnp=no`, `value~100n`,
/// `field:MPN!=` (not empty).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BomCond {
    /// What is tested: `dnp`, `mount`, `side`, `value`, `footprint`, or a
    /// field (`field:<label>`, or a bare label).
    pub key: String,
    pub op: CondOp,
    /// The text compared; empty tests for an empty cell.
    pub value: String,
    pub negate: bool,
}

/// Keys a condition may test that are not part fields.
pub const COND_KEYS: [&str; 5] = ["dnp", "mount", "side", "value", "footprint"];

/// Keys that exist as columns but cannot be filtered on, because they
/// say nothing about a part: the item number, the quantity and the
/// reference list of a group.
pub const UNFILTERABLE: [&str; 3] = ["item", "qty", "refs"];

impl BomCond {
    /// `key=value`, `key!=value`, `key~value`, `key!~value`; with nothing
    /// after the operator, `key=` tests for an empty cell and `key!=` for
    /// one that holds something.
    pub fn parse(text: &str) -> Option<BomCond> {
        let t = text.trim();
        for (sep, op, negate) in [
            ("!~", CondOp::Contains, true),
            ("!=", CondOp::Is, true),
            ("~", CondOp::Contains, false),
            ("=", CondOp::Is, false),
        ] {
            if let Some((k, v)) = t.split_once(sep) {
                let key = k.trim();
                if key.is_empty() {
                    return None;
                }
                return Some(BomCond {
                    key: key.to_string(),
                    op,
                    value: v.trim().to_string(),
                    negate,
                });
            }
        }
        None
    }

    pub fn as_text(&self) -> String {
        let sep = match (self.op, self.negate) {
            (CondOp::Is, false) => "=",
            (CondOp::Is, true) => "!=",
            (CondOp::Contains, false) => "~",
            (CondOp::Contains, true) => "!~",
        };
        format!("{}{sep}{}", self.key, self.value)
    }

    /// Does `line` pass this condition?
    pub fn matches(&self, line: &BomLine) -> bool {
        let cell = line.cell(&self.key);
        let hit = if self.value.is_empty() {
            // `key=`: empty; `key!=`: holds something.
            cell.trim().is_empty()
        } else {
            match self.op {
                CondOp::Is => norm_field(&cell) == norm_field(&self.value),
                CondOp::Contains => cell.to_lowercase().contains(&self.value.to_lowercase()),
            }
        };
        hit != self.negate
    }

    /// The grouping key this condition needs, so that no line mixes
    /// parts the condition would separate.
    pub fn group_key(&self) -> String {
        if COND_KEYS.contains(&self.key.as_str()) {
            self.key.clone()
        } else {
            format!(
                "{FIELD_PREFIX}{}",
                self.key.strip_prefix(FIELD_PREFIX).unwrap_or(&self.key)
            )
        }
    }

    /// What this condition says, for a table's title (`SMD`, `FITTED`).
    pub fn label(&self) -> String {
        let v = norm_field(&self.value);
        match (self.key.as_str(), v.as_str(), self.negate) {
            ("mount", "smd", false) | ("mount", "through_hole", true) => "SMD".into(),
            ("mount", "through_hole", false) | ("mount", "smd", true) => "THROUGH HOLE".into(),
            ("dnp", "no", false) | ("dnp", "yes", true) => "FITTED".into(),
            ("dnp", "yes", false) | ("dnp", "no", true) => "NOT FITTED".into(),
            ("side", s, false) if !s.is_empty() => s.to_uppercase(),
            _ if self.value.is_empty() => format!(
                "{} {}",
                self.key.to_uppercase(),
                if self.negate { "GIVEN" } else { "EMPTY" }
            ),
            _ => format!(
                "{}{} {}",
                self.key.to_uppercase(),
                if self.negate { " NOT" } else { "" },
                self.value.to_uppercase()
            ),
        }
    }
}

/// The conditions of a filter; unreadable ones are left out.
pub fn parse_filter(conds: &[String]) -> Vec<BomCond> {
    conds.iter().filter_map(|c| BomCond::parse(c)).collect()
}

/// Why `text` cannot be a filter condition, if it cannot: it is not
/// `key=value`, or it tests something that says nothing about a part
/// and so cannot group either ([`UNFILTERABLE`]).
pub fn cond_error(text: &str) -> Option<String> {
    match BomCond::parse(text) {
        None => Some(format!(
            "{text:?} is not a condition: write key=value, key!=value, key~value or key!~value (key: dnp, mount, side, value, footprint or field:<label>)"
        )),
        Some(c) if UNFILTERABLE.contains(&c.key.as_str()) => Some(format!(
            "a BOM cannot be filtered by {:?}: it belongs to a group of parts, not to a part, so filtering by it would give a wrong quantity",
            c.key
        )),
        Some(_) => None,
    }
}

/// True when `line` passes every condition.
pub fn passes(line: &BomLine, conds: &[BomCond]) -> bool {
    conds.iter().all(|c| c.matches(line))
}

/// What a filtered table is called after "BILL OF MATERIALS": the
/// conditions in words, or nothing when there are none.
pub fn filter_label(conds: &[BomCond]) -> Option<String> {
    (!conds.is_empty()).then(|| {
        conds
            .iter()
            .map(|c| c.label())
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// Fills in the mount type and side of lines that came from outside the
/// board (the schematic export, a job's own BOM), by their references,
/// so that filters by `mount` and `side` work there too. A line whose
/// parts differ says all of their values.
pub fn add_board_attrs(bom: &mut Bom, board: &Board) {
    let by_ref: BTreeMap<&str, &crate::model::Footprint> = board
        .footprints
        .iter()
        .filter_map(|f| f.reference.as_deref().map(|r| (r, f)))
        .collect();
    for l in &mut bom.lines {
        let mut mount: Vec<&str> = Vec::new();
        let mut side: Vec<&str> = Vec::new();
        for r in &l.refs {
            if let Some(f) = by_ref.get(r.as_str()) {
                let m = f.attributes.mount.as_str();
                if !mount.contains(&m) {
                    mount.push(m);
                }
                let s = f.side.as_str();
                if !side.contains(&s) {
                    side.push(s);
                }
            }
        }
        l.mount = mount.join(", ");
        l.side = side.join(", ");
    }
}

/// Fills in fields that a BOM from elsewhere (the schematic export) does
/// not carry, from the board's own parts, by reference.
///
/// The schematic is the authority on parts, so a field it exports wins:
/// only cells that are empty are filled. This is how a field that lives
/// on the footprint but not on the symbol reaches the BOM, since
/// kicad-cli can only export what the symbols have. A line whose parts
/// disagree lists the distinct values, as the PCB fallback does.
///
/// Returns the field names that were filled in from the board.
pub fn add_board_fields(bom: &mut Bom, board: &Board) -> Vec<String> {
    let by_ref: BTreeMap<&str, &crate::model::Footprint> = board
        .footprints
        .iter()
        .filter_map(|f| f.reference.as_deref().map(|r| (r, f)))
        .collect();
    let names = board_fields(board);
    let mut used: Vec<String> = Vec::new();
    for l in &mut bom.lines {
        for name in &names {
            // The schematic's own value stands, however it is spelled.
            if l.fields
                .iter()
                .any(|(k, v)| norm_field(k) == norm_field(name) && !v.trim().is_empty())
            {
                continue;
            }
            let mut vals: Vec<String> = Vec::new();
            for r in &l.refs {
                let Some(f) = by_ref.get(r.as_str()) else {
                    continue;
                };
                if let Some(v) = f
                    .properties
                    .iter()
                    .find(|(k, _)| norm_field(k) == norm_field(name))
                    .map(|(_, v)| v.trim())
                    .filter(|v| !v.is_empty())
                {
                    if !vals.iter().any(|x| x == v) {
                        vals.push(v.to_string());
                    }
                }
            }
            if vals.is_empty() {
                continue;
            }
            l.fields.insert(name.clone(), vals.join(", "));
            if !used.contains(name) {
                used.push(name.clone());
            }
        }
    }
    for n in &used {
        if !bom
            .extra_columns
            .iter()
            .any(|c| norm_field(c) == norm_field(n))
        {
            bom.extra_columns.push(n.clone());
        }
    }
    // A column that stayed empty everywhere says nothing: kicad-cli
    // writes one for a field no symbol carries, and a board field no
    // part of this BOM has would be another.
    bom.extra_columns.retain(|c| {
        bom.lines
            .iter()
            .any(|l| l.fields.get(c).is_some_and(|v| !v.trim().is_empty()))
    });
    for l in &mut bom.lines {
        l.fields.retain(|_, v| !v.trim().is_empty());
    }
    bom.extra_columns
        .sort_by_key(|c| (field_rank(c), c.clone()));
    used
}

/// The part fields a board's footprints carry, best first
/// ([`FIRST_FIELDS`]), then by name. Reference, Value, Footprint and
/// Datasheet are columns of their own, and KiCad's own bookkeeping
/// (`ki_*`, `Sim.*`) is not a field.
pub fn board_fields(board: &Board) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in &board.footprints {
        if f.attributes.exclude_from_bom || f.attributes.board_only {
            continue;
        }
        for (k, v) in &f.properties {
            if !SKIP_FIELDS.contains(&k.as_str())
                && !internal_field(k)
                && !v.trim().is_empty()
                && !out.contains(k)
            {
                out.push(k.clone());
            }
        }
    }
    out.sort_by_key(|c| (field_rank(c), c.clone()));
    out
}

/// Properties that are columns of their own, not part fields.
pub const SKIP_FIELDS: [&str; 4] = ["Reference", "Value", "Footprint", "Datasheet"];

/// KiCad's own bookkeeping, not a part field.
pub fn internal_field(key: &str) -> bool {
    key.starts_with("ki_") || key.starts_with("Sim.")
}

/// Item numbers carried from one grouping to another.
///
/// `stored` holds the numbers of `old`'s lines by their key. Lines of
/// `new` whose key is unchanged keep their number; the rest inherit the
/// number of the old line they share the most references with, as long
/// as it is still free. What no old line matches is left out, so
/// [`number_lines`] gives it the next free number.
pub fn carry_numbers(
    old: &[BomLine],
    stored: &BTreeMap<String, usize>,
    new: &[BomLine],
) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    let mut taken: Vec<usize> = Vec::new();
    // Keys that did not change keep their number.
    for l in new {
        let k = l.key();
        if let Some(n) = stored.get(&k) {
            out.insert(k, *n);
            taken.push(*n);
        }
    }
    for l in new {
        let k = l.key();
        if out.contains_key(&k) {
            continue;
        }
        let best = old
            .iter()
            .filter_map(|o| {
                let n = *stored.get(&o.key())?;
                let shared = o.refs.iter().filter(|r| l.refs.contains(r)).count();
                (shared > 0 && !taken.contains(&n)).then_some((shared, n))
            })
            .max_by_key(|(shared, n)| (*shared, std::cmp::Reverse(*n)));
        if let Some((_, n)) = best {
            out.insert(k, n);
            taken.push(n);
        }
    }
    out
}

/// Fallback BOM from the board with kdraft's own field mapping.
pub fn from_board(board: &Board) -> Bom {
    from_board_with(board, &BomMapping::default())
}

/// Fallback BOM from the board: footprints grouped by value and library
/// footprint id; `exclude_from_bom` and `board_only` parts left out; DNP
/// parts in groups of their own, marked.
///
/// Every part field of the board (KiCad `(property ...)` entries, an
/// ODB++ job's PRP records and BOM DATA) becomes an extra column.
/// `mapping` says which field feeds the value and footprint columns;
/// the grouping follows it, so parts that differ in the mapped field
/// become lines of their own.
pub fn from_board_with(board: &Board, mapping: &BomMapping) -> Bom {
    let skip = SKIP_FIELDS;
    let internal = internal_field;
    // The parts that count, and the fields they carry, in the order met.
    let parts: Vec<&crate::model::Footprint> = board
        .footprints
        .iter()
        .filter(|f| !f.attributes.exclude_from_bom && !f.attributes.board_only)
        .filter(|f| f.reference.as_ref().is_some_and(|r| !r.is_empty()))
        .collect();
    let mut available: Vec<String> = Vec::new();
    for f in &parts {
        for (k, v) in &f.properties {
            if !skip.contains(&k.as_str())
                && !internal(k)
                && !v.trim().is_empty()
                && !available.contains(k)
            {
                available.push(k.clone());
            }
        }
    }
    let has_value = parts
        .iter()
        .any(|f| f.value.as_ref().is_some_and(|v| !v.trim().is_empty()));
    let has_fp = parts.iter().any(|f| !f.lib_id.trim().is_empty());
    let mut notes = Vec::new();
    // Fields that every part carries: what can fill a column whole.
    let complete: Vec<String> = available
        .iter()
        .filter(|k| {
            parts
                .iter()
                .all(|f| f.properties.get(*k).is_some_and(|v| !v.trim().is_empty()))
        })
        .cloned()
        .collect();
    let (value_field, n1) = pick_field(
        &mapping.value,
        "value",
        has_value,
        &available,
        &complete,
        VALUE_FIELDS,
    );
    let (fp_field, n2) = pick_field(
        &mapping.footprint,
        "footprint",
        has_fp,
        &available,
        &complete,
        FOOTPRINT_FIELDS,
    );
    notes.extend(n1);
    notes.extend(n2);
    // Some parts have a value and some do not: kdraft fills nothing in
    // (it never overrides what the board gives), but says that a field
    // could, because that is the usual reason a column looks half empty.
    if mapping.value.is_auto() && value_field.is_none() && !parts.is_empty() {
        let empty = parts
            .iter()
            .filter(|f| f.value.as_ref().is_none_or(|v| v.trim().is_empty()))
            .count();
        if empty as f64 > parts.len() as f64 * EMPTY_SHARE {
            if let Some(f) =
                best_field(&complete, VALUE_FIELDS).or_else(|| best_field(&available, VALUE_FIELDS))
            {
                notes.push(format!(
                    "{empty} of {} parts have no value of their own; the field \"{f}\" could fill the column (Value from, in the Table section)",
                    parts.len()
                ));
            }
        }
    }
    // The grouping: which keys make one line. A part whose grouping
    // field is empty is never merged with others (it would be merged by
    // what the board does not say), so its key ends with its reference.
    let group = mapping.group_keys();
    let default_group = mapping.groups_by_default();
    for g in &group {
        if let Some(f) = g.strip_prefix(FIELD_PREFIX) {
            if !available.iter().any(|a| norm_field(a) == norm_field(f)) {
                notes.push(format!(
                    "the BOM groups by the field \"{f}\", which this board does not have; every part that has no {f} is a line of its own{}",
                    field_list(&available)
                ));
            }
        }
    }
    type Group = (Vec<String>, BTreeMap<String, Vec<String>>, BomLine);
    let mut groups: Vec<(String, Group)> = Vec::new();
    let mut columns: Vec<String> = Vec::new();
    for f in &parts {
        let r = f.reference.clone().unwrap_or_default();
        let fields: Vec<(String, String)> = f
            .properties
            .iter()
            .filter(|(k, v)| !skip.contains(&k.as_str()) && !internal(k) && !v.trim().is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (k, _) in &fields {
            if !columns.contains(k) {
                columns.push(k.clone());
            }
        }
        let field_of = |name: &str| {
            fields
                .iter()
                .find(|(n, _)| norm_field(n) == norm_field(name))
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let pick = |field: &Option<String>, own: String| match field {
            Some(k) => field_of(k),
            None => own,
        };
        let value = pick(&value_field, f.value.clone().unwrap_or_default());
        let footprint = pick(&fp_field, f.lib_id.clone());
        let dnp = f.attributes.dnp;
        let mount = f.attributes.mount.as_str();
        let side = f.side.as_str();
        let key = group_key(
            &group,
            default_group,
            &value,
            &footprint,
            dnp,
            mount,
            side,
            &field_of,
            &r,
        );
        let line = BomLine {
            refs: Vec::new(),
            qty: 0,
            value,
            footprint,
            dnp,
            fields: BTreeMap::new(),
            key: (!default_group).then(|| key.clone()),
            mount: String::new(),
            side: String::new(),
        };
        let g = match groups.iter().position(|(k, _)| *k == key) {
            Some(i) => &mut groups[i].1,
            None => {
                groups.push((key, (Vec::new(), BTreeMap::new(), line)));
                &mut groups.last_mut().expect("just pushed").1
            }
        };
        g.0.push(r);
        // Mount type and side travel with the group, so a filter can
        // pick lines by them; a group that mixes them says both.
        for (k, v) in [("mount", mount), ("side", side)] {
            let vals = g.1.entry(format!("\u{1}{k}")).or_default();
            if !vals.contains(&v.to_string()) {
                vals.push(v.to_string());
            }
        }
        for (k, v) in fields {
            let vals = g.1.entry(k).or_default();
            if !vals.contains(&v) {
                vals.push(v);
            }
        }
    }
    // The fields a BOM is usually read by first, the rest by name.
    columns.sort_by_key(|c| (field_rank(c), c.clone()));
    let mut lines: Vec<BomLine> = groups
        .into_iter()
        .map(|(_, (mut refs, mut fields, line))| {
            sort_refs(&mut refs);
            refs.dedup();
            let take = |f: &mut BTreeMap<String, Vec<String>>, k: &str| {
                f.remove(&format!("\u{1}{k}"))
                    .map(|v| v.join(", "))
                    .unwrap_or_default()
            };
            let mount = take(&mut fields, "mount");
            let side = take(&mut fields, "side");
            BomLine {
                qty: refs.len(),
                refs,
                fields: fields.into_iter().map(|(k, v)| (k, v.join(", "))).collect(),
                mount,
                side,
                ..line
            }
        })
        .collect();
    sort_lines(&mut lines);
    Bom {
        source: BomSource::Pcb,
        lines,
        extra_columns: columns,
        notes,
    }
}

/// Lines ordered by their first reference (natural order), DNP last.
pub fn sort_lines(lines: &mut [BomLine]) {
    lines.sort_by(|a, b| {
        a.dnp.cmp(&b.dnp).then_with(|| {
            ref_key(a.refs.first().map_or("", String::as_str))
                .cmp(&ref_key(b.refs.first().map_or("", String::as_str)))
        })
    });
}

/// Splits one CSV line (`,` or the given delimiter; `"` quoting with `""`
/// escapes). Tolerant: an unterminated quote runs to the end.
pub fn csv_fields(line: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            quoted = true;
        } else if c == delim {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out.into_iter().map(|s| s.trim().to_string()).collect()
}

fn find_col(header: &[String], names: &[&str]) -> Option<usize> {
    header.iter().position(|h| {
        let h = h
            .trim_start_matches("${")
            .trim_end_matches('}')
            .to_ascii_lowercase();
        names.iter().any(|n| h == *n)
    })
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BomError {
    #[error("BOM CSV has no header line")]
    Empty,
    #[error("BOM CSV has no reference column (header: {0})")]
    NoReferences(String),
}

/// Parses the CSV written by `kicad-cli sch export bom` as kdraft asks for
/// it (references, value, footprint, quantity, DNP; any extra columns).
/// Column names are matched loosely (`Refs`/`Reference`, `Qty`/
/// `QUANTITY`/`${QUANTITY}`, ...). Reference lists may use `,` or spaces
/// and ranges `R1-R4`, which are expanded. Groups are kept as exported.
pub fn parse_csv(text: &str) -> Result<Bom, BomError> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header_line = lines.next().ok_or(BomError::Empty)?;
    let delim = if header_line.contains(';') && !header_line.contains(',') {
        ';'
    } else if header_line.contains('\t') && !header_line.contains(',') {
        '\t'
    } else {
        ','
    };
    let header = csv_fields(header_line, delim);
    let ci = find_col(&header, &["refs", "reference", "references", "designator"])
        .ok_or_else(|| BomError::NoReferences(header_line.to_string()))?;
    let vi = find_col(&header, &["value"]);
    let fi = find_col(&header, &["footprint"]);
    let qi = find_col(&header, &["qty", "quantity"]);
    let di = find_col(&header, &["dnp", "do not populate"]);
    let known = [Some(ci), vi, fi, qi, di];
    let extra: Vec<(usize, String)> = header
        .iter()
        .enumerate()
        .filter(|(i, _)| !known.contains(&Some(*i)))
        .map(|(i, h)| (i, h.clone()))
        .collect();
    let mut out = Vec::new();
    for l in lines {
        let f = csv_fields(l, delim);
        let get = |i: Option<usize>| i.and_then(|i| f.get(i)).cloned().unwrap_or_default();
        let mut refs = expand_refs(&get(Some(ci)));
        if refs.is_empty() {
            continue;
        }
        sort_refs(&mut refs);
        let qty = get(qi).parse().unwrap_or(refs.len());
        let dnp_s = get(di).to_ascii_lowercase();
        let dnp = !dnp_s.is_empty() && !matches!(dnp_s.as_str(), "0" | "no" | "false" | "-");
        out.push(BomLine {
            key: None,
            mount: String::new(),
            side: String::new(),
            refs,
            qty,
            value: get(vi),
            footprint: get(fi),
            dnp,
            fields: extra
                .iter()
                .map(|(i, h)| (h.clone(), f.get(*i).cloned().unwrap_or_default()))
                .collect(),
        });
    }
    Ok(Bom {
        source: BomSource::Schematic,
        lines: out,
        extra_columns: extra.into_iter().map(|(_, h)| h).collect(),
        notes: Vec::new(),
    })
}

/// Applies `mapping` to a BOM that came grouped from elsewhere (the
/// schematic export, an ODB++ job's own BOM files): the cells of a
/// built-in column are taken from a field, and the note says so. The
/// lines are left as they were exported, so the grouping does not
/// follow the mapping here; only the PCB fallback regroups
/// ([`from_board_with`]).
pub fn apply_mapping(bom: &mut Bom, mapping: &BomMapping) {
    if !mapping.groups_by_default() {
        let n = "this BOM comes grouped from outside kdraft (the schematic export or the job's own BOM), so the grouping set here does not apply to it".to_string();
        if !bom.notes.contains(&n) {
            bom.notes.push(n);
        }
    }
    if mapping.is_default() && bom.lines.iter().any(|l| !l.value.trim().is_empty()) {
        return;
    }
    let available = bom.fields();
    let has_value = bom.lines.iter().any(|l| !l.value.trim().is_empty());
    let has_fp = bom.lines.iter().any(|l| !l.footprint.trim().is_empty());
    let complete: Vec<String> = available
        .iter()
        .filter(|k| {
            bom.lines
                .iter()
                .all(|l| l.fields.get(*k).is_some_and(|v| !v.trim().is_empty()))
        })
        .cloned()
        .collect();
    let (value_field, n1) = pick_field(
        &mapping.value,
        "value",
        has_value,
        &available,
        &complete,
        VALUE_FIELDS,
    );
    let (fp_field, n2) = pick_field(
        &mapping.footprint,
        "footprint",
        has_fp,
        &available,
        &complete,
        FOOTPRINT_FIELDS,
    );
    for n in [n1, n2].into_iter().flatten() {
        if !bom.notes.contains(&n) {
            bom.notes.push(n);
        }
    }
    if value_field.is_none() && fp_field.is_none() {
        return;
    }
    for l in &mut bom.lines {
        if let Some(k) = &value_field {
            l.value = l.fields.get(k).cloned().unwrap_or_default();
        }
        if let Some(k) = &fp_field {
            l.footprint = l.fields.get(k).cloned().unwrap_or_default();
        }
    }
}

/// `R1,R2 R5-R7` -> R1, R2, R5, R6, R7.
fn expand_refs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tok in s
        .split([',', ' ', ';'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        if let Some((a, b)) = tok.split_once('-') {
            let (pa, na, sa) = ref_key(a);
            let (pb, nb, sb) = ref_key(b);
            if pa == pb
                && sa.is_empty()
                && sb.is_empty()
                && nb >= na
                && nb - na < 10_000
                && !pa.is_empty()
            {
                for n in na..=nb {
                    out.push(format!("{pa}{n}"));
                }
                continue;
            }
        }
        out.push(tok.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_parse_with_quotes_ranges_and_dnp() {
        let csv = "\"Refs\",\"Value\",\"Footprint\",\"Qty\",\"DNP\",\"MPN\"\n\
                   \"R1,R2,R10\",\"10k\",\"Resistor_SMD:R_0603\",\"3\",\"\",\"RC0603\"\n\
                   \"C1-C3\",\"100n, 50V\",\"C_0402\",\"3\",\"\",\"\"\n\
                   \"U1\",\"MCU \"\"rev B\"\"\",\"QFN\",\"1\",\"DNP\",\"X\"\n";
        let b = parse_csv(csv).unwrap();
        assert_eq!(b.lines.len(), 3);
        assert_eq!(b.lines[0].refs, vec!["R1", "R2", "R10"]);
        assert_eq!(b.lines[1].refs, vec!["C1", "C2", "C3"]);
        assert_eq!(b.lines[1].value, "100n, 50V");
        assert_eq!(b.lines[2].value, "MCU \"rev B\"");
        assert!(b.lines[2].dnp && !b.lines[0].dnp);
        assert_eq!(b.extra_columns, vec!["MPN"]);
        assert_eq!(b.lines[0].fields["MPN"], "RC0603");
        assert!(parse_csv("").is_err());
        assert!(parse_csv("a,b\n1,2").is_err());
    }

    #[test]
    fn wrapping_and_numbers() {
        let refs: Vec<String> = (1..=40)
            .filter(|n| n % 3 != 0)
            .map(|n| format!("C{n}"))
            .collect();
        let w = wrap_refs(&refs, 20);
        assert!(w.len() > 1);
        assert!(w.iter().all(|l| l.len() <= 20), "{w:?}");
        assert_eq!(
            w.join(" ").matches('C').count(),
            compress_refs(&refs).len()
                + compress_refs(&refs)
                    .iter()
                    .filter(|p| p.contains('-'))
                    .count()
        );
        let line = |v: &str| BomLine {
            refs: vec!["R1".into()],
            qty: 1,
            value: v.into(),
            footprint: "F".into(),
            dnp: false,
            fields: BTreeMap::new(),
            key: None,
            mount: String::new(),
            side: String::new(),
        };
        let lines = vec![line("a"), line("b"), line("c")];
        let mut stored = BTreeMap::new();
        stored.insert("b|F".to_string(), 7);
        assert_eq!(number_lines(&lines, &stored), vec![8, 7, 9]);
    }

    #[test]
    fn ranges() {
        let r: Vec<String> = ["R1", "R2", "R3", "R4", "R7", "R9", "R10", "C1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(compress_refs(&r), vec!["R1-R4", "R7", "R9", "R10", "C1"]);
        let mut s: Vec<String> = ["R10", "R2", "C3", "R1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        sort_refs(&mut s);
        assert_eq!(s, vec!["C3", "R1", "R2", "R10"]);
    }

    fn bom_board() -> Board {
        Board::load(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/kicad9-bom.kicad_pcb"),
        )
        .unwrap()
    }

    #[test]
    fn a_kicad_boards_own_part_fields_reach_the_bom() {
        let b = bom_board();
        let bom = from_board(&b);
        // The fields a KiCad footprint carries are columns of their own.
        assert!(
            bom.fields().contains(&"MPN".to_string()),
            "{:?}",
            bom.fields()
        );
        assert!(bom.fields().contains(&"Part Number".to_string()));
        assert!(bom.fields().contains(&"Manufacturer".to_string()));
        // The mounting hole is out, the DNP part is on a line of its own.
        let refs: Vec<&str> = bom
            .lines
            .iter()
            .flat_map(|l| l.refs.iter().map(String::as_str))
            .collect();
        assert!(!refs.contains(&"H1"), "{refs:?}");
        let dnp: Vec<&str> = bom
            .lines
            .iter()
            .filter(|l| l.dnp)
            .flat_map(|l| l.refs.iter().map(String::as_str))
            .collect();
        assert_eq!(dnp, vec!["U2"]);
        // Mount type and side travel with the line, for filters.
        let r1 = bom
            .lines
            .iter()
            .find(|l| l.refs.contains(&"R1".to_string()))
            .unwrap();
        assert_eq!((r1.mount.as_str(), r1.side.as_str()), ("smd", "front"));
        assert_eq!(r1.qty, 2, "R1 and R2 are one line");
        let r4 = bom
            .lines
            .iter()
            .find(|l| l.refs.contains(&"R4".to_string()))
            .unwrap();
        assert_eq!(r4.side, "back");
    }

    #[test]
    fn a_column_with_nothing_of_its_own_is_filled_from_a_field() {
        let mut b = bom_board();
        // A board that gives no value at all, as some Altium ODB++ jobs
        // and KiCad boards without schematics do.
        for f in &mut b.footprints {
            f.value = None;
        }
        let bom = from_board(&b);
        // MPN is on every part; Part Number is not, so MPN fills it.
        assert!(
            bom.notes.iter().any(|n| n.contains("\"MPN\"")),
            "{:?}",
            bom.notes
        );
        assert!(
            bom.lines.iter().all(|l| !l.value.trim().is_empty()),
            "every line has a value now"
        );
        // Pinned to the column's own text: empty, and said so.
        let own = from_board_with(
            &b,
            &BomMapping {
                value: FieldSource::Own,
                ..Default::default()
            },
        );
        assert!(own.lines.iter().all(|l| l.value.is_empty()));
        assert!(own.notes.is_empty(), "{:?}", own.notes);
        // A field by name, loosely matched.
        let named = from_board_with(
            &b,
            &BomMapping {
                value: FieldSource::Field("part number".into()),
                ..Default::default()
            },
        );
        let u1 = named
            .lines
            .iter()
            .find(|l| l.refs.contains(&"U1".to_string()))
            .unwrap();
        assert_eq!(u1.value, "PN-LVC2G14");
        // A field the board does not have: nothing invented, and said.
        let missing = from_board_with(
            &b,
            &BomMapping {
                value: FieldSource::Field("Nope".into()),
                ..Default::default()
            },
        );
        assert!(
            missing.notes.iter().any(|n| n.contains("does not have")),
            "{:?}",
            missing.notes
        );
    }

    #[test]
    fn some_parts_without_a_value_are_only_reported() {
        // Some parts have a value and some do not: kdraft fills nothing
        // in, but says a field could.
        let mut b = bom_board();
        for f in &mut b.footprints {
            if f.reference.as_deref().is_some_and(|r| r.starts_with('R')) {
                f.value = None;
            }
        }
        let bom = from_board(&b);
        assert!(bom.lines.iter().any(|l| l.value.is_empty()));
        assert!(
            bom.notes
                .iter()
                .any(|n| n.contains("no value of their own") && n.contains("could fill")),
            "{:?}",
            bom.notes
        );
    }

    #[test]
    fn the_grouping_is_the_users_to_choose() {
        let b = bom_board();
        let group = |keys: Option<Vec<&str>>| {
            from_board_with(
                &b,
                &BomMapping {
                    group: keys.map(|k| k.iter().map(|x| x.to_string()).collect()),
                    ..Default::default()
                },
            )
        };
        let def = group(None);
        // No grouping: one line per part.
        let none = group(Some(vec![]));
        assert_eq!(none.lines.len(), 11);
        assert!(none.lines.iter().all(|l| l.qty == 1));
        // By value alone: the two 100n capacitors join whatever their
        // package, the two 10k resistors too.
        let by_value = group(Some(vec!["value"]));
        assert!(by_value.lines.len() < def.lines.len());
        // By a field: parts that differ in it are separate lines, and a
        // part that has no such field stays alone.
        let by_mpn = group(Some(vec!["field:MPN"]));
        let c = by_mpn
            .lines
            .iter()
            .find(|l| l.refs.contains(&"C1".to_string()))
            .unwrap();
        assert_eq!(c.qty, 2, "C1 and C2 share an MPN");
        let by_pn = group(Some(vec!["field:Part Number"]));
        let c2 = by_pn
            .lines
            .iter()
            .find(|l| l.refs.contains(&"C2".to_string()))
            .unwrap();
        assert_eq!(
            c2.qty, 1,
            "C2 has no Part Number, so it is not merged with C1"
        );
        // The default grouping writes the keys documents already store.
        assert!(def.lines.iter().all(|l| l.key.is_none()));
        assert!(def.lines[0].key().contains('|'));
    }

    #[test]
    fn filters_choose_lines_and_say_what_they_are() {
        let b = bom_board();
        let bom = from_board(&b);
        let pick = |conds: &[&str]| {
            let c = parse_filter(&conds.iter().map(|x| x.to_string()).collect::<Vec<_>>());
            bom.lines
                .iter()
                .filter(|l| passes(l, &c))
                .map(|l| l.refs.join("+"))
                .collect::<Vec<_>>()
        };
        let smd = pick(&["mount=smd"]);
        let tht = pick(&["mount=through_hole"]);
        assert!(smd.iter().any(|r| r.contains("R1")));
        assert!(tht.iter().any(|r| r.contains("J1")));
        assert!(!smd.iter().any(|r| r.contains("J1")));
        // Every part is in one of the two, none in both.
        let all: usize = bom.lines.len();
        assert_eq!(smd.len() + tht.len(), all);
        assert!(pick(&["dnp=no"]).iter().all(|r| !r.contains("U2")));
        assert!(pick(&["value~100n"]).iter().all(|r| r.contains('C')));
        assert!(!pick(&["field:Part Number!="]).is_empty());
        assert_eq!(pick(&["side=back"]).len(), 1);
        // The text form round trips, and reads as a table title.
        let c = BomCond::parse("mount=smd").unwrap();
        assert_eq!(c.as_text(), "mount=smd");
        assert_eq!(c.label(), "SMD");
        assert_eq!(BomCond::parse("dnp=no").unwrap().label(), "FITTED");
        assert_eq!(
            filter_label(&parse_filter(&["mount=smd".into(), "dnp=no".into()])),
            Some("SMD, FITTED".to_string())
        );
        // What cannot be a condition is refused, not ignored.
        assert!(cond_error("mount=smd").is_none());
        assert!(cond_error("mount").is_some());
        assert!(cond_error("qty=3").is_some());
        assert!(cond_error("refs~R1").is_some());
    }

    #[test]
    fn item_numbers_survive_a_regrouping_as_far_as_they_can() {
        let b = bom_board();
        let old = from_board(&b);
        let stored: BTreeMap<String, usize> = old
            .lines
            .iter()
            .enumerate()
            .map(|(i, l)| (l.key(), i + 1))
            .collect();
        let new = from_board_with(
            &b,
            &BomMapping {
                group: Some(vec!["value".into()]),
                ..Default::default()
            },
        );
        let carried = carry_numbers(&old.lines, &stored, &new.lines);
        // Every new line that shares a part with an old one keeps a
        // number, and no number is used twice.
        let mut seen: Vec<usize> = carried.values().copied().collect();
        let before = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), before, "numbers are not shared");
        assert!(carried.len() >= new.lines.len() - 1, "{carried:?}");
        let nums = number_lines(&new.lines, &carried);
        assert_eq!(nums.len(), new.lines.len());
    }

    #[test]
    fn fallback_from_fixture() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/kicad9-minimal.kicad_pcb");
        let b = Board::load(p).unwrap();
        let bom = from_board(&b);
        assert_eq!(bom.source, BomSource::Pcb);
        let refs: Vec<&str> = bom
            .lines
            .iter()
            .flat_map(|l| l.refs.iter().map(String::as_str))
            .collect();
        assert!(refs.contains(&"R1"), "{refs:?}");
        // Mounting holes are excluded from the BOM in the fixture.
        assert!(!refs.contains(&"H1"), "{refs:?}");
    }
}
