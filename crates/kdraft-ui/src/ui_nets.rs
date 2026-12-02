//! Net groups in the editor: the inspector's "Nets" section for views that
//! show copper, the "Net groups" window (groups, members, a searchable net
//! list), the net pick tool and the canvas highlight of a hovered group.

use std::collections::BTreeSet;
use std::sync::Arc;

use eframe::egui::{self, Pos2, Stroke};
use kdraft_board::copper::{CopperItem, CopperShape};
use kdraft_board::geom::{Affine, Point};
use kdraft_doc::netgroup::{NetMode, REST_DEFAULT};
use kdraft_doc::{Id, View};
use serde_json::json;

use crate::app::App;
use crate::theme::text;
use crate::ui_style::{swatch, ColorEdit};
use crate::widgets::{self as w, Seg};

/// State of the "Net groups" window.
#[derive(Debug, Clone, Default)]
pub struct NetGroupsDialog {
    /// Group being edited.
    pub group: Option<String>,
    /// Filter of the net list.
    pub filter: String,
    /// Nets ticked in the list.
    pub picked: BTreeSet<String>,
    /// "Pick on canvas" is on: the pick tool is active and every click on
    /// copper puts that net into `group` at once.
    pub pick: bool,
}

/// Copper of one view's layers in board coordinates, for picking and
/// highlighting; rebuilt when the board, the view or its layers change.
#[derive(Debug, Clone)]
pub struct NetHits {
    key: (u64, Id, Vec<String>, [u8; 32]),
    /// Board to sheet of the view.
    pub to_sheet: Affine,
    /// Copper pieces with their boxes (board mm).
    pub items: Arc<Vec<(CopperItem, Option<kdraft_board::geom::BBox>)>>,
}

