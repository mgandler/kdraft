//! Sessions over an ODB++ job: document source, reload, capabilities.

use std::path::{Path, PathBuf};

use kdraft_doc::BoardFormat;

use crate::{Registry, Session};

fn job() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/odb/minimal")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let d = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &d);
        } else {
            std::fs::copy(e.path(), d).unwrap();
        }
    }
}

#[test]
fn new_document_for_a_job_saves_reopens_and_reloads() {
    let t = tempfile::tempdir().unwrap();
    let j = t.path().join("job");
    copy_dir(&job(), &j);
    let doc = t.path().join("job.kdraft");
    let mut s =
        Session::new_for_board_with(&j, Some(&doc), None, &Default::default(), None).unwrap();
    assert_eq!(
        s.doc().source.format,
        BoardFormat::Odb {
            step: Some("PCB".into()),
            outline: None,
        }
    );
    assert_eq!(s.doc().source.board, "job");
    assert!(!s.capabilities().kicad_cli && !s.capabilities().schematic_bom);
    assert!(s.project().is_none());
    // Same default set as for KiCad boards: fabrication, assembly, drill
    // and stack-up.
    assert!(s.doc().pages.len() >= 4);
    let reg = Registry::new();
    reg.execute(&mut s, "document.save", serde_json::json!({}))
        .unwrap();
    let text = std::fs::read_to_string(&doc).unwrap();
    assert!(text.contains("(odb \"job\""), "{text}");

    let mut o = Session::open(&doc).unwrap();
    assert!(
        o.board_state().error.is_none(),
        "{:?}",
        o.board_state().error
    );
    assert_eq!(o.board().unwrap().footprints.len(), 4);
    assert_eq!(o.board_state().format, s.doc().source.format);

    // A change in the job folder is a semantic change on reload.
    let comps = j.join("steps/pcb/layers/comp_+_top/components");
    let c = std::fs::read_to_string(&comps).unwrap();
    std::fs::write(
        &comps,
        c.replace("CMP 0 10 10 0 N R1", "CMP 0 11 10 0 N R1"),
    )
    .unwrap();
    let d = o.reload_board().unwrap().unwrap();
    assert!(!d.is_empty());

    // KiCad-only features say why they are missing.
    let page = o.doc().pages[0].id.0.clone();
    let e = reg
        .execute(
            &mut o,
            "item.add_view",
            serde_json::json!({ "page": page, "kind": "render3d" }),
        )
        .unwrap_err();
    assert!(e.to_string().contains("ODB++"), "{e}");
    let view = o.doc().pages[0].views().next().unwrap().id.0.clone();
    let e = reg
        .execute(
            &mut o,
            "item.set_render",
            serde_json::json!({ "ids": [view], "mode": "plot" }),
        )
        .unwrap_err();
    assert!(e.to_string().contains("ODB++"), "{e}");
}

#[test]
fn export_of_a_job_has_no_kicad_notes() {
    let t = tempfile::tempdir().unwrap();
    let doc = t.path().join("m.kdraft");
    let mut s =
        Session::new_for_board_with(&job(), Some(&doc), None, &Default::default(), None).unwrap();
    let r = crate::pipeline::export(
        &mut s,
        &crate::pipeline::ExportOptions {
            out: t.path().join("m.pdf"),
            format: crate::pipeline::Format::Pdf,
            kicad: None,
            cache: t.path().join("cache"),
            sheet_from_kicad: false,
        },
    )
    .unwrap();
    assert!(
        r.notes
            .iter()
            .all(|n| !n.contains("kicad-cli") && !n.contains("natively")),
        "{:?}",
        r.notes
    );
}

