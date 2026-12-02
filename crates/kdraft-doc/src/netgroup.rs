//! Net groups: named sets of nets drawn in one colour in views that show
//! copper (voltage groups such as mains, 24 V, SELV), and each view's net
//! colour setting.
//!
//! Members are net name patterns (`*` any run, `?` one character, whole
//! name, case-sensitive like KiCad's net names) and KiCad net classes.
//! A net that matches several groups belongs to the first in list order.
//!
//! File form, in the document:
//! `(net_groups (group (name "Mains") (color "#D62728") (label "230 V AC")
//!   (net "/ac/*") (class "Mains")))`
//! and in a view: `(net_colors (mode highlight) (group "Mains") (rest
//! "#D9D9D9") (hide_rest yes))`.

use std::collections::{BTreeMap, HashMap};

use kdraft_sexpr::Value;

use crate::model::{Document, View};
use crate::style::Rgba;

pub const NET_GROUPS: &str = "net_groups";
pub const NET_COLORS: &str = "net_colors";

/// Default colour of copper that belongs to no chosen group.
pub const REST_DEFAULT: Rgba = Rgba::rgb(0xD9, 0xD9, 0xD9);

/// Distinct group colours, each at least 3:1 against white.
pub const GROUP_COLORS: [Rgba; 10] = [
    Rgba::rgb(0xD6, 0x27, 0x28),
    Rgba::rgb(0x1F, 0x5F, 0xBF),
    Rgba::rgb(0x2E, 0x7D, 0x32),
    Rgba::rgb(0x8E, 0x24, 0xAA),
    Rgba::rgb(0xB2, 0x5B, 0x00),
    Rgba::rgb(0x00, 0x83, 0x8F),
    Rgba::rgb(0xC2, 0x18, 0x5B),
    Rgba::rgb(0x5D, 0x40, 0x37),
    Rgba::rgb(0x45, 0x5A, 0x64),
    Rgba::rgb(0x6A, 0x7D, 0x00),
];

#[derive(Debug, Clone, PartialEq)]
pub struct NetGroup {
    pub name: String,
    pub color: Rgba,
    /// Free text shown in legends, e.g. `230 V AC`.
    pub label: Option<String>,
    /// Net name patterns.
    pub nets: Vec<String>,
    /// KiCad net class names.
    pub classes: Vec<String>,
    pub extra: Vec<Value>,
}

impl NetGroup {
    pub fn new(name: &str, color: Rgba) -> NetGroup {
        NetGroup {
            name: name.to_string(),
            color,
            label: None,
            nets: Vec::new(),
            classes: Vec::new(),
            extra: Vec::new(),
        }
    }

    /// Whether `net` (with its classes) is a member.
    pub fn matches(&self, net: &str, classes: &[String]) -> bool {
        self.nets
            .iter()
            .any(|p| kdraft_sheet::net_pattern_match(p, net))
            || self.classes.iter().any(|c| classes.contains(c))
    }

    fn from_value(v: &Value) -> Option<NetGroup> {
        let text = |h: &str| {
            v.find(h)
                .and_then(|x| x.args().first())
                .and_then(Value::atom_text)
        };
        let name = text("name")?.to_string();
        let mut g = NetGroup::new(
            &name,
            text("color")
                .and_then(Rgba::parse)
                .unwrap_or(GROUP_COLORS[0]),
        );
        g.label = text("label").map(str::to_string);
        for c in v.args() {
            let a = c.args().first().and_then(Value::atom_text);
            match (c.head(), a) {
                (Some("name" | "color" | "label"), _) => {}
                (Some("net"), Some(p)) => g.nets.push(p.to_string()),
                (Some("class"), Some(p)) => g.classes.push(p.to_string()),
                _ => g.extra.push(c.clone()),
            }
        }
        Some(g)
    }

    fn to_value(&self) -> Value {
        let mut o = vec![
            Value::node("name", [Value::str(&self.name)]),
            Value::node("color", [Value::str(self.color.to_string())]),
        ];
        if let Some(l) = &self.label {
            o.push(Value::node("label", [Value::str(l)]));
        }
        for n in &self.nets {
            o.push(Value::node("net", [Value::str(n)]));
        }
        for c in &self.classes {
            o.push(Value::node("class", [Value::str(c)]));
        }
        o.extend(self.extra.iter().cloned());
        Value::node("group", o)
    }
}

