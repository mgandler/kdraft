//! A compact binary form of [`Model`] for the cache and for the hand-over
//! from the import worker: little-endian numbers, a magic and a version,
//! lengths checked against what is left so a short or damaged file is an
//! error, never a panic or a huge allocation.

use crate::model::{Box3, Curve, Edge, Model, Node, Part, V3};

const MAGIC: &[u8; 8] = b"KDSTEPM\x01";

#[derive(Debug, thiserror::Error)]
#[error("model data damaged: {0}")]
pub struct CodecError(pub &'static str);

#[derive(Default)]
struct W(Vec<u8>);

impl W {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn len(&mut self, v: usize) {
        self.u32(u32::try_from(v).unwrap_or(u32::MAX));
    }
    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn v3(&mut self, v: V3) {
        v.iter().for_each(|x| self.f64(*x));
    }
    fn str(&mut self, s: &str) {
        self.len(s.len());
        self.0.extend_from_slice(s.as_bytes());
    }
    fn bbox(&mut self, b: &Box3) {
        self.v3(b.min);
        self.v3(b.max);
    }
}

struct R<'a>(&'a [u8]);

impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], CodecError> {
        if self.0.len() < n {
            return Err(CodecError("truncated"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u32(&mut self) -> Result<u32, CodecError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    /// A count of items of at least `item` bytes each.
    fn len(&mut self, item: usize) -> Result<usize, CodecError> {
        let n = self.u32()? as usize;
        if n.saturating_mul(item.max(1)) > self.0.len() {
            return Err(CodecError("length beyond the end"));
        }
        Ok(n)
    }
    fn f64(&mut self) -> Result<f64, CodecError> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }
    fn f32(&mut self) -> Result<f32, CodecError> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn v3(&mut self) -> Result<V3, CodecError> {
        Ok([self.f64()?, self.f64()?, self.f64()?])
    }
    fn str(&mut self) -> Result<String, CodecError> {
        let n = self.len(1)?;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn bbox(&mut self) -> Result<Box3, CodecError> {
        Ok(Box3 {
            min: self.v3()?,
            max: self.v3()?,
        })
    }
    fn opt_index(&mut self) -> Result<Option<usize>, CodecError> {
        let v = self.u32()?;
        Ok((v != u32::MAX).then_some(v as usize))
    }
}

pub fn encode(m: &Model) -> Vec<u8> {
    let mut w = W::default();
    w.0.extend_from_slice(MAGIC);
    w.len(m.nodes.len());
    for n in &m.nodes {
        w.str(&n.name);
        match n.color {
            Some(c) => {
                w.u32(1);
                c.iter().for_each(|x| w.f32(*x));
            }
            None => w.u32(0),
        }
        w.u32(n.parent.map_or(u32::MAX, |p| p as u32));
        w.u32(n.part.map_or(u32::MAX, |p| p as u32));
        n.placement.iter().for_each(|x| w.f64(*x));
        w.len(n.children.len());
        n.children.iter().for_each(|c| w.u32(*c as u32));
    }
    w.len(m.parts.len());
    for p in &m.parts {
        w.len(p.positions.len());
        for q in &p.positions {
            q.iter().for_each(|x| w.f32(*x));
        }
        w.len(p.triangles.len());
        for t in &p.triangles {
            t.iter().for_each(|x| w.u32(*x));
        }
        w.len(p.edges.len());
        for e in &p.edges {
            match &e.curve {
                Curve::Line { a, b } => {
                    w.u32(1);
                    w.v3(*a);
                    w.v3(*b);
                }
                Curve::Circle {
                    center,
                    axis,
                    x_dir,
                    radius,
                    a0,
                    a1,
                } => {
                    w.u32(2);
                    w.v3(*center);
                    w.v3(*axis);
                    w.v3(*x_dir);
                    w.f64(*radius);
                    w.f64(*a0);
                    w.f64(*a1);
                }
                Curve::Other => w.u32(0),
            }
            w.len(e.points.len());
            e.points.iter().for_each(|q| w.v3(*q));
        }
        w.len(p.vertices.len());
        p.vertices.iter().for_each(|q| w.v3(*q));
        w.bbox(&p.bbox);
    }
    w.bbox(&m.bbox);
    w.len(m.warnings.len());
    m.warnings.iter().for_each(|s| w.str(s));
    w.0
}

pub fn decode(b: &[u8]) -> Result<Model, CodecError> {
    let mut r = R(b);
    if r.take(8)? != MAGIC {
        return Err(CodecError("not a kdraft model file"));
    }
    let mut m = Model::default();
    let n = r.len(8)?;
    for _ in 0..n {
        let name = r.str()?;
        let color = match r.u32()? {
            0 => None,
            _ => Some([r.f32()?, r.f32()?, r.f32()?]),
        };
        let parent = r.opt_index()?;
        let part = r.opt_index()?;
        let mut placement = [0.0; 12];
        for x in &mut placement {
            *x = r.f64()?;
        }
        let k = r.len(4)?;
        let mut children = Vec::with_capacity(k);
        for _ in 0..k {
            children.push(r.u32()? as usize);
        }
        m.nodes.push(Node {
            name,
            color,
            parent,
            children,
            part,
            placement,
        });
    }
    let n = r.len(4)?;
    for _ in 0..n {
        let mut p = Part::default();
        let k = r.len(12)?;
        p.positions.reserve(k);
        for _ in 0..k {
            p.positions.push([r.f32()?, r.f32()?, r.f32()?]);
        }
        let k = r.len(12)?;
        p.triangles.reserve(k);
        for _ in 0..k {
            let t = [r.u32()?, r.u32()?, r.u32()?];
            if t.iter().any(|i| *i as usize >= p.positions.len()) {
                return Err(CodecError("triangle index out of range"));
            }
            p.triangles.push(t);
        }
        let k = r.len(8)?;
        for _ in 0..k {
            let curve = match r.u32()? {
                1 => Curve::Line {
                    a: r.v3()?,
                    b: r.v3()?,
                },
                2 => Curve::Circle {
                    center: r.v3()?,
                    axis: r.v3()?,
                    x_dir: r.v3()?,
                    radius: r.f64()?,
                    a0: r.f64()?,
                    a1: r.f64()?,
                },
                _ => Curve::Other,
            };
            let np = r.len(24)?;
            let mut points = Vec::with_capacity(np);
            for _ in 0..np {
                points.push(r.v3()?);
            }
            p.edges.push(Edge { curve, points });
        }
        let k = r.len(24)?;
        for _ in 0..k {
            p.vertices.push(r.v3()?);
        }
        p.bbox = r.bbox()?;
        m.parts.push(p);
    }
    m.bbox = r.bbox()?;
    let k = r.len(4)?;
    for _ in 0..k {
        m.warnings.push(r.str()?);
    }
    // Links must stay inside the model.
    let (nn, np) = (m.nodes.len(), m.parts.len());
    for n in &m.nodes {
        if n.parent.is_some_and(|p| p >= nn)
            || n.part.is_some_and(|p| p >= np)
            || n.children.iter().any(|c| *c >= nn)
        {
            return Err(CodecError("node link out of range"));
        }
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::IDENTITY;

    pub(crate) fn sample() -> Model {
        let mut p = Part {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            triangles: vec![[0, 1, 2]],
            edges: vec![
                Edge {
                    curve: Curve::Line {
                        a: [0.0; 3],
                        b: [1.0, 0.0, 0.0],
                    },
                    points: vec![[0.0; 3], [1.0, 0.0, 0.0]],
                },
                Edge {
                    curve: Curve::Circle {
                        center: [0.0; 3],
                        axis: [0.0, 0.0, 1.0],
                        x_dir: [1.0, 0.0, 0.0],
                        radius: 2.0,
                        a0: 0.0,
                        a1: 1.0,
                    },
                    points: vec![[2.0, 0.0, 0.0]],
                },
            ],
            vertices: vec![[0.0; 3]],
            bbox: Box3::EMPTY,
        };
        p.bbox.add([0.0; 3]);
        Model {
            nodes: vec![
                Node {
                    name: "asm".into(),
                    color: None,
                    parent: None,
                    children: vec![1],
                    part: None,
                    placement: IDENTITY,
                },
                Node {
                    name: "part ä".into(),
                    color: Some([0.5, 0.25, 1.0]),
                    parent: Some(0),
                    children: vec![],
                    part: Some(0),
                    placement: IDENTITY,
                },
            ],
            bbox: p.bbox,
            parts: vec![p],
            warnings: vec!["w".into()],
        }
    }

    #[test]
    fn round_trip_and_damage() {
        let m = sample();
        let b = encode(&m);
        assert_eq!(decode(&b).unwrap(), m);
        // Every truncation is an error, never a panic.
        for n in 0..b.len() {
            assert!(decode(&b[..n]).is_err(), "{n}");
        }
        let mut bad = b.clone();
        bad[0] = b'X';
        assert!(decode(&bad).is_err());
        // Random bytes after the magic.
        let mut x = MAGIC.to_vec();
        x.extend((0..500u32).map(|i| (i.wrapping_mul(2654435761) >> 7) as u8));
        let _ = decode(&x);
    }
}
