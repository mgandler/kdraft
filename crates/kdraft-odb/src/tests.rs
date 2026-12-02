//! Reading the hand-written fixture job as a directory and as archives,
//! the public sample jobs when fetched, and hostile input.

use std::path::{Path, PathBuf};

use crate::job::{Job, StepChoice};
use crate::text::Units;
use crate::vfs::{build, Container, Vfs};

pub(crate) fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/odb/minimal")
}

/// All files of a directory as (relative path, bytes).
pub(crate) fn files(dir: &Path, prefix: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((format!("{prefix}{rel}"), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn check_minimal(j: &Job) {
    assert_eq!(j.info.name.as_deref(), Some("minimal"));
    assert_eq!(j.units(), Units::Mm);
    assert_eq!(j.choose_step(), StepChoice::One("PCB".into()));
    let s = j.summary(None);
    let b = s.board.as_ref().unwrap();
    assert_eq!(b.size, Some((40.0, 30.0)));
    assert_eq!(b.copper_layers, 3);
    assert_eq!((b.components_top, b.components_bottom), (3, 1));
    assert_eq!(b.packages, 3);
    assert_eq!(b.nets, 3);
    assert_eq!(b.drill_layers, 3);
    assert_eq!(b.holes, 7, "holes and the slot");
    assert_eq!(b.drill_sizes, 4);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let text = s.text();
    assert!(
        text.contains("step:        PCB (board) repeated by PANEL"),
        "{text}"
    );
    assert!(text.contains("step:        PANEL repeats PCB"), "{text}");
    assert!(text.contains("GND"), "{text}");
    assert!(text.contains("span top..gnd"), "{text}");
    let f = j.features("PCB", "TOP").unwrap();
    assert_eq!(f.features.len(), 14, "{:?}", f.warnings);
    let eda = j.eda("PCB").unwrap();
    let nets = eda.feature_nets("top");
    assert_eq!(eda.nets[nets[&6]].name, "GND");
    assert_eq!(eda.nets[nets[&0]].name, "VCC");
    let sym = j.symbol_features("kd_cross").unwrap().unwrap();
    assert_eq!(sym.features.len(), 2);
    let font = j.font().unwrap().unwrap();
    assert!(font.glyphs.contains_key(&'R'));
}

#[test]
fn minimal_job_as_directory() {
    let j = Job::open(&fixture()).unwrap();
    assert_eq!(j.vfs.container, Container::Directory);
    check_minimal(&j);
}

#[test]
fn minimal_job_as_archives_with_mixed_case_and_compression() {
    let mut fs = files(&fixture(), "Minimal/");
    // Upper-case folder spelling and one file compressed per file.
    for (p, b) in &mut fs {
        if p.ends_with("steps/pcb/layers/top/features") {
            *p = p.replace(
                "steps/pcb/layers/top/features",
                "Steps/PCB/Layers/TOP/Features.Z",
            );
            *b = crate::lzw::compress(b);
        }
        if p.ends_with("eda/data") {
            *p = format!("{p}.gz");
            use std::io::Write;
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            e.write_all(b).unwrap();
            *b = e.finish().unwrap();
        }
    }
    let refs: Vec<(&str, &[u8])> = fs.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes, kind) in [
        ("job.tgz", build::tgz(&refs), Container::Tgz),
        ("job.tar", build::tar(&refs), Container::Tar),
        ("job.zip", build::zip(&refs), Container::Zip),
    ] {
        let p = dir.path().join(name);
        std::fs::write(&p, &bytes).unwrap();
        assert!(crate::job::is_job(&p));
        let j = Job::open(&p).unwrap();
        assert_eq!(j.vfs.container, kind);
        assert_eq!(j.vfs.root, "Minimal");
        check_minimal(&j);
    }
}

#[test]
fn bad_input_names_the_file_and_never_panics() {
    let fs = files(&fixture(), "");
    // Truncate each text file at several points and parse what remains.
    for (p, b) in &fs {
        for cut in [0, b.len() / 3, b.len() / 2, b.len().saturating_sub(1)] {
            let mut v = fs.clone();
            for (q, c) in &mut v {
                if q == p {
                    c.truncate(cut);
                }
            }
            let refs: Vec<(&str, &[u8])> =
                v.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
            let Ok(vfs) = Vfs::from_bytes(&build::zip(&refs)) else {
                continue;
            };
            let Ok(j) = Job::from_vfs(Path::new("x.zip"), vfs, [0; 32]) else {
                continue;
            };
            let _ = j.summary(None);
        }
    }
    // A broken surface names file and line.
    let mut v = fs.clone();
    for (q, c) in &mut v {
        if q == "steps/pcb/profile" {
            *c = b"UNITS=MM\nS P 0\nOB 0 0 I\nOS 1 1\nSE\n".to_vec();
        }
    }
    let refs: Vec<(&str, &[u8])> = v.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let j = Job::from_vfs(
        Path::new("x"),
        Vfs::from_bytes(&build::zip(&refs)).unwrap(),
        [0; 32],
    )
    .unwrap();
    let e = j.profile("PCB").unwrap_err().to_string();
    assert!(e.starts_with("steps/pcb/profile:5:"), "{e}");
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]
    #[test]
    fn random_and_shuffled_features_never_panic(
        bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..4000),
        seed in 0u64..1000,
    ) {
        let text = String::from_utf8_lossy(&bytes);
        let _ = crate::features::parse("f", &text, Units::Mm);
        let _ = crate::eda::EdaData::parse("e", &text, Units::Mm);
        let _ = crate::eda::components("c", &text, Units::Mm);
        let _ = crate::bom::Bom::parse("b", &text);
        let _ = crate::matrix::Matrix::parse("m", &text);
        let _ = crate::step::tools("t", &text, Units::Mm);
        let _ = crate::step::StepHeader::parse("s", &text, Units::Mm);
        let _ = crate::lzw::decompress(&bytes);
        let _ = Vfs::from_bytes(&bytes);
        // Lines of the real top layer in a shuffled order.
        let top = std::fs::read_to_string(fixture().join("steps/pcb/layers/top/features")).unwrap();
        let mut lines: Vec<&str> = top.lines().collect();
        let n = lines.len();
        for i in 0..n {
            let j = ((seed as usize).wrapping_mul(2654435761) ^ i.wrapping_mul(40503)) % n;
            lines.swap(i, j);
        }
        let _ = crate::features::parse("f", &lines.join("\n"), Units::Mm);
        for name in ["r", "rect10", "thr", "s_ths1x1x1x99999x1", "dpack1x1x0x0x0x0", "moire1x1x99999999", "oct1x1x5", "x1x1"] {
            let _ = crate::symbols::shape(name, Units::Mm);
        }
    }
}