impl Document {
    /// The document's net groups, in order.
    pub fn net_groups(&self) -> Vec<NetGroup> {
        self.extra
            .iter()
            .find(|v| v.is(NET_GROUPS))
            .map(|v| v.args().iter().filter_map(NetGroup::from_value).collect())
            .unwrap_or_default()
    }

    pub fn set_net_groups(&mut self, groups: &[NetGroup]) {
        let at = self.extra.iter().position(|v| v.is(NET_GROUPS));
        self.extra.retain(|v| !v.is(NET_GROUPS));
        if groups.is_empty() {
            return;
        }
        let v = Value::node(NET_GROUPS, groups.iter().map(NetGroup::to_value));
        let i = at.unwrap_or(self.extra.len()).min(self.extra.len());
        self.extra.insert(i, v);
    }
}

/// Whether a net is found by the text typed into a net search field.
///
/// Every word of `query` has to match, ignoring case: a plain word is
/// looked for in the net's name and in the names of its net classes,
/// `class:WORD` in the classes only. A net without a class is in
/// "Default". An empty query finds everything.
pub fn search_matches(query: &str, net: &str, classes: &[String]) -> bool {
    let name = net.to_lowercase();
    let in_class = |word: &str| {
        if classes.is_empty() {
            "default".contains(word)
        } else {
            classes.iter().any(|c| c.to_lowercase().contains(word))
        }
    };
    query
        .to_lowercase()
        .split_whitespace()
        .all(|term| match term.strip_prefix("class:") {
            Some(word) => in_class(word),
            None => name.contains(term) || in_class(term),
        })
}

/// A view's net colour mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetMode {
    /// The layer's own colour.
    #[default]
    Off,
    /// The chosen groups in their colours over the layer: other copper
    /// keeps the layer's own colour.
    Overlay,
    /// The chosen groups in their colours, other copper in the rest colour.
    Highlight,
    /// Every group in its colour, ungrouped copper in the rest colour.
    All,
}

impl NetMode {
    pub fn as_str(self) -> &'static str {
        match self {
            NetMode::Off => "off",
            NetMode::Overlay => "overlay",
            NetMode::Highlight => "highlight",
            NetMode::All => "all",
        }
    }

    pub fn parse(s: &str) -> Option<NetMode> {
        match s {
            "off" => Some(NetMode::Off),
            "overlay" => Some(NetMode::Overlay),
            "highlight" => Some(NetMode::Highlight),
            "all" => Some(NetMode::All),
            _ => None,
        }
    }

    /// Whether the view's list of chosen groups decides what is coloured
    /// (overlay and highlight), as opposed to none or all of them.
    pub fn picks_groups(self) -> bool {
        matches!(self, NetMode::Overlay | NetMode::Highlight)
    }

    /// Whether other copper keeps the colour of its layer.
    pub fn keeps_layer_color(self) -> bool {
        self == NetMode::Overlay
    }
}

/// A view's net colour settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NetColors {
    pub mode: NetMode,
    /// Groups shown in overlay and highlight mode (by name).
    pub groups: Vec<String>,
    /// Colour of other copper in highlight and all mode; `None` is
    /// [`REST_DEFAULT`]. Overlay mode uses the layer's colour instead.
    pub rest: Option<Rgba>,
    /// Do not draw other copper at all (highlight and all mode).
    pub hide_rest: bool,
    pub extra: Vec<Value>,
}

impl NetColors {
    pub fn is_default(&self) -> bool {
        *self == NetColors::default()
    }

    pub fn rest_color(&self) -> Rgba {
        self.rest.unwrap_or(REST_DEFAULT)
    }

    /// Whether group `name` is drawn in its colour.
    pub fn shows(&self, name: &str) -> bool {
        match self.mode {
            NetMode::Off => false,
            NetMode::All => true,
            NetMode::Overlay | NetMode::Highlight => self.groups.iter().any(|g| g == name),
        }
    }

