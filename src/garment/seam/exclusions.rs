//! Compiler-owned OGC local seam contact exclusions, sub-interval `weld_pairs`,
//! and shared 1D co-refinement core.
//!
//! Step 0 provides `EdgeLink` extraction, per-edge knot-span-scaled tolerance
//! `eps_alpha(e)`, fast-path overlap detection, and the Scope (i) 0D `PointKey`
//! union-find accepting an arrangement `junction_vertices` set.
//! Step 1 adds the shared 1D co-refinement core (`co_refine_1d`, `build_1d_components`,
//! `extract_cycle_seam_sets`) consumed by `seam::validate_ownership` (Rules 3–4 and
//! static redundant cycles over `[0, 1]`).
//! Step 2 adds Part (b) 1D shared-stretch exclusions (`uf_all` + `uf_closed`), unified
//! 0D+1D Scope (i) + Scope (ii) `PointKey` union-find, sub-interval `CompiledSeam.weld_pairs`
//! computation, and active closed-cycle warnings in a single canonicalized pass.

use super::{
    BoundaryCurve, BoundaryKey, CompiledSeam, MAX_CUTS_PER_EDGE, StitchGuide, interpolate,
};
use crate::model::Mesh;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

pub(crate) const EPS: f64 = 1e-12;
const MAX_EPS_ALPHA: f64 = 1e-4;
/// Upper cap on per-link edge-local overlap slack, kept strictly below the canonical edge length
/// (`1.0`) so synthetic micro-edges with `delta_k <= 1e-12` never saturate to `>= 1.0` and hide
/// full-edge overlaps.
const MAX_OVERLAP_EPS_ALPHA: f64 = 1.0 - 1e-6;
/// Extra ULP safety margin added when mapping whole-boundary `EPS` (`1e-12`) into edge-local
/// `alpha` space for ownership/fast-path overlap checks, absorbing 1–4 ULP rounding in
/// `locate_edge_on_curve` (`(s - k_i) / delta_k`, `1.0 - w`, and sweep subtraction).
pub(crate) const OVERLAP_ULP_SLACK: f64 = 8.0 * f64::EPSILON;
/// Physical rest-length tolerance (10 µm, matching `EPS_SNAP_M`) applied to exact total
/// cycle round-trip displacements in `co_refine_1d` and `component_has_shifted_self_cycle`,
/// and to the non-sliver width filter in `validate_ownership` and `compute_exclusions_and_welding`.
/// Does not snap or move cuts in `build_initial_cuts` or `build_1d_components`, and does not
/// alter `eps_alpha` in co-refinement or per-link `overlap_eps` in Rules 1–2 / `find_overlapping_edges`.
pub(crate) const CO_REFINE_SNAP_M: f64 = 1e-5;
/// Picometre (`1e-12 m = 1e-7 * CO_REFINE_SNAP_M`) binary64 rounding slack on the `10 µm`
/// cycle-displacement limit so exact decimal `10.0 µm` shifts (e.g. `0.0001` on a `0.10 m`
/// edge whose affine composition rounds up by ~1 ULP) stay deterministically accepted while
/// shifts above `10 µm` (e.g. `10.1 µm`, `11 µm`) remain rejected.
const CO_REFINE_SNAP_LIMIT_M: f64 = CO_REFINE_SNAP_M + 1e-12;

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
    /// Side-A normalized arclength span `[s0, s1]` within `[0, until]`.
    pub s_span: [f64; 2],
    pub e_a: (usize, usize),
    pub alpha_a: [f64; 2],
    /// Per-link side-A overlap tolerance mapped from this link's own `delta_k` and capped
    /// strictly below the canonical edge length (`1.0`), so unrelated links sharing `e_a` never
    /// widen this link's `1e-12` boundary-parameter slack.
    pub overlap_eps_a: f64,
    pub e_b: (usize, usize),
    pub alpha_b: [f64; 2],
    /// Per-link side-B overlap tolerance mapped from this link's own `delta_k` and capped
    /// strictly below the canonical edge length (`1.0`).
    pub overlap_eps_b: f64,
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
    /// Knot-span-scaled numerical tolerance `(1e-12 / min_delta_k).min(1e-4)` for cut
    /// deduplication, 1D co-refinement, `build_1d_components`, and `PointKey` lookup.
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

pub(crate) fn overlap_eps_alpha_for(delta_k: f64) -> f64 {
    if delta_k > 0.0 {
        ((EPS + OVERLAP_ULP_SLACK) / delta_k + OVERLAP_ULP_SLACK).min(MAX_OVERLAP_EPS_ALPHA)
    } else {
        MAX_OVERLAP_EPS_ALPHA
    }
}

fn snap_alpha_for(edge_len_m: f64, eps_alpha: f64) -> f64 {
    if edge_len_m > 0.0 {
        (CO_REFINE_SNAP_LIMIT_M / edge_len_m).max(eps_alpha)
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
                s_span: [s0, s1],
                e_a: loc_a.edge,
                alpha_a: loc_a.alpha,
                overlap_eps_a: overlap_eps_alpha_for(loc_a.delta_k),
                e_b: loc_b.edge,
                alpha_b: loc_b.alpha,
                overlap_eps_b: overlap_eps_alpha_for(loc_b.delta_k),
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

    let mut eps_alpha: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for (edge, dk) in min_delta_k {
        eps_alpha.insert(edge, eps_alpha_for(dk));
    }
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
/// strictly overlap beyond their per-link `overlap_eps` (including intra-seam collinear
/// self-overlaps). Uses a Pareto frontier over `(eps, hi)` so a wider-tolerance link on the same
/// canonical edge never masks an overlap between two tighter-tolerance links.
pub(crate) fn find_overlapping_edges(links: &[EdgeLink]) -> BTreeSet<(usize, usize)> {
    type CanonicalEdge = (usize, usize);
    type EdgeSpanWithEps = (f64, f64, f64);
    let mut by_edge: BTreeMap<CanonicalEdge, Vec<EdgeSpanWithEps>> = BTreeMap::new();
    for link in links {
        let [a0, a1] = link.alpha_a;
        by_edge
            .entry(link.e_a)
            .or_default()
            .push((a0.min(a1), a0.max(a1), link.overlap_eps_a));
        let [b0, b1] = link.alpha_b;
        by_edge
            .entry(link.e_b)
            .or_default()
            .push((b0.min(b1), b0.max(b1), link.overlap_eps_b));
    }
    let mut overlapping = BTreeSet::new();
    for (edge, mut spans) in by_edge {
        if spans.len() < 2 {
            continue;
        }
        spans.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| x.1.total_cmp(&y.1)));
        let mut frontier: Vec<(f64, f64)> = Vec::new();
        for (lo, hi, eps) in spans {
            if hi - lo <= eps {
                continue;
            }
            frontier.retain(|&(_, prev_hi)| prev_hi > lo);
            if frontier
                .iter()
                .any(|&(prev_eps, prev_hi)| lo < prev_hi.min(hi) - prev_eps.max(eps))
            {
                overlapping.insert(edge);
                break;
            }
            let dominated = frontier
                .iter()
                .any(|&(prev_eps, prev_hi)| prev_eps <= eps && prev_hi >= hi);
            if !dominated {
                frontier.retain(|&(prev_eps, prev_hi)| !(prev_eps >= eps && prev_hi <= hi));
                let pos = frontier.partition_point(|&(prev_eps, _)| prev_eps < eps);
                frontier.insert(pos, (eps, hi));
            }
        }
    }
    overlapping
}