/// Timings on user board B (KDRAFT_ODB_SAMPLE): board model, and drawing
/// each copper layer view into a display list. Prints counts and times.
#[test]
#[ignore]
fn private_job_layer_view_timings() {
    let Some(p) = std::env::var_os("KDRAFT_ODB_SAMPLE") else {
        eprintln!("KDRAFT_ODB_SAMPLE not set");
        return;
    };
    let p = PathBuf::from(p);
    let t = std::time::Instant::now();
    let mut s = Session::new_for_board_with(&p, None, None, &Default::default(), None).unwrap();
    eprintln!("session (board model with artwork): {:?}", t.elapsed());
    let reg = Registry::new();
    let view = s.doc().pages[0].views().next().unwrap().id.0.clone();
    reg.execute(
        &mut s,
        "view.pages_per_layer",
        serde_json::json!({ "view": view, "set": "copper" }),
    )
    .unwrap();
    let (inputs, _) = crate::pipeline::RenderInputs::from_session(&mut s, None).unwrap();
    let b = s.board().unwrap();
    let n: usize = b.art.iter().map(|a| a.items.len()).sum();
    eprintln!("{} layers of artwork, {n} items", b.art.len());
    for page in &s.doc().pages {
        for it in &page.items {
            if let kdraft_doc::Item::View(v) = it {
                let t = std::time::Instant::now();
                let (items, _) = inputs.render_item(it);
                eprintln!(
                    "view {:?} {:?}: {} display items in {:?}",
                    v.kind,
                    v.layers.first(),
                    items.len(),
                    t.elapsed()
                );
            }
        }
    }
}

/// Rendered SVG of every page of `s`.
fn svg_pages(s: &mut Session, dir: &Path) -> String {
    let ex = crate::pipeline::export(
        s,
        &crate::pipeline::ExportOptions {
            out: dir.join("out"),
            format: crate::pipeline::Format::Svg,
            kicad: None,
            cache: dir.join("cache"),
            sheet_from_kicad: false,
        },
    )
    .unwrap();
    ex.files
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Net groups over a job's nets (eda/data NET records): group commands,
/// the four colour modes on its copper layer pages, the legend.
#[test]
fn net_groups_colour_a_job_in_all_modes() {
    use kdraft_doc::netgroup::{NetMode, REST_DEFAULT};
    use serde_json::json;
    let t = tempfile::tempdir().unwrap();
    let mut s = Session::new_for_board_with(&job(), None, None, &Default::default(), None).unwrap();
    let r = Registry::new();
    // The job's nets are what groups match.
    let nets = s.board().unwrap().net_names();
    assert!(
        nets.iter().any(|n| n == "GND") && nets.iter().any(|n| n == "VCC"),
        "{nets:?}"
    );
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Ground", "nets": ["GND"], "color": "#2E7D32", "label": "0 V" }),
    )
    .unwrap();
    r.execute(
        &mut s,
        "netgroup.add",
        json!({ "name": "Supply", "nets": ["V?C"], "color": "#D62728" }),
    )
    .unwrap();
    let a = s.net_assignment();
    assert_eq!(a.group_of["GND"], 0);
    assert_eq!(a.group_of["VCC"], 1);
    let o = r
        .execute(
            &mut s,
            "view.pages_per_layer",
            json!({ "reference": "new", "set": "copper" }),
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
    let base = svg_pages(&mut s, t.path());
    assert!(base.contains("#1F77B4") && !base.contains("#D62728"));
    assert!(!base.contains("NET GROUPS"));

    // All: every group in its colour, other copper in the rest colour.
    r.execute(
        &mut s,
        "view.set_net_colors",
        json!({ "ids": [v], "mode": "all" }),
    )
    .unwrap();
    let all = svg_pages(&mut s, t.path());
    assert!(all.contains("#D62728") && all.contains("#2E7D32"));
    assert!(!all.contains("<image"), "net copper must stay vector");
    // The legend lists both groups with their nets, counts and labels.
    for w in ["NET GROUPS", "Ground", "Supply", "0 V", "GND", "VCC"] {
        assert!(all.contains(w), "legend misses {w}");
    }

    // Highlight: only the chosen group, the rest grey.
    r.execute(
        &mut s,
        "view.set_net_colors",
        json!({ "ids": [v], "mode": "highlight", "groups": ["Supply"] }),
    )
    .unwrap();
    let hl = svg_pages(&mut s, t.path());
    assert!(hl.contains("#D62728") && hl.contains(&rest));

    // Overlay: the chosen group over the layer colour, no grey.
    r.execute(
        &mut s,
        "view.set_net_colors",
        json!({ "ids": [v], "mode": "overlay", "groups": ["Supply"] }),
    )
    .unwrap();
    let ov = svg_pages(&mut s, t.path());
    assert!(ov.contains("#D62728") && ov.contains("#1F77B4"));
    assert!(!ov.contains(&rest));

    // Off: back to the layer colour only.
    r.execute(
        &mut s,
        "view.set_net_colors",
        json!({ "ids": [v], "mode": "off" }),
    )
    .unwrap();
    let off_view = match s.find_item(&kdraft_doc::Id(v.clone())).unwrap().1 {
        kdraft_doc::Item::View(x) => x.net_colors().mode,
        _ => unreachable!(),
    };
    assert_eq!(off_view, NetMode::Off);
    let off = svg_pages(&mut s, t.path());
    // Only the legends that stay on the pages show the group colour.
    let red = |x: &str| x.matches("#D62728").count();
    let legends = off.matches("NET GROUPS").count();
    assert!(off.contains("#1F77B4"));
    assert_eq!(red(&off), legends, "{} {}", red(&off), red(&all));
    assert!(red(&all) > legends);
}

/// A job whose step profile is not the board (as some writers leave it).
fn altium_job() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/odb/altium-profile")
}