impl App {
    /// The inspector's "Nets" section of a view that shows copper.
    pub(crate) fn nets_section(&mut self, ui: &mut egui::Ui, v: &View) {
        if !v.shows_copper() || !self.section(ui, "nets", "Nets") {
            return;
        }
        let t = self.tokens();
        let nc = v.net_colors();
        // Four modes do not fit beside a label at the default panel width.
        ui.label(
            egui::RichText::new("Net colours")
                .font(text::small())
                .color(t.text_secondary),
        );
        let segs = [
            Seg::text("Off"),
            Seg::text("Overlay"),
            Seg::text("Highlight"),
            Seg::text("All"),
        ];
        let cur = match nc.mode {
            NetMode::Off => 0,
            NetMode::Overlay => 1,
            NetMode::Highlight => 2,
            NetMode::All => 3,
        };
        let width = ui.available_width().min(272.0);
        if let Some(k) = w::segmented(ui, "net-mode", &segs, Some(cur), width) {
            self.cmd(
                "view.set_net_colors",
                json!({ "mode": (["off", "overlay", "highlight", "all"])[k] }),
            );
        }
        let groups = self.s.doc().net_groups();
        let a = self.s.net_assignment();
        if nc.mode.keeps_layer_color() {
            ui.label(
                egui::RichText::new(
                    "Ticked groups in their colours; other copper keeps the layer colour.",
                )
                .font(text::small())
                .color(t.text_secondary),
            );
        }
        if matches!(nc.mode, NetMode::Highlight | NetMode::All) {
            ui.horizontal(|ui| {
                Self::label_row(ui, "Other copper");
                let rest = nc.rest_color();
                let resp = swatch(ui, Some(rest), "Colour of copper outside the groups", false);
                let popup = egui::Popup::from_toggle_button_response(&resp)
                    .id(egui::Id::unique("net-rest-popup"))
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                let mut edit = None;
                popup.show(|ui| {
                    ui.set_min_width(212.0);
                    edit = self.color_popup(ui, ("net", "rest"), Some(rest), false);
                    if ui.button("Default grey").clicked() {
                        edit = Some(ColorEdit::Set(REST_DEFAULT));
                    }
                });
                if let Some(ColorEdit::Set(c) | ColorEdit::Live(c)) = edit {
                    self.cmd("view.set_net_colors", json!({ "rest": c.to_string() }));
                }
                let mut hide = nc.hide_rest;
                if ui.checkbox(&mut hide, "Hide").changed() {
                    self.cmd("view.set_net_colors", json!({ "hide_rest": hide }));
                }
            });
        }
        if groups.is_empty() {
            ui.label(
                egui::RichText::new("No net groups yet.")
                    .font(text::small())
                    .color(t.text_secondary),
            );
        }
        let mut hovered = None;
        for (i, g) in groups.iter().enumerate() {
            let row = ui.horizontal(|ui| {
                let shown = nc.shows(&g.name);
                let mut on = if nc.mode.picks_groups() {
                    shown
                } else {
                    nc.groups.contains(&g.name)
                };
                swatch(ui, Some(g.color), &g.name, false);
                let cb = ui.add_enabled(
                    nc.mode != NetMode::All,
                    egui::Checkbox::new(&mut on, egui::RichText::new(&g.name).font(text::body())),
                );
                if cb.changed() {
                    let mut chosen = nc.groups.clone();
                    if on {
                        chosen.push(g.name.clone());
                    } else {
                        chosen.retain(|x| *x != g.name);
                    }
                    self.cmd("view.set_net_colors", json!({ "groups": chosen }));
                }
                let n = a.members.get(i).map_or(0, Vec::len);
                let extra = match &g.label {
                    Some(l) => format!("{l} · {n} nets"),
                    None => format!("{n} nets"),
                };
                ui.label(
                    egui::RichText::new(extra)
                        .font(text::small())
                        .color(t.text_secondary),
                );
            });
            if row.response.hovered() || row.response.contains_pointer() {
                hovered = Some(g.name.clone());
            }
        }
        if hovered.is_some() {
            self.net_hover_group = hovered;
        }
        ui.horizontal(|ui| {
            if w::button(ui, None, "Net groups…", false, true).clicked() {
                self.net_groups = Some(NetGroupsDialog::default());
            }
            let picking = self.tool.kind == crate::tools::ToolKind::NetPick;
            if w::button(
                ui,
                Some(crate::icons::Icon::NetPick),
                "Pick net",
                picking,
                true,
            )
            .clicked()
            {
                self.set_tool(crate::tools::ToolKind::NetPick);
            }
        });
    }

