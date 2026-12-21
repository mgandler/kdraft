//! Headless tests of net groups: groups made in the Net groups window, a
//! layer view switched to highlight in the inspector, a net picked on the
//! canvas, the legend on the page, and the export's group colours.

use std::path::PathBuf;

use eframe::egui;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use kdraft_board::geom::Point;
use kdraft_doc::netgroup::NetMode;
use kdraft_doc::{Item, TableKind};
use kdraft_engine::Session;
use kdraft_ui::App;
use serde_json::json;

fn harness() -> Harness<'static, App> {
    let ctx = egui::Context::default();
    let s = Session::new_for_board(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-minimal.kicad_pcb"),
        None,
    )
    .unwrap();
    Harness::builder()
        .with_size(egui::Vec2::new(1600.0, 1200.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(kdraft_ui::app::install_fonts)
        .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(&ctx, s, false))
}

fn screen(app: &App, p: Point) -> egui::Pos2 {
    let s = app.camera.to_screen(p);
    let o = app.canvas_origin;
    egui::pos2((o.x + s.x) as f32, (o.y + s.y) as f32)
}

#[test]
fn groups_highlight_pick_legend_and_export() {
    let mut h = harness();
    h.run_steps(3);
    // A layer view of F.Cu on the first page, selected.
    let v = h.state().s.doc().pages[0]
        .views()
        .next()
        .unwrap()
        .id
        .0
        .clone();
    h.state_mut().cmd(
        "item.set_layers",
        json!({ "ids": [v], "layers": ["F.Cu", "Edge.Cuts"] }),
    );
    h.state_mut()
        .cmd("item.set_kind", json!({ "ids": [v], "kind": "layer" }));
    h.state_mut().cmd("select.set", json!({ "ids": [v] }));
    h.run_steps(3);

    // Two groups from the Net groups window.
    h.state_mut().net_groups = Some(Default::default());
    h.run_steps(3);
    h.get_by_label("Add group").click();
    h.run_steps(3);
    h.get_by_label("Add group").click();
    h.run_steps(3);
    let names: Vec<String> = h
        .state()
        .s
        .doc()
        .net_groups()
        .into_iter()
        .map(|g| g.name)
        .collect();
    assert_eq!(names, vec!["Group 1", "Group 2"]);
    // Patterns through the commands the window runs.
    h.state_mut().cmd(
        "netgroup.update",
        json!({ "name": "Group 1", "add_nets": ["VCC"] }),
    );
    h.state_mut().cmd(
        "netgroup.update",
        json!({ "name": "Group 2", "add_nets": ["GND"] }),
    );
    h.state_mut().net_groups = None;
    h.run_steps(3);

    // Inspector: highlight, then tick Group 1.
    h.get_by_label("Highlight").click();
    h.run_steps(3);
    let view = |app: &App| match app.s.find_item(&kdraft_doc::Id(v.clone())).unwrap().1 {
        Item::View(v) => v.clone(),
        o => panic!("{o:?}"),
    };
    assert_eq!(view(h.state()).net_colors().mode, NetMode::Highlight);
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::CheckBox && n.label().as_deref() == Some("Group 1")
    })
    .click();
    h.run_steps(3);
    assert_eq!(view(h.state()).net_colors().groups, vec!["Group 1"]);
    // The page got a net legend.
    let legend = h.state().s.doc().pages[0]
        .items
        .iter()
        .any(|i| matches!(i, Item::Table(t) if t.kind == TableKind::NetLegend));
    assert!(legend);

    // Pick tool: the VCC pad of R1 (board 19.175, 10).
    h.state_mut().set_tool(kdraft_ui::tools::ToolKind::NetPick);
    h.run_steps(3);
    let board = h.state().s.board_arc().unwrap();
    let pad = board.footprint_by_reference("R1").unwrap().pads[0].position;
    let vv = view(h.state());
    let map = kdraft_render::view::ViewMap::new(&vv, h.state().s.board_box());
    let at = screen(h.state(), map.point(pad));
    h.hover_at(at);
    h.run_steps(3);
    let status = h.state().net_status.clone();
    assert_eq!(status.as_deref(), Some("net VCC (R1:1)"), "{status:?}");
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(3);
    assert!(h
        .state()
        .net_groups
        .as_ref()
        .is_some_and(|d| d.picked.contains("VCC")));

    // Export: the group colour as vector paths.
    let dir = tempfile::tempdir().unwrap();
    let g1 = h.state().s.doc().net_groups()[0].color.to_string();
    let ex = kdraft_engine::pipeline::export(
        &mut h.state_mut().s,
        &kdraft_engine::pipeline::ExportOptions {
            out: dir.path().join("x"),
            format: kdraft_engine::pipeline::Format::Svg,
            kicad: None,
            sheet_from_kicad: false,
            cache: dir.path().join("c"),
        },
    )
    .unwrap();
    let svg = std::fs::read_to_string(&ex.files[0]).unwrap();
    let n = svg.matches(g1.as_str()).count();
    assert!(n >= 3, "{g1} appears {n} times");
    assert!(svg.contains("NET GROUPS"));
}

