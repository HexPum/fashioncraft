//! Compiler-owned OGC local seam contact exclusions and shared 1D co-refinement core.
//!
//! Step 0 provides `EdgeLink` extraction, per-edge knot-span-scaled tolerance
//! `eps_alpha(e)`, fast-path overlap detection, and the Scope (i) 0D `PointKey`
//! union-find accepting an arrangement `junction_vertices` set.
//! Step 1 adds the shared 1D co-refinement core (`co_refine_1d`, `build_1d_components`,
//! `extract_cycle_seam_sets`) consumed by `seam::validate_ownership` (Rules 3–4 and
//! static redundant cycles over `[0, 1]`) and `GarmentTemplate::compile` (closed
//! redundant-cycle warnings). Part (b) 1D contact exclusions and Scope (ii) feed
//! into `compute_extra_exclusions` in Step 2.

use super::{BoundaryCurve, BoundaryKey, CompiledSeam, interpolate};
use crate::model::Mesh;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

pub(crate) const EPS: f64 = 1e-12;
const MAX_EPS_ALPHA: f64 = 1e-4;
/// Physical rest-length tolerance (10 µm, matching `EPS_SNAP_M`) applied to exact total
/// cycle round-trip displacements in `co_refine_1d` and `component_has_shifted_self_cycle`,
/// and to the non-sliver width filter in `validate_ownership` and `closed_redundant_cycles`.
/// Does not snap or move cuts in `build_initial_cuts` or `build_1d_components`, and does not
/// alter `eps_alpha` in Rules 1–2 or `find_overlapping_edges`.
pub(crate) const CO_REFINE_SNAP_M: f64 = 1e-5;

/// Total-ordering wrapper for finite `f64` boundary positions (`-0.0` canonicalized to `0.0`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OrdF64(pub f64);

impl OrdF64 {
    fn canonical(v: f64) -> Self {
        Self(if v == 0.0 { 0.0 } else { v })
    }
}

impl PartialEq for OrdF64 {
    fn eq(&self, other: &Self) -> bool {
        self.0.total_cmp(&other.0) == std::cmp::Ordering::Equal
    }
}

impl Eq for OrdF64 {}

impl PartialOrd for OrdF64 {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OrdF64 {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Order-independent identity of a compiled canonical mesh edge:
/// `(panel_id, boundary_key, edge_start_along_boundary)`.
/// Never uses mesh vertex indices, which shift when `template.panels` is reordered.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct EdgeCanonKey {
    pub panel_id: String,
    pub boundary_name: String,
    pub boundary_pos: OrdF64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SideCanonKey {
    edge_key: EdgeCanonKey,
    alpha_lo: OrdF64,
    alpha_hi: OrdF64,
}

/// Active compiled seam curves and metadata used to derive local OGC contact exclusions.
pub(crate) struct ActiveSeamCurve<'a> {
    pub seam_idx: usize,
    pub seam_id: &'a str,
    pub a: &'a BoundaryCurve,
    pub b: &'a BoundaryCurve,
    /// Per-leaf authored boundary keys in traversal order of `a.leaves()`.
    pub a_keys: &'a [BoundaryKey],
    /// Per-leaf authored boundary keys in traversal order of `b.leaves()`
    /// (already reversed when `reverse_b`).
    pub b_keys: &'a [BoundaryKey],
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
    pub seam_id: String,
    pub leaf_a: usize,
    pub leaf_b: usize,
    pub on_internal_line_a: bool,
    pub on_internal_line_b: bool,
    pub e_a: (usize, usize),
    pub alpha_a: [f64; 2],
    pub e_b: (usize, usize),
    pub alpha_b: [f64; 2],
    /// Canonical side ordering independent of `template.panels`, `template.seams`, and A/B side:
    /// `canon_e0` carries the smaller `SideCanonKey` and `canon_alpha0[0] <= canon_alpha0[1]`.
    pub canon_e0: (usize, usize),
    pub canon_alpha0: [f64; 2],
    pub canon_e1: (usize, usize),
    pub canon_alpha1: [f64; 2],
    /// `true` iff `canon_e0` corresponds to authored side B (and `canon_e1` to side A).
    pub canon_swapped: bool,
    pub upper_is_joint: bool,
    pub closed: bool,
}

#[derive(Clone, Copy, Debug)]
struct LocatedEdge {
    leaf_idx: usize,
    edge: (usize, usize),
    alpha: [f64; 2],
    delta_k: f64,
    edge_len_m: f64,
    edge_knot_start: f64,
}

/// Output of `extract_edge_links`: canonically ordered elementary affine links plus per-edge
/// normalized tolerances, physical rest lengths, and order-independent edge keys.
pub(crate) struct ExtractedEdgeLinks {
    pub links: Vec<EdgeLink>,
    /// Knot-span-scaled numerical tolerance `(1e-12 / min_delta_k).min(1e-4)` for Rules 1–2
    /// and `find_overlapping_edges`.
    pub eps_alpha: BTreeMap<(usize, usize), f64>,
    /// Physical-length 10 µm tolerance `(10 µm / edge_len_m).max(eps_alpha)` for exact
    /// cycle-displacement checking in `co_refine_1d` and `component_has_shifted_self_cycle`.
    pub snap_alpha: BTreeMap<(usize, usize), f64>,
    /// Physical rest material length (in metres) of each canonical mesh edge.
    pub edge_len_m: BTreeMap<(usize, usize), f64>,
    /// Canonical order-independent key for every canonical mesh edge.
    pub edge_canon_key: BTreeMap<(usize, usize), EdgeCanonKey>,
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

fn snap_alpha_for(edge_len_m: f64, eps_alpha: f64) -> f64 {
    if edge_len_m > 0.0 {
        (CO_REFINE_SNAP_M / edge_len_m).max(eps_alpha)
    } else {
        eps_alpha
    }
}

/// Snaps `alpha` onto canonical edge endpoints `0.0` or `1.0` when within `tol`, always
/// choosing the closer endpoint so `1.0` never collapses onto `0.0` on sub-10 µm edges.
fn snap_alpha_endpoint(alpha: f64, tol: f64) -> f64 {
    let clamped = alpha.clamp(0.0, 1.0);
    if clamped <= tol && clamped <= 1.0 - clamped {
        0.0
    } else if 1.0 - clamped <= tol {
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
    let range_span = leaf.range[1] - leaf.range[0];
    let edge_len_m = if range_span > 0.0 {
        delta_k * (leaf.length / range_span)
    } else {
        0.0
    };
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
        edge_len_m,
        edge_knot_start: leaf.knots[i],
    })
}

fn fallback_edge_canon_key(edge: (usize, usize)) -> EdgeCanonKey {
    EdgeCanonKey {
        panel_id: String::new(),
        boundary_name: format!("v:{}:{}", edge.0, edge.1),
        boundary_pos: OrdF64::canonical(0.0),
    }
}

fn make_edge_canon_key(
    keys: &[BoundaryKey],
    leaf_idx: usize,
    edge: (usize, usize),
    edge_knot_start: f64,
) -> EdgeCanonKey {
    if let Some((panel_id, boundary_name)) = keys.get(leaf_idx) {
        EdgeCanonKey {
            panel_id: panel_id.clone(),
            boundary_name: boundary_name.clone(),
            boundary_pos: OrdF64::canonical(edge_knot_start),
        }
    } else {
        fallback_edge_canon_key(edge)
    }
}

fn edge_key_for(
    edge_canon_key: &BTreeMap<(usize, usize), EdgeCanonKey>,
    edge: (usize, usize),
) -> Option<&EdgeCanonKey> {
    edge_canon_key.get(&edge)
}

fn cmp_edges_canon(
    a: (usize, usize),
    b: (usize, usize),
    edge_canon_key: &BTreeMap<(usize, usize), EdgeCanonKey>,
) -> std::cmp::Ordering {
    match (
        edge_key_for(edge_canon_key, a),
        edge_key_for(edge_canon_key, b),
    ) {
        (Some(ka), Some(kb)) => ka.cmp(kb),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.cmp(&b),
    }
}

/// Extracts elementary affine mesh-edge links across `[0, until]` for every active seam,
/// including torn stretches, computes per-canonical-edge `eps_alpha(e)`, `snap_alpha(e)`,
/// `edge_len_m(e)`, and `edge_canon_key(e)`, and sorts `links` in canonical order independent
/// of `template.panels`, `template.seams`, and A/B seam side orientation.
pub(crate) fn extract_edge_links(seams: &[ActiveSeamCurve<'_>]) -> ExtractedEdgeLinks {
    let mut links = Vec::new();
    let mut min_delta_k: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    let mut edge_len_m: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    let mut edge_canon_key: BTreeMap<(usize, usize), EdgeCanonKey> = BTreeMap::new();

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
            let open = seam
                .torn
                .iter()
                .any(|[lo, hi]| sm > lo + EPS && sm < hi - EPS);

            min_delta_k
                .entry(loc_a.edge)
                .and_modify(|d| *d = d.min(loc_a.delta_k))
                .or_insert(loc_a.delta_k);
            min_delta_k
                .entry(loc_b.edge)
                .and_modify(|d| *d = d.min(loc_b.delta_k))
                .or_insert(loc_b.delta_k);
            edge_len_m
                .entry(loc_a.edge)
                .and_modify(|l| *l = l.min(loc_a.edge_len_m))
                .or_insert(loc_a.edge_len_m);
            edge_len_m
                .entry(loc_b.edge)
                .and_modify(|l| *l = l.min(loc_b.edge_len_m))
                .or_insert(loc_b.edge_len_m);

            let key_a = make_edge_canon_key(
                seam.a_keys,
                loc_a.leaf_idx,
                loc_a.edge,
                loc_a.edge_knot_start,
            );
            edge_canon_key
                .entry(loc_a.edge)
                .and_modify(|existing| {
                    if key_a < *existing {
                        *existing = key_a.clone();
                    }
                })
                .or_insert(key_a);
            let key_b = make_edge_canon_key(
                seam.b_keys,
                loc_b.leaf_idx,
                loc_b.edge,
                loc_b.edge_knot_start,
            );
            edge_canon_key
                .entry(loc_b.edge)
                .and_modify(|existing| {
                    if key_b < *existing {
                        *existing = key_b.clone();
                    }
                })
                .or_insert(key_b);

            links.push(EdgeLink {
                seam_idx: seam.seam_idx,
                seam_id: seam.seam_id.to_string(),
                leaf_a: loc_a.leaf_idx,
                leaf_b: loc_b.leaf_idx,
                on_internal_line_a,
                on_internal_line_b,
                e_a: loc_a.edge,
                alpha_a: loc_a.alpha,
                e_b: loc_b.edge,
                alpha_b: loc_b.alpha,
                canon_e0: loc_a.edge,
                canon_alpha0: loc_a.alpha,
                canon_e1: loc_b.edge,
                canon_alpha1: loc_b.alpha,
                canon_swapped: false,
                upper_is_joint,
                closed: !open,
            });
        }
    }

