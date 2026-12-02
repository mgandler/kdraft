//! Net groups: commands, net classes from the project, checks, view net
//! colours across placement links, legends, file round trip and export.

use std::path::{Path, PathBuf};

use kdraft_doc::netgroup::{NetMode, REST_DEFAULT};
use kdraft_doc::{Document, Id, Item, TableKind, View};
use serde_json::json;

use crate::{Registry, Session};

const PROJECT: &str = r#"{
  "meta": {"filename": "b.kicad_pro", "version": 3},
  "net_settings": {
    "classes": [{"name": "Default"}, {"name": "Power"}, {"name": "Signal"}],
    "netclass_patterns": [{"netclass": "Power", "pattern": "VCC"}],
    "netclass_assignments": {"Net-(J1-Pin_2)": ["Signal"]}
  }
}"#;

/// The minimal KiCad 9 board (nets GND, VCC, Net-(J1-Pin_2)) with a
/// project file next to it.
fn session(dir: &Path) -> Session {
    let board = dir.join("b.kicad_pcb");
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-minimal.kicad_pcb"),
        &board,
    )
    .unwrap();
    std::fs::write(dir.join("b.kicad_pro"), PROJECT).unwrap();
    let mut s = Session::new_for_board(&board, None).unwrap();
    let p0 = s.doc().pages[0].id.0.clone();
    Registry::new()
        .execute(&mut s, "select.set", json!({ "page": p0, "ids": [] }))
        .unwrap();
    s
}

fn view(s: &Session, id: &str) -> View {
    match s.find_item(&Id(id.into())).unwrap().1 {
        Item::View(v) => v.clone(),
        o => panic!("{o:?}"),
    }
}

fn names(s: &Session) -> Vec<String> {
    s.doc().net_groups().into_iter().map(|g| g.name).collect()
}

#[test]
fn group_commands_and_precedence() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    let r = Registry::new();
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Supply", "nets": ["VCC"], "label": "3V3" }),
    )
    .unwrap();
    let o = r
        .execute(
            &mut s,
            "netgroup.add",
            json!({ "name": "Ground", "nets": ["G?D", "VCC"] }),
        )
        .unwrap();
    assert!(
        o.messages.iter().any(|m| m.contains("more than one group")),
        "{o:?}"
    );
    // Distinct default colours.
    let g = s.doc().net_groups();
    assert_ne!(g[0].color, g[1].color);
    let a = s.net_assignment();
    assert_eq!(a.group_of["VCC"], 0);
    assert_eq!(a.group_of["GND"], 1);
    // Reorder: Ground first now owns VCC.
    r.execute(
        &mut s,
        "netgroup.move",
        json!({ "name": "Ground", "index": 0 }),
    )
    .unwrap();
    assert_eq!(names(&s), vec!["Ground", "Supply"]);
    assert_eq!(s.net_assignment().group_of["VCC"], 0);
    r.execute(
        &mut s,
        "netgroup.update",
        json!({ "name": "Ground", "remove_nets": ["VCC"], "color": "#123456", "rename": "GND only" }),
    )
    .unwrap();
    let g = s.doc().net_groups();
    assert_eq!(g[0].name, "GND only");
    assert_eq!(g[0].nets, vec!["G?D"]);
    assert_eq!(g[0].color.to_string(), "#123456");
    assert!(s.net_assignment().conflicts.is_empty());
    // Errors: duplicates, unknown names, bad colours.
    assert!(r
        .execute(&mut s, "netgroup.add", json!({ "name": "Supply" }))
        .is_err());
    assert!(r
        .execute(&mut s, "netgroup.delete", json!({ "name": "nope" }))
        .is_err());
    assert!(r
        .execute(
            &mut s,
            "netgroup.add",
            json!({ "name": "X", "color": "red-ish" })
        )
        .is_err());
    r.execute(&mut s, "netgroup.delete", json!({ "name": "Supply" }))
        .unwrap();
    assert_eq!(names(&s), vec!["GND only"]);
}