#[test]
fn an_outline_from_a_layer_is_used_reported_and_can_be_chosen() {
    let t = tempfile::tempdir().unwrap();
    let j = t.path().join("job");
    copy_dir(&altium_job(), &j);
    let doc = t.path().join("job.kdraft");
    let mut s =
        Session::new_for_board_with(&j, Some(&doc), None, &Default::default(), None).unwrap();
    // The board is the rectangle the mechanical layer draws, not the
    // small circle in the profile.
    let b = s.board().unwrap();
    let bb = b.outline.bbox.unwrap();
    assert_eq!((bb.width(), bb.height()), (60.0, 40.0));
    assert_eq!(
        b.origin.as_ref().unwrap().outline_source,
        kdraft_board::OutlineSource::Layer("BOARD_OUTLINE_M8".into())
    );
    assert!(
        b.warnings.iter().any(|w| w.contains("BOARD_OUTLINE_M8")),
        "{:?}",
        b.warnings
    );
    // Said in `check` as well.
    let rep = crate::check::check(&mut s);
    let f = rep
        .findings
        .iter()
        .find(|f| f.code == "odb-outline")
        .expect("a finding");
    assert!(
        f.message.contains("the layer BOARD_OUTLINE_M8"),
        "{}",
        f.message
    );

    // The user forces the profile: the board is the circle again, and
    // the choice is written to the file and read back.
    let reg = Registry::new();
    reg.execute(
        &mut s,
        "document.set_odb_outline",
        serde_json::json!({ "outline": "profile" }),
    )
    .unwrap();
    s.reload_board().unwrap();
    let bb = s.board().unwrap().outline.bbox.unwrap();
    assert!(bb.width() < 7.0 && bb.height() < 7.0, "{bb:?}");
    assert!(s
        .board()
        .unwrap()
        .origin
        .as_ref()
        .unwrap()
        .outline_source
        .is_profile());
    assert!(!crate::check::check(&mut s)
        .findings
        .iter()
        .any(|f| f.code == "odb-outline"));
    reg.execute(&mut s, "document.save", serde_json::json!({}))
        .unwrap();
    let text = std::fs::read_to_string(&doc).unwrap();
    assert!(text.contains("(outline \"profile\")"), "{text}");
    let o = Session::open(&doc).unwrap();
    assert_eq!(
        o.doc().source.format,
        BoardFormat::Odb {
            step: Some("PCB".into()),
            outline: Some("profile".into()),
        }
    );
    assert!(o.board().unwrap().outline.bbox.unwrap().width() < 7.0);

    // A layer by name, and back to kdraft's own choice.
    reg.execute(
        &mut s,
        "document.set_odb_outline",
        serde_json::json!({ "outline": "KEEP-OUT_LAYER" }),
    )
    .unwrap();
    s.reload_board().unwrap();
    let bb = s.board().unwrap().outline.bbox.unwrap();
    assert_eq!((bb.width(), bb.height()), (56.0, 36.0));
    reg.execute(
        &mut s,
        "document.set_odb_outline",
        serde_json::json!({ "outline": null }),
    )
    .unwrap();
    s.reload_board().unwrap();
    assert_eq!(
        s.board().unwrap().origin.as_ref().unwrap().outline_source,
        kdraft_board::OutlineSource::Layer("BOARD_OUTLINE_M8".into())
    );
    // Undo takes the setting back.
    assert!(s.undo().is_some());
    assert_eq!(
        s.doc().source.format,
        BoardFormat::Odb {
            step: Some("PCB".into()),
            outline: Some("KEEP-OUT_LAYER".into()),
        }
    );
}
