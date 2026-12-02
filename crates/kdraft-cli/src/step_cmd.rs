//! `kdraft inspect part.step`: what kdraft reads from a STEP file.

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use kdraft_engine::kdraft_step::model::{Curve, Model};
use serde_json::json;

fn tree(m: &Model, i: usize, depth: usize, out: &mut Vec<String>) {
    if out.len() >= 60 {
        return;
    }
    let n = &m.nodes[i];
    let what = match n.part {
        Some(p) => format!(
            "part, {} triangles, {} edges",
            m.parts[p].triangles.len(),
            m.parts[p].edges.len()
        ),
        None => format!("{} components", n.children.len()),
    };
    out.push(format!("{}{}  ({what})", "  ".repeat(depth), n.name));
    for c in &n.children {
        tree(m, *c, depth + 1, out);
    }
}

pub fn inspect(path: &Path, json_out: bool) -> Result<ExitCode> {
    let s = kdraft_engine::models::step();
    let t = std::time::Instant::now();
    let (m, key) = s.import(path, &mut |p| eprintln!("{p}"))?;
    let secs = t.elapsed().as_secs_f64();
    let sz = m.bbox.size();
    let circles = m
        .parts
        .iter()
        .flat_map(|p| &p.edges)
        .filter(|e| matches!(e.curve, Curve::Circle { .. }))
        .count();
    let coloured = m.nodes.iter().filter(|n| n.color.is_some()).count();
    let mut lines = Vec::new();
    for r in m.roots() {
        tree(&m, r, 0, &mut lines);
    }
    if json_out {
        let nodes: Vec<_> = m
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                json!({
                    "name": n.name,
                    "path": m.path(i),
                    "parent": n.parent,
                    "part": n.part,
                    "color": n.color,
                    "placement": n.placement,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "file": path.display().to_string(),
                "key": key,
                "nodes": nodes,
                "parts": m.parts.len(),
                "depth": m.depth(),
                "bbox_mm": { "min": m.bbox.min, "max": m.bbox.max, "size": sz },
                "triangles": m.triangle_count(),
                "edges": m.edge_count(),
                "circles": circles,
                "warnings": m.warnings,
                "seconds": secs,
            }))?
        );
    } else {
        println!("file:        {}", path.display());
        println!(
            "model:       {} parts, {} nodes, depth {}, {coloured} with colour",
            m.parts.len(),
            m.nodes.len(),
            m.depth()
        );
        println!("size:        {:.3} x {:.3} x {:.3} mm", sz[0], sz[1], sz[2]);
        println!("mesh:        {} triangles", m.triangle_count());
        println!(
            "edges:       {} ({circles} circles or arcs)",
            m.edge_count()
        );
        println!("read in:     {secs:.2} s");
        println!("tree:");
        for l in &lines {
            println!("  {l}");
        }
        for w in &m.warnings {
            println!("warning:     {w}");
        }
    }
    Ok(ExitCode::SUCCESS)
}