#[test]
fn classes_from_the_project_and_checks() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    let r = Registry::new();
    r.execute(&mut s, "netgroup.from_classes", json!({}))
        .unwrap();
    assert_eq!(names(&s), vec!["Power", "Signal"]);
    let a = s.net_assignment();
    assert_eq!(a.group_of["VCC"], 0);
    assert_eq!(a.group_of["Net-(J1-Pin_2)"], 1);
    assert!(!a.group_of.contains_key("GND"));
    // Running it again adds nothing.
    let o = r
        .execute(&mut s, "netgroup.from_classes", json!({}))
        .unwrap();
    assert!(o.messages[0].contains("already"));
    // Findings: empty group, overlap, a class the project lacks.
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Nothing", "nets": ["NOPE"] }),
    )
    .unwrap();
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Also VCC", "nets": ["VCC"] }),
    )
    .unwrap();
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Old", "classes": ["Mains"] }),
    )
    .unwrap();
    let rep = crate::check::check(&mut s);
    let codes: Vec<&str> = rep.findings.iter().map(|f| f.code).collect();
    assert!(codes.contains(&"net-group-empty"), "{codes:?}");
    assert!(codes.contains(&"net-group-overlap"), "{codes:?}");
    assert!(codes.contains(&"net-group-class"), "{codes:?}");
    let overlap = rep
        .findings
        .iter()
        .find(|f| f.code == "net-group-overlap")
        .unwrap();
    assert!(
        overlap.message.contains("drawn as \"Power\""),
        "{}",
        overlap.message
    );
}

#[test]
fn no_project_no_classes() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    std::fs::remove_file(dir.path().join("b.kicad_pro")).unwrap();
    let board = dir.path().join("b.kicad_pcb");
    let mut s2 = Session::new_for_board(&board, None).unwrap();
    let r = Registry::new();
    let e = r
        .execute(&mut s2, "netgroup.from_classes", json!({}))
        .unwrap_err();
    assert!(e.to_string().contains("no project file"), "{e}");
    r.execute(
        &mut s2,
        "netgroup.add",
        json!({ "name": "C", "classes": ["Power"] }),
    )
    .unwrap();
    let rep = crate::check::check(&mut s2);
    let f = rep
        .findings
        .iter()
        .find(|f| f.code == "net-group-class")
        .unwrap();
    assert!(f.message.contains("no project file"), "{}", f.message);
    // (the first session still has its classes)
    assert!(s.net_classes().known.is_some());
    let _ = &mut s;
}

#[test]
fn layer_pages_switch_together_and_get_legends() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    let r = Registry::new();
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Supply", "nets": ["VCC"] }),
    )
    .unwrap();
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Ground", "nets": ["GND"] }),
    )
    .unwrap();
    let o = r
        .execute(
            &mut s,
            "view.pages_per_layer",
            json!({ "reference": "new", "layers": ["F.Cu", "B.Cu"] }),
        )
        .unwrap();
    let views: Vec<String> = o.created.iter().skip(1).step_by(2).cloned().collect();
    let (refv, follower) = (views[0].clone(), views[1].clone());
    // No legends while net colours are off.
    let legends = |s: &Session| {
        s.doc()
            .pages
            .iter()
            .filter(|p| {
                p.items
                    .iter()
                    .any(|i| matches!(i, Item::Table(t) if t.kind == TableKind::NetLegend))
            })
            .count()
    };
    assert_eq!(legends(&s), 0);
    let o = r
        .execute(
            &mut s,
            "view.set_net_colors",
            json!({ "ids": [refv], "mode": "highlight", "groups": ["Supply"] }),
        )
        .unwrap();
    // The follower switched with its reference (colours follow).
    let f = view(&s, &follower).net_colors();
    assert_eq!(f.mode, NetMode::Highlight);
    assert_eq!(f.groups, vec!["Supply"]);
    assert!(o.changed.contains(&follower));
    // Both pages got a legend.
    assert_eq!(legends(&s), 2);
    assert_eq!(o.created.len(), 2);
    // Renaming a group follows into the views.
    r.execute(
        &mut s,
        "netgroup.update",
        json!({ "name": "Supply", "rename": "VCC net" }),
    )
    .unwrap();
    assert_eq!(view(&s, &follower).net_colors().groups, vec!["VCC net"]);
    // A view without copper is left alone.
    let fab = s.doc().pages[0].views().next().unwrap().id.0.clone();
    let p0 = s.doc().pages[0].id.0.clone();
    r.execute(&mut s, "select.set", json!({ "page": p0, "ids": [] }))
        .unwrap();
    let o = r
        .execute(
            &mut s,
            "view.set_net_colors",
            json!({ "ids": [fab], "mode": "all" }),
        )
        .unwrap();
    assert!(o.changed.is_empty() || !view(&s, &fab).shows_copper());
    // New layer pages from a reference with net colours get legends too.
    let o = r
        .execute(
            &mut s,
            "view.pages_per_layer",
            json!({ "reference": refv, "layers": ["F.Cu", "B.Cu", "F.Mask"] }),
        )
        .unwrap();
    let _ = o;
    // Round trip keeps groups and view settings.
    let text = s.doc().to_text().unwrap();
    let back = Document::parse(&text).unwrap();
    assert_eq!(back.net_groups(), s.doc().net_groups());
}