    pub fn from_value(v: &Value) -> NetColors {
        let mut o = NetColors::default();
        for c in v.args() {
            let a = c.args().first().and_then(Value::atom_text);
            match (c.head(), a) {
                (Some("mode"), Some(m)) if NetMode::parse(m).is_some() => {
                    o.mode = NetMode::parse(m).unwrap_or_default();
                }
                (Some("group"), Some(g)) => o.groups.push(g.to_string()),
                (Some("rest"), Some(r)) if Rgba::parse(r).is_some() => o.rest = Rgba::parse(r),
                (Some("hide_rest"), Some(h)) => o.hide_rest = matches!(h, "yes" | "true"),
                _ => o.extra.push(c.clone()),
            }
        }
        o
    }

    pub fn to_value(&self) -> Option<Value> {
        if self.is_default() {
            return None;
        }
        let mut o = vec![Value::node("mode", [Value::sym(self.mode.as_str())])];
        for g in &self.groups {
            o.push(Value::node("group", [Value::str(g)]));
        }
        if let Some(r) = self.rest {
            o.push(Value::node("rest", [Value::str(r.to_string())]));
        }
        if self.hide_rest {
            o.push(Value::node("hide_rest", [Value::sym("yes")]));
        }
        o.extend(self.extra.iter().cloned());
        Some(Value::node(NET_COLORS, o))
    }
}

impl View {
    pub fn net_colors(&self) -> NetColors {
        self.extra
            .iter()
            .find(|v| v.is(NET_COLORS))
            .map(NetColors::from_value)
            .unwrap_or_default()
    }

    pub fn set_net_colors(&mut self, nc: &NetColors) {
        let at = self.extra.iter().position(|v| v.is(NET_COLORS));
        self.extra.retain(|v| !v.is(NET_COLORS));
        if let Some(v) = nc.to_value() {
            let i = at.unwrap_or(self.extra.len()).min(self.extra.len());
            self.extra.insert(i, v);
        }
    }

    /// Whether this view could colour copper by net (it shows a copper
    /// layer).
    pub fn shows_copper(&self) -> bool {
        self.layers.iter().any(|l| l.ends_with(".Cu"))
    }
}

/// Group membership of a board's nets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Assignment {
    /// Net name to group index (first matching group).
    pub group_of: HashMap<String, usize>,
    /// Nets per group, sorted.
    pub members: Vec<Vec<String>>,
    /// Nets that match more than one group: net, group names in order.
    pub conflicts: Vec<(String, Vec<String>)>,
    /// Groups that match no net.
    pub empty: Vec<String>,
    /// (group, class) for classes the project does not define.
    pub missing_classes: Vec<(String, String)>,
}

/// Assigns `nets` to `groups`. `classes_of` gives a net's KiCad classes;
/// `known_classes` the classes the project defines (`None`: no project).
pub fn assign(
    groups: &[NetGroup],
    nets: &[String],
    classes_of: &dyn Fn(&str) -> Vec<String>,
    known_classes: Option<&[String]>,
) -> Assignment {
    let mut a = Assignment {
        members: vec![Vec::new(); groups.len()],
        ..Default::default()
    };
    for net in nets {
        let cls = classes_of(net);
        let hits: Vec<usize> = groups
            .iter()
            .enumerate()
            .filter(|(_, g)| g.matches(net, &cls))
            .map(|(i, _)| i)
            .collect();
        if let Some(&first) = hits.first() {
            a.group_of.insert(net.clone(), first);
            a.members[first].push(net.clone());
        }
        if hits.len() > 1 {
            a.conflicts.push((
                net.clone(),
                hits.iter().map(|&i| groups[i].name.clone()).collect(),
            ));
        }
    }
    for m in &mut a.members {
        m.sort();
    }
    for (g, m) in groups.iter().zip(&a.members) {
        if m.is_empty() {
            a.empty.push(g.name.clone());
        }
        for c in &g.classes {
            if !known_classes.is_some_and(|k| k.contains(c)) {
                a.missing_classes.push((g.name.clone(), c.clone()));
            }
        }
    }
    a
}

/// The KiCad net classes of a board's nets, from its project file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetClasses {
    /// Classes the project defines; `None` when there is no project.
    pub known: Option<Vec<String>>,
    /// Classes per net (assignments and patterns); nets in `Default` only
    /// are absent.
    pub by_net: HashMap<String, Vec<String>>,
}

