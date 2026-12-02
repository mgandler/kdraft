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