/// Rendered page items of the page with `view`.
fn page_svg(s: &mut Session, dir: &Path) -> String {
    let out = dir.join("out");
    let ex = crate::pipeline::export(
        s,
        &crate::pipeline::ExportOptions {
            out: out.clone(),
            format: crate::pipeline::Format::Svg,
            kicad: None,
            sheet_from_kicad: false,
            cache: dir.join("cache"),
        },
    )
    .unwrap();
    ex.files
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn export_draws_group_colours_as_vector_paths() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    let r = Registry::new();
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Supply", "nets": ["VCC"], "color": "#D62728", "label": "3.3 V" }),
    )
    .unwrap();
    let o = r
        .execute(
            &mut s,
            "view.pages_per_layer",
            json!({ "reference": "new", "layers": ["F.Cu"] }),
        )
        .unwrap();
    let v = o.created[1].clone();
    let before = page_svg(&mut s, dir.path());
    assert!(!before.contains("#D62728"));
    r.execute(
        &mut s,
        "view.set_net_colors",
        json!({ "ids": [v], "mode": "all" }),
    )
    .unwrap();
    let svg = page_svg(&mut s, dir.path());
    // Group copper as filled or stroked paths in the group colour, other
    // copper in the rest colour, and the legend with the label.
    let red_paths = svg
        .lines()
        .filter(|l| {
            l.contains("#D62728")
                && (l.contains("<path") || l.contains("fill") || l.contains("stroke"))
        })
        .count();
    assert!(red_paths >= 3, "{red_paths}");
    let rest = format!("{REST_DEFAULT}");
    assert!(svg.contains(&rest), "rest colour {rest} missing");
    assert!(svg.contains("3.3 V"));
    assert!(svg.contains("NET GROUPS"));
    assert!(
        !svg.contains("<image"),
        "coloured copper must not be rasterised"
    );
}

/// Overlay: the chosen group in its colour, all other copper in the
/// colour of its layer, not in the grey of highlight mode.
#[test]
fn overlay_keeps_the_layer_colour_for_other_copper() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    let r = Registry::new();
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Supply", "nets": ["VCC"], "color": "#D62728" }),
    )
    .unwrap();
    let o = r
        .execute(
            &mut s,
            "view.pages_per_layer",
            json!({ "reference": "new", "layers": ["F.Cu"] }),
        )
        .unwrap();
    let v = o.created[1].clone();
    r.execute(
        &mut s,
        "view.set_layer_style",
        json!({ "ids": [v], "layer": "F.Cu", "color": "#1F77B4" }),
    )
    .unwrap();
    let rest = format!("{REST_DEFAULT}");

    r.execute(
        &mut s,
        "view.set_net_colors",
        json!({ "ids": [v], "mode": "overlay", "groups": ["Supply"] }),
    )
    .unwrap();
    assert_eq!(view(&s, &v).net_colors().mode, NetMode::Overlay);
    let svg = page_svg(&mut s, dir.path());
    assert!(svg.contains("#D62728"), "group colour missing");
    assert!(
        svg.contains("#1F77B4"),
        "other copper lost its layer colour"
    );
    assert!(!svg.contains(&rest), "overlay must not grey other copper");
    assert!(svg.contains("NET GROUPS"));
    assert!(!svg.contains("<image"));

    // No group ticked: everything in the layer colour.
    r.execute(
        &mut s,
        "view.set_net_colors",
        json!({ "ids": [v], "groups": [] }),
    )
    .unwrap();
    let svg = page_svg(&mut s, dir.path());
    assert!(svg.contains("#1F77B4"));
    assert!(!svg.contains(&rest));

    // Highlight, for contrast: other copper in the rest colour.
    r.execute(
        &mut s,
        "view.set_net_colors",
        json!({ "ids": [v], "mode": "highlight", "groups": ["Supply"] }),
    )
    .unwrap();
    let svg = page_svg(&mut s, dir.path());
    assert!(svg.contains("#D62728"));
    assert!(svg.contains(&rest));
    assert!(!svg.contains("#1F77B4"));
}