/// A click at a screen position.
fn click_at(h: &mut Harness<'static, App>, at: egui::Pos2) {
    h.hover_at(at);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(3);
}

/// Overlay mode from the inspector, then the Net groups window: "Pick on
/// canvas" puts a clicked net into the selected group at once, the search
/// finds nets by class, and "Tick shown" ticks what the search found.
#[test]
fn overlay_pick_from_the_window_and_class_search() {
    let mut h = harness();
    h.run_steps(3);
    let v = h.state().s.doc().pages[0]
        .views()
        .next()
        .unwrap()
        .id
        .0
        .clone();
    h.state_mut().cmd(
        "item.set_layers",
        json!({ "ids": [v], "layers": ["F.Cu", "Edge.Cuts"] }),
    );
    h.state_mut()
        .cmd("item.set_kind", json!({ "ids": [v], "kind": "layer" }));
    h.state_mut().cmd("select.set", json!({ "ids": [v] }));
    h.state_mut()
        .cmd("netgroup.add", json!({ "name": "Supply" }));
    h.state_mut()
        .cmd("netgroup.add", json!({ "name": "Ground", "nets": ["GND"] }));
    h.run_steps(3);
    let view = |app: &App| match app.s.find_item(&kdraft_doc::Id(v.clone())).unwrap().1 {
        Item::View(v) => v.clone(),
        o => panic!("{o:?}"),
    };
    let group = |app: &App, name: &str| {
        app.s
            .doc()
            .net_groups()
            .into_iter()
            .find(|g| g.name == name)
            .unwrap()
    };

    // Inspector: Overlay, with Ground ticked.
    h.get_by_label("Overlay").click();
    h.run_steps(3);
    assert_eq!(view(h.state()).net_colors().mode, NetMode::Overlay);
    h.get_by(|n| {
        n.role() == egui::accesskit::Role::CheckBox && n.label().as_deref() == Some("Ground")
    })
    .click();
    h.run_steps(3);
    assert_eq!(view(h.state()).net_colors().groups, vec!["Ground"]);
    // The rest colour belongs to highlight and all, not to overlay.
    assert!(h.query_by_label("Hide").is_none());

    // The window, with the first group (Supply) selected.
    h.state_mut().net_groups = Some(Default::default());
    h.run_steps(3);
    h.get_by_label("Pick on canvas").click();
    h.run_steps(3);
    assert_eq!(h.state().tool.kind, kdraft_ui::tools::ToolKind::NetPick);
    assert!(h.state().net_groups.as_ref().is_some_and(|d| d.pick));
    // The window has shrunk to the pick bar.
    assert!(h.query_by_label("Tick shown").is_none());
    assert!(h.query_by_label("Done").is_some());

    // One plain click on the VCC pad of R1 puts VCC into Supply.
    let board = h.state().s.board_arc().unwrap();
    let pad = board.footprint_by_reference("R1").unwrap().pads[0].position;
    let vv = view(h.state());
    let map = kdraft_render::view::ViewMap::new(&vv, h.state().s.board_box());
    let at = screen(h.state(), map.point(pad));
    let over_window = h
        .ctx
        .layer_id_at(at)
        .is_some_and(|l| l.order == egui::Order::Middle);
    assert!(!over_window, "the window covers the pad at {at:?}");
    click_at(&mut h, at);
    assert_eq!(group(h.state(), "Supply").nets, vec!["VCC"]);
    assert!(h.state().net_groups.as_ref().unwrap().picked.is_empty());
    // A second click does not add it twice.
    click_at(&mut h, at);
    assert_eq!(group(h.state(), "Supply").nets, vec!["VCC"]);

    // Esc leaves the pick tool and ends picking from the window.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_ne!(h.state().tool.kind, kdraft_ui::tools::ToolKind::NetPick);
    assert!(!h.state().net_groups.as_ref().unwrap().pick);
    assert!(h.query_by_label("Done").is_none());

    // "Done" in the bar does the same.
    h.get_by_label("Pick on canvas").click();
    h.run_steps(3);
    h.get_by_label("Done").click();
    h.run_steps(3);
    assert_ne!(h.state().tool.kind, kdraft_ui::tools::ToolKind::NetPick);
    assert!(!h.state().net_groups.as_ref().unwrap().pick);

    // Search by class (the fixture has no project: every net is in
    // Default), narrowed by a name, then "Tick shown".
    let all = h.state().s.board_arc().unwrap().net_names().len();
    assert!(all >= 2);
    h.state_mut().net_groups.as_mut().unwrap().filter = "class:default gnd".to_string();
    h.run_steps(3);
    h.get_by_label("Tick shown").click();
    h.run_steps(3);
    let picked: Vec<String> = h
        .state()
        .net_groups
        .as_ref()
        .unwrap()
        .picked
        .iter()
        .cloned()
        .collect();
    assert_eq!(picked, vec!["GND"]);
    h.get_by_label("Untick all").click();
    h.run_steps(3);
    h.state_mut().net_groups.as_mut().unwrap().filter = "class:default".to_string();
    h.run_steps(3);
    h.get_by_label("Tick shown").click();
    h.run_steps(3);
    assert_eq!(h.state().net_groups.as_ref().unwrap().picked.len(), all);
    h.state_mut().net_groups.as_mut().unwrap().filter = "class:mains".to_string();
    h.run_steps(3);
    h.get_by_label("Untick all").click();
    h.run_steps(3);
    assert!(h.state().net_groups.as_ref().unwrap().picked.is_empty());
}

