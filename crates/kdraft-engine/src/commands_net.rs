//! Net groups (named sets of nets coloured together in copper views), the
//! net colour mode of views, and net legends.

use kdraft_board::geom::Point;
use kdraft_doc::link;
use kdraft_doc::netgroup::{self, NetColors, NetGroup, NetMode};
use kdraft_doc::style::Rgba;
use kdraft_doc::{Item, Table, TableKind};
use serde::Deserialize;

use crate::commands::{ids_arg, page_arg, spec};
use crate::error::{EngineError, R};
use crate::registry::{opt, req, ArgType as T, CommandKind, Outcome, Registry};
use crate::session::Session;

const MODES: &[&str] = &["off", "overlay", "highlight", "all"];
const SCOPES: &[&str] = &["page", "all"];

/// Margin of a legend from the drawing area's corner, mm.
const LEGEND_MARGIN: f64 = 5.0;

pub(crate) fn register(r: &mut Registry) {
    r.add(
        spec(
            "netgroup.add",
            "Add net group",
            CommandKind::Edit,
            "Adds a net group at the end of the list. Members are net name patterns (* any characters, ? one; the whole name, case-sensitive) and KiCad net classes. A net in several groups is drawn in the first.",
            vec![
                req("name", T::String, "group name (unique)"),
                opt("color", T::String, "colour #RRGGBB (default: the next free group colour)"),
                opt("label", T::String, "description shown in legends, e.g. 230 V AC"),
                opt("nets", T::StringList, "net name patterns"),
                opt("classes", T::StringList, "KiCad net class names"),
            ],
        ),
        add,
    );
    r.add(
        spec(
            "netgroup.update",
            "Change net group",
            CommandKind::Edit,
            "Changes a net group: name, colour, label, members. add_nets / remove_nets change the pattern list without replacing it.",
            vec![
                req("name", T::String, "group name"),
                opt("rename", T::String, "new name (views and legends follow)"),
                opt("color", T::String, "colour #RRGGBB"),
                opt("label", T::String, "legend description (empty clears it)"),
                opt("nets", T::StringList, "replaces the net patterns"),
                opt("classes", T::StringList, "replaces the net classes"),
                opt("add_nets", T::StringList, "patterns to add"),
                opt("remove_nets", T::StringList, "patterns to remove"),
            ],
        ),
        update,
    );
    r.add(
        spec(
            "netgroup.delete",
            "Delete net group",
            CommandKind::Edit,
            "Deletes a net group; views stop showing it.",
            vec![req("name", T::String, "group name")],
        ),
        delete,
    );
    r.add(
        spec(
            "netgroup.move",
            "Move net group",
            CommandKind::Edit,
            "Moves a net group to a position in the list (0 is first). Earlier groups win for nets in several groups.",
            vec![
                req("name", T::String, "group name"),
                req("index", T::Integer, "new position, 0-based"),
            ],
        ),
        move_group,
    );
    r.add(
        spec(
            "netgroup.from_classes",
            "One net group per net class",
            CommandKind::Edit,
            "Adds a group for every net class of the project (except Default) that has no group of its name yet, each in its own colour.",
            vec![],
        ),
        from_classes,
    );
    r.add(
        spec(
            "netgroup.import",
            "Import net groups...",
            CommandKind::Edit,
            "Adds the net groups of another .kdraft document. Groups whose name exists are kept unless replace is true.",
            vec![
                req("path", T::String, "path of the other .kdraft file"),
                opt("replace", T::Bool, "replace groups of the same name (default false)"),
            ],
        ),
        import,
    );
    r.add(
        spec(
            "view.set_net_colors",
            "Net colours",
            CommandKind::Edit,
            "Colours copper by net group in views that show copper. off: the layer colour; overlay: the chosen groups in their colours, other copper keeps the layer colour; highlight: the chosen groups in their colours, other copper in the rest colour; all: every group in its colour. Pages that get net colours get a net legend unless legend is false.",
            vec![
                opt("ids", T::IdList, "views (default: the selection)"),
                opt("mode", T::Enum { values: MODES }, "off, overlay, highlight or all"),
                opt("groups", T::StringList, "groups shown in overlay and highlight mode"),
                opt("rest", T::String, "colour of other copper #RRGGBB, or default (highlight, all)"),
                opt("hide_rest", T::Bool, "leave other copper out (highlight, all)"),
                opt("legend", T::Bool, "add a net legend to pages without one (default true)"),
            ],
        ),
        set_view,
    );
    r.add(
        spec(
            "legend.add_nets",
            "Net legend",
            CommandKind::Edit,
            "Adds a net legend: the net groups shown by the views on the page (scope page) or all groups, with colour, name, description and nets.",
            vec![
                opt("page", T::Id, "page id (default: current)"),
                opt("at", T::Point, "top-left corner (default: drawing-area corner)"),
                opt("scope", T::Enum { values: SCOPES }, "page (default) or all"),
            ],
        ),
        add_legend,
    );
}