fn ext(name: &str) -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures-ext/odb")
        .join(name);
    if p.exists() {
        Some(p)
    } else {
        eprintln!(
            "{} not present; skipping (run scripts/fetch-fixtures.sh)",
            p.display()
        );
        None
    }
}

#[test]
fn ext_public_samples() {
    for (name, step) in [
        ("sample_design.tgz", "step"),
        ("designodb_rigidflex.tgz", "cellular_flip-phone"),
    ] {
        let Some(p) = ext(name) else { continue };
        let t = std::time::Instant::now();
        let j = Job::open(&p).unwrap();
        match j.choose_step() {
            StepChoice::One(s) => assert!(s.eq_ignore_ascii_case(step), "{s}"),
            o => panic!("{o:?}"),
        }
        let s = j.summary(None);
        let b = s.board.as_ref().unwrap();
        eprintln!("{name}: {:?}; {}", t.elapsed(), s.text());
        assert!(b.components_top + b.components_bottom > 10);
        assert!(b.holes > 10);
        assert!(b.size.is_some());
        assert_eq!(j.units(), Units::Inch);
        let t = std::time::Instant::now();
        let board = crate::board::board(&j, step).unwrap();
        let holes = board.holes();
        eprintln!(
            "{name}: board model in {:?}: {} footprints, {} holes ({} with pads), {} drill rows, {} nets, stackup {:?} layers, thickness {:?}, {} warnings",
            t.elapsed(),
            board.footprints.len(),
            holes.len(),
            holes.iter().filter(|h| h.kind == kdraft_board::HoleKind::Pad).count(),
            board.drill_table().len(),
            board.nets.len(),
            board.stackup.as_ref().map(|s| s.layers.len()),
            board.thickness,
            board.warnings.len()
        );
        assert!(board.outline.is_closed());
        assert_eq!(
            board.footprints.len(),
            b.components_top + b.components_bottom
        );
        assert_eq!(holes.len(), b.holes);
        // Every toeprint is where the package pin lands.
        let eda = j.eda(step).unwrap();
        for bottom in [false, true] {
            for c in j.components(step, bottom).unwrap().0 {
                let pkg = &eda.packages[c.pkg];
                for tp in &c.toeprints {
                    let p = crate::board::place(&c, bottom, pkg.pins[tp.pin].center);
                    assert!(p.approx_eq(tp.at, 2e-3), "{name} {} {}", c.name, tp.pin);
                }
            }
        }
    }
}