    // Orient both sides of every link canonically by `(panel_id, boundary_key, edge_pos, alpha_lo, alpha_hi)`
    // with `canon_alpha0[0] <= canon_alpha0[1]`, then sort `links` in the same canonical order
    // followed by `seam_id` so propagation and graph traversal never depend on panel order,
    // seam order, or A/B side orientation.
    let side_key = |edge: (usize, usize), alpha: [f64; 2]| -> SideCanonKey {
        SideCanonKey {
            edge_key: edge_canon_key
                .get(&edge)
                .cloned()
                .unwrap_or_else(|| fallback_edge_canon_key(edge)),
            alpha_lo: OrdF64::canonical(alpha[0].min(alpha[1])),
            alpha_hi: OrdF64::canonical(alpha[0].max(alpha[1])),
        }
    };
    for link in &mut links {
        let sk_a = side_key(link.e_a, link.alpha_a);
        let sk_b = side_key(link.e_b, link.alpha_b);
        let (e0, mut a0, e1, mut a1, swapped) = if sk_a <= sk_b {
            (link.e_a, link.alpha_a, link.e_b, link.alpha_b, false)
        } else {
            (link.e_b, link.alpha_b, link.e_a, link.alpha_a, true)
        };
        if a0[0] > a0[1] {
            a0.swap(0, 1);
            a1.swap(0, 1);
        }
        link.canon_e0 = e0;
        link.canon_alpha0 = a0;
        link.canon_e1 = e1;
        link.canon_alpha1 = a1;
        link.canon_swapped = swapped;
    }
    links.sort_by(|x, y| {
        let x0 = side_key(x.canon_e0, x.canon_alpha0);
        let y0 = side_key(y.canon_e0, y.canon_alpha0);
        x0.cmp(&y0)
            .then_with(|| {
                let x1 = side_key(x.canon_e1, x.canon_alpha1);
                let y1 = side_key(y.canon_e1, y.canon_alpha1);
                x1.cmp(&y1)
            })
            .then_with(|| x.seam_id.cmp(&y.seam_id))
            .then_with(|| {
                OrdF64::canonical(x.canon_alpha0[0]).cmp(&OrdF64::canonical(y.canon_alpha0[0]))
            })
            .then_with(|| {
                OrdF64::canonical(x.canon_alpha0[1]).cmp(&OrdF64::canonical(y.canon_alpha0[1]))
            })
            .then_with(|| {
                OrdF64::canonical(x.canon_alpha1[0]).cmp(&OrdF64::canonical(y.canon_alpha1[0]))
            })
            .then_with(|| {
                OrdF64::canonical(x.canon_alpha1[1]).cmp(&OrdF64::canonical(y.canon_alpha1[1]))
            })
    });

    let eps_alpha: BTreeMap<(usize, usize), f64> = min_delta_k
        .into_iter()
        .map(|(edge, dk)| (edge, eps_alpha_for(dk)))
        .collect();
    let snap_alpha: BTreeMap<(usize, usize), f64> = eps_alpha
        .iter()
        .map(|(&edge, &eps)| {
            let len = edge_len_m.get(&edge).copied().unwrap_or(0.0);
            (edge, snap_alpha_for(len, eps))
        })
        .collect();
    ExtractedEdgeLinks {
        links,
        eps_alpha,
        snap_alpha,
        edge_len_m,
        edge_canon_key,
    }
}