/// Returns `true` iff any canonical mesh edge `e` carries two `EdgeLink`s whose intervals
/// strictly overlap beyond their per-link `overlap_eps`.
#[cfg(test)]
pub(crate) fn has_any_edge_overlap(links: &[EdgeLink]) -> bool {
    !find_overlapping_edges(links).is_empty()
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
                if d_alpha_opp <= snap_opp && max_cycle_shift_m <= CO_REFINE_SNAP_LIMIT_M {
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
    /// Cut index `j` into `corefined.cuts[sub_edges[i]]` for each sub-interval.
    pub sub_cut_indices: Vec<usize>,
    /// Number of mutual `EdgeLink`s incident to each sub-interval.
    pub sub_link_counts: Vec<usize>,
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

/// Returns the set of `(edge, cut_idx)` sub-intervals belonging to a contiguous run of
/// qualifying sub-intervals (within one canonical mesh edge or stitched across shared mesh
/// vertices) whose merged physical span is either a full mesh edge or strictly wider than
/// `CO_REFINE_SNAP_M` (10 µm).
///
/// Using contiguous qualifying runs ensures:
/// - Any isolated `<= 10 µm` overlap sliver (even if split into smaller sub-slices across cuts
///   or interior mesh vertices whose total span is `<= 10 µm`) is rejected identically to
///   `component_is_non_sliver` and never leaves the fast path.
/// - Interior `<= 10 µm` slices inside a macroscopic qualifying stretch (e.g. notches,
///   nonmatching mesh vertices, abutting sub-seams, or staggered seam switch points) inherit
///   the macroscopic span of their contiguous qualifying run instead of being misclassified.
pub(crate) fn non_sliver_qualifying_subs(
    comps: &[Component1d],
    qualifies: impl Fn(&Component1d) -> bool,
    cuts: &BTreeMap<(usize, usize), Vec<f64>>,
    eps_alpha: &BTreeMap<(usize, usize), f64>,
    edge_len_m: &BTreeMap<(usize, usize), f64>,
    edge_canon_key: &BTreeMap<(usize, usize), EdgeCanonKey>,
) -> BTreeSet<((usize, usize), usize)> {
    struct Run {
        edge: (usize, usize),
        indices: Vec<usize>,
        len_m: f64,
        full_edge: bool,
        touches_u: bool,
        touches_v: bool,
    }

    let mut by_edge: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for comp in comps {
        if !qualifies(comp) {
            continue;
        }
        for (&edge, &cut_idx) in comp.sub_edges.iter().zip(&comp.sub_cut_indices) {
            by_edge.entry(edge).or_default().push(cut_idx);
        }
    }

    let mut ordered_edges: Vec<(usize, usize)> = by_edge.keys().copied().collect();
    ordered_edges.sort_by(|&a, &b| cmp_edges_canon(a, b, edge_canon_key));

    let mut runs: Vec<Run> = Vec::new();
    let mut uf = DisjointSet::new();
    let mut by_vertex: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for edge in ordered_edges {
        let Some(mut indices) = by_edge.remove(&edge) else {
            continue;
        };
        let Some(edge_cuts) = cuts.get(&edge) else {
            continue;
        };
        indices.sort_unstable();
        indices.dedup();
        let eps = eps_alpha.get(&edge).copied().unwrap_or(EPS);
        let len_m = edge_len_m.get(&edge).copied().unwrap_or(0.0);
        let mut run_start = 0usize;
        while run_start < indices.len() {
            let mut run_end = run_start;
            while run_end + 1 < indices.len() && indices[run_end + 1] == indices[run_end] + 1 {
                run_end += 1;
            }
            let j0 = indices[run_start];
            let j1 = indices[run_end];
            if j1 + 1 < edge_cuts.len() {
                let c0 = edge_cuts[j0];
                let c1 = edge_cuts[j1 + 1];
                let touches_u = c0 <= eps;
                let touches_v = 1.0 - c1 <= eps;
                let full_edge = touches_u && touches_v;
                let run_id = uf.push();
                if touches_u {
                    by_vertex.entry(edge.0).or_default().push(run_id);
                }
                if touches_v {
                    by_vertex.entry(edge.1).or_default().push(run_id);
                }
                runs.push(Run {
                    edge,
                    indices: indices[run_start..=run_end].to_vec(),
                    len_m: (c1 - c0) * len_m,
                    full_edge,
                    touches_u,
                    touches_v,
                });
            }
            run_start = run_end + 1;
        }
    }

    for incident in by_vertex.values() {
        if let Some((&first, rest)) = incident.split_first() {
            for &other in rest {
                uf.union(first, other);
            }
        }
    }

    let mut cluster_len_m = vec![0.0f64; runs.len()];
    let mut cluster_full_edge = vec![false; runs.len()];
    for (run_id, run) in runs.iter().enumerate() {
        let root = uf.find(run_id);
        cluster_len_m[root] += run.len_m;
        cluster_full_edge[root] |= run.full_edge;
        let _ = (run.touches_u, run.touches_v);
    }

    let mut non_sliver = BTreeSet::new();
    for (run_id, run) in runs.iter().enumerate() {
        let root = uf.find(run_id);
        if cluster_full_edge[root] || cluster_len_m[root] > CO_REFINE_SNAP_M {
            for &j in &run.indices {
                non_sliver.insert((run.edge, j));
            }
        }
    }
    non_sliver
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
    let mut all_sub_cut_indices: Vec<usize> = Vec::new();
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
                all_sub_cut_indices.push(j);
                all_sub_spans.push([edge_cuts[j], edge_cuts[j + 1]]);
            }
        }
    }

    let mut sub_link_counts: Vec<usize> = vec![0; all_sub_edges.len()];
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
                sub_link_counts[id_0] += 1;
                sub_link_counts[id_1] += 1;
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
        let mut sub_cut_indices = Vec::with_capacity(nodes.len());
        let mut comp_sub_link_counts = Vec::with_capacity(nodes.len());
        let mut sub_spans = Vec::with_capacity(nodes.len());
        let mut participants = Vec::new();
        for (local_id, &global_id) in nodes.iter().enumerate() {
            local_index.insert(global_id, local_id);
            sub_edges.push(all_sub_edges[global_id]);
            sub_cut_indices.push(all_sub_cut_indices[global_id]);
            comp_sub_link_counts.push(sub_link_counts[global_id]);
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
                sub_cut_indices,
                sub_link_counts: comp_sub_link_counts,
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
            if shift_alpha > snap_e || (len_e > 0.0 && shift_alpha * len_e > CO_REFINE_SNAP_LIMIT_M)
            {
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
            if shift_alpha > snap_w || (len_w > 0.0 && shift_alpha * len_w > CO_REFINE_SNAP_LIMIT_M)
            {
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
                if b0[1] - b0[0] > CO_REFINE_SNAP_LIMIT_M || b1[1] - b1[0] > CO_REFINE_SNAP_LIMIT_M
                {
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
    extract_cycle_seam_sets_with(comp, |idx| seam_ids.get(idx).copied())
}

fn extract_cycle_seam_sets_with<'a>(
    comp: &Component1d,
    lookup: impl Fn(usize) -> Option<&'a str>,
) -> Vec<Vec<String>> {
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
        if let Some(id) = lookup(seam_idx) {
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

fn same_panel_triangle(
    tri_edges: &HashSet<[usize; 2]>,
    candidates: &HashSet<usize>,
    u: usize,
    w: usize,
) -> bool {
    debug_assert!(
        candidates.contains(&u) && candidates.contains(&w),
        "same_panel_triangle requires both vertices ({u}, {w}) to be in candidate_vertices"
    );
    tri_edges.contains(&[u.min(w), u.max(w)])
}

fn emit_pair(
    out: &mut Vec<[usize; 2]>,
    tri_edges: &HashSet<[usize; 2]>,
    candidates: &HashSet<usize>,
    u: usize,
    w: usize,
) {
    if u != w && !same_panel_triangle(tri_edges, candidates, u, w) {
        out.push([u.min(w), u.max(w)]);
    }
}

fn point_key_within(
    edge: (usize, usize),
    alpha: f64,
    cuts: &BTreeMap<(usize, usize), Vec<f64>>,
    eps_alpha: &BTreeMap<(usize, usize), f64>,
    max_dist: f64,
) -> Option<PointKey> {
    let eps = eps_alpha.get(&edge).copied().unwrap_or(EPS);
    let a = snap_alpha_endpoint(alpha, eps);
    if a <= eps {
        return Some(PointKey::Vertex(edge.0));
    }
    if a >= 1.0 - eps {
        return Some(PointKey::Vertex(edge.1));
    }
    let edge_cuts = cuts.get(&edge)?;
    if edge_cuts.is_empty() {
        return None;
    }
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
    if best_dist > max_dist {
        return None;
    }
    let c = edge_cuts[best_idx];
    if c <= eps {
        Some(PointKey::Vertex(edge.0))
    } else if c >= 1.0 - eps {
        Some(PointKey::Vertex(edge.1))
    } else {
        Some(PointKey::EdgeInterior(edge, best_idx))
    }
}

fn point_key(
    edge: (usize, usize),
    alpha: f64,
    cuts: &BTreeMap<(usize, usize), Vec<f64>>,
    eps_alpha: &BTreeMap<(usize, usize), f64>,
) -> PointKey {
    point_key_within(edge, alpha, cuts, eps_alpha, f64::INFINITY).unwrap_or(if alpha <= 0.5 {
        PointKey::Vertex(edge.0)
    } else {
        PointKey::Vertex(edge.1)
    })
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

pub(crate) fn format_cut_overflow_error(seam_ids: &[&str]) -> String {
    let mut ids: Vec<&str> = seam_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    format!(
        "Seam co-refinement exceeded the {MAX_CUTS_PER_EDGE}-cut limit per boundary edge (unbounded refinement on seams: {})",
        ids.join(", ")
    )
}

/// Output of the unified Step 2 exclusion, sub-interval welding, and active closed-cycle pass.
pub(crate) struct ExclusionsAndWelding {
    pub extra_seam_exclusions: Vec<[usize; 2]>,
    /// Aligned 1-to-1 with input `seams`; `None` when no sub-interval has >= 3 closed layers.
    pub weld_pairs: Vec<Option<Vec<StitchGuide>>>,
    /// Deduplicated canonical sorted seam-ID lists for active closed non-sliver redundant cycles.
    pub redundant_cycles: BTreeSet<Vec<String>>,
    /// Present iff runtime 1D co-refinement exceeded `MAX_CUTS_PER_EDGE` on any component;
    /// callers must refuse compilation rather than silently dropping multi-layer protection.
    pub overflow_error: Option<String>,
}

/// Propagates `closed_multilayer_subs` across one-way midpoint inclusion along closed `EdgeLink`s.
///
/// When `co_refine_1d` stops a cut trace on a `<= 10 µm` shifted simple cycle, the stopped edge
/// keeps one coarse sub-interval while partner edges split off a `<= 10 µm` sliver. Because
/// `build_1d_components` requires mutual midpoint inclusion (preventing slivers from bridging
/// distinct macro components), the sliver can land in a 2-edge component even though its midpoint
/// maps via a closed link directly into a `>= 3`-closed-layer sub-interval on the stopped edge.
/// Closing `closed_multilayer_subs` over one-way midpoint inclusion marks every such interior
/// sliver as `>= 3`-layer, order-independently and without changing any acyclic or unshifted stack.
fn expand_closed_multilayer_slivers(
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
    cuts: &BTreeMap<(usize, usize), Vec<f64>>,
    overflow_edges: &BTreeSet<(usize, usize)>,
    closed_multilayer_subs: &mut BTreeSet<((usize, usize), usize)>,
) {
    if closed_multilayer_subs.is_empty() {
        return;
    }
    type SubKey = ((usize, usize), usize);
    let mut reverse_adj: BTreeMap<SubKey, Vec<SubKey>> = BTreeMap::new();
    for link in links {
        if !link.closed
            || overflow_edges.contains(&link.canon_e0)
            || overflow_edges.contains(&link.canon_e1)
        {
            continue;
        }
        for (e_src, a_src, e_dst, a_dst) in [
            (
                link.canon_e0,
                link.canon_alpha0,
                link.canon_e1,
                link.canon_alpha1,
            ),
            (
                link.canon_e1,
                link.canon_alpha1,
                link.canon_e0,
                link.canon_alpha0,
            ),
        ] {
            let (Some(cuts_src), Some(cuts_dst)) = (cuts.get(&e_src), cuts.get(&e_dst)) else {
                continue;
            };
            if cuts_src.len() < 2 || cuts_dst.len() < 2 {
                continue;
            }
            let eps_src = eps_alpha.get(&e_src).copied().unwrap_or(EPS);
            let eps_dst = eps_alpha.get(&e_dst).copied().unwrap_or(EPS);
            let src_lo = a_src[0].min(a_src[1]);
            let src_hi = a_src[0].max(a_src[1]);
            let dst_lo = a_dst[0].min(a_dst[1]);
            let dst_hi = a_dst[0].max(a_dst[1]);
            let span_src = a_src[1] - a_src[0];
            let span_dst = a_dst[1] - a_dst[0];
            if span_src.abs() <= eps_src || span_dst.abs() <= eps_dst {
                continue;
            }
            let j_start = cuts_src.partition_point(|&c| src_lo - c > eps_src);
            let j_end = cuts_src
                .partition_point(|&c| c - src_hi <= eps_src)
                .saturating_sub(1);
            if j_start >= j_end {
                continue;
            }
            for j_src in j_start..j_end {
                let c0 = cuts_src[j_src];
                let c1 = cuts_src[j_src + 1];
                if src_lo - c0 > eps_src || c1 - src_hi > eps_src || c1 - c0 <= eps_src {
                    continue;
                }
                let alpha_m = 0.5 * (c0 + c1);
                let theta = ((alpha_m - a_src[0]) / span_src).clamp(0.0, 1.0);
                let beta_m = a_dst[0] + theta * span_dst;
                let pos_dst = cuts_dst.partition_point(|&c| c <= beta_m);
                let j_dst = pos_dst.saturating_sub(1).min(cuts_dst.len() - 2);
                let d0 = cuts_dst[j_dst];
                let d1 = cuts_dst[j_dst + 1];
                if dst_lo - d0 > eps_dst || d1 - dst_hi > eps_dst || d1 - d0 <= eps_dst {
                    continue;
                }
                reverse_adj
                    .entry((e_dst, j_dst))
                    .or_default()
                    .push((e_src, j_src));
            }
        }
    }
    let mut queue: VecDeque<SubKey> = closed_multilayer_subs.iter().copied().collect();
    while let Some(dst) = queue.pop_front() {
        let Some(srcs) = reverse_adj.get(&dst) else {
            continue;
        };
        for &src in srcs {
            if closed_multilayer_subs.insert(src) {
                queue.push_back(src);
            }
        }
    }
}

fn compute_weld_pairs_for_seams(
    seams: &[ActiveSeamCurve<'_>],
    links: &[EdgeLink],
    eps_alpha: &BTreeMap<(usize, usize), f64>,
    cuts: &BTreeMap<(usize, usize), Vec<f64>>,
    closed_multilayer_subs: &BTreeSet<((usize, usize), usize)>,
    torn_multilayer_seams: &BTreeSet<usize>,
) -> Vec<Option<Vec<StitchGuide>>> {
    if closed_multilayer_subs.is_empty() && torn_multilayer_seams.is_empty() {
        return vec![None; seams.len()];
    }

    let pos_by_seam_idx: BTreeMap<usize, usize> = seams
        .iter()
        .enumerate()
        .map(|(pos, s)| (s.seam_idx, pos))
        .collect();
    let mut raw_a_by_pos: Vec<Vec<[f64; 2]>> = vec![Vec::new(); seams.len()];
    let mut raw_b_by_pos: Vec<Vec<[f64; 2]>> = vec![Vec::new(); seams.len()];

    let project_side =
        |out: &mut Vec<[f64; 2]>, edge: (usize, usize), alpha: [f64; 2], s_span: [f64; 2]| {
            let Some(edge_cuts) = cuts.get(&edge) else {
                return;
            };
            if edge_cuts.len() < 2 {
                return;
            }
            let eps = eps_alpha.get(&edge).copied().unwrap_or(EPS);
            let [a0, a1] = alpha;
            let a_lo = a0.min(a1);
            let a_hi = a0.max(a1);
            let span = a1 - a0;
            if span.abs() <= eps {
                return;
            }
            let [s0, s1] = s_span;
            let j_start = edge_cuts.partition_point(|&c| a_lo - c > eps);
            let j_end = edge_cuts
                .partition_point(|&c| c - a_hi <= eps)
                .saturating_sub(1);
            if j_start >= j_end {
                return;
            }
            for j in j_start..j_end {
                if !closed_multilayer_subs.contains(&(edge, j)) {
                    continue;
                }
                let c0 = edge_cuts[j];
                let c1 = edge_cuts[j + 1];
                if a_lo - c0 > eps || c1 - a_hi > eps {
                    continue;
                }
                let theta0 = ((c0 - a0) / span).clamp(0.0, 1.0);
                let theta1 = ((c1 - a0) / span).clamp(0.0, 1.0);
                let u0 = s0 + theta0 * (s1 - s0);
                let u1 = s0 + theta1 * (s1 - s0);
                let lo = u0.min(u1);
                let hi = u0.max(u1);
                if hi - lo > EPS {
                    out.push([lo, hi]);
                }
            }
        };

    for link in links {
        if !link.closed {
            continue;
        }
        let Some(&seam_pos) = pos_by_seam_idx.get(&link.seam_idx) else {
            continue;
        };
        project_side(
            &mut raw_a_by_pos[seam_pos],
            link.e_a,
            link.alpha_a,
            link.s_span,
        );
        project_side(
            &mut raw_b_by_pos[seam_pos],
            link.e_b,
            link.alpha_b,
            link.s_span,
        );
    }

    let merge_spans = |mut spans: Vec<[f64; 2]>| -> Vec<[f64; 2]> {
        spans.sort_by(|x, y| x[0].total_cmp(&y[0]).then_with(|| x[1].total_cmp(&y[1])));
        let mut merged: Vec<[f64; 2]> = Vec::with_capacity(spans.len());
        for [lo, hi] in spans {
            if let Some(last) = merged.last_mut()
                && lo <= last[1] + EPS
            {
                last[1] = last[1].max(hi);
            } else {
                merged.push([lo, hi]);
            }
        }
        merged
    };

    let mut out = Vec::with_capacity(seams.len());
    for (seam_pos, seam) in seams.iter().enumerate() {
        let raw_a = std::mem::take(&mut raw_a_by_pos[seam_pos]);
        let raw_b = std::mem::take(&mut raw_b_by_pos[seam_pos]);
        if raw_a.is_empty() && raw_b.is_empty() && !torn_multilayer_seams.contains(&seam.seam_idx) {
            out.push(None);
            continue;
        }
        let mut closed_multilayer_spans = merge_spans(raw_a);
        let mut added_from_b = false;
        for [lo, hi] in raw_b {
            let idx = closed_multilayer_spans.partition_point(|span| span[0] <= lo + EPS);
            let covered = idx > 0 && hi <= closed_multilayer_spans[idx - 1][1] + EPS;
            if !covered {
                closed_multilayer_spans.push([lo, hi]);
                added_from_b = true;
            }
        }
        if added_from_b {
            closed_multilayer_spans = merge_spans(closed_multilayer_spans);
        }

        let mut torn_raw: Vec<[f64; 2]> = seam
            .torn
            .iter()
            .copied()
            .filter(|&[lo, hi]| hi - lo > EPS)
            .collect();
        torn_raw.sort_by(|x, y| x[0].total_cmp(&y[0]).then_with(|| x[1].total_cmp(&y[1])));
        let mut torn_spans: Vec<[f64; 2]> = Vec::with_capacity(torn_raw.len());
        for [lo, hi] in torn_raw {
            if let Some(last) = torn_spans.last_mut()
                && lo <= last[1] + EPS
            {
                last[1] = last[1].max(hi);
            } else {
                torn_spans.push([lo, hi]);
            }
        }

        let until = seam.until;
        let is_torn = |s: f64| {
            let idx = torn_spans.partition_point(|span| span[0] < s - EPS);
            idx > 0 && s < torn_spans[idx - 1][1] - EPS
        };
        let is_multilayer = |s: f64| {
            let idx = closed_multilayer_spans.partition_point(|span| span[0] < s - EPS);
            idx > 0 && s < closed_multilayer_spans[idx - 1][1] - EPS
        };
        let is_closed_two_layer = |lo: f64, hi: f64| -> bool {
            if hi - lo <= EPS {
                return false;
            }
            let mid = 0.5 * (lo + hi);
            !is_torn(mid) && !is_multilayer(mid)
        };

        let mut partition = seam.a.breakpoints();
        partition.extend(
            seam.b
                .breakpoints()
                .into_iter()
                .map(|t| interpolate(seam.knots, t, 1)),
        );
        partition.extend(seam.knots.iter().map(|k| k[0]));
        partition.push(until);
        partition.extend(seam.torn.iter().flatten().map(|s| s.clamp(0.0, until)));
        partition.extend(
            closed_multilayer_spans
                .iter()
                .flatten()
                .map(|s| s.clamp(0.0, until)),
        );
        partition.retain(|s| *s <= until + EPS);
        partition.sort_by(f64::total_cmp);
        partition.dedup_by(|x, y| (*x - *y).abs() < EPS);

        let mut joints: Vec<f64> = seam
            .a
            .joints()
            .into_iter()
            .chain(
                seam.b
                    .joints()
                    .into_iter()
                    .map(|t| interpolate(seam.knots, t, 1)),
            )
            .filter(|s| *s <= until + EPS)
            .collect();
        joints.sort_by(f64::total_cmp);
        joints.dedup_by(|x, y| (*x - *y).abs() < EPS);

        let mut filtered: Vec<StitchGuide> = Vec::new();
        for (idx, &s) in partition.iter().enumerate() {
            let left_ok = idx > 0 && is_closed_two_layer(partition[idx - 1], s);
            let right_ok = idx + 1 < partition.len() && is_closed_two_layer(s, partition[idx + 1]);
            let jpos = joints.partition_point(|&js| js < s - EPS);
            let is_joint = joints.get(jpos).is_some_and(|&js| (s - js).abs() <= EPS);
            // At a chain joint (`s in joints`), `left = false` is the right-limit and must check
            // ONLY the interval to its right `(s, s + δ)`; non-joint partition points check either.
            let keep = if is_joint {
                right_ok
            } else {
                left_ok || right_ok
            };
            if keep {
                filtered.push([seam.a.point(s), seam.b.point(interpolate(seam.knots, s, 0))]);
            }
        }
        // Chain-joint left-limits (`left = true`): check ONLY the interval to the left `(s - δ, s)`.
        for &s in &joints {
            let prev_idx = partition.partition_point(|&p| p < s - EPS);
            let left_ok = prev_idx > 0 && is_closed_two_layer(partition[prev_idx - 1], s);
            if left_ok {
                filtered.push([
                    seam.a.point_limit(s, true),
                    seam.b.point_limit(interpolate(seam.knots, s, 0), true),
                ]);
            }
        }
        out.push(Some(filtered));
    }
    out
}

/// Computes local OGC multi-layer/junction exclusions, per-seam sub-interval `weld_pairs`,
/// and deduplicated active closed-cycle warnings in a single canonicalized pass.
pub(crate) fn compute_exclusions_and_welding(
    seams: &[ActiveSeamCurve<'_>],
    mesh: &Mesh,
    junction_vertices: &BTreeSet<usize>,
    compiled_seams: &[CompiledSeam],
) -> ExclusionsAndWelding {
    if seams.is_empty() {
        return ExclusionsAndWelding {
            extra_seam_exclusions: Vec::new(),
            weld_pairs: Vec::new(),
            redundant_cycles: BTreeSet::new(),
            overflow_error: None,
        };
    }
    let extracted = extract_edge_links(seams);
    let links = &extracted.links;
    let eps_alpha = &extracted.eps_alpha;
    let snap_alpha = &extracted.snap_alpha;
    let edge_len_m = &extracted.edge_len_m;
    let edge_canon_key = &extracted.edge_canon_key;
    let overlapping_edges = find_overlapping_edges(links);
    if junction_vertices.is_empty() && overlapping_edges.is_empty() {
        return ExclusionsAndWelding {
            extra_seam_exclusions: Vec::new(),
            weld_pairs: vec![None; seams.len()],
            redundant_cycles: BTreeSet::new(),
            overflow_error: None,
        };
    }

    let corefined = if overlapping_edges.is_empty() {
        CorefinedCuts {
            cuts: build_initial_cuts(links, eps_alpha),
            overflow_edges: BTreeSet::new(),
            overflow_participants: Vec::new(),
        }
    } else {
        co_refine_1d(
            links,
            eps_alpha,
            snap_alpha,
            edge_len_m,
            edge_canon_key,
            &overlapping_edges,
            MAX_CUTS_PER_EDGE,
        )
    };
    if !corefined.overflow_edges.is_empty() {
        let id_by_seam_idx: BTreeMap<usize, &str> =
            seams.iter().map(|s| (s.seam_idx, s.seam_id)).collect();
        let offending: Vec<&str> = corefined
            .overflow_participants
            .iter()
            .filter_map(|&(idx, _, _)| id_by_seam_idx.get(&idx).copied())
            .collect();
        return ExclusionsAndWelding {
            extra_seam_exclusions: Vec::new(),
            weld_pairs: vec![None; seams.len()],
            redundant_cycles: BTreeSet::new(),
            overflow_error: Some(format_cut_overflow_error(&offending)),
        };
    }

    let mut scope_ii_points: BTreeSet<PointKey> = BTreeSet::new();
    let mut raw_1d_pairs: Vec<[usize; 2]> = Vec::new();
    let mut candidate_vertices: HashSet<usize> = HashSet::new();
    let mut closed_multilayer_subs: BTreeSet<((usize, usize), usize)> = BTreeSet::new();
    let mut torn_multilayer_seams: BTreeSet<usize> = BTreeSet::new();
    let mut redundant_cycles: BTreeSet<Vec<String>> = BTreeSet::new();

    if !overlapping_edges.is_empty() {
        let torn_seam_idxs: BTreeSet<usize> = seams
            .iter()
            .filter(|s| !s.torn.is_empty())
            .map(|s| s.seam_idx)
            .collect();
        let comps_all = build_1d_components(links, eps_alpha, edge_canon_key, &corefined, false);
        let is_qualifying_1d = |comp: &Component1d| {
            comp.sub_edges.len() >= 3 || comp.sub_link_counts.iter().any(|&c| c >= 2)
        };
        let non_sliver_all = non_sliver_qualifying_subs(
            &comps_all,
            is_qualifying_1d,
            &corefined.cuts,
            eps_alpha,
            edge_len_m,
            edge_canon_key,
        );
        for comp in &comps_all {
            let comp_non_sliver = comp
                .sub_edges
                .iter()
                .zip(&comp.sub_cut_indices)
                .any(|(&e, &j)| non_sliver_all.contains(&(e, j)));
            if !is_qualifying_1d(comp) || !comp_non_sliver {
                continue;
            }
            for &(s_idx, _, _) in &comp.participants {
                if torn_seam_idxs.contains(&s_idx) {
                    torn_multilayer_seams.insert(s_idx);
                }
            }
            for (&edge, &[c0, c1]) in comp.sub_edges.iter().zip(&comp.sub_spans) {
                scope_ii_points.insert(point_key(edge, c0, &corefined.cuts, eps_alpha));
                scope_ii_points.insert(point_key(edge, c1, &corefined.cuts, eps_alpha));
            }
            for i in 0..comp.sub_edges.len() {
                let (u0, u1) = comp.sub_edges[i];
                candidate_vertices.insert(u0);
                candidate_vertices.insert(u1);
                for j in (i + 1)..comp.sub_edges.len() {
                    let (w0, w1) = comp.sub_edges[j];
                    candidate_vertices.insert(w0);
                    candidate_vertices.insert(w1);
                    for a in [u0, u1] {
                        for b in [w0, w1] {
                            if a != b {
                                raw_1d_pairs.push([a.min(b), a.max(b)]);
                            }
                        }
                    }
                }
            }
        }

        let id_by_seam_idx: BTreeMap<usize, &str> =
            seams.iter().map(|s| (s.seam_idx, s.seam_id)).collect();
        let comps_closed = build_1d_components(links, eps_alpha, edge_canon_key, &corefined, true);
        let is_closed_multilayer = |comp: &Component1d| {
            let distinct: BTreeSet<(usize, usize)> = comp.sub_edges.iter().copied().collect();
            distinct.len() >= 3
        };
        let non_sliver_closed = non_sliver_qualifying_subs(
            &comps_closed,
            is_closed_multilayer,
            &corefined.cuts,
            eps_alpha,
            edge_len_m,
            edge_canon_key,
        );
        for comp in &comps_closed {
            if is_closed_multilayer(comp) {
                let comp_non_sliver = comp
                    .sub_edges
                    .iter()
                    .zip(&comp.sub_cut_indices)
                    .any(|(&e, &j)| non_sliver_closed.contains(&(e, j)));
                if comp_non_sliver {
                    for (&edge, &cut_idx) in comp.sub_edges.iter().zip(&comp.sub_cut_indices) {
                        closed_multilayer_subs.insert((edge, cut_idx));
                    }
                }
                if component_is_non_sliver(comp, eps_alpha, edge_len_m) {
                    for cycle in
                        extract_cycle_seam_sets_with(comp, |idx| id_by_seam_idx.get(&idx).copied())
                    {
                        redundant_cycles.insert(cycle);
                    }
                }
            }
        }
        expand_closed_multilayer_slivers(
            links,
            eps_alpha,
            &corefined.cuts,
            &corefined.overflow_edges,
            &mut closed_multilayer_subs,
        );
    }

    if junction_vertices.is_empty()
        && scope_ii_points.is_empty()
        && raw_1d_pairs.is_empty()
        && closed_multilayer_subs.is_empty()
    {
        return ExclusionsAndWelding {
            extra_seam_exclusions: Vec::new(),
            weld_pairs: vec![None; seams.len()],
            redundant_cycles,
            overflow_error: None,
        };
    }

    // Unified 0D `PointKey` union-find (Scope (i) arrangement junctions + Scope (ii) 1D cut nodes).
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

    for link in links {
        if corefined.overflow_edges.contains(&link.canon_e0)
            || corefined.overflow_edges.contains(&link.canon_e1)
        {
            continue;
        }
        for src_is_canon1 in [false, true] {
            let (e_src, a_src, e_dst, a_dst) = if src_is_canon1 {
                (
                    link.canon_e1,
                    link.canon_alpha1,
                    link.canon_e0,
                    link.canon_alpha0,
                )
            } else {
                (
                    link.canon_e0,
                    link.canon_alpha0,
                    link.canon_e1,
                    link.canon_alpha1,
                )
            };
            let tol_src = eps_alpha.get(&e_src).copied().unwrap_or(EPS);
            let snap_dst = snap_alpha.get(&e_dst).copied().unwrap_or(EPS);
            let src_lo = a_src[0].min(a_src[1]) - tol_src;
            let src_hi = a_src[0].max(a_src[1]) + tol_src;
            let span_src = a_src[1] - a_src[0];
            let Some(edge_cuts_src) = corefined.cuts.get(&e_src) else {
                continue;
            };
            let src_is_side_b = src_is_canon1 ^ link.canon_swapped;
            for &c_src in edge_cuts_src {
                if c_src < src_lo || c_src > src_hi {
                    continue;
                }
                let beta = if (c_src - a_src[0]).abs() <= tol_src {
                    a_dst[0]
                } else if (c_src - a_src[1]).abs() <= tol_src {
                    a_dst[1]
                } else if span_src.abs() > 0.0 {
                    let theta = ((c_src - a_src[0]) / span_src).clamp(0.0, 1.0);
                    a_dst[0] + theta * (a_dst[1] - a_dst[0])
                } else {
                    a_dst[0]
                };

                let p_src = point_key(e_src, c_src, &corefined.cuts, eps_alpha);
                let Some(p_dst) =
                    point_key_within(e_dst, beta, &corefined.cuts, eps_alpha, snap_dst)
                else {
                    continue;
                };

                let upper_alpha = if src_is_side_b {
                    link.alpha_b[1]
                } else {
                    link.alpha_a[1]
                };
                let at_upper_joint = link.upper_is_joint && (c_src - upper_alpha).abs() <= tol_src;
                let branch_a: BranchKey = (link.seam_idx, false, link.leaf_a, at_upper_joint);
                let branch_b: BranchKey = (link.seam_idx, true, link.leaf_b, at_upper_joint);
                let (p_a, p_b) = if src_is_side_b {
                    (p_dst, p_src)
                } else {
                    (p_src, p_dst)
                };

                let id_a = intern_point(p_a, &mut key_to_id, &mut keys, &mut branches, &mut uf);
                let id_b = intern_point(p_b, &mut key_to_id, &mut keys, &mut branches, &mut uf);
                branches[id_a].push((branch_a, link.on_internal_line_a));
                branches[id_b].push((branch_b, link.on_internal_line_b));
                uf.union(id_a, id_b);
            }
        }
    }

    let mut components: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for id in 0..keys.len() {
        let root = uf.find(id);
        components.entry(root).or_default().push(id);
    }

    let mut qualifying_groups: Vec<Vec<usize>> = Vec::new();
    for nodes in components.values() {
        let has_junction_vertex = nodes
            .iter()
            .any(|&id| matches!(keys[id], PointKey::Vertex(v) if junction_vertices.contains(&v)));
        let has_internal_line = nodes
            .iter()
            .any(|&id| branches[id].iter().any(|&(_, on_il)| on_il));
        let qualifies_scope_i = has_junction_vertex && has_internal_line;
        let qualifies_scope_ii = nodes.iter().any(|&id| scope_ii_points.contains(&keys[id]));
        if !(qualifies_scope_i || qualifies_scope_ii) {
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

    let mut extra: Vec<[usize; 2]> = Vec::new();
    if !raw_1d_pairs.is_empty() || !qualifying_groups.is_empty() {
        let tri_edges = build_tri_neighbors(mesh, &candidate_vertices);
        for [u, w] in raw_1d_pairs {
            emit_pair(&mut extra, &tri_edges, &candidate_vertices, u, w);
        }
        for verts in &qualifying_groups {
            for (i, &u) in verts.iter().enumerate() {
                for &w in &verts[i + 1..] {
                    emit_pair(&mut extra, &tri_edges, &candidate_vertices, u, w);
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
    }

    let weld_pairs = compute_weld_pairs_for_seams(
        seams,
        links,
        eps_alpha,
        &corefined.cuts,
        &closed_multilayer_subs,
        &torn_multilayer_seams,
    );

    ExclusionsAndWelding {
        extra_seam_exclusions: extra,
        weld_pairs,
        redundant_cycles,
        overflow_error: None,
    }
}

/// Computes additional local OGC seam vertex-pair exclusions beyond direct
/// `CompiledSeam::contact_exclusions()` (Scope (i) arrangement junctions + Part (b) 1D
/// multi-layer stretches and Scope (ii) cut nodes).
#[cfg(test)]
pub(crate) fn compute_extra_exclusions(
    seams: &[ActiveSeamCurve<'_>],
    mesh: &Mesh,
    junction_vertices: &BTreeSet<usize>,
    compiled_seams: &[CompiledSeam],
) -> Vec<[usize; 2]> {
    compute_exclusions_and_welding(seams, mesh, junction_vertices, compiled_seams)
        .extra_seam_exclusions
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
            !has_any_edge_overlap(&extracted.links),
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
        assert!(same_panel_triangle(&tri_edges, &candidates, 10, 20));
        assert!(same_panel_triangle(&tri_edges, &candidates, 20, 10));
        assert!(!same_panel_triangle(&tri_edges, &candidates, 10, 40_000));
        assert!(!same_panel_triangle(&tri_edges, &candidates, 20, 40_000));
        // Non-candidate edges (including [10, 30] and [100, 101]) are not stored.
        assert!(!tri_edges.contains(&[10, 30]));
        assert!(!tri_edges.contains(&[100, 101]));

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
        let overlapping = find_overlapping_edges(&extracted.links);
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

    #[test]
    fn scope_i_single_internal_line_branch_at_junction_emits_nothing() {
        // Hostile Construction 16c: one single-leaf 2-layer seam on an internal line touching
        // v_j in junction_vertices has only 1 distinct BranchKey on the internal-line side,
        // and same-triangle neighbors on Q are filtered -> zero extra exclusions.
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0), // 0: P.L1 start
                DVec2::new(0.1, 0.0), // 1: P.L1 junction vertex v_j
                DVec2::new(0.2, 0.0), // 2: P.L1 end
                DVec2::new(0.1, 0.1), // 3: P interior
                DVec2::new(0.0, 0.0), // 4: Q start
                DVec2::new(0.1, 0.0), // 5: Q mid
                DVec2::new(0.2, 0.0), // 6: Q end
                DVec2::new(0.1, 0.1), // 7: Q interior
            ],
            vec![[0, 1, 3], [1, 2, 3], [4, 5, 7], [5, 6, 7]],
        );
        let p_l1 = BoundaryCurve::new(&mesh, vec![0, 1, 2], [0.0, 1.0], false).unwrap();
        let q = BoundaryCurve::new(&mesh, vec![4, 5, 6], [0.0, 1.0], false).unwrap();
        let c0 = CompiledSeam::compile_until_ref(&dummy_spec("s0"), &p_l1, &q, 1.0, &[]).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let kp = [("P".to_string(), "edge:L1".to_string())];
        let kq = [("Q".to_string(), "edge:e".to_string())];
        let active = [ActiveSeamCurve {
            seam_idx: 0,
            seam_id: "s0",
            a: &p_l1,
            b: &q,
            a_keys: &kp,
            b_keys: &kq,
            a_is_internal_line: &[true],
            b_is_internal_line: &[false],
            knots: &knots,
            until: 1.0,
            torn: &[],
        }];
        let junctions = BTreeSet::from([1usize]);
        let extra = compute_extra_exclusions(&active, &mesh, &junctions, &[c0]);
        assert!(
            extra.is_empty(),
            "single internal-line branch at junction must emit nothing: {extra:?}"
        );
    }

    #[test]
    fn collinear_internal_lines_part_b_exclusions_and_weld_pairs() {
        // Spec §5.5 #9 / Hostile Construction 17a: two distinct collinear internal lines
        // P.L1 and P.L2 sharing compiled mesh vertices [0, 1, 2] on panel P sewn to distinct
        // partners Q.edge [4, 5, 6] and R.edge [8, 9, 10] emit transitive (Q, R) exclusions,
        // zero same-triangle pairs on P, and mark both seams closed_multilayer (`Some(vec![])`).
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0), // 0: P start
                DVec2::new(0.2, 0.0), // 1: P mid
                DVec2::new(0.4, 0.0), // 2: P end
                DVec2::new(0.2, 0.1), // 3: P interior
                DVec2::new(0.0, 0.0), // 4: Q start
                DVec2::new(0.2, 0.0), // 5: Q mid
                DVec2::new(0.4, 0.0), // 6: Q end
                DVec2::new(0.2, 0.1), // 7: Q interior
                DVec2::new(0.0, 0.0), // 8: R start
                DVec2::new(0.2, 0.0), // 9: R mid
                DVec2::new(0.4, 0.0), // 10: R end
                DVec2::new(0.2, 0.1), // 11: R interior
            ],
            vec![
                [0, 1, 3],
                [1, 2, 3],
                [4, 5, 7],
                [5, 6, 7],
                [8, 9, 11],
                [9, 10, 11],
            ],
        );
        let p_l1 = BoundaryCurve::new(&mesh, vec![0, 1, 2], [0.0, 1.0], false).unwrap();
        let p_l2 = BoundaryCurve::new(&mesh, vec![0, 1, 2], [0.0, 1.0], false).unwrap();
        let q = BoundaryCurve::new(&mesh, vec![4, 5, 6], [0.0, 1.0], false).unwrap();
        let r = BoundaryCurve::new(&mesh, vec![8, 9, 10], [0.0, 1.0], false).unwrap();

        let c0 = CompiledSeam::compile_until_ref(&dummy_spec("s0"), &p_l1, &q, 1.0, &[]).unwrap();
        let c1 = CompiledSeam::compile_until_ref(&dummy_spec("s1"), &p_l2, &r, 1.0, &[]).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let k_p1 = [("P".to_string(), "edge:L1".to_string())];
        let k_p2 = [("P".to_string(), "edge:L2".to_string())];
        let k_q = [("Q".to_string(), "edge:e".to_string())];
        let k_r = [("R".to_string(), "edge:e".to_string())];
        let active = [
            ActiveSeamCurve {
                seam_idx: 0,
                seam_id: "s0",
                a: &p_l1,
                b: &q,
                a_keys: &k_p1,
                b_keys: &k_q,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "s1",
                a: &p_l2,
                b: &r,
                a_keys: &k_p2,
                b_keys: &k_r,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];

        let computed = compute_exclusions_and_welding(&active, &mesh, &BTreeSet::new(), &[c0, c1]);
        assert!(computed.redundant_cycles.is_empty());
        // Transitive (Q, R) exclusions must cover matching sub-edges [4,5]<->[8,9] and [5,6]<->[9,10].
        for expected in [[4, 8], [4, 9], [5, 8], [5, 9], [5, 10], [6, 9], [6, 10]] {
            assert!(
                computed.extra_seam_exclusions.contains(&expected),
                "missing transitive (Q, R) pair {expected:?} in {:?}",
                computed.extra_seam_exclusions
            );
        }
        // Far pair [4, 10] and [6, 8] must NOT be excluded, and zero same-triangle pairs on P/Q/R.
        assert!(!computed.extra_seam_exclusions.contains(&[4, 10]));
        assert!(!computed.extra_seam_exclusions.contains(&[6, 8]));
        for tri_edge in [[0, 1], [1, 2], [4, 5], [5, 6], [8, 9], [9, 10]] {
            assert!(
                !computed.extra_seam_exclusions.contains(&tri_edge),
                "same-triangle edge {tri_edge:?} leaked into extra_seam_exclusions"
            );
        }
        // Both seams have 3 closed layers everywhere -> weld_pairs == Some(vec![]).
        assert_eq!(computed.weld_pairs.len(), 2);
        assert_eq!(computed.weld_pairs[0].as_deref(), Some(&[][..]));
        assert_eq!(computed.weld_pairs[1].as_deref(), Some(&[][..]));
    }

    #[test]
    fn scope_i_crossing_internal_lines_and_1d_overlap_unified_uf() {
        // Hostile Constructions 16a & 16b: two crossing internal lines on panel P share a
        // junction vertex v_j = 1 (`junction_vertices = {1}`), sewn to distinct partners Q and R;
        // plus a 3rd layer S sewn onto branch L1 (`[0, 1, 2]`), proving unified Scope (i) +
        // Scope (ii) PointKey union-find links Q, R, and S at the junction without leaking far
        // endpoints or same-triangle pairs.
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.1), // 0: P.L1 start
                DVec2::new(0.1, 0.1), // 1: P junction v_j (shared by L1 and L2)
                DVec2::new(0.2, 0.1), // 2: P.L1 end
                DVec2::new(0.1, 0.0), // 3: P.L2 start
                DVec2::new(0.1, 0.2), // 4: P.L2 end
                DVec2::new(0.0, 0.0), // 5: Q start
                DVec2::new(0.1, 0.0), // 6: Q mid (maps to v_j)
                DVec2::new(0.2, 0.0), // 7: Q end
                DVec2::new(0.1, 0.1), // 8: Q interior
                DVec2::new(0.0, 0.0), // 9: R start
                DVec2::new(0.1, 0.0), // 10: R mid (maps to v_j)
                DVec2::new(0.2, 0.0), // 11: R end
                DVec2::new(0.1, 0.1), // 12: R interior
                DVec2::new(0.0, 0.0), // 13: S start
                DVec2::new(0.1, 0.0), // 14: S mid (maps to v_j)
                DVec2::new(0.2, 0.0), // 15: S end
                DVec2::new(0.1, 0.1), // 16: S interior
            ],
            vec![
                [0, 1, 3],
                [1, 2, 3],
                [0, 4, 1],
                [1, 4, 2],
                [5, 6, 8],
                [6, 7, 8],
                [9, 10, 12],
                [10, 11, 12],
                [13, 14, 16],
                [14, 15, 16],
            ],
        );
        let p_l1 = BoundaryCurve::new(&mesh, vec![0, 1, 2], [0.0, 1.0], false).unwrap();
        let p_l2 = BoundaryCurve::new(&mesh, vec![3, 1, 4], [0.0, 1.0], false).unwrap();
        let q = BoundaryCurve::new(&mesh, vec![5, 6, 7], [0.0, 1.0], false).unwrap();
        let r = BoundaryCurve::new(&mesh, vec![9, 10, 11], [0.0, 1.0], false).unwrap();
        let s_curve = BoundaryCurve::new(&mesh, vec![13, 14, 15], [0.0, 1.0], false).unwrap();

        let c0 = CompiledSeam::compile_until_ref(&dummy_spec("s0"), &p_l1, &q, 1.0, &[]).unwrap();
        let c1 = CompiledSeam::compile_until_ref(&dummy_spec("s1"), &p_l2, &r, 1.0, &[]).unwrap();
        let c2 =
            CompiledSeam::compile_until_ref(&dummy_spec("s2"), &p_l1, &s_curve, 1.0, &[]).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let k_p1 = [("P".to_string(), "edge:L1".to_string())];
        let k_p2 = [("P".to_string(), "edge:L2".to_string())];
        let k_q = [("Q".to_string(), "edge:e".to_string())];
        let k_r = [("R".to_string(), "edge:e".to_string())];
        let k_s = [("S".to_string(), "edge:e".to_string())];
        let active = [
            ActiveSeamCurve {
                seam_idx: 0,
                seam_id: "s0",
                a: &p_l1,
                b: &q,
                a_keys: &k_p1,
                b_keys: &k_q,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "s1",
                a: &p_l2,
                b: &r,
                a_keys: &k_p2,
                b_keys: &k_r,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 2,
                seam_id: "s2",
                a: &p_l1,
                b: &s_curve,
                a_keys: &k_p1,
                b_keys: &k_s,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];

        let junctions = BTreeSet::from([1usize]);
        let computed = compute_exclusions_and_welding(&active, &mesh, &junctions, &[c0, c1, c2]);
        // At junction v_j=1: Q(6), R(10), S(14) must all be mutually excluded.
        assert!(computed.extra_seam_exclusions.contains(&[6, 10]));
        assert!(computed.extra_seam_exclusions.contains(&[6, 14]));
        assert!(computed.extra_seam_exclusions.contains(&[10, 14]));
        // Far endpoints on R (9, 11) must NOT pair with far endpoints on Q (5, 7) or S (13, 15).
        assert!(!computed.extra_seam_exclusions.contains(&[5, 9]));
        assert!(!computed.extra_seam_exclusions.contains(&[7, 11]));
        assert!(!computed.extra_seam_exclusions.contains(&[9, 13]));
        assert!(!computed.extra_seam_exclusions.contains(&[11, 15]));
        // 16a check: with ONLY s0 and s1 (no 1D overlap), Q(6) and R(10) are still excluded via Scope (i),
        // and weld_pairs stays None for both 2-layer seams.
        let c0_only =
            CompiledSeam::compile_until_ref(&dummy_spec("s0"), &p_l1, &q, 1.0, &[]).unwrap();
        let c1_only =
            CompiledSeam::compile_until_ref(&dummy_spec("s1"), &p_l2, &r, 1.0, &[]).unwrap();
        let computed_16a =
            compute_exclusions_and_welding(&active[..2], &mesh, &junctions, &[c0_only, c1_only]);
        assert!(computed_16a.extra_seam_exclusions.contains(&[6, 10]));
        assert!(!computed_16a.extra_seam_exclusions.contains(&[5, 9]));
        assert_eq!(computed_16a.weld_pairs, vec![None, None]);
    }

    #[test]
    fn micro_edge_below_1e8_next_to_macro_edge_keeps_1e12_touch_on_fast_path() {
        // Host boundary of length 1.0 m with a 5e-9 micro-edge (1, 2) (delta_k = 5e-9 < 1e-8,
        // where EPS / delta_k = 2e-4 > MAX_EPS_ALPHA = 1e-4) adjacent to 0.5 m macro-edges
        // (0, 1) and (2, 3). Tested in both vertex orderings (v0 < v1 and v0 > v1).
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),        // 0
                DVec2::new(0.5, 0.0),        // 1
                DVec2::new(0.5 + 5e-9, 0.0), // 2
                DVec2::new(1.0, 0.0),        // 3
                DVec2::new(0.5, 0.2),        // 4 (H interior)
                DVec2::new(0.0, 0.3),        // 5 (P1 start)
                DVec2::new(0.5, 0.3),        // 6 (P1 end)
                DVec2::new(0.25, 0.5),       // 7 (P1 interior)
                DVec2::new(0.5, 0.6),        // 8 (P2 start)
                DVec2::new(1.0, 0.6),        // 9 (P2 end)
                DVec2::new(0.75, 0.8),       // 10 (P2 interior)
            ],
            vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [5, 6, 7], [8, 9, 10]],
        );
        let p1 = BoundaryCurve::new(&mesh, vec![5, 6], [0.0, 1.0], false).unwrap();
        let p2 = BoundaryCurve::new(&mesh, vec![8, 9], [0.0, 1.0], false).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let k_h = [("H".to_string(), "edge:e".to_string())];
        let k_p1 = [("P1".to_string(), "edge:e".to_string())];
        let k_p2 = [("P2".to_string(), "edge:e".to_string())];

        for (dir_label, verts, micro_mid, micro_lo, micro_hi) in [
            ("asc", vec![0, 1, 2, 3], 0.5 + 2.5e-9, 0.5, 0.5 + 5e-9),
            ("desc", vec![3, 2, 1, 0], 0.5 - 2.5e-9, 0.5 - 5e-9, 0.5),
        ] {
            let touch_cases = [
                ("inside_micro", micro_mid, micro_mid - 1.0e-12),
                ("macro_micro_lo_right", micro_lo + 1.0e-12, micro_lo),
                ("macro_micro_lo_left", micro_lo, micro_lo - 1.0e-12),
                ("macro_micro_hi_left", micro_hi, micro_hi - 1.0e-12),
            ];
            for (case_label, hi1, lo2) in touch_cases {
                assert!(
                    lo2 >= hi1 - 1e-12,
                    "{dir_label}/{case_label} must satisfy 71da698 touching comparator"
                );
                let h1 = BoundaryCurve::new(&mesh, verts.clone(), [0.0, hi1], false).unwrap();
                let h2 = BoundaryCurve::new(&mesh, verts.clone(), [lo2, 1.0], false).unwrap();
                let c1 =
                    CompiledSeam::compile_until_ref(&dummy_spec("s1"), &h1, &p1, 1.0, &[]).unwrap();
                let c2 =
                    CompiledSeam::compile_until_ref(&dummy_spec("s2"), &h2, &p2, 1.0, &[]).unwrap();
                let active = [
                    ActiveSeamCurve {
                        seam_idx: 0,
                        seam_id: "s1",
                        a: &h1,
                        b: &p1,
                        a_keys: &k_h,
                        b_keys: &k_p1,
                        a_is_internal_line: &[false],
                        b_is_internal_line: &[false],
                        knots: &knots,
                        until: 1.0,
                        torn: &[],
                    },
                    ActiveSeamCurve {
                        seam_idx: 1,
                        seam_id: "s2",
                        a: &h2,
                        b: &p2,
                        a_keys: &k_h,
                        b_keys: &k_p2,
                        a_is_internal_line: &[false],
                        b_is_internal_line: &[false],
                        knots: &knots,
                        until: 1.0,
                        torn: &[],
                    },
                ];
                let extracted = extract_edge_links(&active);
                assert!(
                    !has_any_edge_overlap(&extracted.links),
                    "{dir_label}/{case_label}: 1e-12 touch on delta_k=5e-9 micro-edge must not overlap"
                );
                let computed =
                    compute_exclusions_and_welding(&active, &mesh, &BTreeSet::new(), &[c1, c2]);
                assert!(
                    computed.extra_seam_exclusions.is_empty(),
                    "{dir_label}/{case_label}: expected zero extra exclusions"
                );
                assert_eq!(computed.weld_pairs, vec![None, None]);
                assert!(computed.redundant_cycles.is_empty());
            }

            // Negative control: genuine 1e-10 overlap inside the 5e-9 micro-edge MUST be detected.
            let h1 = BoundaryCurve::new(&mesh, verts.clone(), [0.0, micro_mid], false).unwrap();
            let h2 = BoundaryCurve::new(&mesh, verts.clone(), [micro_mid - 1.0e-10, 1.0], false)
                .unwrap();
            let active = [
                ActiveSeamCurve {
                    seam_idx: 0,
                    seam_id: "s1",
                    a: &h1,
                    b: &p1,
                    a_keys: &k_h,
                    b_keys: &k_p1,
                    a_is_internal_line: &[false],
                    b_is_internal_line: &[false],
                    knots: &knots,
                    until: 1.0,
                    torn: &[],
                },
                ActiveSeamCurve {
                    seam_idx: 1,
                    seam_id: "s2",
                    a: &h2,
                    b: &p2,
                    a_keys: &k_h,
                    b_keys: &k_p2,
                    a_is_internal_line: &[false],
                    b_is_internal_line: &[false],
                    knots: &knots,
                    until: 1.0,
                    torn: &[],
                },
            ];
            let extracted = extract_edge_links(&active);
            let ov = find_overlapping_edges(&extracted.links);
            assert!(
                ov.contains(&(1, 2)),
                "{dir_label}: genuine 1e-10 overlap on 5e-9 micro-edge must be detected, got {ov:?}"
            );
        }
    }

    #[test]
    fn sub_10um_sliver_overlap_stays_on_fast_path_for_part_b_and_weld_pairs() {
        // Two 2-layer seams on a 0.40 m edge overlapping by 2 um (<= 10 um sliver) must never
        // emit Part (b) exclusions or flip weld_pairs from None to Some.
        let mesh = make_mesh(
            vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.4, 0.0),
                DVec2::new(0.2, 0.2),
                DVec2::new(0.0, 0.3),
                DVec2::new(0.2, 0.3),
                DVec2::new(0.1, 0.5),
                DVec2::new(0.2, 0.6),
                DVec2::new(0.4, 0.6),
                DVec2::new(0.3, 0.8),
            ],
            vec![[0, 1, 2], [3, 4, 5], [6, 7, 8]],
        );
        let sliver = 2e-6 / 0.4; // 2 um in boundary parameter
        let h1 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 0.5], false).unwrap();
        let h2 = BoundaryCurve::new(&mesh, vec![0, 1], [0.5 - sliver, 1.0], false).unwrap();
        let p1 = BoundaryCurve::new(&mesh, vec![3, 4], [0.0, 1.0], false).unwrap();
        let p2 = BoundaryCurve::new(&mesh, vec![6, 7], [0.0, 1.0], false).unwrap();
        let c1 = CompiledSeam::compile_until_ref(&dummy_spec("s1"), &h1, &p1, 1.0, &[]).unwrap();
        let c2 = CompiledSeam::compile_until_ref(&dummy_spec("s2"), &h2, &p2, 1.0, &[]).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let k_h = [("H".to_string(), "edge:e".to_string())];
        let k_p1 = [("P1".to_string(), "edge:e".to_string())];
        let k_p2 = [("P2".to_string(), "edge:e".to_string())];
        let active = [
            ActiveSeamCurve {
                seam_idx: 0,
                seam_id: "s1",
                a: &h1,
                b: &p1,
                a_keys: &k_h,
                b_keys: &k_p1,
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "s2",
                a: &h2,
                b: &p2,
                a_keys: &k_h,
                b_keys: &k_p2,
                a_is_internal_line: &[false],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];
        let computed = compute_exclusions_and_welding(&active, &mesh, &BTreeSet::new(), &[c1, c2]);
        assert!(
            computed.extra_seam_exclusions.is_empty(),
            "2 um sliver must emit zero extra exclusions, got {:?}",
            computed.extra_seam_exclusions
        );
        assert_eq!(computed.weld_pairs, vec![None, None]);
        assert!(computed.redundant_cycles.is_empty());
    }
}
