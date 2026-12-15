//! Compiler-owned OGC local seam contact exclusions.
//!
//! Step 0 implements the crate-internal `EdgeLink` extraction, per-edge
//! knot-span-scaled tolerance `eps_alpha(e)`, fast-path overlap detection,
//! and the Scope (i) 0D `PointKey` union-find accepting an arrangement
//! `junction_vertices` set. Part (b) 1D shared-stretch co-refinement and
//! Scope (ii) feed into this same union-find in Step 2.

use super::{BoundaryCurve, CompiledSeam, interpolate};
use crate::model::Mesh;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const EPS: f64 = 1e-12;
const MAX_EPS_ALPHA: f64 = 1e-4;

/// Active compiled seam curves and metadata used to derive local OGC contact exclusions.
pub(crate) struct ActiveSeamCurve<'a> {
    pub seam_idx: usize,
    pub a: &'a BoundaryCurve,
    pub b: &'a BoundaryCurve,
    /// Per-leaf flag in traversal order of `a.leaves()`.
    pub a_is_internal_line: &'a [bool],
    /// Per-leaf flag in traversal order of `b.leaves()` (already reversed when `reverse_b`).
    pub b_is_internal_line: &'a [bool],
    /// Monotone correspondence knots starting with `[0.0, 0.0]` and ending with `[1.0, 1.0]`.
    pub knots: &'a [[f64; 2]],
    /// Zipper closure upper bound in side-A normalized parameter space `(0, 1]`.
    pub until: f64,
    /// Torn stretches in side-A normalized parameter space; retained for OGC continuity.
    pub torn: &'a [[f64; 2]],
}

#[derive(Clone, Debug)]
pub(crate) struct EdgeLink {
    pub seam_idx: usize,
    pub leaf_a: usize,
    pub leaf_b: usize,
    pub on_internal_line_a: bool,
    pub on_internal_line_b: bool,
    pub e_a: (usize, usize),
    pub alpha_a: [f64; 2],
    pub e_b: (usize, usize),
    pub alpha_b: [f64; 2],
    pub upper_is_joint: bool,
}

#[derive(Clone, Copy, Debug)]
struct LocatedEdge {
    leaf_idx: usize,
    edge: (usize, usize),
    alpha: [f64; 2],
    delta_k: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum PointKey {
    Vertex(usize),
    EdgeInterior((usize, usize), usize),
}

impl PointKey {
    fn support(self) -> [usize; 2] {
        match self {
            PointKey::Vertex(v) => [v, v],
            PointKey::EdgeInterior((u0, u1), _) => [u0, u1],
        }
    }
}

/// Distinguishes every seam side, leaf, and one-sided chain-joint limit.
/// Tuple: `(seam_idx, is_b, leaf_idx, limit_side)`.
type BranchKey = (usize, bool, usize, bool);

struct DisjointSet {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl DisjointSet {
    fn new() -> Self {
        Self {
            parent: Vec::new(),
            rank: Vec::new(),
        }
    }

    fn push(&mut self) -> usize {
        let id = self.parent.len();
        self.parent.push(id);
        self.rank.push(0);
        id
    }