/// The net legend can be picked up and moved like any other table: its
/// bounds used to be a single point, so there was nothing on the canvas to
/// grab.
#[test]
fn the_net_legend_can_be_selected_and_dragged() {
    let mut h = harness();
    h.run_steps(3);
    h.state_mut()
        .cmd("netgroup.add", json!({ "name": "Supply", "nets": ["VCC"] }));
    h.state_mut()
        .cmd("netgroup.add", json!({ "name": "Ground", "nets": ["GND"] }));
    assert!(h.state_mut().cmd(
        "item.add_table",
        json!({ "kind": "net_legend", "at": [60.0, 60.0] })
    ));
    h.run_steps(3);
    let legend = |app: &App| match app.s.doc().pages[0]
        .items
        .iter()
        .find(|i| matches!(i, Item::Table(t) if t.kind == TableKind::NetLegend))
        .expect("a net legend on the page")
    {
        Item::Table(t) => t.clone(),
        o => panic!("{o:?}"),
    };
    let t = legend(h.state());
    // It has a box of its own, and it is hit where it is drawn.
    let item = Item::Table(t.clone());
    let b = h.state().s.item_bounds(&item).expect("a box");
    assert!(
        b.max.x - b.min.x > 1.0 && b.max.y - b.min.y > 1.0,
        "the legend has no box to grab: {b:?}"
    );
    let mid = Point::new((b.min.x + b.max.x) / 2.0, (b.min.y + b.max.y) / 2.0);
    assert!(h.state().s.item_hit(&item, mid, 0.0), "no hit at {mid:?}");
    // Clicked on the canvas it is selected, and dragged it moves.
    let at = screen(h.state(), mid);
    click_at(&mut h, at);
    assert_eq!(
        h.state().s.selection.items,
        vec![t.id.clone()],
        "the legend was not selected"
    );
    let to = Point::new(mid.x + 20.0, mid.y + 15.0);
    let (from, dest) = (screen(h.state(), mid), screen(h.state(), to));
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for k in 1..=6 {
        h.hover_at(from + (dest - from) * (k as f32 / 6.0));
        h.step();
    }
    h.drop_at(dest);
    h.run_steps(3);
    let moved = legend(h.state());
    assert!(
        (moved.at.x - t.at.x).abs() > 10.0 && (moved.at.y - t.at.y).abs() > 5.0,
        "the legend did not move: {:?} -> {:?}",
        t.at,
        moved.at
    );
}