/// Returns all canonical mesh edges `e` that carry at least two `EdgeLink`s whose intervals
/// strictly overlap beyond `eps_alpha(e)` (including intra-seam collinear self-overlaps).
pub(crate) fn find_overlapping_edges(
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
) -> BTreeSet<(usize, usize)> {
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
    let mut overlapping = BTreeSet::new();
    for (edge, mut spans) in by_edge {
        if spans.len() < 2 {
            continue;
        }
        let eps = eps_alpha.get(&edge).copied().unwrap_or(EPS);
        spans.sort_by(|x, y| x[0].total_cmp(&y[0]).then_with(|| x[1].total_cmp(&y[1])));
        let mut furthest = spans[0][1];
        for span in &spans[1..] {
            if span[0] < furthest - eps {
                overlapping.insert(edge);
                break;
            }
            furthest = furthest.max(span[1]);
        }
    }
    overlapping
}

/// Returns `true` iff any canonical mesh edge `e` carries two `EdgeLink`s whose intervals
/// strictly overlap beyond `eps_alpha(e)`.
pub(crate) fn has_any_edge_overlap(
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
) -> bool {
    !find_overlapping_edges(links, eps_alpha).is_empty()
}

/// Result of 1D co-refinement across overlapping canonical mesh edges.
pub(crate) struct CorefinedCuts {
    pub cuts: BTreeMap<(usize, usize), Vec<f64>>,
    /// Canonical edges whose connected component exceeded `max_cuts_per_edge`.
    pub overflow_edges: BTreeSet<(usize, usize)>,
    /// `(seam_idx, leaf_idx, is_b)` for every link endpoint incident to an overflowing component.
    pub overflow_participants: Vec<(usize, usize, bool)>,
}

fn mark_overflow_component(
    start: (usize, usize),
    links: &[EdgeLink],
    links_by_edge: &BTreeMap<(usize, usize), Vec<(usize, bool)>>,
    overflow_edges: &mut BTreeSet<(usize, usize)>,
    overflow_participants: &mut Vec<(usize, usize, bool)>,
) {
    if !overflow_edges.insert(start) {
        return;
    }
    let mut bfs = VecDeque::new();
    bfs.push_back(start);
    while let Some(edge) = bfs.pop_front() {
        let Some(incident) = links_by_edge.get(&edge) else {
            continue;
        };
        for &(link_idx, src_is_canon1) in incident {
            let link = &links[link_idx];
            overflow_participants.push((link.seam_idx, link.leaf_a, false));
            overflow_participants.push((link.seam_idx, link.leaf_b, true));
            let opp = if src_is_canon1 {
                link.canon_e0
            } else {
                link.canon_e1
            };
            if overflow_edges.insert(opp) {
                bfs.push_back(opp);
            }
        }
    }
}

/// Propagates exact 1D breakpoints across canonically ordered `links` starting from
/// `overlapping_edges` (seeded in `edge_canon_key` order) until convergence or until a
/// canonical edge exceeds `max_cuts_per_edge`.
///
/// Cuts are never moved during propagation (deduplication uses `eps_alpha` only). Each trace
/// carries its ancestry `(edge, alpha, cumulative_physical_scale)`: when a trace closes a simple
/// cycle onto an already-visited edge `e_opp`, propagation of that trace stops iff the cycle's
/// physical round-trip displacement is within `CO_REFINE_SNAP_M` (10 µm) across every edge on
/// the cycle. Shifted cycles exceeding 10 µm continue propagating until their local step decays
/// to <= 10 µm or an edge exceeds `max_cuts_per_edge`.
pub(crate) fn co_refine_1d(
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
    snap_alpha: &BTreeMap<(usize, usize), f64>,
    edge_len_m: &BTreeMap<(usize, usize), f64>,
    edge_canon_key: &BTreeMap<(usize, usize), EdgeCanonKey>,
    overlapping_edges: &BTreeSet<(usize, usize)>,
    max_cuts_per_edge: usize,
) -> CorefinedCuts {
    let mut cuts = build_initial_cuts(links, eps_alpha);
    let mut links_by_edge: BTreeMap<(usize, usize), Vec<(usize, bool)>> = BTreeMap::new();
    for (idx, link) in links.iter().enumerate() {
        links_by_edge
            .entry(link.canon_e0)
            .or_default()
            .push((idx, false));
        links_by_edge
            .entry(link.canon_e1)
            .or_default()
            .push((idx, true));
    }

    let mut overflow_edges = BTreeSet::new();
    let mut overflow_participants = Vec::new();
    let mut initial_overflow: Vec<(usize, usize)> = cuts
        .iter()
        .filter(|(_, edge_cuts)| edge_cuts.len() > max_cuts_per_edge)
        .map(|(&edge, _)| edge)
        .collect();
    initial_overflow.sort_by(|&a, &b| cmp_edges_canon(a, b, edge_canon_key));
    for edge in initial_overflow {
        mark_overflow_component(
            edge,
            links,
            &links_by_edge,
            &mut overflow_edges,
            &mut overflow_participants,
        );
    }

    struct PropItem {
        edge: (usize, usize),
        alpha: f64,
        last_link: Option<usize>,
        /// Simple ancestry `(edge, alpha, cumulative_physical_scale)` from trace origin.
        path: Vec<((usize, usize), f64, f64)>,
    }

    let mut seed_edges: Vec<(usize, usize)> = overlapping_edges.iter().copied().collect();
    seed_edges.sort_by(|&a, &b| cmp_edges_canon(a, b, edge_canon_key));

    let mut queue: VecDeque<PropItem> = VecDeque::new();
    for edge in seed_edges {
        if overflow_edges.contains(&edge) {
            continue;
        }
        if let Some(edge_cuts) = cuts.get(&edge) {
            for &c in edge_cuts {
                queue.push_back(PropItem {
                    edge,
                    alpha: c,
                    last_link: None,
                    path: vec![(edge, c, 1.0)],
                });
            }
        }
    }

    while let Some(item) = queue.pop_front() {
        let e = item.edge;
        let alpha = item.alpha;
        if overflow_edges.contains(&e) {
            continue;
        }
        let eps_src = eps_alpha.get(&e).copied().unwrap_or(EPS);
        let len_src = edge_len_m.get(&e).copied().unwrap_or(0.0);
        let Some(incident) = links_by_edge.get(&e) else {
            continue;
        };
        for &(link_idx, src_is_canon1) in incident {
            if item.last_link == Some(link_idx) {
                continue;
            }
            let link = &links[link_idx];
            let (src_alpha, e_opp, dst_alpha) = if src_is_canon1 {
                (link.canon_alpha1, link.canon_e0, link.canon_alpha0)
            } else {
                (link.canon_alpha0, link.canon_e1, link.canon_alpha1)
            };
            if overflow_edges.contains(&e_opp) {
                continue;
            }
            let src_lo = src_alpha[0].min(src_alpha[1]);
            let src_hi = src_alpha[0].max(src_alpha[1]);
            if alpha - src_lo <= eps_src || src_hi - alpha <= eps_src {
                continue;
            }
            let denom = src_alpha[1] - src_alpha[0];
            if denom.abs() <= eps_src {
                continue;
            }
            let theta = (alpha - src_alpha[0]) / denom;
            let raw_beta = dst_alpha[0] + theta * (dst_alpha[1] - dst_alpha[0]);
            let eps_opp = eps_alpha.get(&e_opp).copied().unwrap_or(EPS);
            let beta = snap_alpha_endpoint(raw_beta, eps_opp);

            let Some(opp_cuts) = cuts.get_mut(&e_opp) else {
                continue;
            };
            let pos = opp_cuts.partition_point(|&c| c < beta);
            let already_present = (pos > 0 && beta - opp_cuts[pos - 1] <= eps_opp)
                || (pos < opp_cuts.len() && opp_cuts[pos] - beta <= eps_opp);
            if already_present {
                continue;
            }

            let len_opp = edge_len_m.get(&e_opp).copied().unwrap_or(0.0);
            let cur_scale = item.path.last().map_or(1.0, |&(_, _, s)| s);
            let link_scale = if len_src > 0.0 && len_opp > 0.0 {
                ((dst_alpha[1] - dst_alpha[0]).abs() * len_opp) / (denom.abs() * len_src)
            } else {
                1.0
            };
            let next_scale = cur_scale * link_scale;

            // Ignore a 1-hop self-fold (`e_opp == e` on `path.len() == 1`); only multi-hop
            // returns close a transitive cycle.
            let cycle_pos = if e_opp == e && item.path.len() == 1 {
                None
            } else {
                item.path.iter().position(|&(pe, _, _)| pe == e_opp)
            };

            let next_path = if let Some(j) = cycle_pos {
                let (_, alpha_j, scale_j) = item.path[j];
                let snap_opp = snap_alpha.get(&e_opp).copied().unwrap_or(eps_opp);
                let d_alpha_opp = (beta - alpha_j).abs();
                let d_m_opp = d_alpha_opp * len_opp;
                let mut max_cycle_shift_m = d_m_opp;
                for &(_, _, sk) in &item.path[j..] {
                    if scale_j > 0.0 {
                        max_cycle_shift_m = max_cycle_shift_m.max(d_m_opp * (sk / scale_j));
                    }
                    if next_scale > 0.0 {
                        max_cycle_shift_m = max_cycle_shift_m.max(d_m_opp * (sk / next_scale));
                    }
                }
                if d_alpha_opp <= snap_opp && max_cycle_shift_m <= CO_REFINE_SNAP_M {
                    continue;
                }
                vec![(e_opp, beta, 1.0)]
            } else {
                let mut p = Vec::with_capacity(item.path.len() + 1);
                p.extend_from_slice(&item.path);
                p.push((e_opp, beta, next_scale));
                p
            };

            opp_cuts.insert(pos, beta);
            if opp_cuts.len() > max_cuts_per_edge {
                mark_overflow_component(
                    e_opp,
                    links,
                    &links_by_edge,
                    &mut overflow_edges,
                    &mut overflow_participants,
                );
                break;
            }
            queue.push_back(PropItem {
                edge: e_opp,
                alpha: beta,
                last_link: Some(link_idx),
                path: next_path,
            });
        }
    }

    overflow_participants.sort_unstable();
    overflow_participants.dedup();
    CorefinedCuts {
        cuts,
        overflow_edges,
        overflow_participants,
    }
}

