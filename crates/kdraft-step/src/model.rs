//! The model kdraft draws from: an assembly tree with names, colours and
//! placements, and per part its triangle mesh, B-rep edges (exact lines
//! and circles, everything else as polylines) and vertices, all in
//! millimetres in the model's own frame (placements applied).

/// A point or direction in model space, mm.
pub type V3 = [f64; 3];

/// Row-major 3 x 4 placement (rotation and translation), as OpenCascade
/// gives it.
pub type Placement = [f64; 12];

pub const IDENTITY: Placement = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Box3 {
    pub min: V3,
    pub max: V3,
}

impl Box3 {
    pub const EMPTY: Box3 = Box3 {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };

    pub fn is_empty(&self) -> bool {
        (0..3).any(|i| self.min[i] > self.max[i])
    }

    pub fn add(&mut self, p: V3) {
        for (i, v) in p.iter().enumerate() {
            self.min[i] = self.min[i].min(*v);
            self.max[i] = self.max[i].max(*v);
        }
    }

    pub fn union(&mut self, o: &Box3) {
        if !o.is_empty() {
            self.add(o.min);
            self.add(o.max);
        }
    }

    pub fn size(&self) -> V3 {
        if self.is_empty() {
            return [0.0; 3];
        }
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    pub fn center(&self) -> V3 {
        [
            (self.min[0] + self.max[0]) / 2.0,
            (self.min[1] + self.max[1]) / 2.0,
            (self.min[2] + self.max[2]) / 2.0,
        ]
    }
}

/// One node of the assembly tree.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub name: String,
    /// sRGB 0..1, when the file gives one (the node's or its part's).
    pub color: Option<[f32; 3]>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// The part (index into [`Model::parts`]) a leaf node shows.
    pub part: Option<usize>,
    /// Placement relative to the parent.
    pub placement: Placement,
}

/// The exact curve of an edge where kdraft can draw it exactly.
#[derive(Debug, Clone, PartialEq)]
pub enum Curve {
    Line {
        a: V3,
        b: V3,
    },
    /// An arc (or full circle when `a1 - a0` is 2 pi), angles in radians
    /// from `x_dir` around `axis`.
    Circle {
        center: V3,
        axis: V3,
        x_dir: V3,
        radius: f64,
        a0: f64,
        a1: f64,
    },
    /// Anything else: only the polyline.
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub curve: Curve,
    /// The edge as a polyline (tessellated within the import's
    /// deflection), always present.
    pub points: Vec<V3>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Part {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub edges: Vec<Edge>,
    pub vertices: Vec<V3>,
    pub bbox: Box3,
}

/// An imported model.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Model {
    /// Nodes; roots have no parent.
    pub nodes: Vec<Node>,
    pub parts: Vec<Part>,
    pub bbox: Box3,
    pub warnings: Vec<String>,
}

impl Model {
    pub fn roots(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent.is_none())
            .map(|(i, _)| i)
    }

    /// The path of a node: names from the root, `/`-separated.
    pub fn path(&self, mut i: usize) -> String {
        let mut v = Vec::new();
        loop {
            v.push(self.nodes[i].name.as_str());
            match self.nodes[i].parent {
                Some(p) => i = p,
                None => break,
            }
        }
        v.reverse();
        v.join("/")
    }

    /// Depth of the tree (1 for a single part).
    pub fn depth(&self) -> usize {
        fn d(m: &Model, i: usize) -> usize {
            1 + m.nodes[i]
                .children
                .iter()
                .map(|c| d(m, *c))
                .max()
                .unwrap_or(0)
        }
        self.roots().map(|r| d(self, r)).max().unwrap_or(0)
    }

    /// Leaf nodes below (and including) `i` that show a part.
    pub fn leaves(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![i];
        while let Some(n) = stack.pop() {
            if self.nodes[n].part.is_some() {
                out.push(n);
            }
            stack.extend(self.nodes[n].children.iter().rev());
        }
        out
    }

    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(|p| p.triangles.len()).sum()
    }

    pub fn edge_count(&self) -> usize {
        self.parts.iter().map(|p| p.edges.len()).sum()
    }

    /// The colour a node is drawn with: its own, else its nearest
    /// ancestor's.
    pub fn color_of(&self, mut i: usize) -> Option<[f32; 3]> {
        loop {
            if let Some(c) = self.nodes[i].color {
                return Some(c);
            }
            i = self.nodes[i].parent?;
        }
    }
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l < 1e-300 {
        a
    } else {
        [a[0] / l, a[1] / l, a[2] / l]
    }
}

pub fn add3(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn scale3(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