    /// The "Net groups" window.
    pub(crate) fn net_groups_window(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.net_groups.take() else {
            return;
        };
        let mut open = true;
        let t = self.tokens();
        let groups = self.s.doc().net_groups();
        let a = self.s.net_assignment();
        if dlg
            .group
            .as_ref()
            .is_none_or(|g| !groups.iter().any(|x| &x.name == g))
        {
            dlg.group = groups.first().map(|g| g.name.clone());
        }
        let has_project = self.s.net_classes().known.is_some();
        let classes = self.s.net_classes();
        // Leaving the pick tool by any other way (Esc, another tool) ends
        // picking from this window.
        if dlg.pick && self.tool.kind != crate::tools::ToolKind::NetPick {
            dlg.pick = false;
        }
        if dlg.pick {
            self.net_pick_bar(ctx, &mut dlg);
            self.net_groups = Some(dlg);
            return;
        }
        egui::Window::new("Net groups")
            .open(&mut open)
            .collapsible(false)
            .default_width(640.0)
            .default_height(460.0)
            .show(ctx, |ui| {
                ui.columns(2, |cols| {
                    // ---- groups
                    let ui = &mut cols[0];
                    ui.label(
                        egui::RichText::new("Groups (first match wins)")
                            .font(text::small())
                            .color(t.text_secondary),
                    );
                    let mut hovered = None;
                    for (i, g) in groups.iter().enumerate() {
                        let sel = dlg.group.as_deref() == Some(g.name.as_str());
                        let row = ui.horizontal(|ui| {
                            let resp = swatch(ui, Some(g.color), "Group colour", false);
                            let popup = egui::Popup::from_toggle_button_response(&resp)
                                .id(egui::Id::unique(("net-group-color", &g.name)))
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                            let mut edit = None;
                            popup.show(|ui| {
                                ui.set_min_width(212.0);
                                edit = self.color_popup(
                                    ui,
                                    ("netgroup", &g.name),
                                    Some(g.color),
                                    false,
                                );
                            });
                            if let Some(ColorEdit::Set(c) | ColorEdit::Live(c)) = edit {
                                self.cmd(
                                    "netgroup.update",
                                    json!({ "name": g.name, "color": c.to_string() }),
                                );
                            }
                            let n = a.members.get(i).map_or(0, Vec::len);
                            if ui
                                .selectable_label(sel, format!("{}  ({n})", g.name))
                                .clicked()
                            {
                                dlg.group = Some(g.name.clone());
                            }
                            if w::icon_button_sized(
                                ui,
                                crate::icons::Icon::Raise,
                                "Move up",
                                None,
                                i > 0,
                                false,
                                20.0,
                            )
                            .clicked()
                            {
                                self.cmd(
                                    "netgroup.move",
                                    json!({ "name": g.name, "index": i - 1 }),
                                );
                            }
                            if w::icon_button_sized(
                                ui,
                                crate::icons::Icon::Lower,
                                "Move down",
                                None,
                                i + 1 < groups.len(),
                                false,
                                20.0,
                            )
                            .clicked()
                            {
                                self.cmd(
                                    "netgroup.move",
                                    json!({ "name": g.name, "index": i + 1 }),
                                );
                            }
                            if w::icon_button_sized(
                                ui,
                                crate::icons::Icon::Trash,
                                &format!("Delete {}", g.name),
                                None,
                                true,
                                false,
                                20.0,
                            )
                            .clicked()
                            {
                                self.cmd("netgroup.delete", json!({ "name": g.name }));
                            }
                        });
                        if row.response.contains_pointer() {
                            hovered = Some(g.name.clone());
                        }
                    }
                    // Painted on the next frame (the canvas is drawn first).
                    self.net_hover_window = hovered;
                    ui.horizontal_wrapped(|ui| {
                        if w::button(ui, Some(crate::icons::Icon::Plus), "Add group", false, true)
                            .clicked()
                        {
                            let mut k = groups.len() + 1;
                            while groups.iter().any(|g| g.name == format!("Group {k}")) {
                                k += 1;
                            }
                            let name = format!("Group {k}");
                            if self.cmd("netgroup.add", json!({ "name": name })) {
                                dlg.group = Some(name);
                            }
                        }
                        if w::button(ui, None, "One group per net class", false, has_project)
                            .on_disabled_hover_text("Needs the board's .kicad_pro next to it")
                            .clicked()
                        {
                            self.cmd("netgroup.from_classes", json!({}));
                        }
                        if w::button(ui, None, "Import…", false, true)
                            .on_hover_text("Net groups of another .kdraft document")
                            .clicked()
                        {
                            self.ask(crate::dialogs::DialogKind::NetGroupsImport);
                        }
                    });
                    ui.separator();
                    // ---- the selected group
                    if let Some(g) = dlg
                        .group
                        .as_ref()
                        .and_then(|n| groups.iter().find(|g| &g.name == n))
                        .cloned()
                    {
                        ui.horizontal(|ui| {
                            Self::label_row(ui, "Name");
                            if let Some(n) = w::text_field_named(
                                ui,
                                ("ng-name", &g.name),
                                &g.name,
                                180.0,
                                "",
                                Some("Group name"),
                            ) {
                                if self
                                    .cmd("netgroup.update", json!({ "name": g.name, "rename": n }))
                                {
                                    dlg.group = Some(n);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            Self::label_row(ui, "Description");
                            let l = g.label.clone().unwrap_or_default();
                            if let Some(n) = w::text_field_named(
                                ui,
                                ("ng-label", &g.name),
                                &l,
                                180.0,
                                "e.g. 230 V AC",
                                Some("Group description"),
                            ) {
                                self.cmd("netgroup.update", json!({ "name": g.name, "label": n }));
                            }
                        });
                        ui.label(
                            egui::RichText::new("Net patterns (* any, ? one character)")
                                .font(text::small())
                                .color(t.text_secondary),
                        );
                        for p in &g.nets {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(p).font(text::mono()));
                                if w::icon_button_sized(
                                    ui,
                                    crate::icons::Icon::Close,
                                    &format!("Remove pattern {p}"),
                                    None,
                                    true,
                                    false,
                                    18.0,
                                )
                                .clicked()
                                {
                                    self.cmd(
                                        "netgroup.update",
                                        json!({ "name": g.name, "remove_nets": [p] }),
                                    );
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            if let Some(p) = w::text_field_named(
                                ui,
                                ("ng-pat", &g.name),
                                "",
                                180.0,
                                "Add pattern, e.g. /power/*",
                                Some("Add net pattern"),
                            ) {
                                if !p.trim().is_empty() {
                                    self.cmd(
                                        "netgroup.update",
                                        json!({ "name": g.name, "add_nets": [p.trim()] }),
                                    );
                                }
                            }
                        });
                        if let Some(known) = &classes.known {
                            ui.label(
                                egui::RichText::new("Net classes")
                                    .font(text::small())
                                    .color(t.text_secondary),
                            );
                            ui.horizontal_wrapped(|ui| {
                                for c in known
                                    .iter()
                                    .chain(g.classes.iter().filter(|c| !known.contains(c)))
                                {
                                    let on = g.classes.contains(c);
                                    if w::chip(ui, c, on, true).clicked() {
                                        let mut cl = g.classes.clone();
                                        if on {
                                            cl.retain(|x| x != c);
                                        } else {
                                            cl.push(c.clone());
                                        }
                                        self.cmd(
                                            "netgroup.update",
                                            json!({ "name": g.name, "classes": cl }),
                                        );
                                    }
                                }
                            });
                        }
                    }
                    // ---- nets
                    let ui = &mut cols[1];
                    let board = self.s.board_arc();
                    let Some(board) = board else {
                        ui.label("No board loaded.");
                        return;
                    };
                    // Picking with the mouse: the fastest way to fill a group.
                    ui.horizontal(|ui| {
                        let target = dlg.group.clone();
                        let resp = w::button(
                            ui,
                            Some(crate::icons::Icon::NetPick),
                            "Pick on canvas",
                            dlg.pick,
                            target.is_some(),
                        )
                        .on_hover_text(
                            "This window shrinks to a bar; click copper in a view and its net goes into the selected group. Done or Esc brings the window back.",
                        )
                        .on_disabled_hover_text("Add a group first");
                        if resp.clicked() {
                            dlg.pick = !dlg.pick;
                            self.set_tool(if dlg.pick {
                                crate::tools::ToolKind::NetPick
                            } else {
                                crate::tools::ToolKind::Select
                            });
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut dlg.filter)
                                .hint_text("Search nets or classes (class:Power)")
                                .desired_width(200.0),
                        )
                        .on_hover_text(
                            "Words are looked for in net names and net class names; class:NAME looks in classes only.",
                        );
                        let target = dlg.group.clone();
                        let n = dlg.picked.len();
                        let label = match &target {
                            Some(g) => format!("Add {n} to {g}"),
                            None => "Add to group".to_string(),
                        };
                        if w::button(ui, None, &label, true, n > 0 && target.is_some()).clicked() {
                            if let Some(g) = target {
                                let nets: Vec<String> = dlg.picked.iter().cloned().collect();
                                if self
                                    .cmd("netgroup.update", json!({ "name": g, "add_nets": nets }))
                                {
                                    dlg.picked.clear();
                                }
                            }
                        }
                    });
                    let stats = board.net_stats();
                    let nets: Vec<&String> = board
                        .net_names()
                        .iter()
                        .filter(|n| {
                            kdraft_doc::netgroup::search_matches(&dlg.filter, n, &classes.of(n))
                        })
                        .collect();
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} of {} nets · class · pads · tracks · group",
                                nets.len(),
                                board.net_names().len()
                            ))
                            .font(text::small())
                            .color(t.text_secondary),
                        );
                        if w::button(ui, None, "Tick shown", false, !nets.is_empty())
                            .on_hover_text("Tick every net in the list below")
                            .clicked()
                        {
                            dlg.picked.extend(nets.iter().map(|n| (*n).clone()));
                        }
                        if w::button(ui, None, "Untick all", false, !dlg.picked.is_empty())
                            .clicked()
                        {
                            dlg.picked.clear();
                        }
                    });
                    egui::ScrollArea::vertical().id_salt("net-list").show_rows(
                        ui,
                        20.0,
                        nets.len(),
                        |ui, range| {
                            for n in &nets[range] {
                                ui.horizontal(|ui| {
                                    let mut on = dlg.picked.contains(*n);
                                    if ui.checkbox(&mut on, "").changed() {
                                        if on {
                                            dlg.picked.insert((*n).clone());
                                        } else {
                                            dlg.picked.remove(*n);
                                        }
                                    }
                                    ui.label(egui::RichText::new(n.as_str()).font(text::mono()));
                                    let cls = classes.of(n);
                                    let st = stats.get(*n).cloned().unwrap_or_default();
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} · {} · {}",
                                            if cls.is_empty() {
                                                "Default".to_string()
                                            } else {
                                                cls.join(",")
                                            },
                                            st.pads,
                                            st.tracks
                                        ))
                                        .font(text::small())
                                        .color(t.text_secondary),
                                    );
                                    if let Some(gi) = a.group_of.get(*n) {
                                        let g = &groups[*gi];
                                        swatch(ui, Some(g.color), &g.name, false);
                                    }
                                });
                            }
                        },
                    );
                });
            });
        if open {
            self.net_groups = Some(dlg);
        } else if dlg.pick {
            self.set_tool(crate::tools::ToolKind::Select);
        }
    }

    /// While "Pick on canvas" is on, the Net groups window makes room for
    /// the canvas: a small bar that names the group the clicked nets go
    /// into (it can be changed there) and ends picking with "Done".
    fn net_pick_bar(&mut self, ctx: &egui::Context, dlg: &mut NetGroupsDialog) {
        let t = self.tokens();
        let groups = self.s.doc().net_groups();
        let a = self.s.net_assignment();
        let names: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
        let cur = dlg.group.clone().unwrap_or_default();
        let at = groups.iter().position(|g| g.name == cur);
        let mut done = false;
        egui::Window::new("Pick nets")
            .id(egui::Id::unique("net-pick-bar"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 64.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Click copper: its net goes into").font(text::body()),
                    );
                    if let Some(i) = at {
                        swatch(ui, Some(groups[i].color), &groups[i].name, false);
                    }
                    if let Some(k) = w::dropdown(ui, "net-pick-group", &cur, &names, 150.0) {
                        dlg.group = Some(names[k].to_string());
                    }
                    let n = at.and_then(|i| a.members.get(i)).map_or(0, Vec::len);
                    ui.label(
                        egui::RichText::new(format!("{n} nets"))
                            .font(text::small())
                            .color(t.text_secondary),
                    );
                    if w::button(ui, None, "Done", true, true)
                        .on_hover_text("Back to the Net groups window (Esc)")
                        .clicked()
                    {
                        done = true;
                    }
                });
            });
        // The group being filled stays outlined on the canvas.
        self.net_hover_window = dlg.group.clone();
        if done {
            dlg.pick = false;
            self.set_tool(crate::tools::ToolKind::Select);
        }
    }

    /// Copper of a view in board coordinates (cached).
    pub(crate) fn net_hits(&mut self, v: &View) -> Option<NetHits> {
        let board = self.s.board_arc()?;
        let key = (
            self.s.revision(),
            v.id.clone(),
            v.layers.clone(),
            board.hash.0,
        );
        if let Some(h) = &self.net_hits_cache {
            if h.key.1 == key.1 && h.key.2 == key.2 && h.key.3 == key.3 {
                let map = kdraft_render::view::ViewMap::new(v, self.s.board_box());
                let mut h = h.clone();
                h.to_sheet = map.board_to_sheet;
                return Some(h);
            }
        }
        let mut items = Vec::new();
        for l in v.layers.iter().filter(|l| l.ends_with(".Cu")) {
            items.extend(board.copper(l).into_iter().map(|it| {
                let b = it.bbox();
                (it, b)
            }));
        }
        let map = kdraft_render::view::ViewMap::new(v, self.s.board_box());
        let h = NetHits {
            key,
            to_sheet: map.board_to_sheet,
            items: Arc::new(items),
        };
        self.net_hits_cache = Some(h.clone());
        Some(h)
    }

    /// The net under sheet point `p` in a view of the current page:
    /// (view, net, owner).
    pub(crate) fn net_at(
        &mut self,
        p: Point,
        tol_sheet: f64,
    ) -> Option<(Id, String, Option<String>)> {
        let page = self.s.current_page()?.clone();
        // Topmost view first.
        for v in page.views().collect::<Vec<_>>().into_iter().rev() {
            if !v.shows_copper() {
                continue;
            }
            let bb = kdraft_doc::ops::view_bounds(v, self.s.board_box());
            if !(p.x >= bb.min.x && p.x <= bb.max.x && p.y >= bb.min.y && p.y <= bb.max.y) {
                continue;
            }
            let h = self.net_hits(v)?;
            let inv = h.to_sheet.inverse()?;
            let q = inv.apply(p);
            let tol = tol_sheet / h.to_sheet.mean_scale().max(1e-9);
            // Small items (pads, vias, tracks) above zones.
            let mut best: Option<&CopperItem> = None;
            for (it, b) in h.items.iter() {
                if it.net.is_none() {
                    continue;
                }
                let Some(b) = b else { continue };
                if q.x < b.min.x - tol
                    || q.x > b.max.x + tol
                    || q.y < b.min.y - tol
                    || q.y > b.max.y + tol
                {
                    continue;
                }
                if it.contains(q, tol) && best.is_none_or(|x| x.kind <= it.kind) {
                    best = Some(it);
                }
            }
            if let Some(it) = best {
                return Some((v.id.clone(), it.net.clone()?, it.owner.clone()));
            }
        }
        None
    }

    /// Pointer input of the net pick tool: the net under the pointer in
    /// the status bar; a click ticks the net in the Net groups window,
    /// Shift+click adds it to the group being edited. While "Pick on
    /// canvas" is on in that window, every click adds at once.
    pub(crate) fn net_pick_input(&mut self, resp: &egui::Response, p: Point, mm_per_px: f64) {
        let hit = self.net_at(p, 3.0 * mm_per_px);
        self.net_status = hit.as_ref().map(|(_, n, o)| match o {
            Some(o) => format!("net {n} ({o})"),
            None => format!("net {n}"),
        });
        if !resp.clicked() {
            return;
        }
        let Some((_, net, _)) = hit else {
            self.info("no copper with a net here");
            return;
        };
        let shift = resp.ctx.input(|i| i.modifiers.shift);
        let dlg = self.net_groups.get_or_insert_with(NetGroupsDialog::default);
        let direct = shift || dlg.pick;
        let group = dlg
            .group
            .clone()
            .or_else(|| self.s.doc().net_groups().first().map(|g| g.name.clone()));
        if direct {
            match group {
                Some(g) => {
                    let groups = self.s.doc().net_groups();
                    let gi = groups.iter().position(|x| x.name == g);
                    let before = self.s.net_assignment().group_of.get(&net).copied();
                    if gi.is_some() && before == gi {
                        self.info(format!("net {net} is already in {g}"));
                    } else if self.cmd("netgroup.update", json!({ "name": g, "add_nets": [net] })) {
                        // A group earlier in the list keeps a net it matches.
                        match self.s.net_assignment().group_of.get(&net).copied() {
                            Some(k) if Some(k) != gi => self.info(format!(
                                "net {net} added to {g}, but {} comes first and keeps it",
                                groups[k].name
                            )),
                            _ => self.info(format!("net {net} added to {g}")),
                        }
                    }
                }
                None => self.warn("add a net group first (Net groups…)"),
            }
        } else {
            let dlg = self.net_groups.get_or_insert_with(NetGroupsDialog::default);
            dlg.picked.insert(net.clone());
            self.info(format!(
                "net {net} ticked in Net groups (Shift+click adds it to the group)"
            ));
        }
    }

    /// Outlines of the hovered group's copper over the canvas.
    pub(crate) fn paint_net_highlight(
        &mut self,
        painter: &egui::Painter,
        sp: &dyn Fn(Point) -> Pos2,
    ) {
        let Some(name) = self.net_hover_group.clone() else {
            return;
        };
        let groups = self.s.doc().net_groups();
        let Some(gi) = groups.iter().position(|g| g.name == name) else {
            return;
        };
        let a = self.s.net_assignment();
        let nets: BTreeSet<&String> = a
            .members
            .get(gi)
            .map(|m| m.iter().collect())
            .unwrap_or_default();
        if nets.is_empty() {
            return;
        }
        let Some(page) = self.s.current_page().cloned() else {
            return;
        };
        let t = self.tokens();
        let stroke = Stroke::new(1.5, t.accent);
        for v in page.views().filter(|v| v.shows_copper()) {
            let Some(h) = self.net_hits(v) else { continue };
            let m = h.to_sheet;
            let s = |p: Point| sp(m.apply(p));
            for (it, _) in h
                .items
                .iter()
                .filter(|(i, _)| i.net.as_ref().is_some_and(|n| nets.contains(n)))
            {
                for sh in &it.shapes {
                    paint_outline(painter, sh, &s, stroke, &m);
                }
            }
        }
    }
}

fn paint_outline(
    painter: &egui::Painter,
    sh: &CopperShape,
    s: &dyn Fn(Point) -> Pos2,
    stroke: Stroke,
    m: &Affine,
) {
    use kdraft_board::copper::{arc_points, flatten_ring};
    match sh {
        CopperShape::Segment { a, b, .. } => {
            painter.line_segment([s(*a), s(*b)], stroke);
        }
        CopperShape::Arc {
            start, mid, end, ..
        } => {
            let pts: Vec<Pos2> = arc_points(*start, *mid, *end, 16)
                .into_iter()
                .map(s)
                .collect();
            painter.add(egui::Shape::line(pts, stroke));
        }
        CopperShape::Disc { center, radius } => {
            let c = s(*center);
            let e = s(Point::new(center.x + radius, center.y));
            let _ = m;
            painter.circle_stroke(c, (e - c).length(), stroke);
        }
        CopperShape::Area { rings } => {
            for r in rings {
                let pts: Vec<Pos2> = flatten_ring(r).into_iter().map(s).collect();
                if pts.len() > 1 {
                    painter.add(egui::Shape::closed_line(pts, stroke));
                }
            }
        }
    }
}