impl NetClasses {
    pub fn of(&self, net: &str) -> Vec<String> {
        self.by_net.get(net).cloned().unwrap_or_default()
    }

    /// From a project for the given nets.
    pub fn from_project(p: &kdraft_sheet::Project, nets: &[String]) -> NetClasses {
        NetClasses {
            known: Some(p.net_classes.clone()),
            by_net: nets
                .iter()
                .filter_map(|n| {
                    let c = p.classes_of(n);
                    (!c.is_empty()).then(|| (n.clone(), c))
                })
                .collect(),
        }
    }

    /// [`assign`] with these classes.
    pub fn assign(&self, groups: &[NetGroup], nets: &[String]) -> Assignment {
        assign(groups, nets, &|n| self.of(n), self.known.as_deref())
    }
}

/// A colour for a new group: the first of [`GROUP_COLORS`] not in use.
pub fn next_color(groups: &[NetGroup]) -> Rgba {
    GROUP_COLORS
        .iter()
        .copied()
        .find(|c| groups.iter().all(|g| g.color != *c))
        .unwrap_or(GROUP_COLORS[groups.len() % GROUP_COLORS.len()])
}

/// One group per net class (except `Default`), in class order, appended
/// to `groups` for classes that have no group of the same name yet.
pub fn groups_from_classes(groups: &[NetGroup], classes: &[String]) -> Vec<NetGroup> {
    let mut out = groups.to_vec();
    for c in classes.iter().filter(|c| c.as_str() != "Default") {
        if out.iter().any(|g| &g.name == c) {
            continue;
        }
        let mut g = NetGroup::new(c, next_color(&out));
        g.classes.push(c.clone());
        out.push(g);
    }
    out
}