fn color_arg(c: Option<&str>) -> R<Option<Rgba>> {
    match c {
        None => Ok(None),
        Some(t) => Rgba::parse(t)
            .filter(|c| !c.is_none())
            .map(Some)
            .ok_or_else(|| EngineError::invalid(format!("not a colour: {t}"))),
    }
}

/// Ids of the items whose drawing depends on net groups: views with net
/// colours on and net legends.
fn net_dependents(s: &Session) -> Vec<String> {
    let mut out = Vec::new();
    for p in &s.doc().pages {
        for it in &p.items {
            let dep = match it {
                Item::View(v) => v.net_colors().mode != NetMode::Off,
                Item::Table(t) => t.kind == TableKind::NetLegend,
                _ => false,
            };
            if dep {
                if let Some(id) = it.id() {
                    out.push(id.to_string());
                }
            }
        }
    }
    out
}

fn set_groups(s: &mut Session, groups: Vec<NetGroup>, msg: String) -> R<Outcome> {
    s.doc_mut().set_net_groups(&groups);
    let mut o = Outcome::changed(net_dependents(s)).msg(msg);
    let a = s.net_assignment();
    if !a.conflicts.is_empty() {
        o = o.msg(format!(
            "{} net(s) match more than one group; the first group wins",
            a.conflicts.len()
        ));
    }
    Ok(o)
}