/// One connected component of the 1D sub-interval correspondence graph.
///
/// Nodes (`0..sub_edges.len()`), `link_edges`, and components are ordered by `edge_canon_key`
/// and canonical link orientation, independent of `template.panels`, `template.seams`, and
/// A/B seam side swaps.
pub(crate) struct Component1d {
    /// Canonical edge `(v_min, v_max)` for each sub-interval in this component.
    pub sub_edges: Vec<(usize, usize)>,
    /// Exact normalized parameter span `[c0, c1]` on `sub_edges[i]` for each sub-interval.
    pub sub_spans: Vec<[f64; 2]>,
    /// Deduplicated undirected edges `(local_u, local_v, seam_idx)` linking sub-intervals.
    pub graph_edges: Vec<(usize, usize, usize)>,
    /// Deduplicated directed mutual link edges `(local_0, local_1, link_idx)` where `local_0`
    /// lies on `links[link_idx].canon_e0` and `local_1` lies on `links[link_idx].canon_e1`.
    pub link_edges: Vec<(usize, usize, usize)>,
    /// Deduplicated `(seam_idx, leaf_idx, is_b)` participating in this component.
    pub participants: Vec<(usize, usize, bool)>,
}

/// Returns `true` iff at least one sub-interval in `comp` is either a full mesh edge or
/// wider than `CO_REFINE_SNAP_M` (10 µm) in physical rest length.
pub(crate) fn component_is_non_sliver(
    comp: &Component1d,
    eps_alpha: &BTreeMap<(usize, usize), f64>,
    edge_len_m: &BTreeMap<(usize, usize), f64>,
) -> bool {
    comp.sub_edges
        .iter()
        .zip(&comp.sub_spans)
        .any(|(&edge, &[c0, c1])| {
            let eps = eps_alpha.get(&edge).copied().unwrap_or(EPS);
            let full_edge = c0 <= eps && 1.0 - c1 <= eps;
            let len_m = edge_len_m.get(&edge).copied().unwrap_or(0.0);
            full_edge || (c1 - c0) * len_m > CO_REFINE_SNAP_M
        })
}