    fn find(&mut self, mut x: usize) -> usize {
        let mut root = x;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        while self.parent[x] != root {
            let next = self.parent[x];
            self.parent[x] = root;
            x = next;
        }
        root
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return;
        }
        if self.rank[ra] < self.rank[rb] {
            self.parent[ra] = rb;
        } else if self.rank[ra] > self.rank[rb] {
            self.parent[rb] = ra;
        } else {
            self.parent[rb] = ra;
            self.rank[ra] += 1;
        }
    }
}

fn eps_alpha_for(min_delta_k: f64) -> f64 {
    if min_delta_k > 0.0 {
        (EPS / min_delta_k).min(MAX_EPS_ALPHA)
    } else {
        MAX_EPS_ALPHA
    }
}

fn snap_alpha(alpha: f64, eps: f64) -> f64 {
    let clamped = alpha.clamp(0.0, 1.0);
    if clamped <= eps {
        0.0
    } else if clamped >= 1.0 - eps {
        1.0
    } else {
        clamped
    }
}

fn locate_edge_on_curve(curve: &BoundaryCurve, u0: f64, u1: f64, um: f64) -> Option<LocatedEdge> {
    let dist_m = um.clamp(0.0, 1.0) * curve.length;
    let mut chosen = None;
    let mut last = None;
    let mut leaf_count = 0usize;
    for leaf in curve.leaves() {
        leaf_count += 1;
        if chosen.is_none() && dist_m < leaf.offset + leaf.length {
            chosen = Some(leaf);
        }
        last = Some(leaf);
    }
    let leaf = chosen.or(last)?;
    if leaf.vertices.len() < 2 || leaf.length <= 0.0 {
        return None;
    }
    let is_first_leaf = leaf.leaf_idx == 0;
    let is_last_leaf = leaf.leaf_idx + 1 == leaf_count;
    let leaf_s = |u: f64| -> f64 {
        let tau = if is_first_leaf && u <= 0.0 {
            0.0
        } else if is_last_leaf && u >= 1.0 {
            1.0
        } else {
            ((u.clamp(0.0, 1.0) * curve.length - leaf.offset) / leaf.length).clamp(0.0, 1.0)
        };
        let t = if leaf.reverse { 1.0 - tau } else { tau };
        if t <= 0.0 {
            leaf.range[0]
        } else if t >= 1.0 {
            leaf.range[1]
        } else {
            (leaf.range[0] + t * (leaf.range[1] - leaf.range[0]))
                .clamp(leaf.range[0], leaf.range[1])
        }
    };
    let s0 = leaf_s(u0);
    let s1 = leaf_s(u1);
    let sm = leaf_s(um);
    let i = leaf
        .knots
        .partition_point(|k| *k <= sm)
        .saturating_sub(1)
        .min(leaf.vertices.len() - 2);
    let delta_k = leaf.knots[i + 1] - leaf.knots[i];
    if delta_k <= 0.0 {
        return None;
    }
    let v0 = leaf.vertices[i];
    let v1 = leaf.vertices[i + 1];
    let edge = (v0.min(v1), v0.max(v1));
    let to_alpha = |s: f64| -> f64 {
        let w = ((s - leaf.knots[i]) / delta_k).clamp(0.0, 1.0);
        if v0 < v1 { w } else { 1.0 - w }
    };
    Some(LocatedEdge {
        leaf_idx: leaf.leaf_idx,
        edge,
        alpha: [to_alpha(s0), to_alpha(s1)],
        delta_k,
    })
}

/// Extracts elementary affine mesh-edge links across `[0, until]` for every active seam,
/// including torn stretches, and computes knot-span-scaled `eps_alpha(e)` per canonical edge.
pub(crate) fn extract_edge_links(
    seams: &[ActiveSeamCurve<'_>],
) -> (Vec<EdgeLink>, BTreeMap<(usize, usize), f64>) {
    let mut links = Vec::new();
    let mut min_delta_k: BTreeMap<(usize, usize), f64> = BTreeMap::new();

    for seam in seams {
        if !seam.until.is_finite() || seam.until <= 0.0 || seam.knots.len() < 2 {
            continue;
        }
        let mut partition = seam.a.breakpoints();
        partition.extend(
            seam.b
                .breakpoints()
                .into_iter()
                .map(|t| interpolate(seam.knots, t, 1)),
        );
        partition.extend(seam.knots.iter().map(|p| p[0]));
        partition.push(seam.until);
        partition.extend(seam.torn.iter().flatten().map(|s| s.clamp(0.0, seam.until)));
        partition.retain(|s| *s <= seam.until + EPS);
        partition.sort_by(f64::total_cmp);
        partition.dedup_by(|x, y| (*x - *y).abs() < EPS);

        let mut all_joints_s = seam.a.joints();
        all_joints_s.extend(
            seam.b
                .joints()
                .into_iter()
                .map(|t| interpolate(seam.knots, t, 1)),
        );
        all_joints_s.retain(|s| *s <= seam.until + EPS);

        for interval in partition.windows(2) {
            let [s0, s1] = [interval[0], interval[1]];
            if s1 - s0 <= EPS {
                continue;
            }
            let sm = 0.5 * (s0 + s1);
            let t0 = interpolate(seam.knots, s0, 0);
            let t1 = interpolate(seam.knots, s1, 0);
            let tm = interpolate(seam.knots, sm, 0);

            let (Some(loc_a), Some(loc_b)) = (
                locate_edge_on_curve(seam.a, s0, s1, sm),
                locate_edge_on_curve(seam.b, t0, t1, tm),
            ) else {
                continue;
            };
            let on_internal_line_a = seam
                .a_is_internal_line
                .get(loc_a.leaf_idx)
                .copied()
                .unwrap_or(false);
            let on_internal_line_b = seam
                .b_is_internal_line
                .get(loc_b.leaf_idx)
                .copied()
                .unwrap_or(false);
            let upper_is_joint = all_joints_s.iter().any(|&js| (s1 - js).abs() <= EPS);

            min_delta_k
                .entry(loc_a.edge)
                .and_modify(|d| *d = d.min(loc_a.delta_k))
                .or_insert(loc_a.delta_k);
            min_delta_k
                .entry(loc_b.edge)
                .and_modify(|d| *d = d.min(loc_b.delta_k))
                .or_insert(loc_b.delta_k);

            links.push(EdgeLink {
                seam_idx: seam.seam_idx,
                leaf_a: loc_a.leaf_idx,
                leaf_b: loc_b.leaf_idx,
                on_internal_line_a,
                on_internal_line_b,
                e_a: loc_a.edge,
                alpha_a: loc_a.alpha,
                e_b: loc_b.edge,
                alpha_b: loc_b.alpha,
                upper_is_joint,
            });
        }
    }

    let eps_alpha = min_delta_k
        .into_iter()
        .map(|(edge, dk)| (edge, eps_alpha_for(dk)))
        .collect();
    (links, eps_alpha)
}

/// Returns `true` iff any canonical mesh edge `e` carries two `EdgeLink`s whose intervals
/// strictly overlap beyond `eps_alpha(e)`.
pub(crate) fn has_any_edge_overlap(
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
) -> bool {
    let mut by_edge: BTreeMap<(usize, usize), Vec<[f64; 2]>> = BTreeMap::new();
    for link in links {
        let [a0, a1] = link.alpha_a;
        by_edge
            .entry(link.e_a)
            .or_default()
            .push([a0.min(a1), a0.max(a1)]);
        let [b0, b1] = link.alpha_b;
        by_edge
            .entry(link.e_b)
            .or_default()
            .push([b0.min(b1), b0.max(b1)]);
    }
    for (edge, mut spans) in by_edge {
        if spans.len() < 2 {
            continue;
        }
        let eps = eps_alpha.get(&edge).copied().unwrap_or(EPS);
        spans.sort_by(|x, y| x[0].total_cmp(&y[0]).then_with(|| x[1].total_cmp(&y[1])));
        let mut furthest = spans[0][1];
        for span in &spans[1..] {
            if span[0] < furthest - eps {
                return true;
            }
            furthest = furthest.max(span[1]);
        }
    }
    false
}

fn build_tri_neighbors(mesh: &Mesh) -> Vec<Vec<usize>> {
    let mut adj = vec![Vec::new(); mesh.uv.len()];
    for t in &mesh.triangles {
        let [a, b, c] = t.vertices;
        adj[a].push(b);
        adj[a].push(c);
        adj[b].push(a);
        adj[b].push(c);
        adj[c].push(a);
        adj[c].push(b);
    }
    for row in &mut adj {
        row.sort_unstable();
        row.dedup();
    }
    adj
}

fn same_panel_triangle(tri_neighbors: &[Vec<usize>], u: usize, w: usize) -> bool {
    tri_neighbors
        .get(u)
        .is_some_and(|row| row.binary_search(&w).is_ok())
}

fn emit_pair(out: &mut Vec<[usize; 2]>, tri_neighbors: &[Vec<usize>], u: usize, w: usize) {
    if u != w && !same_panel_triangle(tri_neighbors, u, w) {
        out.push([u.min(w), u.max(w)]);
    }
}

fn point_key(
    edge: (usize, usize),
    alpha: f64,
    cuts: &BTreeMap<(usize, usize), Vec<f64>>,
    eps_alpha: &BTreeMap<(usize, usize), f64>,
) -> PointKey {
    let eps = eps_alpha.get(&edge).copied().unwrap_or(EPS);
    let a = snap_alpha(alpha, eps);
    if a <= eps {
        return PointKey::Vertex(edge.0);
    }
    if a >= 1.0 - eps {
        return PointKey::Vertex(edge.1);
    }
    let edge_cuts = &cuts[&edge];
    let pos = edge_cuts.partition_point(|&c| c < a);
    let mut best_idx = 0usize;
    let mut best_dist = f64::INFINITY;
    for idx in [pos.saturating_sub(1), pos] {
        if let Some(&c) = edge_cuts.get(idx) {
            let d = (c - a).abs();
            if d < best_dist {
                best_dist = d;
                best_idx = idx;
            }
        }
    }
    let c = edge_cuts[best_idx];
    if c <= eps {
        PointKey::Vertex(edge.0)
    } else if c >= 1.0 - eps {
        PointKey::Vertex(edge.1)
    } else {
        PointKey::EdgeInterior(edge, best_idx)
    }
}

fn build_initial_cuts(
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
) -> BTreeMap<(usize, usize), Vec<f64>> {
    let mut cuts: BTreeMap<(usize, usize), Vec<f64>> = BTreeMap::new();
    for link in links {
        let eps_a = eps_alpha.get(&link.e_a).copied().unwrap_or(EPS);
        let entry_a = cuts.entry(link.e_a).or_default();
        entry_a.push(snap_alpha(link.alpha_a[0], eps_a));
        entry_a.push(snap_alpha(link.alpha_a[1], eps_a));

        let eps_b = eps_alpha.get(&link.e_b).copied().unwrap_or(EPS);
        let entry_b = cuts.entry(link.e_b).or_default();
        entry_b.push(snap_alpha(link.alpha_b[0], eps_b));
        entry_b.push(snap_alpha(link.alpha_b[1], eps_b));
    }
    for (edge, edge_cuts) in &mut cuts {
        let eps = eps_alpha.get(edge).copied().unwrap_or(EPS);
        edge_cuts.sort_by(f64::total_cmp);
        edge_cuts.dedup_by(|a, b| (*a - *b).abs() <= eps);
    }
    cuts
}

/// Computes additional local OGC seam vertex-pair exclusions beyond direct
/// `CompiledSeam::contact_exclusions()`.
///
/// In Step 0 this evaluates Scope (i) only: 0D arrangement junctions in `junction_vertices`
/// where at least one incident `uf_0d` branch belongs to a sewn internal line. Any pair
/// sharing a triangle of `mesh.triangles` or already present in `compiled_seams` direct
/// exclusions is omitted.
pub(crate) fn compute_extra_exclusions(
    seams: &[ActiveSeamCurve<'_>],
    mesh: &Mesh,
    junction_vertices: &BTreeSet<usize>,
    compiled_seams: &[CompiledSeam],
) -> Vec<[usize; 2]> {
    if seams.is_empty() {
        return Vec::new();
    }
    let (links, eps_alpha) = extract_edge_links(seams);
    let any_overlap = has_any_edge_overlap(&links, &eps_alpha);
    if junction_vertices.is_empty() && !any_overlap {
        return Vec::new();
    }
    // Step 0 implements Scope (i) (junction_vertices) only; Part (b) / Scope (ii) lands in Step 2.
    if junction_vertices.is_empty() {
        return Vec::new();
    }

    let cuts = build_initial_cuts(&links, &eps_alpha);
    let tri_neighbors = build_tri_neighbors(mesh);

    let mut key_to_id: BTreeMap<PointKey, usize> = BTreeMap::new();
    let mut keys: Vec<PointKey> = Vec::new();
    let mut branches: Vec<Vec<(BranchKey, bool)>> = Vec::new();
    let mut uf = DisjointSet::new();

    fn intern_point(
        key: PointKey,
        key_to_id: &mut BTreeMap<PointKey, usize>,
        keys: &mut Vec<PointKey>,
        branches: &mut Vec<Vec<(BranchKey, bool)>>,
        uf: &mut DisjointSet,
    ) -> usize {
        if let Some(&id) = key_to_id.get(&key) {
            return id;
        }
        let id = uf.push();
        key_to_id.insert(key, id);
        keys.push(key);
        branches.push(Vec::new());
        id
    }

    for link in &links {
        let eps_a = eps_alpha.get(&link.e_a).copied().unwrap_or(EPS);
        let [a0, a1] = link.alpha_a;
        let [b0, b1] = link.alpha_b;
        let a_lo = a0.min(a1) - eps_a;
        let a_hi = a0.max(a1) + eps_a;
        let span_a = a1 - a0;

        let Some(edge_cuts_a) = cuts.get(&link.e_a) else {
            continue;
        };
        for &c_j in edge_cuts_a {
            if c_j < a_lo || c_j > a_hi {
                continue;
            }
            let beta = if (c_j - a0).abs() <= eps_a {
                b0
            } else if (c_j - a1).abs() <= eps_a {
                b1
            } else if span_a.abs() > 0.0 {
                let theta = ((c_j - a0) / span_a).clamp(0.0, 1.0);
                b0 + theta * (b1 - b0)
            } else {
                b0
            };

            let p_a = point_key(link.e_a, c_j, &cuts, &eps_alpha);
            let p_b = point_key(link.e_b, beta, &cuts, &eps_alpha);

            let at_upper_joint = link.upper_is_joint && (c_j - a1).abs() <= eps_a;
            let branch_a: BranchKey = (link.seam_idx, false, link.leaf_a, at_upper_joint);
            let branch_b: BranchKey = (link.seam_idx, true, link.leaf_b, at_upper_joint);

            let id_a = intern_point(p_a, &mut key_to_id, &mut keys, &mut branches, &mut uf);
            let id_b = intern_point(p_b, &mut key_to_id, &mut keys, &mut branches, &mut uf);
            branches[id_a].push((branch_a, link.on_internal_line_a));
            branches[id_b].push((branch_b, link.on_internal_line_b));
            uf.union(id_a, id_b);
        }
    }

    let mut components: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for id in 0..keys.len() {
        let root = uf.find(id);
        components.entry(root).or_default().push(id);
    }

    let mut extra: Vec<[usize; 2]> = Vec::new();
    for nodes in components.values() {
        let has_junction_vertex = nodes
            .iter()
            .any(|&id| matches!(keys[id], PointKey::Vertex(v) if junction_vertices.contains(&v)));
        let has_internal_line = nodes
            .iter()
            .any(|&id| branches[id].iter().any(|&(_, on_il)| on_il));
        let qualifies_scope_i = has_junction_vertex && has_internal_line;
        if !qualifies_scope_i {
            continue;
        }
        let mut distinct_branches: BTreeSet<BranchKey> = BTreeSet::new();
        let mut support_vertices: BTreeSet<usize> = BTreeSet::new();
        for &id in nodes {
            for &(bkey, _) in &branches[id] {
                distinct_branches.insert(bkey);
            }
            for v in keys[id].support() {
                support_vertices.insert(v);
            }
        }
        if distinct_branches.len() < 2 {
            continue;
        }
        let verts: Vec<usize> = support_vertices.into_iter().collect();
        for (i, &u) in verts.iter().enumerate() {
            for &w in &verts[i + 1..] {
                emit_pair(&mut extra, &tri_neighbors, u, w);
            }
        }
    }

    if !extra.is_empty() {
        let direct: BTreeSet<[usize; 2]> = compiled_seams
            .iter()
            .flat_map(|s| s.contact_exclusions())
            .filter(|&[a, b]| a != b)
            .collect();
        extra.retain(|pair| !direct.contains(pair));
        extra.sort_unstable();
        extra.dedup();
    }
    extra
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        garment::seam::{BoundaryRef, SeamSpec, Side},
        model::{Mesh, Triangle},
    };
    use glam::{DMat2, DVec2};

    fn dummy_tri(vertices: [usize; 3]) -> Triangle {
        Triangle {
            vertices,
            material: 0,
            rest: [DVec2::ZERO; 3],
            inv_dm: DMat2::IDENTITY,
            area: 0.01,
        }
    }

    fn make_mesh(uv: Vec<DVec2>, tris: Vec<[usize; 3]>) -> Mesh {
        let n = uv.len();
        Mesh {
            uv,
            triangles: tris.into_iter().map(dummy_tri).collect(),
            hinges: vec![],
            rest_area: vec![0.01; n],
            masses: vec![0.01; n],
            pins: vec![None; n],
        }
    }

    fn dummy_spec(id: &str) -> SeamSpec {
        let r = BoundaryRef {
            reversed: false,
            panel: "p".into(),
            side: Side::Top,
            edge: None,
            range: [0.0, 1.0],
        };
        SeamSpec {
            id: id.into(),
            a: r.clone(),
            b: r,
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: 50_000.0,
            allow_ease: true,
        }
    }

    #[test]
    fn scope_i_mn_chain_at_junction_emits_partner_pair_and_never_same_triangle() {
        // Panel P (vertices 0..=3): two internal lines L1=(0->1) and L2=(1->2) meeting at
        // junction vertex v=1, plus triangle vertices with vertex 3.
        // Panel Q (vertices 4..=6): edge (4->5) with q_end=5, forming triangle [4, 5, 6].
        // Panel R (vertices 7..=9): edge (7->8) with r_start=7, forming triangle [7, 8, 9].
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),  // 0: L1 start
                DVec2::new(0.1, 0.0),  // 1: junction vertex v
                DVec2::new(0.2, 0.0),  // 2: L2 end
                DVec2::new(0.1, 0.1),  // 3: P interior
                DVec2::new(0.0, 0.0),  // 4: Q start
                DVec2::new(0.1, 0.0),  // 5: Q end (q_end)
                DVec2::new(0.05, 0.1), // 6: Q interior
                DVec2::new(0.0, 0.0),  // 7: R start (r_start)
                DVec2::new(0.1, 0.0),  // 8: R end
                DVec2::new(0.05, 0.1), // 9: R interior
            ],
            vec![[0, 1, 3], [1, 2, 3], [4, 5, 6], [7, 8, 9]],
        );