/// User board B (a KiCad ODB++ export), from KDRAFT_ODB_SAMPLE.
#[test]
#[ignore]
fn private_job_summary() {
    let Some(p) = std::env::var_os("KDRAFT_ODB_SAMPLE") else {
        eprintln!("KDRAFT_ODB_SAMPLE not set");
        return;
    };
    let t = std::time::Instant::now();
    let j = Job::open(Path::new(&p)).unwrap();
    let s = j.summary(None);
    let b = s.board.as_ref().unwrap();
    eprintln!(
        "user board B: {:?}; steps {}, {} matrix rows, {} copper, components {}+{}, nets {}, holes {} in {} sizes, {} warnings",
        t.elapsed(),
        s.steps.len(),
        s.layers.len(),
        b.copper_layers,
        b.components_top,
        b.components_bottom,
        b.nets,
        b.holes,
        b.drill_sizes,
        s.warnings.len()
    );
    assert_eq!(j.units(), Units::Mm);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
}

/// Layers of other tools get names by kind (the palette colours them like
/// their KiCad kin): the rigid-flex job's stiffener, coverlays and
/// document layers, sample_design's outline document and rout layer.
#[test]
fn ext_layers_named_by_kind() {
    for (name, step, want) in [
        (
            "designodb_rigidflex.tgz",
            "cellular_flip-phone",
            &[
                ("STIFFENER", "Mask", "mask"),
                ("COVERTOP", "Mask", "mask"),
                ("COVERBOTTOM", "Mask", "mask"),
                ("SOLDERMASK_TOP", "F.Mask", "mask"),
                ("SOLDERMASK_BOTTOM", "B.Mask", "mask"),
                ("SPT", "F.Paste", "paste"),
                ("SPB", "B.Paste", "paste"),
                ("ASSEMT", "Doc", "document"),
                ("ROUT", "Rout", "rout"),
                ("PLANE_4", "In3.Cu", "power"),
            ][..],
        ),
        (
            "sample_design.tgz",
            "step",
            &[
                ("SILKSCREEN-TOP", "F.SilkS", "silk"),
                ("SILKSCREEN-BOTTOM", "B.SilkS", "silk"),
                ("BOARD-OUTLINE.DOC", "Doc", "document"),
                ("ROUT", "Rout", "rout"),
                ("LAYER-2", "In1.Cu", "mixed"),
            ][..],
        ),
    ] {
        let Some(p) = ext(name) else { continue };
        let j = Job::open(&p).unwrap();
        let b = crate::board::board(&j, step).unwrap();
        for (odb, kd, kind) in want {
            let l = b
                .layers
                .iter()
                .find(|l| l.user_name.as_deref() == Some(*odb))
                .unwrap_or_else(|| panic!("{name}: {odb} not mapped"));
            assert!(
                l.name == *kd || l.name.starts_with(&format!("{kd}.")),
                "{name}: {odb} -> {}",
                l.name
            );
            assert_eq!(l.kind, *kind, "{name}: {odb}");
            assert!(b.art(&l.name).is_some(), "{name}: no artwork for {odb}");
        }
    }
}