/// Builds connected components of the 1D sub-interval union-find over non-overflowing edges
/// using symmetric mutual midpoint matching (`link(mid(j_0)) in j_1` AND
/// `link^{-1}(mid(j_1)) in j_0`), with node numbering and edge ordering driven solely by
/// `edge_canon_key` and canonical link order.
/// When `closed_only` is `true`, only links with `link.closed == true` are unioned.
pub(crate) fn build_1d_components(
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
    edge_canon_key: &BTreeMap<(usize, usize), EdgeCanonKey>,
    corefined: &CorefinedCuts,
    closed_only: bool,
) -> Vec<Component1d> {
    let mut uf = DisjointSet::new();
    let mut sub_id_map: BTreeMap<((usize, usize), usize), usize> = BTreeMap::new();
    let mut all_sub_edges: Vec<(usize, usize)> = Vec::new();
    let mut all_sub_spans: Vec<[f64; 2]> = Vec::new();

    let mut ordered_edges: Vec<(usize, usize)> = corefined
        .cuts
        .keys()
        .copied()
        .filter(|e| !corefined.overflow_edges.contains(e))
        .collect();
    ordered_edges.sort_by(|&a, &b| cmp_edges_canon(a, b, edge_canon_key));

    for edge in ordered_edges {
        let Some(edge_cuts) = corefined.cuts.get(&edge) else {
            continue;
        };
        let eps = eps_alpha.get(&edge).copied().unwrap_or(EPS);
        for j in 0..edge_cuts.len().saturating_sub(1) {
            if edge_cuts[j + 1] - edge_cuts[j] > eps {
                let id = uf.push();
                sub_id_map.insert((edge, j), id);
                all_sub_edges.push(edge);
                all_sub_spans.push([edge_cuts[j], edge_cuts[j + 1]]);
            }
        }
    }

    let mut sub_participants: Vec<Vec<(usize, usize, bool)>> =
        vec![Vec::new(); all_sub_edges.len()];
    let mut raw_edges: Vec<(usize, usize, usize)> = Vec::new();
    let mut raw_link_edges: Vec<(usize, usize, usize)> = Vec::new();

    for (link_idx, link) in links.iter().enumerate() {
        if closed_only && !link.closed {
            continue;
        }
        if corefined.overflow_edges.contains(&link.canon_e0)
            || corefined.overflow_edges.contains(&link.canon_e1)
        {
            continue;
        }
        let eps_0 = eps_alpha.get(&link.canon_e0).copied().unwrap_or(EPS);
        let eps_1 = eps_alpha.get(&link.canon_e1).copied().unwrap_or(EPS);
        let (Some(cuts_0), Some(cuts_1)) = (
            corefined.cuts.get(&link.canon_e0),
            corefined.cuts.get(&link.canon_e1),
        ) else {
            continue;
        };
        if cuts_0.len() < 2 || cuts_1.len() < 2 {
            continue;
        }
        let [a0, a1] = link.canon_alpha0;
        let [b0, b1] = link.canon_alpha1;
        let a_lo = a0.min(a1);
        let a_hi = a0.max(a1);
        let b_lo = b0.min(b1);
        let b_hi = b0.max(b1);
        let span_a = a1 - a0;
        let span_b = b1 - b0;
        if span_a.abs() <= eps_0 || span_b.abs() <= eps_1 {
            continue;
        }
        let scale = span_b.abs() / span_a.abs();
        let j_start = cuts_0.partition_point(|&c| a_lo - c > eps_0);
        let j_end = cuts_0
            .partition_point(|&c| c - a_hi <= eps_0)
            .saturating_sub(1);
        if j_start >= j_end {
            continue;
        }

        for j_0 in j_start..j_end {
            let c0 = cuts_0[j_0];
            let c1 = cuts_0[j_0 + 1];
            if a_lo - c0 > eps_0 || c1 - a_hi > eps_0 {
                continue;
            }
            let width_0 = c1 - c0;
            if width_0 <= eps_0 || width_0 * scale <= eps_1 {
                continue;
            }
            let alpha_m = 0.5 * (c0 + c1);
            let theta = ((alpha_m - a0) / span_a).clamp(0.0, 1.0);
            let beta_m = b0 + theta * span_b;
            let pos_1 = cuts_1.partition_point(|&c| c <= beta_m);
            let j_1 = pos_1.saturating_sub(1).min(cuts_1.len() - 2);

            // Symmetric mutual partner verification: `j_1` must lie within `[b_lo, b_hi]`
            // and map its own midpoint back into `j_0`, preventing <= 10 µm stopped slivers
            // from bridging adjacent large intervals across mesh vertices.
            let d0 = cuts_1[j_1];
            let d1 = cuts_1[j_1 + 1];
            if b_lo - d0 > eps_1 || d1 - b_hi > eps_1 {
                continue;
            }
            let width_1 = d1 - d0;
            if width_1 <= eps_1 || width_1 / scale <= eps_0 {
                continue;
            }
            let beta_m2 = 0.5 * (d0 + d1);
            let theta_back = ((beta_m2 - b0) / span_b).clamp(0.0, 1.0);
            let alpha_m2 = a0 + theta_back * span_a;
            let pos_0 = cuts_0.partition_point(|&c| c <= alpha_m2);
            let j_0_back = pos_0.saturating_sub(1).min(cuts_0.len() - 2);
            if j_0_back != j_0 {
                continue;
            }

            if let (Some(&id_0), Some(&id_1)) = (
                sub_id_map.get(&(link.canon_e0, j_0)),
                sub_id_map.get(&(link.canon_e1, j_1)),
            ) {
                uf.union(id_0, id_1);
                if link.canon_swapped {
                    sub_participants[id_0].push((link.seam_idx, link.leaf_b, true));
                    sub_participants[id_1].push((link.seam_idx, link.leaf_a, false));
                } else {
                    sub_participants[id_0].push((link.seam_idx, link.leaf_a, false));
                    sub_participants[id_1].push((link.seam_idx, link.leaf_b, true));
                }
                raw_edges.push((id_0, id_1, link.seam_idx));
                raw_link_edges.push((id_0, id_1, link_idx));
            }
        }
    }

    let mut comp_nodes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for id in 0..all_sub_edges.len() {
        let root = uf.find(id);
        comp_nodes.entry(root).or_default().push(id);
    }

    let mut comp_edges: BTreeMap<usize, Vec<(usize, usize, usize)>> = BTreeMap::new();
    for (u, v, seam_idx) in raw_edges {
        let root = uf.find(u);
        comp_edges.entry(root).or_default().push((u, v, seam_idx));
    }

    let mut comp_link_edges: BTreeMap<usize, Vec<(usize, usize, usize)>> = BTreeMap::new();
    for (u, v, link_idx) in raw_link_edges {
        let root = uf.find(u);
        comp_link_edges
            .entry(root)
            .or_default()
            .push((u, v, link_idx));
    }

    let mut keyed_out: Vec<(usize, Component1d)> = Vec::new();
    for (root, nodes) in comp_nodes {
        let Some(edges_raw) = comp_edges.remove(&root) else {
            continue;
        };
        let min_global = nodes[0];
        let link_edges_raw = comp_link_edges.remove(&root).unwrap_or_default();
        let mut local_index: BTreeMap<usize, usize> = BTreeMap::new();
        let mut sub_edges = Vec::with_capacity(nodes.len());
        let mut sub_spans = Vec::with_capacity(nodes.len());
        let mut participants = Vec::new();
        for (local_id, &global_id) in nodes.iter().enumerate() {
            local_index.insert(global_id, local_id);
            sub_edges.push(all_sub_edges[global_id]);
            sub_spans.push(all_sub_spans[global_id]);
            participants.extend_from_slice(&sub_participants[global_id]);
        }
        participants.sort_unstable();
        participants.dedup();

        let mut graph_edges: Vec<(usize, usize, usize)> = edges_raw
            .into_iter()
            .map(|(u, v, seam_idx)| {
                let lu = local_index[&u];
                let lv = local_index[&v];
                (lu.min(lv), lu.max(lv), seam_idx)
            })
            .collect();
        graph_edges.sort_unstable();
        graph_edges.dedup();

        let mut link_edges: Vec<(usize, usize, usize)> = link_edges_raw
            .into_iter()
            .map(|(u, v, link_idx)| (local_index[&u], local_index[&v], link_idx))
            .collect();
        link_edges.sort_unstable();
        link_edges.dedup();

        keyed_out.push((
            min_global,
            Component1d {
                sub_edges,
                sub_spans,
                graph_edges,
                link_edges,
                participants,
            },
        ));
    }
    keyed_out.sort_by_key(|(min_global, _)| *min_global);
    keyed_out.into_iter().map(|(_, comp)| comp).collect()
}

fn eval_link_point(link: &EdgeLink, forward: bool, x: f64) -> f64 {
    let (src, dst) = if forward {
        (link.canon_alpha0, link.canon_alpha1)
    } else {
        (link.canon_alpha1, link.canon_alpha0)
    };
    let denom = src[1] - src[0];
    if denom == 0.0 {
        return dst[0];
    }
    dst[0] + ((x - src[0]) / denom) * (dst[1] - dst[0])
}