        let l1 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let l2 = BoundaryCurve::new(&mesh, vec![1, 2], [0.0, 1.0], false).unwrap();
        let a = BoundaryCurve::concatenate(vec![l1, l2], false).unwrap();

        let q = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 1.0], false).unwrap();
        let r = BoundaryCurve::new(&mesh, vec![7, 8], [0.0, 1.0], false).unwrap();
        let b = BoundaryCurve::concatenate(vec![q, r], false).unwrap();

        let spec = dummy_spec("mn_junction");
        let compiled = CompiledSeam::compile_until_ref(&spec, &a, &b, 1.0, &[]).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let active = [ActiveSeamCurve {
            seam_idx: 0,
            a: &a,
            b: &b,
            a_is_internal_line: &[true, true],
            b_is_internal_line: &[false, false],
            knots: &knots,
            until: 1.0,
            torn: &[],
        }];

        // Without junction_vertices, zero extra exclusions are emitted.
        let empty_junctions = BTreeSet::new();
        assert!(
            compute_extra_exclusions(
                &active,
                &mesh,
                &empty_junctions,
                std::slice::from_ref(&compiled)
            )
            .is_empty()
        );

        // With v=1 in synthetic junction_vertices, [q_end=5, r_start=7] is emitted.
        let junctions = BTreeSet::from([1usize]);
        let extra = compute_extra_exclusions(&active, &mesh, &junctions, &[compiled]);
        assert_eq!(extra, vec![[5, 7]]);
    }

    #[test]
    fn scope_i_never_emits_same_panel_triangle_edge_even_when_straddling_junction() {
        // Panel P (0..=3): internal lines L1=(0->1) and L2=(1->2) meeting at junction v=1.
        // Panel Q (4..=6): ONE coarser edge (4->5) forming triangle [4, 5, 6], spanning both
        // L1 and L2 so v=1 maps to alpha=0.5 (EdgeInterior) on (4, 5).
        // Panel R (7..=9): edge (7->8) sewn from v=1 onward on a second seam so Q's edge
        // interior (4, 5) meets R's vertex 7 at v=1.
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),  // 0: L1 start
                DVec2::new(0.1, 0.0),  // 1: junction vertex v
                DVec2::new(0.2, 0.0),  // 2: L2 end
                DVec2::new(0.1, 0.1),  // 3: P interior
                DVec2::new(0.0, 0.0),  // 4: Q edge start (s3)
                DVec2::new(0.2, 0.0),  // 5: Q edge end (s4)
                DVec2::new(0.1, 0.1),  // 6: Q interior
                DVec2::new(0.0, 0.0),  // 7: R start
                DVec2::new(0.1, 0.0),  // 8: R end
                DVec2::new(0.05, 0.1), // 9: R interior
            ],
            vec![[0, 1, 3], [1, 2, 3], [4, 5, 6], [7, 8, 9]],
        );

        let a0 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let b0 = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 0.5], false).unwrap();
        let a1 = BoundaryCurve::new(&mesh, vec![1, 2], [0.0, 1.0], false).unwrap();
        let b1_same_q = BoundaryCurve::new(&mesh, vec![4, 5], [0.5, 1.0], false).unwrap();
        let b1_other_r = BoundaryCurve::new(&mesh, vec![7, 8], [0.0, 1.0], false).unwrap();

        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let junctions = BTreeSet::from([1usize]);

        // Case A: both seams evaluate onto the same coarse partner edge (4, 5) of Panel Q.
        // Pair [4, 5] shares triangle [4, 5, 6] and must NEVER be emitted.
        let c0 = CompiledSeam::compile_until_ref(&dummy_spec("s0"), &a0, &b0, 1.0, &[]).unwrap();
        let c1_q =
            CompiledSeam::compile_until_ref(&dummy_spec("s1q"), &a1, &b1_same_q, 1.0, &[]).unwrap();
        let active_same_q = [
            ActiveSeamCurve {
                seam_idx: 0,
                a: &a0,
                b: &b0,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                a: &a1,
                b: &b1_same_q,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];
        let extra_same_q =
            compute_extra_exclusions(&active_same_q, &mesh, &junctions, &[c0.clone(), c1_q]);
        assert!(
            !extra_same_q.contains(&[4, 5]),
            "same-panel triangle edge [4, 5] must never be excluded: {extra_same_q:?}"
        );
        assert!(extra_same_q.is_empty());

        // Case B: seam 0 maps v=1 onto Q's edge interior (4, 5), seam 1 maps v=1 onto R's vertex 7.
        // Cross-panel pairs [4, 7] and [5, 7] must be emitted, while same-triangle [4, 5] is not.
        let c1_r = CompiledSeam::compile_until_ref(&dummy_spec("s1r"), &a1, &b1_other_r, 1.0, &[])
            .unwrap();
        let active_cross = [
            ActiveSeamCurve {
                seam_idx: 0,
                a: &a0,
                b: &b0,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                a: &a1,
                b: &b1_other_r,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];
        let extra_cross = compute_extra_exclusions(&active_cross, &mesh, &junctions, &[c0, c1_r]);
        assert_eq!(extra_cross, vec![[4, 7], [5, 7]]);
    }

    #[test]
    fn scope_i_unsewn_internal_line_on_ordinary_corner_emits_nothing() {
        // Two outer seams E1 <-> Q and E2 <-> R meet at ordinary corner v=1, with v=1 placed
        // in junction_vertices (as when an unsewn internal line terminates at corner v=1).
        // Because neither sewn branch is on an internal line, zero extra exclusions are emitted.
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),  // 0: E1 start
                DVec2::new(0.1, 0.0),  // 1: ordinary corner v
                DVec2::new(0.1, 0.1),  // 2: E2 end
                DVec2::new(0.0, 0.1),  // 3: P interior
                DVec2::new(0.0, 0.0),  // 4: Q start
                DVec2::new(0.1, 0.0),  // 5: Q end
                DVec2::new(0.05, 0.1), // 6: Q interior
                DVec2::new(0.0, 0.0),  // 7: R start
                DVec2::new(0.1, 0.0),  // 8: R end
                DVec2::new(0.05, 0.1), // 9: R interior
            ],
            vec![[0, 1, 3], [1, 2, 3], [4, 5, 6], [7, 8, 9]],
        );

        let e1 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let e2 = BoundaryCurve::new(&mesh, vec![1, 2], [0.0, 1.0], false).unwrap();
        let q = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 1.0], false).unwrap();
        let r = BoundaryCurve::new(&mesh, vec![7, 8], [0.0, 1.0], false).unwrap();

        let c0 = CompiledSeam::compile_until_ref(&dummy_spec("outer0"), &e1, &q, 1.0, &[]).unwrap();
        let c1 = CompiledSeam::compile_until_ref(&dummy_spec("outer1"), &e2, &r, 1.0, &[]).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let active = [
            ActiveSeamCurve {
                seam_idx: 0,
                a: &e1,
                b: &q,
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                a: &e2,
                b: &r,
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];

        let junctions = BTreeSet::from([1usize]);
        let extra = compute_extra_exclusions(&active, &mesh, &junctions, &[c0, c1]);
        assert!(
            extra.is_empty(),
            "unsewn internal line at ordinary corner must emit nothing: {extra:?}"
        );
    }

    #[test]
    fn abutting_partial_seams_on_short_refined_edge_do_not_falsely_overlap() {
        // Boundary of length 1.0 m with a short refined mesh edge of length 5e-5 m (Δk = 5e-5 < 1e-4)
        // straddling s = 0.61, plus 0.5e-12 whole-boundary rounding between abutting ranges
        // [0.07, 0.61] and [0.61 - 5e-13, 0.93].
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),      // 0: s = 0.0
                DVec2::new(0.609975, 0.0), // 1: s = 0.609975
                DVec2::new(0.610025, 0.0), // 2: s = 0.610025 (Δk = 5e-5)
                DVec2::new(1.0, 0.0),      // 3: s = 1.0
                DVec2::new(0.5, 0.2),      // 4: host interior
                DVec2::new(0.0, 0.0),      // 5: partner A start
                DVec2::new(0.54, 0.0),     // 6: partner A end
                DVec2::new(0.27, 0.2),     // 7: partner A interior
                DVec2::new(0.0, 0.0),      // 8: partner B start
                DVec2::new(0.32, 0.0),     // 9: partner B end
                DVec2::new(0.16, 0.2),     // 10: partner B interior
            ],
            vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [5, 6, 7], [8, 9, 10]],
        );

        let h0 = BoundaryCurve::new(&mesh, vec![0, 1, 2, 3], [0.07, 0.61], false).unwrap();
        let h1 = BoundaryCurve::new(&mesh, vec![0, 1, 2, 3], [0.61 - 5e-13, 0.93], false).unwrap();
        let pa = BoundaryCurve::new(&mesh, vec![5, 6], [0.0, 1.0], false).unwrap();
        let pb = BoundaryCurve::new(&mesh, vec![8, 9], [0.0, 1.0], false).unwrap();

        // Also check exact endpoint snapping in point_limit when 0.61 is a knot:
        let exact_knot_mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.61, 0.0),
                DVec2::new(1.0, 0.0),
                DVec2::new(0.5, 0.2),
            ],
            vec![[0, 1, 3], [1, 2, 3]],
        );
        let exact_curve =
            BoundaryCurve::new(&exact_knot_mesh, vec![0, 1, 2], [0.07, 0.61], false).unwrap();
        let end_pt = exact_curve.point_limit(1.0, false);
        assert_eq!(end_pt, [(1, 1.0), (2, 0.0)]);

        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let active = [
            ActiveSeamCurve {
                seam_idx: 0,
                a: &h0,
                b: &pa,
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                a: &h1,
                b: &pb,
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];

        let (links, eps_alpha) = extract_edge_links(&active);
        assert!(
            !has_any_edge_overlap(&links, &eps_alpha),
            "abutting partial seams within 0.5e-12 on Δk=5e-5 edge must not falsely overlap"
        );
    }

    #[test]
    fn scope_i_retains_torn_stretch_and_respects_zipper_until() {
        // Same M:N junction layout as scope_i_mn_chain_at_junction_emits_partner_pair_and_never_same_triangle.
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),  // 0
                DVec2::new(0.1, 0.0),  // 1: junction vertex v
                DVec2::new(0.2, 0.0),  // 2
                DVec2::new(0.1, 0.1),  // 3
                DVec2::new(0.0, 0.0),  // 4
                DVec2::new(0.1, 0.0),  // 5: q_end
                DVec2::new(0.05, 0.1), // 6
                DVec2::new(0.0, 0.0),  // 7: r_start
                DVec2::new(0.1, 0.0),  // 8
                DVec2::new(0.05, 0.1), // 9
            ],
            vec![[0, 1, 3], [1, 2, 3], [4, 5, 6], [7, 8, 9]],
        );
        let l1 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let l2 = BoundaryCurve::new(&mesh, vec![1, 2], [0.0, 1.0], false).unwrap();
        let a = BoundaryCurve::concatenate(vec![l1, l2], false).unwrap();
        let q = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 1.0], false).unwrap();
        let r = BoundaryCurve::new(&mesh, vec![7, 8], [0.0, 1.0], false).unwrap();
        let b = BoundaryCurve::concatenate(vec![q, r], false).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let junctions = BTreeSet::from([1usize]);

        // Torn across the junction [0.25, 0.75]: OGC continuity must still emit [5, 7].
        let torn = [[0.25, 0.75]];
        let compiled_torn =
            CompiledSeam::compile_until_ref(&dummy_spec("torn"), &a, &b, 1.0, &torn).unwrap();
        let active_torn = [ActiveSeamCurve {
            seam_idx: 0,
            a: &a,
            b: &b,
            a_is_internal_line: &[true, true],
            b_is_internal_line: &[false, false],
            knots: &knots,
            until: 1.0,
            torn: &torn,
        }];
        let extra_torn =
            compute_extra_exclusions(&active_torn, &mesh, &junctions, &[compiled_torn]);
        assert_eq!(extra_torn, vec![[5, 7]]);

        // Zippered closed only up to until=0.4 (strictly before the joint at s=0.5):
        // the junction is never reached, so zero extra exclusions are emitted.
        let compiled_zip =
            CompiledSeam::compile_until_ref(&dummy_spec("zip"), &a, &b, 0.4, &[]).unwrap();
        let active_zip = [ActiveSeamCurve {
            seam_idx: 0,
            a: &a,
            b: &b,
            a_is_internal_line: &[true, true],
            b_is_internal_line: &[false, false],
            knots: &knots,
            until: 0.4,
            torn: &[],
        }];
        let extra_zip = compute_extra_exclusions(&active_zip, &mesh, &junctions, &[compiled_zip]);
        assert!(extra_zip.is_empty());
    }
}