/// Group names used by views, in document group order (for legends).
pub fn used_groups(doc: &Document, views: &[&View]) -> Vec<String> {
    let all = doc.net_groups();
    let mut used: BTreeMap<usize, String> = BTreeMap::new();
    for v in views {
        let nc = v.net_colors();
        for (i, g) in all.iter().enumerate() {
            if nc.shows(&g.name) {
                used.insert(i, g.name.clone());
            }
        }
    }
    used.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(name: &str, nets: &[&str], classes: &[&str]) -> NetGroup {
        let mut g = NetGroup::new(name, GROUP_COLORS[0]);
        g.nets = nets.iter().map(|s| s.to_string()).collect();
        g.classes = classes.iter().map(|s| s.to_string()).collect();
        g
    }

    #[test]
    fn search_looks_in_names_and_classes() {
        let none: Vec<String> = Vec::new();
        let mains = vec!["Mains".to_string(), "HV".to_string()];
        // Empty finds everything; plain words look in name and classes.
        assert!(search_matches("", "/ac/L", &mains));
        assert!(search_matches("  ", "GND", &none));
        assert!(search_matches("ac", "/ac/L", &none));
        assert!(search_matches("AC/l", "/ac/L", &none));
        assert!(search_matches("mains", "/ac/L", &mains));
        assert!(!search_matches("mains", "/ac/L", &none));
        // class: looks in classes only.
        assert!(search_matches("class:hv", "/ac/L", &mains));
        assert!(!search_matches("class:ac", "/ac/L", &mains));
        // A net without a class is in Default.
        assert!(search_matches("class:default", "GND", &none));
        assert!(search_matches("class:def", "GND", &none));
        assert!(!search_matches("class:default", "/ac/L", &mains));
        // Every word has to match.
        assert!(search_matches("class:mains /ac", "/ac/L", &mains));
        assert!(!search_matches("class:mains gnd", "/ac/L", &mains));
    }

    #[test]
    fn overlay_uses_the_group_list_and_round_trips() {
        let nc = NetColors {
            mode: NetMode::Overlay,
            groups: vec!["Mains".to_string()],
            ..NetColors::default()
        };
        assert!(nc.shows("Mains"));
        assert!(!nc.shows("24V"));
        assert!(NetMode::Overlay.picks_groups() && NetMode::Highlight.picks_groups());
        assert!(!NetMode::All.picks_groups() && !NetMode::Off.picks_groups());
        assert!(NetMode::Overlay.keeps_layer_color());
        assert!(!NetMode::Highlight.keeps_layer_color() && !NetMode::All.keeps_layer_color());
        let v = nc.to_value().unwrap();
        assert_eq!(NetColors::from_value(&v), nc);
        for m in [
            NetMode::Off,
            NetMode::Overlay,
            NetMode::Highlight,
            NetMode::All,
        ] {
            assert_eq!(NetMode::parse(m.as_str()), Some(m));
        }
    }

    #[test]
    fn colours_hold_three_to_one_on_white() {
        for c in GROUP_COLORS {
            assert!(crate::style::contrast(c, Rgba::WHITE) >= 3.0, "{c}");
        }
        let mut seen = std::collections::HashSet::new();
        assert!(GROUP_COLORS.iter().all(|c| seen.insert(*c)));
    }

    #[test]
    fn first_group_wins_and_conflicts_are_listed() {
        let groups = vec![
            g("Mains", &["/ac/*"], &["Mains"]),
            g("24V", &["+24V", "/ac/L"], &[]),
            g("Nothing", &["NOPE*"], &["Gone"]),
        ];
        let nets: Vec<String> = ["/ac/L", "/ac/N", "+24V", "GND", "HV1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let classes = |n: &str| {
            if n == "HV1" {
                vec!["Mains".to_string()]
            } else {
                vec![]
            }
        };
        let known = vec!["Default".to_string(), "Mains".to_string()];
        let a = assign(&groups, &nets, &classes, Some(&known));
        assert_eq!(a.group_of["/ac/L"], 0);
        assert_eq!(a.group_of["+24V"], 1);
        assert_eq!(a.group_of["HV1"], 0);
        assert!(!a.group_of.contains_key("GND"));
        assert_eq!(a.members[0], vec!["/ac/L", "/ac/N", "HV1"]);
        assert_eq!(
            a.conflicts,
            vec![(
                "/ac/L".to_string(),
                vec!["Mains".to_string(), "24V".to_string()]
            )]
        );
        assert_eq!(a.empty, vec!["Nothing"]);
        assert_eq!(
            a.missing_classes,
            vec![("Nothing".to_string(), "Gone".to_string())]
        );
        // Order decides: swapped, /ac/L goes to 24V.
        let swapped = vec![groups[1].clone(), groups[0].clone()];
        assert_eq!(assign(&swapped, &nets, &classes, None).group_of["/ac/L"], 0);
    }

    #[test]
    fn round_trip_in_document_and_view() {
        let mut d = Document::parse(
            "(kdraft (version 1) (source (board \"b.kicad_pcb\"))
               (page (id \"p1\") (view (id \"v1\") (kind layer) (side front) (scale 1)
                 (at 100 100) (layers F.Cu))))",
        )
        .unwrap();
        let mut a = g("Mains", &["/ac/*"], &["Mains"]);
        a.label = Some("230 V AC".into());
        a.color = Rgba::rgb(1, 2, 3);
        d.set_net_groups(&[a.clone(), g("SELV", &["+5V"], &[])]);
        let text = d.to_text().unwrap();
        let back = Document::parse(&text).unwrap();
        assert_eq!(back.net_groups(), d.net_groups());
        assert_eq!(back.net_groups()[0].label.as_deref(), Some("230 V AC"));
        let mut v = back.pages[0].views().next().unwrap().clone();
        assert!(v.net_colors().is_default());
        let nc = NetColors {
            mode: NetMode::Highlight,
            groups: vec!["Mains".into()],
            rest: Some(Rgba::rgb(200, 200, 200)),
            hide_rest: true,
            extra: vec![],
        };
        v.set_net_colors(&nc);
        assert_eq!(v.net_colors(), nc);
        assert!(nc.shows("Mains") && !nc.shows("SELV"));
        v.set_net_colors(&NetColors::default());
        assert!(v.extra.iter().all(|x| !x.is(NET_COLORS)));
    }

    #[test]
    fn class_groups_get_distinct_colours() {
        let classes: Vec<String> = ["Default", "Mains", "USB", "Mains"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let out = groups_from_classes(&[g("Mine", &["X"], &[])], &classes);
        let names: Vec<_> = out.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, vec!["Mine", "Mains", "USB"]);
        assert_eq!(out[1].classes, vec!["Mains"]);
        assert_ne!(out[1].color, out[0].color);
        assert_ne!(out[1].color, out[2].color);
    }
}