/// Composes exact restricted affine maps along `path`, returning `Some((dom, img))` where
/// `dom` is the surviving sub-interval of `start_span` and `img` is its image on the final edge.
fn compose_affine_path(
    start_span: [f64; 2],
    path: &[(usize, bool)],
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
) -> Option<([f64; 2], [f64; 2])> {
    let mut dom = start_span;
    let mut img = start_span;
    for &(link_idx, forward) in path {
        let link = &links[link_idx];
        let (src_e, src_a, dst_b) = if forward {
            (link.canon_e0, link.canon_alpha0, link.canon_alpha1)
        } else {
            (link.canon_e1, link.canon_alpha1, link.canon_alpha0)
        };
        let eps_src = eps_alpha.get(&src_e).copied().unwrap_or(EPS);
        let src_span = src_a[1] - src_a[0];
        if src_span.abs() <= eps_src {
            return None;
        }
        let src_lo = src_a[0].min(src_a[1]);
        let src_hi = src_a[0].max(src_a[1]);
        let img_lo = img[0].min(img[1]);
        let img_hi = img[0].max(img[1]);
        let clip_lo = img_lo.max(src_lo);
        let clip_hi = img_hi.min(src_hi);
        if clip_hi - clip_lo <= eps_src {
            return None;
        }
        let img_span = img[1] - img[0];
        if img_span.abs() <= eps_src {
            return None;
        }
        let t0 = (clip_lo - img[0]) / img_span;
        let t1 = (clip_hi - img[0]) / img_span;
        let ta = t0.min(t1).clamp(0.0, 1.0);
        let tb = t0.max(t1).clamp(0.0, 1.0);
        let dom_span = dom[1] - dom[0];
        dom = [dom[0] + ta * dom_span, dom[0] + tb * dom_span];
        let new_src0 = img[0] + ta * img_span;
        let new_src1 = img[0] + tb * img_span;
        let dst_span = dst_b[1] - dst_b[0];
        img = [
            dst_b[0] + ((new_src0 - src_a[0]) / src_span) * dst_span,
            dst_b[0] + ((new_src1 - src_a[0]) / src_span) * dst_span,
        ];
    }
    Some((dom, img))
}

/// Checks whether a 1D component (with `>= 3` sub-intervals, preserving 2-node single-seam
/// self-folds) contains a transitive path returning to the same canonical mesh edge with
/// physical rest-length displacement strictly exceeding `CO_REFINE_SNAP_M` (10 µm).
pub(crate) fn component_has_shifted_self_cycle(
    comp: &Component1d,
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
    snap_alpha: &BTreeMap<(usize, usize), f64>,
    edge_len_m: &BTreeMap<(usize, usize), f64>,
) -> bool {
    let n = comp.sub_edges.len();
    if n < 3 {
        return false;
    }

    let mut adj: Vec<Vec<(usize, usize, bool)>> = vec![Vec::new(); n];
    for (e_idx, &(la, lb, _)) in comp.link_edges.iter().enumerate() {
        adj[la].push((lb, e_idx, true));
        adj[lb].push((la, e_idx, false));
    }

    let mut visited = vec![false; n];
    let mut parent: Vec<Option<(usize, usize, bool)>> = vec![None; n];
    let mut depth = vec![0usize; n];
    let mut in_tree = vec![false; comp.link_edges.len()];
    let mut bfs = VecDeque::new();
    visited[0] = true;
    bfs.push_back(0usize);
    while let Some(u) = bfs.pop_front() {
        for &(v, e_idx, forward) in &adj[u] {
            if !visited[v] {
                visited[v] = true;
                in_tree[e_idx] = true;
                let (_, _, link_idx) = comp.link_edges[e_idx];
                parent[v] = Some((u, link_idx, forward));
                depth[v] = depth[u] + 1;
                bfs.push_back(v);
            }
        }
    }

    let tree_path = |mut u: usize, mut v: usize| -> Vec<(usize, bool, usize)> {
        let mut up_u: Vec<(usize, bool, usize)> = Vec::new();
        let mut up_v: Vec<(usize, bool, usize)> = Vec::new();
        while depth[u] > depth[v] {
            if let Some((p, link_idx, fwd)) = parent[u] {
                up_u.push((link_idx, !fwd, p));
                u = p;
            } else {
                break;
            }
        }
        while depth[v] > depth[u] {
            if let Some((p, link_idx, fwd)) = parent[v] {
                up_v.push((link_idx, fwd, v));
                v = p;
            } else {
                break;
            }
        }
        while u != v {
            let (Some((pu, lu, fu)), Some((pv, lv, fv))) = (parent[u], parent[v]) else {
                break;
            };
            up_u.push((lu, !fu, pu));
            up_v.push((lv, fv, v));
            u = pu;
            v = pv;
        }
        up_v.reverse();
        up_u.extend(up_v);
        up_u
    };

    // Check A: duplicate canonical mesh edges in the same component (measures exact
    // physical displacement between the leftmost sub-interval and every other sub-interval
    // on the same canonical edge, preventing transitive chaining across intermediate cuts).
    let mut by_edge: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (node_idx, &edge) in comp.sub_edges.iter().enumerate() {
        by_edge.entry(edge).or_default().push(node_idx);
    }
    for (edge, nodes) in by_edge {
        if nodes.len() < 2 {
            continue;
        }
        let snap_e = snap_alpha.get(&edge).copied().unwrap_or(EPS);
        let len_e = edge_len_m.get(&edge).copied().unwrap_or(0.0);
        let u_min = *nodes
            .iter()
            .min_by(|&&a, &&b| comp.sub_spans[a][0].total_cmp(&comp.sub_spans[b][0]))
            .unwrap_or(&nodes[0]);
        for &v in &nodes {
            if v == u_min {
                continue;
            }
            let path: Vec<(usize, bool)> = tree_path(u_min, v)
                .into_iter()
                .map(|(li, fwd, _)| (li, fwd))
                .collect();
            let shift_alpha = if let Some((dom, img)) =
                compose_affine_path(comp.sub_spans[u_min], &path, links, eps_alpha)
            {
                (img[0] - dom[0]).abs().max((img[1] - dom[1]).abs())
            } else {
                let m_u = 0.5 * (comp.sub_spans[u_min][0] + comp.sub_spans[u_min][1]);
                let m_v = 0.5 * (comp.sub_spans[v][0] + comp.sub_spans[v][1]);
                (m_v - m_u).abs()
            };
            if shift_alpha > snap_e || (len_e > 0.0 && shift_alpha * len_e > CO_REFINE_SNAP_M) {
                return true;
            }
        }
    }

    // Check B: fundamental cycles induced by non-tree edges (catches closed shifted cycles
    // even when every canonical edge appears once, and checks displacement on every edge
    // of the cycle as well as signed-shift diameter across multiple cycles meeting at a node).
    let mut endpoint_bounds: Vec<([f64; 2], [f64; 2])> = vec![([0.0, 0.0], [0.0, 0.0]); n];
    for (e_idx, &(la, lb, link_idx)) in comp.link_edges.iter().enumerate() {
        if in_tree[e_idx] {
            continue;
        }
        let mut cycle_steps = vec![(link_idx, true, lb)];
        cycle_steps.extend(tree_path(lb, la));
        let path_only: Vec<(usize, bool)> =
            cycle_steps.iter().map(|&(li, fwd, _)| (li, fwd)).collect();
        let Some((dom, ret)) =
            compose_affine_path(comp.sub_spans[la], &path_only, links, eps_alpha)
        else {
            continue;
        };
        let mut p = dom;
        let mut q = ret;
        let mut node = la;
        for &(step_link, step_fwd, next_node) in &cycle_steps {
            let e_w = comp.sub_edges[node];
            let snap_w = snap_alpha.get(&e_w).copied().unwrap_or(EPS);
            let len_w = edge_len_m.get(&e_w).copied().unwrap_or(0.0);
            let s0 = q[0] - p[0];
            let s1 = q[1] - p[1];
            let shift_alpha = s0.abs().max(s1.abs());
            if shift_alpha > snap_w || (len_w > 0.0 && shift_alpha * len_w > CO_REFINE_SNAP_M) {
                return true;
            }
            if len_w > 0.0 {
                let (b0, b1) = &mut endpoint_bounds[node];
                let sm0 = s0 * len_w;
                let sm1 = s1 * len_w;
                b0[0] = b0[0].min(sm0);
                b0[1] = b0[1].max(sm0);
                b1[0] = b1[0].min(sm1);
                b1[1] = b1[1].max(sm1);
                if b0[1] - b0[0] > CO_REFINE_SNAP_M || b1[1] - b1[0] > CO_REFINE_SNAP_M {
                    return true;
                }
            }
            let l = &links[step_link];
            p = [
                eval_link_point(l, step_fwd, p[0]),
                eval_link_point(l, step_fwd, p[1]),
            ];
            q = [
                eval_link_point(l, step_fwd, q[0]),
                eval_link_point(l, step_fwd, q[1]),
            ];
            node = next_node;
        }
    }

    false
}