fn find(groups: &[NetGroup], name: &str) -> R<usize> {
    groups
        .iter()
        .position(|g| g.name == name)
        .ok_or_else(|| EngineError::invalid(format!("no net group named \"{name}\"")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddArgs {
    name: String,
    color: Option<String>,
    label: Option<String>,
    nets: Option<Vec<String>>,
    classes: Option<Vec<String>>,
}

fn add(s: &mut Session, a: AddArgs) -> R<Outcome> {
    let name = a.name.trim().to_string();
    if name.is_empty() {
        return Err(EngineError::invalid("a net group needs a name"));
    }
    let mut groups = s.doc().net_groups();
    if groups.iter().any(|g| g.name == name) {
        return Err(EngineError::invalid(format!(
            "a net group \"{name}\" exists already"
        )));
    }
    let color = color_arg(a.color.as_deref())?.unwrap_or_else(|| netgroup::next_color(&groups));
    let mut g = NetGroup::new(&name, color);
    g.label = a.label.filter(|l| !l.trim().is_empty());
    g.nets = a.nets.unwrap_or_default();
    g.classes = a.classes.unwrap_or_default();
    groups.push(g);
    let n = s.net_assignment_for(&groups);
    let count = n.members.last().map_or(0, Vec::len);
    set_groups(s, groups, format!("net group \"{name}\": {count} net(s)"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateArgs {
    name: String,
    rename: Option<String>,
    color: Option<String>,
    label: Option<String>,
    nets: Option<Vec<String>>,
    classes: Option<Vec<String>>,
    add_nets: Option<Vec<String>>,
    remove_nets: Option<Vec<String>>,
}

fn update(s: &mut Session, a: UpdateArgs) -> R<Outcome> {
    let mut groups = s.doc().net_groups();
    let i = find(&groups, &a.name)?;
    let mut renamed = None;
    if let Some(n) = a.rename.map(|n| n.trim().to_string()) {
        if n.is_empty() {
            return Err(EngineError::invalid("a net group needs a name"));
        }
        if n != a.name && groups.iter().any(|g| g.name == n) {
            return Err(EngineError::invalid(format!(
                "a net group \"{n}\" exists already"
            )));
        }
        renamed = Some(n.clone());
        groups[i].name = n;
    }
    let g = &mut groups[i];
    if let Some(c) = color_arg(a.color.as_deref())? {
        g.color = c;
    }
    if let Some(l) = a.label {
        g.label = (!l.trim().is_empty()).then_some(l);
    }
    if let Some(n) = a.nets {
        g.nets = n;
    }
    if let Some(c) = a.classes {
        g.classes = c;
    }
    for n in a.add_nets.unwrap_or_default() {
        if !g.nets.contains(&n) {
            g.nets.push(n);
        }
    }
    let rm = a.remove_nets.unwrap_or_default();
    g.nets.retain(|n| !rm.contains(n));
    let name = g.name.clone();
    if let Some(new) = &renamed {
        rename_in_views(s, &a.name, new);
    }
    set_groups(s, groups, format!("net group \"{name}\" changed"))
}

/// Views that chose `old` in highlight mode choose `new`.
fn rename_in_views(s: &mut Session, old: &str, new: &str) {
    for p in &mut s.doc_mut().pages {
        for it in &mut p.items {
            if let Item::View(v) = it {
                let mut nc = v.net_colors();
                if nc.groups.iter().any(|g| g == old) {
                    for g in &mut nc.groups {
                        if g == old {
                            *g = new.to_string();
                        }
                    }
                    v.set_net_colors(&nc);
                }
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameArg {
    name: String,
}

fn delete(s: &mut Session, a: NameArg) -> R<Outcome> {
    let mut groups = s.doc().net_groups();
    let i = find(&groups, &a.name)?;
    groups.remove(i);
    let deps = net_dependents(s);
    for p in &mut s.doc_mut().pages {
        for it in &mut p.items {
            if let Item::View(v) = it {
                let mut nc = v.net_colors();
                if nc.groups.contains(&a.name) {
                    nc.groups.retain(|g| *g != a.name);
                    v.set_net_colors(&nc);
                }
            }
        }
    }
    let mut o = set_groups(s, groups, format!("net group \"{}\" deleted", a.name))?;
    o.changed.extend(deps);
    Ok(o)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
    name: String,
    index: i64,
}

fn move_group(s: &mut Session, a: MoveArgs) -> R<Outcome> {
    let mut groups = s.doc().net_groups();
    let i = find(&groups, &a.name)?;
    let g = groups.remove(i);
    let to = usize::try_from(a.index.max(0))
        .unwrap_or(0)
        .min(groups.len());
    groups.insert(to, g);
    set_groups(
        s,
        groups,
        format!("net group \"{}\" is now number {}", a.name, to + 1),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

fn from_classes(s: &mut Session, _a: NoArgs) -> R<Outcome> {
    let Some(classes) = s.net_classes().known.clone() else {
        return Err(EngineError::invalid(
            "the board has no project file (.kicad_pro) to read net classes from",
        ));
    };
    let before = s.doc().net_groups();
    let groups = netgroup::groups_from_classes(&before, &classes);
    let added = groups.len() - before.len();
    if added == 0 {
        return Ok(Outcome::default().msg("every net class has a group already"));
    }
    set_groups(s, groups, format!("{added} net group(s) from net classes"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportArgs {
    path: String,
    replace: Option<bool>,
}

fn import(s: &mut Session, a: ImportArgs) -> R<Outcome> {
    let path = std::path::PathBuf::from(&a.path);
    let text = std::fs::read_to_string(&path).map_err(|e| EngineError::io("reading", &path, e))?;
    let other = kdraft_doc::Document::parse(&text)
        .map_err(|e| EngineError::invalid(format!("{}: {e}", path.display())))?;
    let mut groups = s.doc().net_groups();
    let (mut added, mut replaced) = (0, 0);
    for g in other.net_groups() {
        match groups.iter().position(|x| x.name == g.name) {
            Some(i) if a.replace.unwrap_or(false) => {
                groups[i] = g;
                replaced += 1;
            }
            Some(_) => {}
            None => {
                groups.push(g);
                added += 1;
            }
        }
    }
    set_groups(
        s,
        groups,
        format!("{added} net group(s) imported, {replaced} replaced"),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewArgs {
    ids: Option<Vec<String>>,
    mode: Option<String>,
    groups: Option<Vec<String>>,
    rest: Option<String>,
    hide_rest: Option<bool>,
    legend: Option<bool>,
}

fn set_view(s: &mut Session, a: ViewArgs) -> R<Outcome> {
    let (pi, ids) = ids_arg(s, a.ids)?;
    let rest = match a.rest.as_deref() {
        Some("default") | Some("") => Some(None),
        Some(t) => Some(color_arg(Some(t))?),
        None => None,
    };
    let mode = match a.mode.as_deref() {
        Some(m) => Some(
            NetMode::parse(m)
                .ok_or_else(|| EngineError::invalid(format!("mode must be one of {MODES:?}")))?,
        ),
        None => None,
    };
    if let Some(gs) = &a.groups {
        let known = s.doc().net_groups();
        if let Some(g) = gs.iter().find(|g| !known.iter().any(|k| &k.name == *g)) {
            return Err(EngineError::invalid(format!("no net group named \"{g}\"")));
        }
    }
    let mut changed = Vec::new();
    let mut pages = Vec::new();
    for id in &ids {
        let Some(Item::View(v)) = s.doc_mut().pages[pi]
            .items
            .iter_mut()
            .find(|i| i.id() == Some(id))
        else {
            continue;
        };
        if !v.shows_copper() {
            continue;
        }
        let mut nc: NetColors = v.net_colors();
        if let Some(m) = mode {
            nc.mode = m;
        }
        if let Some(g) = &a.groups {
            nc.groups = g.clone();
            if mode.is_none() && nc.mode == NetMode::Off {
                nc.mode = NetMode::Highlight;
            }
        }
        if let Some(r) = rest {
            nc.rest = r;
        }
        if let Some(h) = a.hide_rest {
            nc.hide_rest = h;
        }
        if nc != v.net_colors() {
            v.set_net_colors(&nc);
            changed.push(id.clone());
            if nc.mode != NetMode::Off {
                pages.push(id.clone());
            }
        }
    }
    if changed.is_empty() {
        return Ok(Outcome::default().msg("no view that shows copper changed"));
    }
    // Followers that take colours from these views switch with them.
    let mut d = s.doc().clone();
    let followers = link::resolve(&mut d);
    for f in &followers {
        if let Some((_, Item::View(v))) = d
            .pages
            .iter()
            .flat_map(|p| p.items.iter().map(move |i| (p, i)))
            .find(|(_, i)| i.id() == Some(f))
        {
            if v.net_colors().mode != NetMode::Off {
                pages.push(f.clone());
            }
        }
    }
    s.set_doc(d);
    let mut o = Outcome::changed(changed.iter().chain(&followers));
    if a.legend.unwrap_or(true) {
        for id in pages {
            if let Some((pi, _)) = s.find_item(&id) {
                o.created.extend(ensure_legend(s, pi));
            }
        }
    }
    Ok(o.msg(format!("net colours of {} view(s) set", changed.len())))
}

/// Adds a net legend to page `pi` if it has none; returns its id.
pub(crate) fn ensure_legend(s: &mut Session, pi: usize) -> Option<String> {
    let has = s
        .doc()
        .pages
        .get(pi)?
        .items
        .iter()
        .any(|i| matches!(i, Item::Table(t) if t.kind == TableKind::NetLegend));
    if has {
        return None;
    }
    let at = legend_corner(s, pi);
    let t = Table::new(TableKind::NetLegend, at);
    let id = t.id.to_string();
    s.doc_mut().pages[pi].items.push(Item::Table(t));
    Some(id)
}

fn legend_corner(s: &mut Session, pi: usize) -> Point {
    s.drawing_area(pi).map_or(Point::new(20.0, 20.0), |r| {
        Point::new(r.min.x + LEGEND_MARGIN, r.min.y + LEGEND_MARGIN)
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegendArgs {
    page: Option<String>,
    at: Option<[f64; 2]>,
    scope: Option<String>,
}

fn add_legend(s: &mut Session, a: LegendArgs) -> R<Outcome> {
    let pi = page_arg(s, a.page.as_deref())?;
    let at = match a.at {
        Some([x, y]) if x.is_finite() && y.is_finite() => Point::new(x, y),
        Some(_) => return Err(EngineError::invalid("at must be finite")),
        None => legend_corner(s, pi),
    };
    let mut t = Table::new(TableKind::NetLegend, at);
    match a.scope.as_deref() {
        None | Some("page") => {}
        Some("all") => t.extra.push(kdraft_sexpr::Value::node(
            "groups",
            [kdraft_sexpr::Value::sym("all")],
        )),
        Some(o) => {
            return Err(EngineError::invalid(format!(
                "scope must be page or all, not {o}"
            )))
        }
    }
    let mut o = crate::commands::add_item(s, pi, Item::Table(t))?;
    if s.doc().net_groups().is_empty() {
        o = o.msg("the document has no net groups yet (Page > Net groups...)");
    }
    Ok(o)
}