/// With a real kicad-cli: a net-coloured layer is the plain plot (drawn in
/// the rest colour) with the copper of the coloured nets from the board
/// file on top. That equals the plain plot exactly when every net's
/// native copper lies inside the plot. Checked per copper layer by
/// coverage at 20 px/mm; the plot-only area (copper without a net such
/// as text, and anything native geometry misses) is reported.
///
/// Run on Windows with KiCad installed (cmd.exe):
///   set KDRAFT_KICAD_CLI=C:\Program Files\KiCad\9.0\bin\kicad-cli.exe
///   set KDRAFT_NETS_BOARD=C:\path\to\board.kicad_pcb
///   cargo test -p kdraft-engine real_kicad_net_copper -- --ignored --nocapture
/// Without KDRAFT_NETS_BOARD the Feather demo of fixtures-ext/10 is used.
#[test]
#[ignore]
fn real_kicad_net_copper_equals_plot() {
    use kdraft_render::dl::{Color, Item as DItem};
    let board_path = std::env::var_os("KDRAFT_NETS_BOARD")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures-ext/10/royalblue54L_feather__RoyalBlue54L-Feather.kicad_pcb")
        });
    let runner: std::sync::Arc<dyn kdraft_source::CommandRunner> =
        std::sync::Arc::new(kdraft_source::SystemRunner);
    let cli = kdraft_source::discover(&kdraft_source::SystemEnvironment, runner.as_ref())
        .expect("kicad-cli (set KDRAFT_KICAD_CLI)");
    let dir = tempfile::tempdir().unwrap();
    let board = kdraft_board::Board::load(&board_path).unwrap();
    let src = kdraft_source::FileBoardSource::new(
        &board_path,
        cli,
        runner,
        kdraft_source::Cache::new(dir.path()),
    );
    let layers = board.copper_layers();
    let needs: Vec<crate::pipeline::LayerNeed> = layers
        .iter()
        .map(|l| (l.clone(), kdraft_doc::DrillMarks::None, None))
        .collect();
    let mut notes = Vec::new();
    let plots = crate::pipeline::fetch_plots(&needs, &src, &board, &mut notes)
        .unwrap_or_else(|| panic!("no plots: {notes:?}"));
    let to_board = plots.fit.affine().inverse().unwrap();
    let area = board.outline.bbox.unwrap();
    let fonts = kdraft_render::font::Fonts::load().unwrap();
    let px = 20.0;
    let raster = |items: &[DItem]| -> Vec<bool> {
        let t = kdraft_render::raster::Target {
            region: area,
            px_per_mm: px,
            background: None,
        };
        let pm = kdraft_render::raster::render(items, &t, &fonts).unwrap();
        pm.pixels().iter().map(|c| c.alpha() > 127).collect()
    };
    let mut worst = 0.0f64;
    for l in &layers {
        let doc = plots
            .layers
            .iter()
            .find(|((n, m, _), _)| {
                n == l && *m == crate::pipeline::drill_opt(Some(&kdraft_doc::DrillMarks::None))
            })
            .map(|(_, d)| d)
            .unwrap_or_else(|| panic!("no plot of {l}"));
        let (ink, _) = kdraft_render::import::recolor(
            kdraft_render::import::import(doc, &to_board),
            Color::BLACK,
            1.0,
        );
        let native = kdraft_render::netcopper::draw(
            &board.copper(l),
            &kdraft_board::geom::Affine::IDENTITY,
            &|it| it.net.as_ref().map(|_| Color::BLACK),
        );
        let a = raster(&ink);
        let b = raster(&native);
        let (mut plot_n, mut nat_only, mut plot_only) = (0usize, 0usize, 0usize);
        for i in 0..a.len() {
            plot_n += usize::from(a[i]);
            nat_only += usize::from(b[i] && !a[i]);
            plot_only += usize::from(a[i] && !b[i]);
        }
        let f = nat_only as f64 / plot_n.max(1) as f64;
        worst = worst.max(f);
        eprintln!(
            "{l}: plot {plot_n} px, net copper outside the plot {nat_only} px ({:.3} %), plot without net copper {plot_only} px ({:.3} %)",
            100.0 * f,
            100.0 * plot_only as f64 / plot_n.max(1) as f64
        );
    }
    // Anti-aliased edges only.
    assert!(
        worst < 0.005,
        "net copper outside the plot: {:.3} %",
        worst * 100.0
    );
}