/// Extracts canonical sorted seam-ID lists for every simple cycle block inside a valid
/// 1D component (ignoring tree leaves and bridges attached to the cycle).
pub(crate) fn extract_cycle_seam_sets(comp: &Component1d, seam_ids: &[&str]) -> Vec<Vec<String>> {
    let n = comp.sub_edges.len();
    if n < 2 || comp.graph_edges.len() < n {
        return Vec::new();
    }
    // An edge (u, v) lies on a simple cycle iff u and v remain connected without that edge.
    let mut cycle_edge_indices = Vec::new();
    let mut visited = vec![false; n];
    let mut stack = Vec::with_capacity(n);
    for (skip_idx, &(u, v, _)) in comp.graph_edges.iter().enumerate() {
        if u == v {
            cycle_edge_indices.push(skip_idx);
            continue;
        }
        visited.fill(false);
        stack.clear();
        visited[u] = true;
        stack.push(u);
        let mut reachable = false;
        while let Some(cur) = stack.pop() {
            if cur == v {
                reachable = true;
                break;
            }
            for (idx, &(a, b, _)) in comp.graph_edges.iter().enumerate() {
                if idx == skip_idx {
                    continue;
                }
                let next = if a == cur {
                    b
                } else if b == cur {
                    a
                } else {
                    continue;
                };
                if !visited[next] {
                    visited[next] = true;
                    stack.push(next);
                }
            }
        }
        if reachable {
            cycle_edge_indices.push(skip_idx);
        }
    }
    if cycle_edge_indices.is_empty() {
        return Vec::new();
    }
    let mut uf = DisjointSet::new();
    for _ in 0..n {
        uf.push();
    }
    for &idx in &cycle_edge_indices {
        let (u, v, _) = comp.graph_edges[idx];
        uf.union(u, v);
    }
    let mut groups: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
    for &idx in &cycle_edge_indices {
        let (u, _, seam_idx) = comp.graph_edges[idx];
        let root = uf.find(u);
        if let Some(&id) = seam_ids.get(seam_idx) {
            groups.entry(root).or_default().insert(id.to_string());
        }
    }
    groups
        .into_values()
        .filter(|ids| ids.len() >= 2)
        .map(|ids| ids.into_iter().collect())
        .collect()
}

/// Collects canonical mesh triangle edges whose endpoints both belong to `candidates`
/// in a single pass over `mesh.triangles`, without allocating a per-vertex `Vec`.
fn build_tri_neighbors(mesh: &Mesh, candidates: &HashSet<usize>) -> HashSet<[usize; 2]> {
    let mut edges = HashSet::new();
    if candidates.is_empty() {
        return edges;
    }
    for t in &mesh.triangles {
        let [a, b, c] = t.vertices;
        let ha = candidates.contains(&a);
        let hb = candidates.contains(&b);
        let hc = candidates.contains(&c);
        if ha && hb {
            edges.insert([a.min(b), a.max(b)]);
        }
        if hb && hc {
            edges.insert([b.min(c), b.max(c)]);
        }
        if ha && hc {
            edges.insert([a.min(c), a.max(c)]);
        }
    }
    edges
}

fn same_panel_triangle(tri_edges: &HashSet<[usize; 2]>, u: usize, w: usize) -> bool {
    tri_edges.contains(&[u.min(w), u.max(w)])
}

fn emit_pair(out: &mut Vec<[usize; 2]>, tri_edges: &HashSet<[usize; 2]>, u: usize, w: usize) {
    if u != w && !same_panel_triangle(tri_edges, u, w) {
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
    let a = snap_alpha_endpoint(alpha, eps);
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
        let tol_0 = eps_alpha.get(&link.canon_e0).copied().unwrap_or(EPS);
        let entry_0 = cuts.entry(link.canon_e0).or_default();
        entry_0.push(snap_alpha_endpoint(link.canon_alpha0[0], tol_0));
        entry_0.push(snap_alpha_endpoint(link.canon_alpha0[1], tol_0));

        let tol_1 = eps_alpha.get(&link.canon_e1).copied().unwrap_or(EPS);
        let entry_1 = cuts.entry(link.canon_e1).or_default();
        entry_1.push(snap_alpha_endpoint(link.canon_alpha1[0], tol_1));
        entry_1.push(snap_alpha_endpoint(link.canon_alpha1[1], tol_1));
    }
    for (edge, edge_cuts) in &mut cuts {
        let tol = eps_alpha.get(edge).copied().unwrap_or(EPS);
        edge_cuts.sort_by(f64::total_cmp);
        let mut deduped: Vec<f64> = Vec::with_capacity(edge_cuts.len());
        for &c in edge_cuts.iter() {
            match deduped.last().copied() {
                None => deduped.push(c),
                Some(prev) => {
                    // Always keep both canonical mesh vertices 0.0 and 1.0 distinct even on
                    // sub-10 µm mesh edges so full-edge links never collapse to one point.
                    let distinct_endpoints = prev == 0.0 && c == 1.0;
                    if distinct_endpoints || c - prev > tol {
                        deduped.push(c);
                    }
                }
            }
        }
        *edge_cuts = deduped;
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
    let extracted = extract_edge_links(seams);
    let links = extracted.links;
    let eps_alpha = extracted.eps_alpha;
    let any_overlap = has_any_edge_overlap(&links, &eps_alpha);
    if junction_vertices.is_empty() && !any_overlap {
        return Vec::new();
    }
    // Step 0 implements Scope (i) (junction_vertices) only; Part (b) / Scope (ii) lands in Step 2.
    if junction_vertices.is_empty() {
        return Vec::new();
    }

    let cuts = build_initial_cuts(&links, &eps_alpha);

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
        let tol_a = eps_alpha.get(&link.e_a).copied().unwrap_or(EPS);
        let [a0, a1] = link.alpha_a;
        let [b0, b1] = link.alpha_b;
        let a_lo = a0.min(a1) - tol_a;
        let a_hi = a0.max(a1) + tol_a;
        let span_a = a1 - a0;

        let Some(edge_cuts_a) = cuts.get(&link.e_a) else {
            continue;
        };
        for &c_j in edge_cuts_a {
            if c_j < a_lo || c_j > a_hi {
                continue;
            }
            let beta = if (c_j - a0).abs() <= tol_a {
                b0
            } else if (c_j - a1).abs() <= tol_a {
                b1
            } else if span_a.abs() > 0.0 {
                let theta = ((c_j - a0) / span_a).clamp(0.0, 1.0);
                b0 + theta * (b1 - b0)
            } else {
                b0
            };

            let p_a = point_key(link.e_a, c_j, &cuts, &eps_alpha);
            let p_b = point_key(link.e_b, beta, &cuts, &eps_alpha);

            let at_upper_joint = link.upper_is_joint && (c_j - a1).abs() <= tol_a;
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

    let mut qualifying_groups: Vec<Vec<usize>> = Vec::new();
    let mut candidate_vertices: HashSet<usize> = HashSet::new();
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
        candidate_vertices.extend(support_vertices.iter().copied());
        qualifying_groups.push(support_vertices.into_iter().collect());
    }

    if qualifying_groups.is_empty() {
        return Vec::new();
    }
    let tri_edges = build_tri_neighbors(mesh, &candidate_vertices);

    let mut extra: Vec<[usize; 2]> = Vec::new();
    for verts in &qualifying_groups {
        for (i, &u) in verts.iter().enumerate() {
            for &w in &verts[i + 1..] {
                emit_pair(&mut extra, &tri_edges, u, w);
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
            seam_id: "mn_junction",
            a: &a,
            b: &b,
            a_keys: &[],
            b_keys: &[],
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
                seam_id: "s0",
                a: &a0,
                b: &b0,
                a_keys: &[],
                b_keys: &[],
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "s1q",
                a: &a1,
                b: &b1_same_q,
                a_keys: &[],
                b_keys: &[],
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
                seam_id: "s0",
                a: &a0,
                b: &b0,
                a_keys: &[],
                b_keys: &[],
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "s1r",
                a: &a1,
                b: &b1_other_r,
                a_keys: &[],
                b_keys: &[],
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
                seam_id: "outer0",
                a: &e1,
                b: &q,
                a_keys: &[],
                b_keys: &[],
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "outer1",
                a: &e2,
                b: &r,
                a_keys: &[],
                b_keys: &[],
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
                seam_id: "abut0",
                a: &h0,
                b: &pa,
                a_keys: &[],
                b_keys: &[],
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "abut1",
                a: &h1,
                b: &pb,
                a_keys: &[],
                b_keys: &[],
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];

        let extracted = extract_edge_links(&active);
        assert!(
            !has_any_edge_overlap(&extracted.links, &extracted.eps_alpha),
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
            seam_id: "torn",
            a: &a,
            b: &b,
            a_keys: &[],
            b_keys: &[],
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
            seam_id: "zip",
            a: &a,
            b: &b,
            a_keys: &[],
            b_keys: &[],
            a_is_internal_line: &[true, true],
            b_is_internal_line: &[false, false],
            knots: &knots,
            until: 0.4,
            torn: &[],
        }];
        let extra_zip = compute_extra_exclusions(&active_zip, &mesh, &junctions, &[compiled_zip]);
        assert!(extra_zip.is_empty());
    }

    #[test]
    fn build_tri_neighbors_filters_to_candidate_support_vertices_only() {
        // Sparse mesh with a large vertex space (50_000 vertices) where only a few vertices
        // are candidate support vertices: build_tri_neighbors must record only candidate-candidate
        // triangle edges (no per-vertex Vec over mesh.uv.len()) and match brute-force adjacency.
        let mut uv = vec![DVec2::ZERO; 50_000];
        uv[10] = DVec2::new(0.0, 0.0);
        uv[20] = DVec2::new(0.1, 0.0);
        uv[30] = DVec2::new(0.05, 0.1);
        uv[40_000] = DVec2::new(0.0, 0.0);
        uv[40_001] = DVec2::new(0.1, 0.0);
        uv[40_002] = DVec2::new(0.05, 0.1);
        let tris = vec![[10, 20, 30], [40_000, 40_001, 40_002], [100, 101, 102]];
        let mesh = make_mesh(uv, tris);

        let candidates: HashSet<usize> = [10, 20, 40_000].into_iter().collect();
        let tri_edges = build_tri_neighbors(&mesh, &candidates);
        assert_eq!(tri_edges.len(), 1);
        assert!(same_panel_triangle(&tri_edges, 10, 20));
        assert!(same_panel_triangle(&tri_edges, 20, 10));
        assert!(!same_panel_triangle(&tri_edges, 10, 40_000));
        assert!(!same_panel_triangle(&tri_edges, 20, 40_000));
        // Non-candidate edges (including [10, 30] and [100, 101]) are not stored.
        assert!(!same_panel_triangle(&tri_edges, 10, 30));
        assert!(!same_panel_triangle(&tri_edges, 100, 101));

        // Empty candidates returns empty without scanning.
        assert!(build_tri_neighbors(&mesh, &HashSet::new()).is_empty());
    }

    #[test]
    fn sub_10um_mesh_edge_preserves_distinct_endpoints_in_corefinement() {
        // Two 5 um canonical mesh edges (0, 1) and (2, 3) sewn full-range: even though
        // CO_REFINE_SNAP_M / edge_len_m = 2.0 > 1.0, build_initial_cuts must preserve both
        // canonical vertices 0.0 and 1.0 and build_1d_components must keep the full sub-edge.
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(5e-6, 0.0),
                DVec2::new(0.0, 1e-4),
                DVec2::new(5e-6, 1e-4),
                DVec2::new(0.0, 2e-4),
                DVec2::new(5e-6, 2e-4),
            ],
            vec![],
        );
        let a = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let b = BoundaryCurve::new(&mesh, vec![2, 3], [0.0, 1.0], false).unwrap();
        let c = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 1.0], false).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let ka = [("A".to_string(), "edge:e".to_string())];
        let kb = [("B".to_string(), "edge:e".to_string())];
        let kc = [("C".to_string(), "edge:e".to_string())];
        let active = [
            ActiveSeamCurve {
                seam_idx: 0,
                seam_id: "s0",
                a: &a,
                b: &b,
                a_keys: &ka,
                b_keys: &kb,
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "s1",
                a: &a,
                b: &c,
                a_keys: &ka,
                b_keys: &kc,
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];
        let extracted = extract_edge_links(&active);
        let overlapping = find_overlapping_edges(&extracted.links, &extracted.eps_alpha);
        assert!(overlapping.contains(&(0, 1)));
        let corefined = co_refine_1d(
            &extracted.links,
            &extracted.eps_alpha,
            &extracted.snap_alpha,
            &extracted.edge_len_m,
            &extracted.edge_canon_key,
            &overlapping,
            4096,
        );
        assert_eq!(
            corefined.cuts.get(&(0, 1)).map(Vec::as_slice),
            Some(&[0.0, 1.0][..])
        );
        assert_eq!(
            corefined.cuts.get(&(2, 3)).map(Vec::as_slice),
            Some(&[0.0, 1.0][..])
        );
        assert_eq!(
            corefined.cuts.get(&(4, 5)).map(Vec::as_slice),
            Some(&[0.0, 1.0][..])
        );
        let comps = build_1d_components(
            &extracted.links,
            &extracted.eps_alpha,
            &extracted.edge_canon_key,
            &corefined,
            false,
        );
        assert_eq!(comps.len(), 1);
        assert_eq!(comps[0].sub_edges, vec![(0, 1), (2, 3), (4, 5)]);
    }
}
