//! Deterministic material-space planar straight-line graph (PSLG) arrangement.
//!
//! Converts a flattened outer contour, optional clockwise holes, and optional open/closed
//! internal lines (all in 2D material metres) into a strictly planar graph ready for
//! constrained Delaunay triangulation.
//!
//! Invariants enforced here:
//! - Zero `HashMap` / `HashSet` iteration anywhere; every spatial bucket and candidate order
//!   is deterministic across runs.
//! - Feature-kind priority: `Outer` (3) > `Hole` (2) > `Line` (1).
//! - `Outer` and `Hole` contour vertices never move and never merge with each other.
//! - Only authored non-contour `Line` anchors may snap in Steps 1–2, and only for unconnected
//!   near-misses with at most one canonical target per vertex.
//! - Interior curve samples (`is_interior_curve_sample`) and derived crossing vertices
//!   (`is_derived_crossing`) never snap in Steps 1–2 and never snap `Line`-to-`Line` or across
//!   transverse crossings. An interior curve sample may project at most once in Step 3 onto a
//!   nearly collinear higher-priority `Outer` or `Hole` supporting segment within `EPS_SNAP_M`.
//! - Bounded `<= MAX_ARRANGE_ITERS` (8) convergence loop with explicit non-convergence error
//!   and post-pass sorted-`EdgeGrid` zero-crossing verification.
//! - Post-arrangement cycles `O'` and `H'_j` drive exact integer winding classification,
//!   hole manifold/pinch/overlap rejection, internal-line-in-material checks, and the
//!   `2.0°` material / `1.0°` metric minimum junction-angle floor.

use super::{
    curves,
    domain::{
        self, Hole, InternalLine, MAX_HOLES_PER_PANEL, MAX_INTERNAL_LINE_POINTS,
        MAX_INTERNAL_LINES_PER_PANEL, MAX_LINE_SAMPLES, MAX_PANEL_SAMPLES,
    },
    meshing::MeshingSettings,
};
use glam::DVec2;
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Near-miss snap tolerance on the arrangement path, in material metres (10 µm = 0.01 mm).
pub const EPS_SNAP_M: f64 = 1e-5;
/// Exact intersection clustering merge tolerance, in material metres (0.1 µm).
pub const EPS_MERGE_M: f64 = 1e-7;
/// Maximum snap-and-split convergence passes before returning a non-convergence error.
pub const MAX_ARRANGE_ITERS: usize = 8;
/// Minimum allowed angle between distinct non-collinear constraints in material space (degrees).
pub const MIN_JUNCTION_ANGLE_DEG: f64 = 2.0;
/// Minimum allowed angle between distinct non-collinear constraints in metric space (degrees).
pub const MIN_METRIC_JUNCTION_ANGLE_DEG: f64 = 1.0;

const PARALLEL_SIN_TOL: f64 = 1e-12;
const MIN_COLLINEAR_OVERLAP_M: f64 = 1e-9;
const EXACT_COINCIDENCE_M: f64 = 1e-12;
const MAX_EDGE_CELLS: usize = 64;
const MAX_QUERY_CELLS: usize = MAX_EDGE_CELLS * 4;
const CELL_COORD_LIMIT: f64 = 4.5e18;

/// Maximum number of candidate segment pairs collected by `EdgeGrid::try_candidate_pairs`.
///
/// Realistic large grids stay orders of magnitude below this cap (`60x60` straight post-split:
/// ~21.6k pairs; `100x100` straight post-split: ~60k pairs; `60x60` 20-segment zigzag and
/// `60x60` curved grids: tens to a few hundred thousand pairs), while pathological files with
/// thousands of overlapping segments stacked in the same bounding box are refused deterministically
/// during collection before unbounded memory allocation.
pub const MAX_CANDIDATE_SEGMENT_PAIRS: usize = 4_000_000;

/// Overflow-safe cell-count check over `[x0..=x1] x [y0..=y1]` using `i128`/`u128`.
#[inline]
fn cell_span_exceeds(x0: i64, y0: i64, x1: i64, y1: i64, max_cells: usize) -> bool {
    if x1 < x0 || y1 < y0 {
        return false;
    }
    let nx = (x1 as i128 - x0 as i128 + 1) as u128;
    let ny = (y1 as i128 - y0 as i128 + 1) as u128;
    nx.saturating_mul(ny) > max_cells as u128
}

#[inline]
fn scaled_cell_in_range(v: f64, cell: f64) -> Option<i64> {
    let q = (v / cell).floor();
    if !q.is_finite() || q.abs() > CELL_COORD_LIMIT {
        return None;
    }
    Some(q as i64)
}

/// Feature-kind precedence in the planar arrangement (`Outer > Hole > Line`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FeatureKind {
    Line = 1,
    Hole = 2,
    Outer = 3,
}

impl FeatureKind {
    #[inline]
    pub const fn priority(self) -> u8 {
        self as u8
    }
}

/// Canonical identifier of an input polyline source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SourceId {
    Outer,
    Hole(usize),
    Line(usize),
}

/// Orientation of a source segment along a canonical undirected atomic edge `(u < v)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeDirection {
    Forward,
    Reverse,
}

/// Provenance linking a canonical atomic edge back to an input source segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EdgeProvenance {
    pub source: SourceId,
    pub segment_idx: usize,
    pub direction: EdgeDirection,
}

/// A vertex in the material-space planar arrangement.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangementVertex {
    pub pos: DVec2,
    pub kind: FeatureKind,
    pub is_authored_anchor: bool,
    pub is_free_end: bool,
    pub is_interior_curve_sample: bool,
    pub is_derived_crossing: bool,
    pub source_order: usize,
    pub vertex_index: usize,
    pub snapped: bool,
}

type RepKey = (Reverse<u8>, Reverse<bool>, bool, usize, usize);

impl ArrangementVertex {
    /// True iff this vertex is an un-snapped authored non-contour `Line` anchor eligible to move.
    #[inline]
    pub fn is_movable_anchor(&self) -> bool {
        self.kind == FeatureKind::Line
            && self.is_authored_anchor
            && !self.is_interior_curve_sample
            && !self.is_derived_crossing
            && !self.snapped
    }

    /// Canonical representative key: higher priority, authored anchor, interior vertex before
    /// free end (`is_free_end == false` < `true`), then canonical `(source_order, vertex_index)`.
    #[inline]
    fn rep_key(&self) -> RepKey {
        (
            Reverse(self.kind.priority()),
            Reverse(self.is_authored_anchor),
            self.is_free_end,
            self.source_order,
            self.vertex_index,
        )
    }
}

/// Canonical undirected atomic edge (`u < v`) in the planar graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomicEdge {
    pub u: usize,
    pub v: usize,
    pub provenance: Vec<EdgeProvenance>,
}

/// Directed reference to an `AtomicEdge` along a source path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectedAtomicEdge {
    pub edge_idx: usize,
    pub direction: EdgeDirection,
}

/// Deterministic sorted-bucket spatial hash grid for 2D vertices (`BTreeMap`, zero `HashMap`).
#[derive(Clone, Debug)]
pub struct VertexGrid {
    cell: f64,
    buckets: BTreeMap<(i64, i64), Vec<usize>>,
}

impl VertexGrid {
    pub fn new(cell: f64) -> Self {
        let safe_cell = if cell.is_finite() {
            cell.max(1e-9)
        } else {
            1e-9
        };
        Self {
            cell: safe_cell,
            buckets: BTreeMap::new(),
        }
    }

    pub fn from_vertices(positions: &[(usize, DVec2)], cell: f64) -> Self {
        let mut grid = Self::new(cell);
        for &(id, pos) in positions {
            grid.insert(id, pos);
        }
        grid.finalize();
        grid
    }

    #[inline]
    fn cell_coords(&self, p: DVec2) -> (i64, i64) {
        (
            (p.x / self.cell).floor() as i64,
            (p.y / self.cell).floor() as i64,
        )
    }

    pub fn insert(&mut self, id: usize, pos: DVec2) {
        let key = self.cell_coords(pos);
        self.buckets.entry(key).or_default().push(id);
    }

    pub fn finalize(&mut self) {
        for bucket in self.buckets.values_mut() {
            bucket.sort_unstable();
            bucket.dedup();
        }
    }

    /// Query all vertex IDs in cells overlapping `[pos - radius, pos + radius]`, sorted & deduplicated.
    pub fn query_radius(&self, pos: DVec2, radius: f64, out: &mut Vec<usize>) {
        out.clear();
        if pos.x.is_nan() || pos.y.is_nan() || radius.is_nan() || radius < 0.0 {
            return;
        }
        let lo = pos - DVec2::splat(radius);
        let hi = pos + DVec2::splat(radius);
        let use_fallback = if !lo.is_finite() || !hi.is_finite() {
            true
        } else {
            let (x0, y0) = self.cell_coords(lo);
            let (x1, y1) = self.cell_coords(hi);
            cell_span_exceeds(x0, y0, x1, y1, MAX_QUERY_CELLS)
        };
        if use_fallback {
            for bucket in self.buckets.values() {
                out.extend_from_slice(bucket);
            }
            out.sort_unstable();
            out.dedup();
            return;
        }
        let (x0, y0) = self.cell_coords(lo);
        let (x1, y1) = self.cell_coords(hi);
        for ix in x0..=x1 {
            for iy in y0..=y1 {
                if let Some(bucket) = self.buckets.get(&(ix, iy)) {
                    out.extend_from_slice(bucket);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

/// Deterministic sorted-bucket spatial hash grid for 2D line segments (`BTreeMap`, zero `HashMap`).
#[derive(Clone, Debug)]
pub struct EdgeGrid {
    cell: f64,
    buckets: BTreeMap<(i64, i64), Vec<usize>>,
    wide: Vec<usize>,
    count: usize,
}

impl EdgeGrid {
    pub fn new(segments: &[(DVec2, DVec2)], min_cell: f64) -> Self {
        let safe_min_cell = if min_cell.is_finite() {
            min_cell.max(2.0 * EPS_SNAP_M)
        } else {
            2.0 * EPS_SNAP_M
        };
        let mut lo = DVec2::splat(f64::INFINITY);
        let mut hi = DVec2::splat(f64::NEG_INFINITY);
        let mut has_finite = false;
        for &(a, b) in segments {
            if a.is_finite() && b.is_finite() {
                lo = lo.min(a).min(b);
                hi = hi.max(a).max(b);
                has_finite = true;
            }
        }
        let grid_dim = (segments.len().max(1) as f64)
            .sqrt()
            .ceil()
            .clamp(1.0, 256.0);
        let cell = if has_finite {
            let half_x = (hi.x * 0.5 - lo.x * 0.5).max(0.0);
            let half_y = (hi.y * 0.5 - lo.y * 0.5).max(0.0);
            let raw = (half_x.max(half_y) / grid_dim) * 2.0;
            if raw.is_finite() {
                raw.max(safe_min_cell)
            } else {
                safe_min_cell
            }
        } else {
            safe_min_cell
        };

        let mut buckets: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        let mut wide = Vec::new();
        for (idx, &(a, b)) in segments.iter().enumerate() {
            if !a.is_finite() || !b.is_finite() {
                wide.push(idx);
                continue;
            }
            let s_lo = a.min(b);
            let s_hi = a.max(b);
            let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                scaled_cell_in_range(s_lo.x, cell),
                scaled_cell_in_range(s_lo.y, cell),
                scaled_cell_in_range(s_hi.x, cell),
                scaled_cell_in_range(s_hi.y, cell),
            ) else {
                wide.push(idx);
                continue;
            };
            if cell_span_exceeds(x0, y0, x1, y1, MAX_EDGE_CELLS) {
                wide.push(idx);
            } else {
                for ix in x0..=x1 {
                    for iy in y0..=y1 {
                        buckets.entry((ix, iy)).or_default().push(idx);
                    }
                }
            }
        }
        for bucket in buckets.values_mut() {
            bucket.sort_unstable();
            bucket.dedup();
        }
        Self {
            cell,
            buckets,
            wide,
            count: segments.len(),
        }
    }

    /// Collect all segment indices whose bounding cells overlap `[lo, hi]`, in ascending index order.
    pub fn query_aabb(&self, lo: DVec2, hi: DVec2, out: &mut Vec<usize>) {
        out.clear();
        if lo.x.is_nan()
            || lo.y.is_nan()
            || hi.x.is_nan()
            || hi.y.is_nan()
            || hi.x < lo.x
            || hi.y < lo.y
        {
            return;
        }
        if !lo.is_finite() || !hi.is_finite() {
            out.extend(0..self.count);
            return;
        }
        let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
            scaled_cell_in_range(lo.x, self.cell),
            scaled_cell_in_range(lo.y, self.cell),
            scaled_cell_in_range(hi.x, self.cell),
            scaled_cell_in_range(hi.y, self.cell),
        ) else {
            out.extend(0..self.count);
            return;
        };
        if cell_span_exceeds(x0, y0, x1, y1, MAX_QUERY_CELLS) {
            out.extend(0..self.count);
            return;
        }
        for ix in x0..=x1 {
            for iy in y0..=y1 {
                if let Some(bucket) = self.buckets.get(&(ix, iy)) {
                    out.extend_from_slice(bucket);
                }
            }
        }
        out.extend_from_slice(&self.wide);
        out.sort_unstable();
        out.dedup();
    }

    /// Collect all candidate pairs `(i, j)` (`i < j`) whose AABBs are within `pad`,
    /// sorted in strict canonical ascending `(i, j)` order.
    pub fn candidate_pairs(&self, segments: &[(DVec2, DVec2)], pad: f64) -> Vec<(usize, usize)> {
        self.try_candidate_pairs(segments, pad, usize::MAX)
            .unwrap_or_default()
    }

    /// Collect all candidate pairs `(i, j)` (`i < j`) whose AABBs are within `pad`,
    /// sorted in strict canonical ascending `(i, j)` order, returning an explicit error as soon
    /// as the collected pair count would exceed `max_pairs`.
    pub fn try_candidate_pairs(
        &self,
        segments: &[(DVec2, DVec2)],
        pad: f64,
        max_pairs: usize,
    ) -> Result<Vec<(usize, usize)>, String> {
        let mut pairs = Vec::new();
        let mut buf = Vec::new();
        let pad_v = DVec2::splat(pad);
        for (i, &(a, b)) in segments.iter().enumerate() {
            let i_lo = a.min(b);
            let i_hi = a.max(b);
            // Widen the coarse grid query by 1 ULP so `query_aabb` is guaranteed to cover every
            // segment `j` passing the exact symmetric padded-AABB test below.
            let q_lo = DVec2::new(
                (i_lo.x - pad_v.x).next_down(),
                (i_lo.y - pad_v.y).next_down(),
            );
            let q_hi = DVec2::new((i_hi.x + pad_v.x).next_up(), (i_hi.y + pad_v.y).next_up());
            self.query_aabb(q_lo, q_hi, &mut buf);
            for &j in &buf {
                if j > i {
                    let (c, d) = segments[j];
                    let j_lo = c.min(d);
                    let j_hi = c.max(d);
                    // Symmetric padded-AABB overlap test: bit-for-bit invariant under `(i, j)`
                    // swap and endpoint reversal, and conservative for every pair within `pad`.
                    if i_lo.x - j_hi.x > pad
                        || j_lo.x - i_hi.x > pad
                        || i_lo.y - j_hi.y > pad
                        || j_lo.y - i_hi.y > pad
                    {
                        continue;
                    }
                    if pairs.len() >= max_pairs {
                        return Err(format!(
                            "Planar arrangement candidate segment-pair budget exceeded ({max_pairs})"
                        ));
                    }
                    pairs.push((i, j));
                }
            }
        }
        Ok(pairs)
    }
}

/// Validated, strictly planar material-space arrangement.
#[derive(Clone, Debug)]
pub struct PlanarArrangement {
    pub vertices: Vec<ArrangementVertex>,
    pub edges: Vec<AtomicEdge>,
    /// Post-arrangement closed outer contour cycle (CCW vertex indices).
    pub outer_cycle: Vec<usize>,
    /// Ordered atomic edges covering each input outer segment `0..outer.len()`.
    pub outer_chains: Vec<Vec<DirectedAtomicEdge>>,
    /// Semantic name for each input outer segment `0..outer.len()`.
    pub outer_segment_names: Vec<String>,
    /// Post-arrangement closed hole cycles (CW vertex indices).
    pub hole_cycles: Vec<Vec<usize>>,
    /// Ordered atomic edges covering each hole edge `hole_chains[h][k]`.
    pub hole_chains: Vec<Vec<Vec<DirectedAtomicEdge>>>,
    /// Semantic names for each hole's edges.
    pub hole_edge_names: Vec<Vec<String>>,
    /// Ordered atomic edges covering each internal line `0..lines.len()`.
    pub line_chains: Vec<Vec<DirectedAtomicEdge>>,
    /// Semantic ID for each internal line `0..lines.len()`.
    pub line_ids: Vec<String>,
    /// Arrangement vertices that are interior crossings or T-junctions involving an internal line
    /// (incident to >= 1 `SourceId::Line(_)` atomic edge AND >= 1 atomic edge from a distinct `SourceId`).
    pub junction_vertices: BTreeSet<usize>,
    /// Number of snap-and-split passes executed to reach planarity.
    pub passes: usize,
}

/// Exact integer winding number of `p` with respect to closed polygon `cycle`.
/// Returns `+1` inside a simple CCW cycle, `-1` inside a simple CW cycle, and `0` outside.
pub fn winding_number(p: DVec2, cycle: &[DVec2]) -> i32 {
    let n = cycle.len();
    let mut wn = 0i32;
    for i in 0..n {
        let a = cycle[i];
        let b = cycle[(i + 1) % n];
        if a.y <= p.y {
            if b.y > p.y && (b - a).perp_dot(p - a) > 0.0 {
                wn += 1;
            }
        } else if b.y <= p.y && (b - a).perp_dot(p - a) < 0.0 {
            wn -= 1;
        }
    }
    wn
}

impl PlanarArrangement {
    /// Build and validate a deterministic planar arrangement in material metres.
    pub fn build(
        outer: &[DVec2],
        outer_segment_names: &[String],
        holes: &[Hole],
        lines: &[InternalLine],
        settings: &MeshingSettings,
    ) -> Result<Self, String> {
        settings.validate()?;
        if outer.len() < 3 {
            return Err("Outer contour requires at least 3 vertices".into());
        }
        if outer_segment_names.len() != outer.len() {
            return Err("Outer segment names must match outer contour length".into());
        }
        if holes.len() > MAX_HOLES_PER_PANEL || lines.len() > MAX_INTERNAL_LINES_PER_PANEL {
            return Err(format!(
                "At most {MAX_HOLES_PER_PANEL} holes and {MAX_INTERNAL_LINES_PER_PANEL} internal lines are supported per panel"
            ));
        }
        if outer.iter().any(|p| !p.is_finite()) {
            return Err("Coordinate must be finite".into());
        }
        domain::simple_outline_named(outer, outer_segment_names)?;
        if domain::area(outer) <= 1e-8 {
            return Err("Polygon must have positive signed area in (u,v)".into());
        }

        let mut sample_budget = outer.len();
        if sample_budget > MAX_PANEL_SAMPLES {
            return Err("Outline and internal-line sampling budget exceeded".into());
        }

        let mut vertices: Vec<ArrangementVertex> = Vec::new();
        let mut source_paths: Vec<SourceSegmentChain> = Vec::new();
        let mut hole_edge_names: Vec<Vec<String>> = Vec::with_capacity(holes.len());
        let mut line_ids: Vec<String> = Vec::with_capacity(lines.len());

        // 1. Ingest Outer contour (priority 3, source_order 0).
        let outer_n = outer.len();
        let outer_v_start = vertices.len();
        for k in 0..outer_n {
            let prev_name = &outer_segment_names[(k + outer_n - 1) % outer_n];
            let curr_name = &outer_segment_names[k];
            let is_corner = prev_name != curr_name || k == 0;
            vertices.push(ArrangementVertex {
                pos: outer[k],
                kind: FeatureKind::Outer,
                is_authored_anchor: is_corner,
                is_free_end: false,
                is_interior_curve_sample: !is_corner,
                is_derived_crossing: false,
                source_order: 0,
                vertex_index: k,
                snapped: false,
            });
        }
        for k in 0..outer_n {
            let v0 = outer_v_start + k;
            let v1 = outer_v_start + (k + 1) % outer_n;
            source_paths.push(SourceSegmentChain {
                source: SourceId::Outer,
                segment_idx: k,
                source_order: 0,
                kind: FeatureKind::Outer,
                verts: vec![v0, v1],
            });
        }

        // 2. Ingest Holes (priority 2, source_order = 1 + h).
        for (h_idx, hole) in holes.iter().enumerate() {
            sample_budget = sample_budget.saturating_add(hole.points.len());
            if sample_budget > MAX_PANEL_SAMPLES {
                return Err("Outline and internal-line sampling budget exceeded".into());
            }
            if !(3..=MAX_LINE_SAMPLES).contains(&hole.points.len())
                || hole.edges.len() != hole.points.len()
                || hole.points.iter().any(|p| !p.is_finite())
                || domain::area(&hole.points) >= -1e-8
            {
                return Err(
                    "Invalid hole: a clockwise outline and named edges are required".into(),
                );
            }
            domain::simple_named_edges(&hole.points, true, &hole.edges)?;
            hole_edge_names.push(hole.edges.clone());

            let source_order = 1 + h_idx;
            let hole_n = hole.points.len();
            let v_start = vertices.len();
            for k in 0..hole_n {
                vertices.push(ArrangementVertex {
                    pos: hole.points[k],
                    kind: FeatureKind::Hole,
                    is_authored_anchor: true,
                    is_free_end: false,
                    is_interior_curve_sample: false,
                    is_derived_crossing: false,
                    source_order,
                    vertex_index: k,
                    snapped: false,
                });
            }
            for k in 0..hole_n {
                source_paths.push(SourceSegmentChain {
                    source: SourceId::Hole(h_idx),
                    segment_idx: k,
                    source_order,
                    kind: FeatureKind::Hole,
                    verts: vec![v_start + k, v_start + (k + 1) % hole_n],
                });
            }
        }

        // 3. Ingest InternalLines in a strict canonical geometric order and direction
        //    (independent of `lines` slice order, open-line endpoint order, and closed-shape
        //    start-vertex rotation/winding), preserving authored-anchor vs flattened curve-sample
        //    roles. `finalize_pslg` maps every canonical line back to its original index and
        //    authored direction.
        struct CanonicalLineInput {
            orig_idx: usize,
            closed: bool,
            reversed: bool,
            /// For closed lines, the starting index in the original flattened ring.
            rot: usize,
            /// Original segment count (`m` for closed, `m - 1` for open).
            seg_count: usize,
            total_len: f64,
            samples: Vec<FlattenedSample>,
            id: String,
        }
        let mut canon_lines: Vec<CanonicalLineInput> = Vec::with_capacity(lines.len());
        for (orig_idx, line) in lines.iter().enumerate() {
            let flattened = flatten_internal_line_with_roles(line)?;
            let sample_count = if line.closed {
                flattened.len() + 1
            } else {
                flattened.len()
            };
            sample_budget = sample_budget.saturating_add(sample_count);
            if sample_budget > MAX_PANEL_SAMPLES {
                return Err("Outline and internal-line sampling budget exceeded".into());
            }
            let raw_pts: Vec<DVec2> = flattened.iter().map(|s| s.pos).collect();
            domain::simple(&raw_pts, line.closed).map_err(|e| format!("{e} ('{}')", line.id))?;

            line_ids.push(line.id.clone());

            let (samples, reversed, rot) = canonicalize_line_samples(flattened, line.closed);
            let seg_count = if line.closed {
                samples.len()
            } else {
                samples.len() - 1
            };
            let total_len: f64 = (0..seg_count)
                .map(|k| {
                    samples[k]
                        .pos
                        .distance(samples[(k + 1) % samples.len()].pos)
                })
                .sum();
            canon_lines.push(CanonicalLineInput {
                orig_idx,
                closed: line.closed,
                reversed,
                rot,
                seg_count,
                total_len,
                samples,
                id: line.id.clone(),
            });
        }
        canon_lines.sort_by(|a, b| {
            a.closed
                .cmp(&b.closed)
                .then_with(|| a.total_len.total_cmp(&b.total_len))
                .then_with(|| cmp_sample_seq(&a.samples, &b.samples))
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut line_restore: Vec<LineRestore> = Vec::with_capacity(canon_lines.len());
        for (canon_idx, cline) in canon_lines.into_iter().enumerate() {
            let source_order = 1 + holes.len() + canon_idx;
            let v_start = vertices.len();
            let sample_len = cline.samples.len();
            for (k, sample) in cline.samples.into_iter().enumerate() {
                vertices.push(ArrangementVertex {
                    pos: sample.pos,
                    kind: FeatureKind::Line,
                    is_authored_anchor: sample.is_authored_anchor,
                    is_free_end: sample.is_free_end,
                    is_interior_curve_sample: sample.is_interior_curve_sample,
                    is_derived_crossing: false,
                    source_order,
                    vertex_index: k,
                    snapped: false,
                });
            }
            for k in 0..cline.seg_count {
                let v0 = v_start + k;
                let v1 = v_start + (k + 1) % sample_len;
                source_paths.push(SourceSegmentChain {
                    source: SourceId::Line(canon_idx),
                    segment_idx: k,
                    source_order,
                    kind: FeatureKind::Line,
                    verts: vec![v0, v1],
                });
            }
            line_restore.push(LineRestore {
                orig_idx: cline.orig_idx,
                closed: cline.closed,
                reversed: cline.reversed,
                rot: cline.rot,
                seg_count: cline.seg_count,
            });
        }

        check_vertex_budget(count_active_vertices(&source_paths), settings.max_vertices)?;

        // Pre-pass exact-coincidence check among immovable vertices (<= EXACT_COINCIDENCE_M = 1e-12 m):
        // - Exact coincidence between Outer/Hole or distinct Holes -> immediate hole-touch rejection.
        // - Exact coincidence between an Outer/Hole vertex and an immovable Line vertex (e.g. curve
        //   sample) -> deduplicate onto the immovable contour vertex without moving the contour.
        // - Exact coincidence between two immovable Line vertices -> canonical deduplication.
        resolve_exact_immovable_coincidences(&vertices, &mut source_paths)?;

        // 4. Bounded deterministic snap-and-split convergence loop (<= MAX_ARRANGE_ITERS passes).
        let initial_pos: Vec<DVec2> = vertices.iter().map(|v| v.pos).collect();
        let mut converged = false;
        let mut passes_run = 0usize;
        let mut allow_zero_dist_contour_split = false;
        for pass in 0..MAX_ARRANGE_ITERS {
            passes_run = pass + 1;
            let mut changed = false;

            // Step 1: Deterministic vertex-vertex clustering (authored Line anchors only).
            if run_step1_vertex_clustering(&mut vertices, &mut source_paths)? {
                changed = true;
            }

            // Step 2: Deterministic unconnected-near-miss T-junction snap (ONE canonical target per vertex).
            if run_step2_t_junction_snap(&mut vertices, &mut source_paths)? {
                changed = true;
            }

            // Step 3 & 4: Segment-segment intersections, collinear overlaps, and atomic edge splits.
            if run_step3_intersections_and_collinear(
                &mut vertices,
                &initial_pos,
                &mut source_paths,
                settings.max_vertices,
                allow_zero_dist_contour_split,
            )? {
                changed = true;
            }

            check_vertex_budget(count_active_vertices(&source_paths), settings.max_vertices)?;

            // Step 5: Post-pass planarity verification when pass converged or on final pass.
            if !changed || pass + 1 == MAX_ARRANGE_ITERS {
                let active_edges = build_working_edges(&source_paths);
                if verify_zero_crossings(&vertices, &active_edges)? {
                    converged = true;
                    break;
                }
                if !changed {
                    // Only if the normal convergence loop stalled on an exact-projection
                    // (`dist == 0.0`, `perp ~ 1 ULP > 0.0`) touch on a slanted contour edge,
                    // allow one retry with zero-distance contour splits enabled. Keeping this
                    // strictly off the normal path preserves bit-identity of every currently
                    // meshing panel.
                    if !allow_zero_dist_contour_split && pass + 1 < MAX_ARRANGE_ITERS {
                        allow_zero_dist_contour_split = true;
                        continue;
                    }
                    break;
                }
            }
        }

        if !converged {
            return Err("Arrangement failed to converge to a planar graph".into());
        }

        // 5. Compact vertices & build canonical atomic edge list and chains, mapping canonical
        //    line order/direction back to the caller's original line indices and directions.
        let arrangement = finalize_pslg(
            &vertices,
            &source_paths,
            &line_restore,
            outer_segment_names.to_vec(),
            hole_edge_names,
            line_ids,
            outer.len(),
            holes.len(),
            lines.len(),
            passes_run,
        )?;

        check_vertex_budget(arrangement.vertices.len(), settings.max_vertices)?;

        // 6. Minimum junction-angle floor (2.0° material / 1.0° metric).
        arrangement.validate_junction_angles(settings)?;

        // 7. Post-arrangement region, hole manifold/pinch/overlap, and line-in-material checks.
        arrangement.validate_regions_and_manifold()?;

        Ok(arrangement)
    }

    /// Return the directed `(start_v, end_v)` vertex indices for a `DirectedAtomicEdge`.
    #[inline]
    pub fn edge_vertices(&self, dir_edge: DirectedAtomicEdge) -> (usize, usize) {
        let e = &self.edges[dir_edge.edge_idx];
        match dir_edge.direction {
            EdgeDirection::Forward => (e.u, e.v),
            EdgeDirection::Reverse => (e.v, e.u),
        }
    }

    /// Expand a slice of `DirectedAtomicEdge`s into an ordered sequence of arrangement vertex indices.
    pub fn chain_vertices(&self, chain: &[DirectedAtomicEdge]) -> Vec<usize> {
        let mut out = Vec::with_capacity(chain.len() + 1);
        for (i, &de) in chain.iter().enumerate() {
            let (a, b) = self.edge_vertices(de);
            if i == 0 {
                out.push(a);
            }
            out.push(b);
        }
        out
    }

    /// Post-arrangement outer cycle coordinates.
    pub fn outer_cycle_positions(&self) -> Vec<DVec2> {
        self.outer_cycle
            .iter()
            .map(|&v| self.vertices[v].pos)
            .collect()
    }

    /// Post-arrangement hole cycle coordinates for hole `h`.
    pub fn hole_cycle_positions(&self, h: usize) -> Vec<DVec2> {
        self.hole_cycles[h]
            .iter()
            .map(|&v| self.vertices[v].pos)
            .collect()
    }

    /// Number of post-arrangement hole cycles containing `point`.
    pub fn hole_depth(&self, point: DVec2) -> usize {
        self.hole_cycles
            .iter()
            .filter(|cycle| {
                let poly: Vec<DVec2> = cycle.iter().map(|&v| self.vertices[v].pos).collect();
                winding_number(point, &poly) != 0
            })
            .count()
    }

    /// Exact post-arrangement region predicate: `W_{O'}(point) == +1 && hole_depth(point) == 0`.
    pub fn is_material(&self, point: DVec2) -> bool {
        let outer_poly = self.outer_cycle_positions();
        winding_number(point, &outer_poly) == 1 && self.hole_depth(point) == 0
    }

    /// Semantic name for an `EdgeProvenance` entry.
    pub fn semantic_name(&self, prov: EdgeProvenance) -> &str {
        match prov.source {
            SourceId::Outer => &self.outer_segment_names[prov.segment_idx],
            SourceId::Hole(h) => &self.hole_edge_names[h][prov.segment_idx],
            SourceId::Line(l) => &self.line_ids[l],
        }
    }

    fn validate_junction_angles(&self, settings: &MeshingSettings) -> Result<(), String> {
        let mut incident: Vec<Vec<(usize, usize)>> = vec![Vec::new(); self.vertices.len()];
        for (e_idx, e) in self.edges.iter().enumerate() {
            incident[e.u].push((e_idx, e.v));
            incident[e.v].push((e_idx, e.u));
        }

        let edge_has_line = |e_idx: usize| -> bool {
            self.edges[e_idx]
                .provenance
                .iter()
                .any(|p| matches!(p.source, SourceId::Line(_)))
        };

        for (v_idx, inc) in incident.iter().enumerate() {
            if inc.len() < 2 {
                continue;
            }
            let origin_mat = self.vertices[v_idx].pos;
            let origin_met = settings.to_metric(origin_mat);

            let mut rays: Vec<(f64, usize, usize, DVec2, DVec2)> = inc
                .iter()
                .map(|&(e_idx, other)| {
                    let d_mat = self.vertices[other].pos - origin_mat;
                    let d_met = settings.to_metric(self.vertices[other].pos) - origin_met;
                    let ang = d_mat.y.atan2(d_mat.x);
                    (ang, other, e_idx, d_mat, d_met)
                })
                .collect();
            rays.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

            let deg = rays.len();
            for k in 0..deg {
                let (_, _, e_a, d_mat_a, d_met_a) = rays[k];
                let (_, _, e_b, d_mat_b, d_met_b) = rays[(k + 1) % deg];
                // Outline corners and same-hole corners are existing material geometry,
                // not junctions: enforce the angle floor only when at least one incident
                // edge carries an internal line (open line or closed internal shape).
                if !edge_has_line(e_a) && !edge_has_line(e_b) {
                    continue;
                }
                let mat_deg = unsigned_angle_deg(d_mat_a, d_mat_b);
                let met_deg = unsigned_angle_deg(d_met_a, d_met_b);
                if mat_deg < MIN_JUNCTION_ANGLE_DEG || met_deg < MIN_METRIC_JUNCTION_ANGLE_DEG {
                    let (name_a, name_b) = self.pick_edge_pair_names(e_a, e_b);
                    if mat_deg < MIN_JUNCTION_ANGLE_DEG {
                        return Err(format!(
                            "Junction angle between '{name_a}' and '{name_b}' is {mat_deg:.2}° in material space (minimum {MIN_JUNCTION_ANGLE_DEG:.1}°)"
                        ));
                    }
                    return Err(format!(
                        "Junction angle between '{name_a}' and '{name_b}' is {met_deg:.2}° in metric space (minimum {MIN_METRIC_JUNCTION_ANGLE_DEG:.1}°)"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Pick a deterministic, meaningful pair of semantic names for two atomic edges meeting at a vertex.
    fn pick_edge_pair_names(&self, e_a: usize, e_b: usize) -> (String, String) {
        let names_for = |e_idx: usize| -> Vec<(bool, String)> {
            let mut names: Vec<(bool, String)> = self.edges[e_idx]
                .provenance
                .iter()
                .map(|&p| {
                    (
                        matches!(p.source, SourceId::Line(_)),
                        self.semantic_name(p).to_string(),
                    )
                })
                .collect();
            names.sort();
            names.dedup();
            names
        };
        let na = names_for(e_a);
        let nb = names_for(e_b);
        let mut best_with_line: Option<(String, String)> = None;
        let mut best_any: Option<(String, String)> = None;
        for (la, a) in &na {
            for (lb, b) in &nb {
                if a != b {
                    let pair = if a <= b {
                        (a.clone(), b.clone())
                    } else {
                        (b.clone(), a.clone())
                    };
                    if (*la || *lb) && best_with_line.as_ref().is_none_or(|cur| pair < *cur) {
                        best_with_line = Some(pair.clone());
                    }
                    if best_any.as_ref().is_none_or(|cur| pair < *cur) {
                        best_any = Some(pair);
                    }
                }
            }
        }
        if let Some(pair) = best_with_line.or(best_any) {
            return pair;
        }
        let a = na.first().map(|(_, s)| s.clone()).unwrap_or_default();
        let b = nb.first().map(|(_, s)| s.clone()).unwrap_or_default();
        if a <= b { (a, b) } else { (b, a) }
    }

    fn validate_regions_and_manifold(&self) -> Result<(), String> {
        let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
        let mut v_to_handle = Vec::with_capacity(self.vertices.len());
        let mut handle_to_v: BTreeMap<usize, usize> = BTreeMap::new();

        let mut lo = DVec2::splat(f64::INFINITY);
        let mut hi = DVec2::splat(f64::NEG_INFINITY);
        for (idx, v) in self.vertices.iter().enumerate() {
            lo = lo.min(v.pos);
            hi = hi.max(v.pos);
            let h = cdt
                .insert(Point2::new(v.pos.x, v.pos.y))
                .map_err(|e| format!("Planar arrangement vertex insertion failed: {e}"))?;
            if handle_to_v.insert(h.index(), idx).is_some() {
                return Err("Duplicate vertex in planar arrangement".into());
            }
            v_to_handle.push(h);
        }

        // Insert a 4-vertex bounding frame around the arrangement so every outer edge
        // has one interior face and one exterior face in the unrefined CDT.
        let pad = (hi - lo).max_element().max(1.0);
        let frame = [
            DVec2::new(lo.x - pad, lo.y - pad),
            DVec2::new(hi.x + pad, lo.y - pad),
            DVec2::new(hi.x + pad, hi.y + pad),
            DVec2::new(lo.x - pad, hi.y + pad),
        ];
        for p in frame {
            cdt.insert(Point2::new(p.x, p.y))
                .map_err(|e| format!("Planar arrangement frame insertion failed: {e}"))?;
        }

        // Insert every atomic edge as a CDT constraint with defensive non-panicking check.
        for e in &self.edges {
            let hu = v_to_handle[e.u];
            let hv = v_to_handle[e.v];
            if hu == hv || !cdt.can_add_constraint(hu, hv) {
                return Err(
                    "Non-planar or degenerate material constraint after arrangement".into(),
                );
            }
            cdt.add_constraint(hu, hv);
        }

        // Precompute post-arrangement outer and hole polygon coordinates & AABBs.
        let outer_poly = self.outer_cycle_positions();
        let outer_box = poly_aabb(&outer_poly);
        let hole_polys: Vec<(Vec<DVec2>, (DVec2, DVec2))> = (0..self.hole_cycles.len())
            .map(|h| {
                let poly = self.hole_cycle_positions(h);
                let bb = poly_aabb(&poly);
                (poly, bb)
            })
            .collect();

        let mut inside_outer_hole_faces = vec![0usize; hole_polys.len()];
        let mut outside_outer_hole_faces = vec![0usize; hole_polys.len()];
        let mut mat_faces: Vec<[usize; 3]> = Vec::new();
        let mut edge_mat_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();

        for face in cdt.inner_faces() {
            let verts = face.vertices();
            let pts = verts.map(|v| {
                let p = v.position();
                DVec2::new(p.x, p.y)
            });
            let c = (pts[0] + pts[1] + pts[2]) / 3.0;

            let w_outer = if point_in_aabb(c, outer_box) {
                winding_number(c, &outer_poly)
            } else {
                0
            };

            let mut hole_depth = 0usize;
            for (h_idx, (h_poly, h_box)) in hole_polys.iter().enumerate() {
                if point_in_aabb(c, *h_box) && winding_number(c, h_poly) != 0 {
                    hole_depth += 1;
                    if w_outer == 1 {
                        inside_outer_hole_faces[h_idx] += 1;
                    } else {
                        outside_outer_hole_faces[h_idx] += 1;
                    }
                }
            }

            if hole_depth > 1 {
                return Err("Holes must not nest or overlap".into());
            }

            let is_mat = w_outer == 1 && hole_depth == 0;
            if is_mat {
                let mut tri = [0usize; 3];
                for (k, v) in verts.iter().enumerate() {
                    let Some(&arr_v) = handle_to_v.get(&v.index()) else {
                        return Err("Material face references bounding frame vertex".into());
                    };
                    tri[k] = arr_v;
                }
                let f_idx = mat_faces.len();
                mat_faces.push(tri);
                for k in 0..3 {
                    let a = tri[k];
                    let b = tri[(k + 1) % 3];
                    edge_mat_faces
                        .entry((a.min(b), a.max(b)))
                        .or_default()
                        .push(f_idx);
                }
            }
        }

        // Condition 1: every hole must lie strictly inside the outer contour and have non-empty interior.
        for h_idx in 0..hole_polys.len() {
            if outside_outer_hole_faces[h_idx] > 0 && inside_outer_hole_faces[h_idx] > 0 {
                return Err("Holes must not touch or cross another outline".into());
            }
            if outside_outer_hole_faces[h_idx] > 0 || inside_outer_hole_faces[h_idx] == 0 {
                return Err("Hole lies outside the panel".into());
            }
        }

        // Condition 2 & 3: Outer/Hole atomic edges bound material on exactly 1 side;
        // Line atomic edges have >= 1 incident material face.
        let mut outside_lines: BTreeSet<&str> = BTreeSet::new();
        for e in &self.edges {
            let mat_count = edge_mat_faces.get(&(e.u, e.v)).map_or(0, Vec::len);
            let has_outer = e.provenance.iter().any(|p| p.source == SourceId::Outer);
            let has_hole = e
                .provenance
                .iter()
                .any(|p| matches!(p.source, SourceId::Hole(_)));
            let has_line = e
                .provenance
                .iter()
                .any(|p| matches!(p.source, SourceId::Line(_)));

            if has_hole && mat_count != 1 {
                return Err("Holes must not touch or cross another outline".into());
            }
            if has_outer && mat_count != 1 {
                return Err("Boundary edge does not bound material on exactly one side".into());
            }
            if has_line && mat_count == 0 {
                for &p in &e.provenance {
                    if matches!(p.source, SourceId::Line(_)) {
                        outside_lines.insert(self.semantic_name(p));
                    }
                }
            }
        }
        if !outside_lines.is_empty() {
            let names = outside_lines
                .into_iter()
                .map(|n| format!("'{n}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "The internal line must stay inside the fabric ({names})"
            ));
        }

        if mat_faces.is_empty() {
            return Err("Panel has no material region".into());
        }

        // Condition 4a: Connected material domain (BFS across edges shared by 2 material faces).
        let mut visited_faces = vec![false; mat_faces.len()];
        let mut queue = VecDeque::new();
        visited_faces[0] = true;
        queue.push_back(0usize);
        let mut visited_count = 1usize;
        while let Some(f) = queue.pop_front() {
            let tri = mat_faces[f];
            for k in 0..3 {
                let a = tri[k];
                let b = tri[(k + 1) % 3];
                if let Some(sharing) = edge_mat_faces.get(&(a.min(b), a.max(b))) {
                    for &nb in sharing {
                        if !visited_faces[nb] {
                            visited_faces[nb] = true;
                            visited_count += 1;
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }
        if visited_count != mat_faces.len() {
            return Err("Material domain is disconnected; holes must not split the panel".into());
        }

        // Condition 4b: Every vertex incident to >= 1 material face has ONE edge-connected material fan
        // (rejects non-manifold pinch vertices where holes touch each other or the outer contour).
        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); self.vertices.len()];
        for (f_idx, tri) in mat_faces.iter().enumerate() {
            for &v in tri {
                vert_faces[v].push(f_idx);
            }
        }
        for (v_idx, inc) in vert_faces.iter().enumerate() {
            if inc.len() <= 1 {
                continue;
            }
            let mut seen = BTreeSet::new();
            let mut q = VecDeque::new();
            seen.insert(inc[0]);
            q.push_back(inc[0]);
            while let Some(f) = q.pop_front() {
                let tri = mat_faces[f];
                // Edges of `tri` incident to `v_idx`.
                for &other in &tri {
                    if other == v_idx {
                        continue;
                    }
                    if let Some(sharing) = edge_mat_faces.get(&(v_idx.min(other), v_idx.max(other)))
                    {
                        for &nb in sharing {
                            if seen.insert(nb) {
                                q.push_back(nb);
                            }
                        }
                    }
                }
            }
            if seen.len() != inc.len() {
                return Err(
                    "Holes must not touch or cross another outline (non-manifold pinch vertex)"
                        .into(),
                );
            }
        }

        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Internal working structures and helpers
// ---------------------------------------------------------------------------

struct FlattenedSample {
    pos: DVec2,
    is_authored_anchor: bool,
    is_free_end: bool,
    is_interior_curve_sample: bool,
}

#[derive(Clone, Copy, Debug)]
struct LineRestore {
    orig_idx: usize,
    closed: bool,
    reversed: bool,
    rot: usize,
    seg_count: usize,
}

impl LineRestore {
    fn map_segment(&self, canon_seg: usize) -> (usize, bool) {
        if self.closed {
            let m = self.seg_count;
            if self.reversed {
                ((self.rot + m - 1 - canon_seg) % m, true)
            } else {
                ((self.rot + canon_seg) % m, false)
            }
        } else if self.reversed {
            (self.seg_count - 1 - canon_seg, true)
        } else {
            (canon_seg, false)
        }
    }
}

#[inline]
fn cmp_dvec2(a: DVec2, b: DVec2) -> std::cmp::Ordering {
    let norm = |x: f64| if x == 0.0 { 0.0 } else { x };
    norm(a.x)
        .total_cmp(&norm(b.x))
        .then_with(|| norm(a.y).total_cmp(&norm(b.y)))
}

fn cmp_sample_seq(a: &[FlattenedSample], b: &[FlattenedSample]) -> std::cmp::Ordering {
    for (sa, sb) in a.iter().zip(b.iter()) {
        let o = cmp_dvec2(sa.pos, sb.pos);
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

fn canonicalize_line_samples(
    mut samples: Vec<FlattenedSample>,
    closed: bool,
) -> (Vec<FlattenedSample>, bool, usize) {
    let m = samples.len();
    if m < 2 {
        return (samples, false, 0);
    }
    if !closed {
        let mut rev_is_smaller = false;
        for k in 0..m {
            match cmp_dvec2(samples[m - 1 - k].pos, samples[k].pos) {
                std::cmp::Ordering::Less => {
                    rev_is_smaller = true;
                    break;
                }
                std::cmp::Ordering::Greater => break,
                std::cmp::Ordering::Equal => {}
            }
        }
        if rev_is_smaller {
            samples.reverse();
            (samples, true, 0)
        } else {
            (samples, false, 0)
        }
    } else {
        let mut best_rev = false;
        let mut best_rot = 0usize;
        let get = |rev: bool, rot: usize, k: usize| -> DVec2 {
            let idx = if rev {
                (rot + m - k) % m
            } else {
                (rot + k) % m
            };
            samples[idx].pos
        };
        for rev in [false, true] {
            for rot in 0..m {
                if !rev && rot == 0 {
                    continue;
                }
                let mut smaller = false;
                for k in 0..m {
                    match cmp_dvec2(get(rev, rot, k), get(best_rev, best_rot, k)) {
                        std::cmp::Ordering::Less => {
                            smaller = true;
                            break;
                        }
                        std::cmp::Ordering::Greater => break,
                        std::cmp::Ordering::Equal => {}
                    }
                }
                if smaller {
                    best_rev = rev;
                    best_rot = rot;
                }
            }
        }
        let out = (0..m)
            .map(|k| {
                let idx = if best_rev {
                    (best_rot + m - k) % m
                } else {
                    (best_rot + k) % m
                };
                FlattenedSample {
                    pos: samples[idx].pos,
                    is_authored_anchor: samples[idx].is_authored_anchor,
                    is_free_end: samples[idx].is_free_end,
                    is_interior_curve_sample: samples[idx].is_interior_curve_sample,
                }
            })
            .collect();
        (out, best_rev, best_rot)
    }
}

fn flatten_internal_line_with_roles(line: &InternalLine) -> Result<Vec<FlattenedSample>, String> {
    if line.closed && line.points.len() < 3 {
        return Err("A closed internal shape needs at least 3 points".into());
    }
    if !(2..=MAX_INTERNAL_LINE_POINTS).contains(&line.points.len())
        || line.tangents.len() != line.points.len()
        || line
            .points
            .iter()
            .chain(&line.tangents)
            .any(|p| !p.is_finite())
    {
        return Err(format!(
            "Internal line requires 2..{MAX_INTERNAL_LINE_POINTS} finite points and matching finite tangents"
        ));
    }

    let n = line.points.len();
    let spans = if line.closed { n } else { n - 1 };
    let mut out = Vec::new();
    out.push(FlattenedSample {
        pos: line.points[0],
        is_authored_anchor: true,
        is_free_end: !line.closed,
        is_interior_curve_sample: false,
    });

    for i in 0..spans {
        let j = (i + 1) % n;
        let pts = curves::flatten(
            [
                line.points[i],
                line.points[i] + line.tangents[i],
                line.points[j] - line.tangents[j],
                line.points[j],
            ],
            curves::FLATNESS_M,
        )?;
        // Intermediate flattened curve samples.
        for &p in &pts[1..pts.len() - 1] {
            out.push(FlattenedSample {
                pos: p,
                is_authored_anchor: false,
                is_free_end: false,
                is_interior_curve_sample: true,
            });
        }
        // End anchor of this span (skip repeating anchor 0 on the closing span of a closed loop).
        if !line.closed || i + 1 < spans {
            out.push(FlattenedSample {
                pos: pts[pts.len() - 1],
                is_authored_anchor: true,
                is_free_end: !line.closed && (i + 1 == spans),
                is_interior_curve_sample: false,
            });
        }
        let effective_len = if line.closed {
            out.len() + 1
        } else {
            out.len()
        };
        if effective_len > MAX_LINE_SAMPLES {
            return Err("Internal line exceeds the sampling budget".into());
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
struct SourceSegmentChain {
    source: SourceId,
    segment_idx: usize,
    source_order: usize,
    kind: FeatureKind,
    verts: Vec<usize>,
}

#[derive(Clone, Debug)]
struct WorkingEdge {
    u: usize,
    v: usize,
    priority: u8,
    best_source_order: usize,
    best_segment_idx: usize,
    provenance: Vec<EdgeProvenance>,
}

fn check_vertex_budget(vertex_count: usize, max_vertices: usize) -> Result<(), String> {
    if vertex_count.saturating_add(4) > max_vertices {
        return Err("Internal constraints exceed meshing vertex budget".into());
    }
    Ok(())
}

fn count_active_vertices(source_paths: &[SourceSegmentChain]) -> usize {
    let mut active = BTreeSet::new();
    for sp in source_paths {
        for &v in &sp.verts {
            active.insert(v);
        }
    }
    active.len()
}

fn active_vertex_list(
    vertices: &[ArrangementVertex],
    source_paths: &[SourceSegmentChain],
) -> Vec<(usize, DVec2)> {
    let mut active = BTreeSet::new();
    for sp in source_paths {
        for &v in &sp.verts {
            active.insert(v);
        }
    }
    active.into_iter().map(|v| (v, vertices[v].pos)).collect()
}

type WorkingEdgeEntry = (u8, usize, usize, EdgeProvenance);

fn build_working_edges(source_paths: &[SourceSegmentChain]) -> Vec<WorkingEdge> {
    let mut map: BTreeMap<(usize, usize), Vec<WorkingEdgeEntry>> = BTreeMap::new();
    for sp in source_paths {
        for pair in sp.verts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a == b {
                continue;
            }
            let (u, v, direction) = if a < b {
                (a, b, EdgeDirection::Forward)
            } else {
                (b, a, EdgeDirection::Reverse)
            };
            map.entry((u, v)).or_default().push((
                sp.kind.priority(),
                sp.source_order,
                sp.segment_idx,
                EdgeProvenance {
                    source: sp.source,
                    segment_idx: sp.segment_idx,
                    direction,
                },
            ));
        }
    }

    let mut edges = Vec::with_capacity(map.len());
    for ((u, v), mut entries) in map {
        entries.sort_by_key(|&(prio, so, si, prov)| (Reverse(prio), so, si, prov));
        let (priority, best_source_order, best_segment_idx, _) = entries[0];
        let mut provenance: Vec<EdgeProvenance> = entries.into_iter().map(|e| e.3).collect();
        provenance.sort();
        provenance.dedup();
        edges.push(WorkingEdge {
            u,
            v,
            priority,
            best_source_order,
            best_segment_idx,
            provenance,
        });
    }
    edges
}

fn build_vertex_sources(
    num_vertices: usize,
    source_paths: &[SourceSegmentChain],
) -> Vec<BTreeSet<SourceId>> {
    let mut out = vec![BTreeSet::new(); num_vertices];
    for sp in source_paths {
        for &v in &sp.verts {
            out[v].insert(sp.source);
        }
    }
    out
}

fn build_vertex_source_segments(
    num_vertices: usize,
    source_paths: &[SourceSegmentChain],
) -> Vec<BTreeSet<(SourceId, usize)>> {
    let mut out = vec![BTreeSet::new(); num_vertices];
    for sp in source_paths {
        for &v in &sp.verts {
            out[v].insert((sp.source, sp.segment_idx));
        }
    }
    out
}

fn build_adjacency(num_vertices: usize, edges: &[WorkingEdge]) -> Vec<BTreeSet<usize>> {
    let mut adj = vec![BTreeSet::new(); num_vertices];
    for e in edges {
        adj[e.u].insert(e.v);
        adj[e.v].insert(e.u);
    }
    adj
}

/// Resolve `x` to its root in `remap` with a strict hop bound (`<= remap.len()`).
/// Returns an explicit error rather than looping forever if a cycle is ever present.
fn resolve_remap_root(mut x: usize, remap: &BTreeMap<usize, usize>) -> Result<usize, String> {
    let max_hops = remap.len();
    let mut hops = 0usize;
    while let Some(&next) = remap.get(&x) {
        if next == x {
            break;
        }
        hops += 1;
        if hops > max_hops {
            return Err("Cycle detected in planar arrangement vertex remap".into());
        }
        x = next;
    }
    Ok(x)
}

fn apply_vertex_remap(
    source_paths: &mut [SourceSegmentChain],
    remap: &BTreeMap<usize, usize>,
) -> Result<(), String> {
    if remap.is_empty() {
        return Ok(());
    }
    for sp in source_paths.iter_mut() {
        for v in &mut sp.verts {
            *v = resolve_remap_root(*v, remap)?;
        }
        sp.verts.dedup();
    }
    Ok(())
}

/// Resolve exact coincidences (`<= EXACT_COINCIDENCE_M = 1e-12 m`) among immovable vertices
/// before the snap loop:
/// - Any `Hole` vertex exactly coincident with `Outer` or another `Hole` is immediately rejected.
/// - Any immovable `Line` vertex (e.g. interior curve sample) exactly coincident with an `Outer`
///   or `Hole` vertex is deduplicated onto the immovable contour vertex without moving the contour.
/// - Two immovable `Line` vertices from distinct lines that are exactly coincident (`<= 1e-12 m`)
///   are canonically deduplicated; disjoint `Line` curve samples separated by `> 1e-12 m` are
///   never snapped Line-to-Line.
fn resolve_exact_immovable_coincidences(
    vertices: &[ArrangementVertex],
    source_paths: &mut [SourceSegmentChain],
) -> Result<(), String> {
    let active = active_vertex_list(vertices, source_paths);
    let grid = VertexGrid::from_vertices(&active, 2.0 * EPS_SNAP_M);
    let vert_sources = build_vertex_sources(vertices.len(), source_paths);

    let mut neighbors = Vec::new();
    let mut merge_pairs: Vec<(f64, usize, usize)> = Vec::new();
    for &(u, pos_u) in &active {
        if vertices[u].is_movable_anchor() {
            continue;
        }
        grid.query_radius(pos_u, EXACT_COINCIDENCE_M, &mut neighbors);
        for &v in &neighbors {
            if v <= u || vertices[v].is_movable_anchor() {
                continue;
            }
            let d = pos_u.distance(vertices[v].pos);
            if d > EXACT_COINCIDENCE_M {
                continue;
            }
            let shares_source = !vert_sources[u].is_disjoint(&vert_sources[v]);
            if shares_source {
                continue;
            }
            let involves_hole =
                vertices[u].kind == FeatureKind::Hole || vertices[v].kind == FeatureKind::Hole;
            let both_contour =
                vertices[u].kind != FeatureKind::Line && vertices[v].kind != FeatureKind::Line;
            if both_contour {
                if involves_hole {
                    return Err("Holes must not touch or cross another outline".into());
                }
                continue;
            }
            // Either Outer/Hole + immovable Line vertex, or two immovable Line vertices at <= 1e-12 m.
            merge_pairs.push((d, u, v));
        }
    }

    if merge_pairs.is_empty() {
        return Ok(());
    }

    merge_pairs.sort_by(|a, b| {
        a.0.total_cmp(&b.0).then_with(|| {
            let ka = (
                vertices[a.1].rep_key().min(vertices[a.2].rep_key()),
                vertices[a.1].rep_key().max(vertices[a.2].rep_key()),
            );
            let kb = (
                vertices[b.1].rep_key().min(vertices[b.2].rep_key()),
                vertices[b.1].rep_key().max(vertices[b.2].rep_key()),
            );
            ka.cmp(&kb)
        })
    });

    let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
    let mut cluster_sources = vert_sources;
    for (_, u, v) in merge_pairs {
        let ru = resolve_remap_root(u, &remap)?;
        let rv = resolve_remap_root(v, &remap)?;
        if ru == rv || !cluster_sources[ru].is_disjoint(&cluster_sources[rv]) {
            continue;
        }
        // Hard immutability invariant: never merge two contour vertices transitively.
        if vertices[ru].kind != FeatureKind::Line && vertices[rv].kind != FeatureKind::Line {
            if vertices[ru].kind == FeatureKind::Hole || vertices[rv].kind == FeatureKind::Hole {
                return Err("Holes must not touch or cross another outline".into());
            }
            continue;
        }
        let (winner, loser) = if vertices[ru].rep_key() <= vertices[rv].rep_key() {
            (ru, rv)
        } else {
            (rv, ru)
        };
        let moved_sources: Vec<SourceId> = cluster_sources[loser].iter().copied().collect();
        cluster_sources[winner].extend(moved_sources);
        remap.insert(loser, winner);
    }
    apply_vertex_remap(source_paths, &remap)?;
    Ok(())
}

/// Step 1: Deterministic vertex-vertex clustering for authored `Line` anchors only.
fn run_step1_vertex_clustering(
    vertices: &mut [ArrangementVertex],
    source_paths: &mut [SourceSegmentChain],
) -> Result<bool, String> {
    let active = active_vertex_list(vertices, source_paths);
    let grid = VertexGrid::from_vertices(&active, 2.0 * EPS_SNAP_M);
    let vert_sources = build_vertex_sources(vertices.len(), source_paths);

    // Collect all eligible unordered pairs `(u, v)` (`u < v`) with `dist <= EPS_SNAP_M` where
    // at least one endpoint is a movable authored Line anchor and the two vertices do not belong
    // to the same polyline source.
    let mut candidate_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut buf = Vec::new();
    for &(u, pos_u) in &active {
        if !vertices[u].is_movable_anchor() {
            continue;
        }
        grid.query_radius(pos_u, EPS_SNAP_M, &mut buf);
        for &v in &buf {
            if v == u {
                continue;
            }
            if pos_u.distance(vertices[v].pos) <= EPS_SNAP_M {
                let pair = (u.min(v), u.max(v));
                if vert_sources[pair.0].is_disjoint(&vert_sources[pair.1]) {
                    candidate_set.insert(pair);
                }
            }
        }
    }

    if candidate_set.is_empty() {
        return Ok(false);
    }

    let mut candidates: Vec<(f64, usize, usize)> = candidate_set
        .into_iter()
        .map(|(u, v)| (vertices[u].pos.distance(vertices[v].pos), u, v))
        .collect();

    // Sort globally by strict total order:
    // (dist asc, min(rep_key(u), rep_key(v)) asc, max(rep_key(u), rep_key(v)) asc).
    candidates.sort_by(|a, b| {
        let ka_u = vertices[a.1].rep_key();
        let ka_v = vertices[a.2].rep_key();
        let kb_u = vertices[b.1].rep_key();
        let kb_v = vertices[b.2].rep_key();
        a.0.total_cmp(&b.0)
            .then_with(|| ka_u.min(ka_v).cmp(&kb_u.min(kb_v)))
            .then_with(|| ka_u.max(ka_v).cmp(&kb_u.max(kb_v)))
    });

    // Union-find clusters tracking members and initial positions for cluster-radius bound.
    let mut parent: Vec<usize> = (0..vertices.len()).collect();
    let mut members: Vec<Vec<usize>> = (0..vertices.len()).map(|i| vec![i]).collect();
    let mut cluster_sources = vert_sources;
    let orig_pos: Vec<DVec2> = vertices.iter().map(|v| v.pos).collect();

    let find = |mut x: usize, parent: &[usize]| -> Result<usize, String> {
        let mut hops = 0usize;
        while parent[x] != x {
            hops += 1;
            if hops > parent.len() {
                return Err("Cycle detected in planar arrangement cluster parent".into());
            }
            x = parent[x];
        }
        Ok(x)
    };

    let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
    for (_, u, v) in candidates {
        let ru = find(u, &parent)?;
        let rv = find(v, &parent)?;
        if ru == rv {
            continue;
        }
        // Never merge two clusters that share a polyline source (keeps every line simple).
        if !cluster_sources[ru].is_disjoint(&cluster_sources[rv]) {
            continue;
        }
        let u_immovable = !vertices[ru].is_movable_anchor();
        let v_immovable = !vertices[rv].is_movable_anchor();
        // Hard immutability invariant: never merge two immovable vertices.
        if u_immovable && v_immovable {
            continue;
        }
        let (winner, loser) = if u_immovable {
            (ru, rv)
        } else if v_immovable {
            (rv, ru)
        } else if vertices[ru].rep_key() <= vertices[rv].rep_key() {
            (ru, rv)
        } else {
            (rv, ru)
        };

        // Maintain cluster radius <= 2 * EPS_SNAP_M around the fixed representative.
        let target_pos = vertices[winner].pos;
        if members[loser]
            .iter()
            .any(|&m| orig_pos[m].distance(target_pos) > 2.0 * EPS_SNAP_M)
        {
            continue;
        }

        // Verify moving every member of `loser` to `target_pos` does not invert/degenerate
        // or self-intersect its own source polyline.
        let mut safe = true;
        for &m in &members[loser] {
            if !move_preserves_polyline_simplicity(source_paths, vertices, m, target_pos) {
                safe = false;
                break;
            }
        }
        if !safe {
            continue;
        }

        // Commit cluster merge.
        parent[loser] = winner;
        let loser_members = std::mem::take(&mut members[loser]);
        for m in loser_members {
            vertices[m].pos = target_pos;
            members[winner].push(m);
        }
        let loser_sources: Vec<SourceId> = cluster_sources[loser].iter().copied().collect();
        cluster_sources[winner].extend(loser_sources);
        remap.insert(loser, winner);
    }

    if remap.is_empty() {
        return Ok(false);
    }
    apply_vertex_remap(source_paths, &remap)?;
    Ok(true)
}

/// Step 2: Deterministic unconnected-near-miss T-junction snap (ONE canonical target per vertex).
fn run_step2_t_junction_snap(
    vertices: &mut [ArrangementVertex],
    source_paths: &mut [SourceSegmentChain],
) -> Result<bool, String> {
    let working_edges = build_working_edges(source_paths);
    if working_edges.is_empty() {
        return Ok(false);
    }
    let seg_coords: Vec<(DVec2, DVec2)> = working_edges
        .iter()
        .map(|e| (vertices[e.u].pos, vertices[e.v].pos))
        .collect();
    let edge_grid = EdgeGrid::new(&seg_coords, 2.0 * EPS_SNAP_M);
    let adj = build_adjacency(vertices.len(), &working_edges);
    let vert_sources = build_vertex_sources(vertices.len(), source_paths);
    let vert_source_segs = build_vertex_source_segments(vertices.len(), source_paths);

    // Map each vertex to its incident working edge indices for the equal-priority tie-break.
    let mut vert_edges: Vec<Vec<usize>> = vec![Vec::new(); vertices.len()];
    for (idx, e) in working_edges.iter().enumerate() {
        vert_edges[e.u].push(idx);
        vert_edges[e.v].push(idx);
    }

    // Iterate eligible movable vertices in ascending `(source_order, vertex_index)` order.
    let mut active_movable: Vec<usize> = active_vertex_list(vertices, source_paths)
        .into_iter()
        .map(|(v, _)| v)
        .filter(|&v| vertices[v].is_movable_anchor() && !vertices[v].snapped)
        .collect();
    active_movable.sort_by_key(|&v| (vertices[v].source_order, vertices[v].vertex_index));

    let snapshot_pos: Vec<DVec2> = vertices.iter().map(|v| v.pos).collect();
    let mut candidate_edges = Vec::new();
    let mut edge_splits: BTreeMap<usize, Vec<(f64, usize)>> = BTreeMap::new();
    let mut snapped_to_edge: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut snaps: Vec<(usize, DVec2, usize, f64)> = Vec::new();

    for v in active_movable {
        let p = snapshot_pos[v];
        edge_grid.query_aabb(
            p - DVec2::splat(EPS_SNAP_M),
            p + DVec2::splat(EPS_SNAP_M),
            &mut candidate_edges,
        );

        struct SnapCandidate {
            dist: f64,
            rev_prio: Reverse<u8>,
            source_order: usize,
            segment_idx: usize,
            edge_idx: usize,
            t: f64,
            q: DVec2,
        }
        let mut best: Option<SnapCandidate> = None;
        let mut already_exact_on_edge = false;
        for &e_idx in &candidate_edges {
            let e = &working_edges[e_idx];
            // Unconnected near-miss filter:
            // 1. Not an endpoint of `e`.
            if v == e.u || v == e.v {
                continue;
            }
            // 2. Not already joined by an existing PSLG edge to either endpoint of `e`.
            if adj[v].contains(&e.u) || adj[v].contains(&e.v) {
                continue;
            }
            // 2b. Never T-snap onto a segment of the vertex's own polyline.
            if e.provenance
                .iter()
                .any(|prov| vert_sources[v].contains(&prov.source))
            {
                continue;
            }

            let a = snapshot_pos[e.u];
            let b = snapshot_pos[e.v];
            let d = b - a;
            let len2 = d.length_squared();
            if len2 <= 1e-24 {
                continue;
            }
            let t = (p - a).dot(d) / len2;
            if !(t > 0.0 && t < 1.0) {
                continue;
            }
            let q = a + d * t;
            if q.distance(a) <= EXACT_COINCIDENCE_M || q.distance(b) <= EXACT_COINCIDENCE_M {
                continue;
            }
            let dist = p.distance(q);
            // Step 2 requires strictly positive near-miss distance (> exact coincidence):
            // if `v` already lies exactly on some target segment `e` (dist <= EXACT_COINCIDENCE_M),
            // `v` is already an exact T-junction on `e` (not an unconnected near-miss) and must
            // NOT be yanked off `e` onto a different farther segment, nor marked `snapped` here;
            // Step 3 splits `e` at `v` without moving `v`.
            if dist <= EXACT_COINCIDENCE_M {
                already_exact_on_edge = true;
                break;
            }
            if dist > EPS_SNAP_M {
                continue;
            }
            // 3. Priority guard.
            if vertices[v].kind.priority() > e.priority {
                continue;
            }

            // 2c. Reject when any neighbour of `v` already lies on `e` (including mid-segment
            //     T-junctions on the same input segment, vertices already snapped to `e` in this
            //     pass, or a neighbour within EPS_SNAP_M of `e` at least as close as `v`).
            //     Prevents collapsing acute wedges across mid-segment T-junctions.
            let neighbor_on_target = adj[v].iter().any(|&nb| {
                if e.provenance
                    .iter()
                    .any(|prov| vert_source_segs[nb].contains(&(prov.source, prov.segment_idx)))
                {
                    return true;
                }
                if snapped_to_edge
                    .get(&e_idx)
                    .is_some_and(|set| set.contains(&nb))
                {
                    return true;
                }
                let nb_dist = point_segment_distance(snapshot_pos[nb], a, b);
                nb_dist <= EXACT_COINCIDENCE_M || (nb_dist <= EPS_SNAP_M && nb_dist <= dist)
            });
            if neighbor_on_target {
                continue;
            }

            // 4. Equal-priority mutual-oscillation tie-break:
            //    if priority(v) == priority(e) and an endpoint of `e` is within EPS_SNAP_M of
            //    any incident segment of `v`, only allow snapping when
            //    `(v.source_order, v.vertex_index) > (e.best_source_order, e.best_segment_idx)`.
            if vertices[v].kind.priority() == e.priority {
                let mutual = vert_edges[v].iter().any(|&inc_idx| {
                    let inc = &working_edges[inc_idx];
                    let p0 = snapshot_pos[inc.u];
                    let p1 = snapshot_pos[inc.v];
                    point_segment_distance(a, p0, p1) <= EPS_SNAP_M
                        || point_segment_distance(b, p0, p1) <= EPS_SNAP_M
                });
                if mutual
                    && (vertices[v].source_order, vertices[v].vertex_index)
                        <= (e.best_source_order, e.best_segment_idx)
                {
                    continue;
                }
            }

            // 5. Moving `v -> q` must not invert/degenerate an incident segment or create a
            //    self-intersection within `v`'s own source polyline.
            if !move_preserves_polyline_simplicity(source_paths, vertices, v, q) {
                continue;
            }

            let cand = SnapCandidate {
                dist,
                rev_prio: Reverse(e.priority),
                source_order: e.best_source_order,
                segment_idx: e.best_segment_idx,
                edge_idx: e_idx,
                t,
                q,
            };
            let better = match &best {
                None => true,
                Some(b) => cand
                    .dist
                    .total_cmp(&b.dist)
                    .then_with(|| cand.rev_prio.cmp(&b.rev_prio))
                    .then_with(|| cand.source_order.cmp(&b.source_order))
                    .then_with(|| cand.segment_idx.cmp(&b.segment_idx))
                    .is_lt(),
            };
            if better {
                best = Some(cand);
            }
        }

        if !already_exact_on_edge && let Some(b) = best {
            snapped_to_edge.entry(b.edge_idx).or_default().insert(v);
            snaps.push((v, b.q, b.edge_idx, b.t));
        }
    }

    if snaps.is_empty() {
        return Ok(false);
    }

    // Apply canonical snaps and deduplicate co-located splits on the same target edge.
    // Maintain `cluster_sources` so merging a vertex of polyline `L` into an existing split
    // vertex `target_v` prevents another vertex of `L` from also merging into `target_v` (which
    // would close an open polyline into a pinch loop), and re-check simplicity against the
    // updated vertex coordinates as each snap commits.
    let mut cluster_sources = vert_sources;
    let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
    let mut applied_any = false;
    for (v, q, e_idx, t) in snaps {
        let mut merged_into = None;
        if let Some(existing) = edge_splits.get(&e_idx) {
            for &(_, prev_v) in existing {
                let target_pos = vertices[prev_v].pos;
                if target_pos.distance(q) <= EPS_MERGE_M
                    && cluster_sources[v].is_disjoint(&cluster_sources[prev_v])
                    && move_preserves_polyline_simplicity(source_paths, vertices, v, target_pos)
                {
                    merged_into = Some(prev_v);
                    break;
                }
            }
        }
        if let Some(target_v) = merged_into {
            vertices[v].pos = vertices[target_v].pos;
            vertices[v].snapped = true;
            let v_sources: Vec<SourceId> = cluster_sources[v].iter().copied().collect();
            cluster_sources[target_v].extend(v_sources);
            remap.insert(v, target_v);
            applied_any = true;
        } else if move_preserves_polyline_simplicity(source_paths, vertices, v, q) {
            vertices[v].pos = q;
            vertices[v].snapped = true;
            edge_splits.entry(e_idx).or_default().push((t, v));
            applied_any = true;
        }
    }

    if !applied_any {
        return Ok(false);
    }

    apply_edge_splits(source_paths, &working_edges, &edge_splits);
    apply_vertex_remap(source_paths, &remap)?;
    Ok(true)
}

/// Step 3 & 4: Segment-segment intersections, collinear overlaps, and atomic edge splitting.
fn run_step3_intersections_and_collinear(
    vertices: &mut Vec<ArrangementVertex>,
    initial_pos: &[DVec2],
    source_paths: &mut [SourceSegmentChain],
    max_vertices: usize,
    allow_zero_dist_contour_split: bool,
) -> Result<bool, String> {
    let working_edges = build_working_edges(source_paths);
    if working_edges.len() < 2 {
        return Ok(false);
    }

    let seg_coords: Vec<(DVec2, DVec2)> = working_edges
        .iter()
        .map(|e| (vertices[e.u].pos, vertices[e.v].pos))
        .collect();
    let edge_grid = EdgeGrid::new(&seg_coords, 2.0 * EPS_SNAP_M);
    let pairs =
        edge_grid.try_candidate_pairs(&seg_coords, EPS_SNAP_M, MAX_CANDIDATE_SEGMENT_PAIRS)?;
    if pairs.is_empty() {
        return Ok(false);
    }

    let sin_collinear_limit = MIN_JUNCTION_ANGLE_DEG.to_radians().sin();
    let mut edge_splits: BTreeMap<usize, Vec<(f64, usize)>> = BTreeMap::new();
    let mut vertex_remap: BTreeMap<usize, usize> = BTreeMap::new();
    let mut remap_targets: BTreeSet<usize> = BTreeSet::new();
    let mut moved_in_pass: BTreeSet<usize> = BTreeSet::new();
    let mut moved_onto_contour: BTreeSet<usize> = BTreeSet::new();
    let mut split_vertices_in_pass: BTreeSet<usize> = BTreeSet::new();
    let mut any_change = false;

    // Collect non-collinear candidate pairs for Phase 3C (after exact vertex-on-segment touches).
    let mut non_collinear_pairs: Vec<(usize, usize)> = Vec::new();
    let snapshot_pos: Vec<DVec2> = vertices.iter().map(|v| v.pos).collect();
    let vert_sources = build_vertex_sources(vertices.len(), source_paths);
    let mut cluster_sources = vert_sources.clone();

    for (seg_i, seg_j) in pairs {
        let e_i = &working_edges[seg_i];
        let e_j = &working_edges[seg_j];
        let a = snapshot_pos[e_i.u];
        let b = snapshot_pos[e_i.v];
        let c = snapshot_pos[e_j.u];
        let d = snapshot_pos[e_j.v];

        // Quick padded AABB rejection.
        let lo_i = a.min(b);
        let hi_i = a.max(b);
        let lo_j = c.min(d);
        let hi_j = c.max(d);
        if lo_i.x > hi_j.x + EPS_SNAP_M
            || lo_j.x > hi_i.x + EPS_SNAP_M
            || lo_i.y > hi_j.y + EPS_SNAP_M
            || lo_j.y > hi_i.y + EPS_SNAP_M
        {
            continue;
        }

        let r = b - a;
        let s = d - c;
        let len_r = r.length();
        let len_s = s.length();
        if len_r <= 1e-15 || len_s <= 1e-15 {
            continue;
        }

        let cross = r.perp_dot(s);
        let sin_theta = cross.abs() / (len_r * len_s);

        // Case A: Collinear / near-collinear overlap check.
        let mut handled_collinear = false;
        if sin_theta < sin_collinear_limit {
            // Choose the higher-priority supporting segment `hi_idx` vs `lo_idx`.
            let key_i = (
                Reverse(e_i.priority),
                e_i.best_source_order,
                e_i.best_segment_idx,
            );
            let key_j = (
                Reverse(e_j.priority),
                e_j.best_source_order,
                e_j.best_segment_idx,
            );
            let (hi_idx, lo_idx) = if key_i <= key_j {
                (seg_i, seg_j)
            } else {
                (seg_j, seg_i)
            };
            let e_hi = &working_edges[hi_idx];
            let e_lo = &working_edges[lo_idx];
            let p0 = snapshot_pos[e_hi.u];
            let p1 = snapshot_pos[e_hi.v];
            let q0 = snapshot_pos[e_lo.u];
            let q1 = snapshot_pos[e_lo.v];
            let len_hi = p0.distance(p1);
            let dir_hi = (p1 - p0) / len_hi;

            let u0 = (q0 - p0).dot(dir_hi);
            let u1 = (q1 - p0).dot(dir_hi);
            let s0 = u0.min(u1).max(0.0);
            let s1 = u0.max(u1).min(len_hi);

            if s1 - s0 > MIN_COLLINEAR_OVERLAP_M {
                let du = u1 - u0;
                if du.abs() > MIN_COLLINEAR_OVERLAP_M {
                    let alpha0 = ((s0 - u0) / du).clamp(0.0, 1.0);
                    let alpha1 = ((s1 - u0) / du).clamp(0.0, 1.0);
                    let dist0 = q0.lerp(q1, alpha0).distance(p0 + dir_hi * s0);
                    let dist1 = q0.lerp(q1, alpha1).distance(p0 + dir_hi * s1);
                    let max_perp = dist0.max(dist1);

                    // Exact collinear overlap among immovable contour segments (<= EXACT_COINCIDENCE_M):
                    // any Hole overlapping Outer or another Hole is rejected immediately without
                    // ever bending contour geometry.
                    let both_immovable_exact = e_hi.priority >= FeatureKind::Hole.priority()
                        && e_lo.priority >= FeatureKind::Hole.priority()
                        && max_perp <= EXACT_COINCIDENCE_M;

                    if both_immovable_exact {
                        let involves_hole = e_hi
                            .provenance
                            .iter()
                            .chain(&e_lo.provenance)
                            .any(|p| matches!(p.source, SourceId::Hole(_)));
                        let distinct_contours = e_hi.provenance.iter().any(|pi| {
                            !matches!(pi.source, SourceId::Line(_))
                                && e_lo.provenance.iter().any(|pj| {
                                    !matches!(pj.source, SourceId::Line(_))
                                        && pi.source != pj.source
                                })
                        });
                        if involves_hole && distinct_contours {
                            return Err("Holes must not touch or cross another outline".into());
                        }
                    }

                    let lo_is_line = e_lo.priority == FeatureKind::Line.priority();

                    if (lo_is_line && max_perp <= EPS_SNAP_M) || both_immovable_exact {
                        handled_collinear = true;
                        // If either endpoint of `e_hi` already moved/remapped earlier in this pass,
                        // defer this pair to the next pass (which sees updated coordinates) so
                        // `vertex_remap` remains strictly acyclic and never projects onto stale ends.
                        if moved_in_pass.contains(&e_hi.u) || moved_in_pass.contains(&e_hi.v) {
                            continue;
                        }
                        let hi_is_contour = e_hi.priority >= FeatureKind::Hole.priority();

                        // Project/split lower-priority endpoints onto higher-priority supporting segment.
                        for &w in &[e_lo.u, e_lo.v] {
                            if w == e_hi.u || w == e_hi.v {
                                continue;
                            }
                            if moved_in_pass.contains(&w) || vertex_remap.contains_key(&w) {
                                continue;
                            }
                            let uw = (snapshot_pos[w] - p0).dot(dir_hi);
                            let perp = (snapshot_pos[w] - p0).perp_dot(dir_hi).abs();
                            if uw < -EPS_SNAP_M || uw > len_hi + EPS_SNAP_M || perp > EPS_SNAP_M {
                                continue;
                            }
                            let t_clamped = (uw / len_hi).clamp(0.0, 1.0);
                            let proj = p0 + dir_hi * (t_clamped * len_hi);

                            // A vertex already chosen as a remap target or split point in this pass
                            // stays frozen for the rest of this pass, guaranteeing strict acyclicity.
                            let is_frozen =
                                remap_targets.contains(&w) || split_vertices_in_pass.contains(&w);

                            // Who is allowed to move here?
                            // - Authored movable Line anchor (if not yet snapped and not frozen).
                            // - Interior curve sample ONLY onto Outer/Hole (`hi_is_contour`), at most once (`!snapped`).
                            let can_move = !is_frozen
                                && (vertices[w].is_movable_anchor()
                                    || (hi_is_contour && vertices[w].is_interior_curve_sample))
                                && !vertices[w].snapped;

                            if can_move {
                                // Check whether `proj` lands at an endpoint of `e_hi`, trying the
                                // closer endpoint first when both are within EPS_SNAP_M.
                                let mut end_cands =
                                    [(proj.distance(p0), e_hi.u), (proj.distance(p1), e_hi.v)];
                                end_cands.sort_by(|a, b| {
                                    a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1))
                                });
                                let mut remapped = false;
                                for &(end_dist, raw_target) in &end_cands {
                                    if end_dist > EPS_SNAP_M {
                                        continue;
                                    }
                                    let target = resolve_remap_root(raw_target, &vertex_remap)?;
                                    if target == w
                                        || moved_in_pass.contains(&target)
                                        || !cluster_sources[w].is_disjoint(&cluster_sources[target])
                                    {
                                        continue;
                                    }
                                    let target_pos = vertices[target].pos;
                                    if proj.distance(target_pos) <= EPS_SNAP_M
                                        && (snapshot_pos[w].distance(target_pos)
                                            <= EXACT_COINCIDENCE_M
                                            || move_preserves_polyline_simplicity(
                                                source_paths,
                                                vertices,
                                                w,
                                                target_pos,
                                            ))
                                    {
                                        vertices[w].pos = target_pos;
                                        vertices[w].snapped = true;
                                        let w_sources: Vec<SourceId> =
                                            cluster_sources[w].iter().copied().collect();
                                        cluster_sources[target].extend(w_sources);
                                        vertex_remap.insert(w, target);
                                        remap_targets.insert(target);
                                        moved_in_pass.insert(w);
                                        any_change = true;
                                        remapped = true;
                                        break;
                                    }
                                }
                                if remapped {
                                    continue;
                                }
                                if t_clamped > 0.0
                                    && t_clamped < 1.0
                                    && proj.distance(p0) > EXACT_COINCIDENCE_M
                                    && proj.distance(p1) > EXACT_COINCIDENCE_M
                                {
                                    if perp > 0.0 {
                                        if move_preserves_polyline_simplicity(
                                            source_paths,
                                            vertices,
                                            w,
                                            proj,
                                        ) {
                                            vertices[w].pos = proj;
                                            vertices[w].snapped = true;
                                            moved_in_pass.insert(w);
                                            if hi_is_contour {
                                                moved_onto_contour.insert(w);
                                            }
                                            edge_splits
                                                .entry(hi_idx)
                                                .or_default()
                                                .push((t_clamped, w));
                                            split_vertices_in_pass.insert(w);
                                            remap_targets.insert(e_hi.u);
                                            remap_targets.insert(e_hi.v);
                                            any_change = true;
                                        }
                                    } else {
                                        // Already exactly collinear on `e_hi` interior (perp == 0.0):
                                        // split `e_hi` without perturbing `w`.
                                        edge_splits.entry(hi_idx).or_default().push((t_clamped, w));
                                        split_vertices_in_pass.insert(w);
                                        any_change = true;
                                    }
                                }
                            } else if perp <= EXACT_COINCIDENCE_M {
                                // Immovable or already-snapped collinear vertex:
                                // deduplicate exact (<= 1e-12 m) endpoint coincidences for Line
                                // vertices, or record an interior topological split on `e_hi`.
                                let mut remapped = false;
                                if !is_frozen && vertices[w].kind == FeatureKind::Line {
                                    let mut end_cands = [
                                        (snapshot_pos[w].distance(p0), e_hi.u),
                                        (snapshot_pos[w].distance(p1), e_hi.v),
                                    ];
                                    end_cands.sort_by(|a, b| {
                                        a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1))
                                    });
                                    for &(end_dist, raw_target) in &end_cands {
                                        if end_dist > EXACT_COINCIDENCE_M {
                                            continue;
                                        }
                                        let target = resolve_remap_root(raw_target, &vertex_remap)?;
                                        if target != w
                                            && !moved_in_pass.contains(&target)
                                            && cluster_sources[w]
                                                .is_disjoint(&cluster_sources[target])
                                        {
                                            let w_sources: Vec<SourceId> =
                                                cluster_sources[w].iter().copied().collect();
                                            cluster_sources[target].extend(w_sources);
                                            vertex_remap.insert(w, target);
                                            remap_targets.insert(target);
                                            moved_in_pass.insert(w);
                                            any_change = true;
                                            remapped = true;
                                            break;
                                        }
                                    }
                                }
                                if !remapped
                                    && t_clamped > 0.0
                                    && t_clamped < 1.0
                                    && snapshot_pos[w].distance(p0) > EXACT_COINCIDENCE_M
                                    && snapshot_pos[w].distance(p1) > EXACT_COINCIDENCE_M
                                {
                                    // Already collinear on `e_hi` — record topological split without moving `w`.
                                    edge_splits.entry(hi_idx).or_default().push((t_clamped, w));
                                    split_vertices_in_pass.insert(w);
                                    any_change = true;
                                }
                            }
                        }

                        // Record splits on `e_lo` at any endpoint of `e_hi` that lies inside `e_lo`.
                        // For Line-to-Line pairs:
                        // - If `h_end` is an un-snapped movable authored `Line` anchor within
                        //   EPS_SNAP_M of `e_lo` (e.g. after a Step-2 snap created a near-collinear
                        //   overlap), project `h_end` onto `e_lo` and split `e_lo` without bending
                        //   `e_lo`.
                        // - If `h_end` is immovable (e.g. interior curve sample), require exact
                        //   collinearity (`<= EXACT_COINCIDENCE_M`) so disjoint curved lines never
                        //   splice into each other; only Outer/Hole onto Line allows up to EPS_SNAP_M.
                        if !moved_in_pass.contains(&e_lo.u) && !moved_in_pass.contains(&e_lo.v) {
                            let h_tol = if hi_is_contour && lo_is_line {
                                EPS_SNAP_M
                            } else {
                                EXACT_COINCIDENCE_M
                            };
                            let len_lo = q0.distance(q1);
                            let dir_lo = (q1 - q0) / len_lo;
                            for &h_end in &[e_hi.u, e_hi.v] {
                                if h_end == e_lo.u || h_end == e_lo.v {
                                    continue;
                                }
                                if moved_in_pass.contains(&h_end)
                                    || vertex_remap.contains_key(&h_end)
                                {
                                    continue;
                                }
                                if e_lo.provenance.iter().any(|p| {
                                    matches!(p.source, SourceId::Line(_))
                                        && cluster_sources[h_end].contains(&p.source)
                                }) {
                                    continue;
                                }
                                let u_h = (snapshot_pos[h_end] - q0).dot(dir_lo);
                                let perp_h = (snapshot_pos[h_end] - q0).perp_dot(dir_lo).abs();
                                let t_lo = u_h / len_lo;
                                if t_lo > 0.0
                                    && t_lo < 1.0
                                    && snapshot_pos[h_end].distance(q0) > EXACT_COINCIDENCE_M
                                    && snapshot_pos[h_end].distance(q1) > EXACT_COINCIDENCE_M
                                {
                                    let h_frozen = remap_targets.contains(&h_end)
                                        || split_vertices_in_pass.contains(&h_end);
                                    if perp_h <= h_tol {
                                        edge_splits.entry(lo_idx).or_default().push((t_lo, h_end));
                                        split_vertices_in_pass.insert(h_end);
                                        any_change = true;
                                    } else if !hi_is_contour
                                        && lo_is_line
                                        && perp_h <= EPS_SNAP_M
                                        && !h_frozen
                                        && vertices[h_end].is_movable_anchor()
                                    {
                                        let proj_h = q0 + dir_lo * u_h;
                                        if proj_h.distance(q0) > EXACT_COINCIDENCE_M
                                            && proj_h.distance(q1) > EXACT_COINCIDENCE_M
                                            && move_preserves_polyline_simplicity(
                                                source_paths,
                                                vertices,
                                                h_end,
                                                proj_h,
                                            )
                                        {
                                            vertices[h_end].pos = proj_h;
                                            vertices[h_end].snapped = true;
                                            moved_in_pass.insert(h_end);
                                            split_vertices_in_pass.insert(h_end);
                                            remap_targets.insert(e_lo.u);
                                            remap_targets.insert(e_lo.v);
                                            edge_splits
                                                .entry(lo_idx)
                                                .or_default()
                                                .push((t_lo, h_end));
                                            any_change = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if handled_collinear {
            continue;
        }

        // Defer non-collinear crossing pairs to Phase 3C after exact vertex-on-segment touches.
        // Segments already sharing a vertex handle cannot cross properly at a second point.
        if e_i.u == e_j.u || e_i.u == e_j.v || e_i.v == e_j.u || e_i.v == e_j.v {
            continue;
        }
        if sin_theta <= PARALLEL_SIN_TOL {
            continue;
        }
        non_collinear_pairs.push((seg_i, seg_j));
    }

    // Phase 3B: Explicit physical `<= EXACT_COINCIDENCE_M` vertex-on-segment touches.
    // Closes the blind spot where Step 2 skips `dist <= EXACT_COINCIDENCE_M` while Case B's
    // dimensionless parameter tolerance `|u| <= 1e-12` misses physical distances in
    // `(1e-12 * |s| * sin θ, 1e-12 m]`, and handles immovable vertices (Outer reflex corner,
    // Hole corner, interior curve sample) touching a Line segment interior within `1e-12 m`.
    let adj = build_adjacency(vertices.len(), &working_edges);
    let mut active_verts: Vec<usize> = active_vertex_list(vertices, source_paths)
        .into_iter()
        .map(|(v, _)| v)
        .collect();
    active_verts.sort_by_key(|&v| (vertices[v].rep_key(), v));

    let mut exact_touch_splits: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut touch_edges = Vec::new();
    for v in active_verts {
        if moved_in_pass.contains(&v) || vertex_remap.contains_key(&v) {
            continue;
        }
        let p = snapshot_pos[v];
        edge_grid.query_aabb(
            p - DVec2::splat(EXACT_COINCIDENCE_M),
            p + DVec2::splat(EXACT_COINCIDENCE_M),
            &mut touch_edges,
        );

        struct InteriorTouch {
            e_idx: usize,
            e_priority: u8,
            e_is_contour: bool,
            best_source_order: usize,
            best_segment_idx: usize,
            dist: f64,
            perp: f64,
            t: f64,
            q: DVec2,
        }
        let mut interior_touches: Vec<InteriorTouch> = Vec::new();
        let v_is_contour = cluster_sources[v]
            .iter()
            .any(|s| !matches!(s, SourceId::Line(_)));
        let v_has_hole = cluster_sources[v]
            .iter()
            .any(|s| matches!(s, SourceId::Hole(_)));
        let mut remapped_v = false;

        for &e_idx in &touch_edges {
            let e = &working_edges[e_idx];
            if v == e.u || v == e.v {
                continue;
            }
            if adj[v].contains(&e.u) || adj[v].contains(&e.v) {
                continue;
            }
            if moved_in_pass.contains(&e.u)
                || moved_in_pass.contains(&e.v)
                || vertex_remap.contains_key(&e.u)
                || vertex_remap.contains_key(&e.v)
            {
                continue;
            }
            if e.provenance
                .iter()
                .any(|prov| cluster_sources[v].contains(&prov.source))
            {
                continue;
            }

            let a = snapshot_pos[e.u];
            let b = snapshot_pos[e.v];
            let d = b - a;
            let len2 = d.length_squared();
            if len2 <= 1e-24 {
                continue;
            }
            let len = len2.sqrt();
            let t_raw = (p - a).dot(d) / len2;
            let t_clamped = t_raw.clamp(0.0, 1.0);
            let q = a + d * t_clamped;
            let dist = p.distance(q);
            if dist > EXACT_COINCIDENCE_M {
                continue;
            }
            let perp = (p - a).perp_dot(d).abs() / len;

            let e_is_contour = e.priority >= FeatureKind::Hole.priority();
            let e_has_hole = e
                .provenance
                .iter()
                .any(|pr| matches!(pr.source, SourceId::Hole(_)));

            if v_is_contour && e_is_contour {
                if v_has_hole || e_has_hole {
                    return Err("Holes must not touch or cross another outline".into());
                }
                continue;
            }

            if q.distance(a) <= EXACT_COINCIDENCE_M || q.distance(b) <= EXACT_COINCIDENCE_M {
                // Exact vertex-to-endpoint coincidence: canonically deduplicate without moving
                // any Outer/Hole contour vertex.
                let raw_end = if p.distance(a) <= p.distance(b) {
                    e.u
                } else {
                    e.v
                };
                // Since `p.distance(q) <= EXACT_COINCIDENCE_M` and `q.distance(end) <= EXACT_COINCIDENCE_M`,
                // `p.distance(end)` can be up to `sqrt(2) * EXACT_COINCIDENCE_M`.
                let end_tol = 2.0 * EXACT_COINCIDENCE_M;
                if p.distance(snapshot_pos[raw_end]) > end_tol {
                    continue;
                }
                let rv = resolve_remap_root(v, &vertex_remap)?;
                let re = resolve_remap_root(raw_end, &vertex_remap)?;
                if rv == re || !cluster_sources[rv].is_disjoint(&cluster_sources[re]) {
                    continue;
                }
                let rv_contour = cluster_sources[rv]
                    .iter()
                    .any(|s| !matches!(s, SourceId::Line(_)));
                let re_contour = cluster_sources[re]
                    .iter()
                    .any(|s| !matches!(s, SourceId::Line(_)));
                if rv_contour && re_contour {
                    if cluster_sources[rv]
                        .iter()
                        .chain(&cluster_sources[re])
                        .any(|s| matches!(s, SourceId::Hole(_)))
                    {
                        return Err("Holes must not touch or cross another outline".into());
                    }
                    continue;
                }
                let (winner, loser) = if rv_contour {
                    (rv, re)
                } else if re_contour {
                    (re, rv)
                } else if vertices[rv].rep_key() <= vertices[re].rep_key() {
                    (rv, re)
                } else {
                    (re, rv)
                };
                let loser_frozen = remap_targets.contains(&loser)
                    || split_vertices_in_pass.contains(&loser)
                    || moved_in_pass.contains(&loser)
                    || vertex_remap.contains_key(&loser);
                if !loser_frozen && !moved_in_pass.contains(&winner) {
                    let target_pos = vertices[winner].pos;
                    if vertices[loser].pos.distance(target_pos) <= end_tol
                        && (vertices[loser].pos.distance(target_pos) == 0.0
                            || move_preserves_polyline_simplicity(
                                source_paths,
                                vertices,
                                loser,
                                target_pos,
                            ))
                    {
                        vertices[loser].pos = target_pos;
                        let moved_sources: Vec<SourceId> =
                            cluster_sources[loser].iter().copied().collect();
                        cluster_sources[winner].extend(moved_sources);
                        vertex_remap.insert(loser, winner);
                        remap_targets.insert(winner);
                        moved_in_pass.insert(loser);
                        any_change = true;
                        if loser == v {
                            remapped_v = true;
                            break;
                        }
                    }
                }
                continue;
            }

            if t_raw > 0.0 && t_raw < 1.0 {
                interior_touches.push(InteriorTouch {
                    e_idx,
                    e_priority: e.priority,
                    e_is_contour,
                    best_source_order: e.best_source_order,
                    best_segment_idx: e.best_segment_idx,
                    dist,
                    perp,
                    t: t_raw,
                    q,
                });
            }
        }

        if remapped_v || interior_touches.is_empty() {
            continue;
        }

        // Order touches canonically, preferring contour edges first so Outer/Hole never bends.
        interior_touches.sort_by(|a, b| {
            Reverse(a.e_priority)
                .cmp(&Reverse(b.e_priority))
                .then_with(|| a.dist.total_cmp(&b.dist))
                .then_with(|| a.best_source_order.cmp(&b.best_source_order))
                .then_with(|| a.best_segment_idx.cmp(&b.best_segment_idx))
        });

        let is_frozen = remap_targets.contains(&v) || split_vertices_in_pass.contains(&v);
        let top = &interior_touches[0];
        // When `perp == 0.0`, `v` already lies exactly on the supporting line of `e` (any tiny
        // `dist` is pure along-edge f64 rounding of `a + d * t`), so do NOT project or mark `snapped`.
        let can_project_v = top.perp > 0.0
            && top.dist > 0.0
            && !is_frozen
            && (vertices[v].is_movable_anchor() || (top.e_is_contour && !v_is_contour))
            && move_preserves_polyline_simplicity(source_paths, vertices, v, top.q);

        if can_project_v {
            let e_top = &working_edges[top.e_idx];
            vertices[v].pos = top.q;
            vertices[v].snapped = true;
            moved_in_pass.insert(v);
            if top.e_is_contour {
                moved_onto_contour.insert(v);
            }
            split_vertices_in_pass.insert(v);
            remap_targets.insert(e_top.u);
            remap_targets.insert(e_top.v);
            edge_splits.entry(top.e_idx).or_default().push((top.t, v));
            exact_touch_splits.insert((top.e_idx, v));
            any_change = true;
        } else {
            for touch in &interior_touches {
                // Split any Line edge at `v` without moving `v`, or split an Outer/Hole edge
                // when `perp == 0.0` (or `dist == 0.0` on the stall-recovery retry, where `v`
                // already equals its exact floating-point projection `a + d * t` and any tiny
                // `perp` is irreducible 1-ULP rounding on a slanted segment).
                if !touch.e_is_contour
                    || touch.perp == 0.0
                    || (allow_zero_dist_contour_split && touch.dist == 0.0)
                {
                    edge_splits
                        .entry(touch.e_idx)
                        .or_default()
                        .push((touch.t, v));
                    exact_touch_splits.insert((touch.e_idx, v));
                    split_vertices_in_pass.insert(v);
                    any_change = true;
                }
            }
        }
    }

    // Phase 3C (Case B): Proper / endpoint intersections (`|r x s| > 1e-12 * |r| * |s|`)
    // for pairs whose endpoints did not move or already split in Phases 3A/3B.
    struct CrossingEvent {
        seg_i: usize,
        seg_j: usize,
        max_prio: u8,
        pos: DVec2,
    }
    let mut crossings: Vec<CrossingEvent> = Vec::new();
    for (seg_i, seg_j) in non_collinear_pairs {
        let e_i = &working_edges[seg_i];
        let e_j = &working_edges[seg_j];
        if moved_in_pass.contains(&e_i.u)
            || moved_in_pass.contains(&e_i.v)
            || moved_in_pass.contains(&e_j.u)
            || moved_in_pass.contains(&e_j.v)
            || vertex_remap.contains_key(&e_i.u)
            || vertex_remap.contains_key(&e_i.v)
            || vertex_remap.contains_key(&e_j.u)
            || vertex_remap.contains_key(&e_j.v)
        {
            continue;
        }
        if exact_touch_splits.contains(&(seg_i, e_j.u))
            || exact_touch_splits.contains(&(seg_i, e_j.v))
            || exact_touch_splits.contains(&(seg_j, e_i.u))
            || exact_touch_splits.contains(&(seg_j, e_i.v))
        {
            continue;
        }
        let a = snapshot_pos[e_i.u];
        let b = snapshot_pos[e_i.v];
        let c = snapshot_pos[e_j.u];
        let d = snapshot_pos[e_j.v];
        if let Some(p) = canonical_segment_intersection(a, b, c, d) {
            crossings.push(CrossingEvent {
                seg_i,
                seg_j,
                max_prio: e_i.priority.max(e_j.priority),
                pos: p,
            });
        }
    }

    // Bind and cluster Case B intersections in canonical order:
    // process higher-priority contour crossings first (so contour coordinates stay exact if
    // clustered within EPS_MERGE_M with a Line-Line crossing), then `(seg_i, seg_j)`.
    if !crossings.is_empty() {
        crossings.sort_by_key(|c| (Reverse(c.max_prio), c.seg_i, c.seg_j));

        let active_existing = active_vertex_list(vertices, source_paths);
        let existing_grid = VertexGrid::from_vertices(&active_existing, 2.0 * EPS_SNAP_M);
        let mut new_grid = VertexGrid::new(2.0 * EPS_SNAP_M);
        let mut nearby_buf = Vec::new();
        let next_source_order = source_paths
            .iter()
            .map(|sp| sp.source_order)
            .max()
            .unwrap_or(0)
            + 1;
        let mut derived_counter = vertices.iter().filter(|v| v.is_derived_crossing).count();

        for ev in crossings {
            let e_i = &working_edges[ev.seg_i];
            let e_j = &working_edges[ev.seg_j];
            let (ai, bi) = (snapshot_pos[e_i.u], snapshot_pos[e_i.v]);
            let (aj, bj) = (snapshot_pos[e_j.u], snapshot_pos[e_j.v]);
            let i_is_contour = e_i.priority >= FeatureKind::Hole.priority();
            let j_is_contour = e_j.priority >= FeatureKind::Hole.priority();

            // Helper: binding to vertex `w` must NEVER bend an Outer or Hole segment off its line,
            // must not bind to a remapped-away vertex, and must not create a self-pinch on a Line's
            // own polyline.
            let can_bind_geometry = |w: usize, vertices: &[ArrangementVertex]| -> bool {
                if vertex_remap.contains_key(&w) {
                    return false;
                }
                let pw = vertices[w].pos;
                if i_is_contour
                    && w != e_i.u
                    && w != e_i.v
                    && point_segment_distance(pw, ai, bi) > EXACT_COINCIDENCE_M
                {
                    return false;
                }
                if j_is_contour
                    && w != e_j.u
                    && w != e_j.v
                    && point_segment_distance(pw, aj, bj) > EXACT_COINCIDENCE_M
                {
                    return false;
                }
                // Avoid binding a crossing to a non-incident existing vertex of the SAME line.
                if w < vert_sources.len() {
                    if w != e_i.u
                        && w != e_i.v
                        && e_i.provenance.iter().any(|p| {
                            matches!(p.source, SourceId::Line(_))
                                && vert_sources[w].contains(&p.source)
                        })
                    {
                        return false;
                    }
                    if w != e_j.u
                        && w != e_j.v
                        && e_j.provenance.iter().any(|p| {
                            matches!(p.source, SourceId::Line(_))
                                && vert_sources[w].contains(&p.source)
                        })
                    {
                        return false;
                    }
                }
                true
            };

            let can_bind_to = |w: usize, vertices: &[ArrangementVertex]| -> bool {
                !moved_in_pass.contains(&w) && can_bind_geometry(w, vertices)
            };

            // 1. Check existing vertices strictly within EPS_MERGE_M (0.1 µm) by canonical order:
            //    (dist asc, Reverse(priority), Reverse(is_authored_anchor), source_order asc, vertex_index asc).
            //    Never bind a crossing beyond EPS_MERGE_M to an earlier-pass derived crossing,
            //    interior curve sample, or third-feature vertex (prevents 5° wedge collapse,
            //    curved-leg zipping, and pulling crossings onto nearby reflex Outer corners).
            existing_grid.query_radius(ev.pos, EPS_MERGE_M, &mut nearby_buf);
            let mut chosen_v: Option<usize> = None;
            let mut best_key: Option<(f64, RepKey)> = None;
            for &w in &nearby_buf {
                let d = ev.pos.distance(vertices[w].pos);
                if d > EPS_MERGE_M || !can_bind_to(w, vertices) {
                    continue;
                }
                let key = (d, vertices[w].rep_key());
                let better = match best_key {
                    None => true,
                    Some(bk) => key
                        .0
                        .total_cmp(&bk.0)
                        .then_with(|| key.1.cmp(&bk.1))
                        .is_lt(),
                };
                if better {
                    best_key = Some(key);
                    chosen_v = Some(w);
                }
            }

            // 2. Otherwise cluster with newly created derived intersections within EPS_MERGE_M.
            if chosen_v.is_none() {
                new_grid.query_radius(ev.pos, EPS_MERGE_M, &mut nearby_buf);
                let mut best_new: Option<(f64, usize)> = None;
                for &w in &nearby_buf {
                    let d = ev.pos.distance(vertices[w].pos);
                    if d > EPS_MERGE_M || !can_bind_to(w, vertices) {
                        continue;
                    }
                    let better = match best_new {
                        None => true,
                        Some((bd, bw)) => d.total_cmp(&bd).then_with(|| w.cmp(&bw)).is_lt(),
                    };
                    if better {
                        best_new = Some((d, w));
                    }
                }
                if let Some((_, w)) = best_new {
                    chosen_v = Some(w);
                }
            }

            // 2b. Before inserting a fresh derived crossing, reuse a vertex that was projected
            //     in the same pass (`moved_in_pass`) if `ev.pos` lies within `EXACT_COINCIDENCE_M`
            //     (`1e-12 m`). Inserting a fresh derived crossing that close to a same-pass moved
            //     vertex creates a `<= 1e-12 m` micro-edge that fails `verify_zero_crossings`
            //     (for `<= 1e-15 m` or `<= eps_t * len`) or creates an OGC-degenerate sliver;
            //     keeping this strictly after Steps 1–2 and `<= EXACT_COINCIDENCE_M` preserves
            //     every previously meshing panel bit-identically.
            if chosen_v.is_none() {
                existing_grid.query_radius(ev.pos, EXACT_COINCIDENCE_M, &mut nearby_buf);
                let mut best_moved: Option<(f64, RepKey, usize)> = None;
                for &w in &nearby_buf {
                    if !moved_in_pass.contains(&w) || !can_bind_geometry(w, vertices) {
                        continue;
                    }
                    let d = ev.pos.distance(vertices[w].pos);
                    if d > EXACT_COINCIDENCE_M {
                        continue;
                    }
                    let key = vertices[w].rep_key();
                    let better = match best_moved {
                        None => true,
                        Some((bd, bk, _)) => d.total_cmp(&bd).then_with(|| key.cmp(&bk)).is_lt(),
                    };
                    if better {
                        best_moved = Some((d, key, w));
                    }
                }
                if let Some((_, _, w)) = best_moved {
                    // Anchor onto the canonical intersection coordinates when safe (never bending
                    // an unrelated contour edge) so exact `|dx| == |dy|` ties remain invariant to
                    // line order and direction.
                    if vertices[w].kind == FeatureKind::Line
                        && (!moved_onto_contour.contains(&w) || i_is_contour || j_is_contour)
                        && move_preserves_polyline_simplicity(source_paths, vertices, w, ev.pos)
                    {
                        vertices[w].pos = ev.pos;
                    }
                    chosen_v = Some(w);
                }
            }

            // 2c. For a Line-Line crossing, if one of the two crossing segments ends in a
            //     degree-1 movable free end `w` that originally sat at exact zero gap
            //     (`<= EXACT_COINCIDENCE_M`) on the opposing segment before an earlier snap
            //     shifted that opposing segment slightly past `w`, pull `w` onto `ev.pos`
            //     rather than splitting off a sub-micron dangling stub that creates a degenerate
            //     CDT triangle. Restricted strictly to `!i_is_contour && !j_is_contour` and to
            //     originally exact-touching free ends so intentional overshoots and exterior
            //     stubs remain completely unchanged.
            if chosen_v.is_none() && !i_is_contour && !j_is_contour {
                let mut best_free: Option<(f64, RepKey, usize)> = None;
                for (w, other_u, other_v) in [
                    (e_i.u, e_j.u, e_j.v),
                    (e_i.v, e_j.u, e_j.v),
                    (e_j.u, e_i.u, e_i.v),
                    (e_j.v, e_i.u, e_i.v),
                ] {
                    if w >= adj.len()
                        || w >= initial_pos.len()
                        || other_u >= initial_pos.len()
                        || other_v >= initial_pos.len()
                        || adj[w].len() != 1
                        || !vertices[w].is_free_end
                        || !vertices[w].is_movable_anchor()
                        || !(vertices[other_u].snapped || vertices[other_v].snapped)
                        || moved_in_pass.contains(&w)
                        || vertex_remap.contains_key(&w)
                        || remap_targets.contains(&w)
                        || split_vertices_in_pass.contains(&w)
                        || !can_bind_geometry(w, vertices)
                    {
                        continue;
                    }
                    if point_segment_distance(
                        initial_pos[w],
                        initial_pos[other_u],
                        initial_pos[other_v],
                    ) > EXACT_COINCIDENCE_M
                    {
                        continue;
                    }
                    let d = ev.pos.distance(vertices[w].pos);
                    if d > EPS_SNAP_M {
                        continue;
                    }
                    if !move_preserves_polyline_simplicity(source_paths, vertices, w, ev.pos) {
                        continue;
                    }
                    let key = vertices[w].rep_key();
                    let better = match best_free {
                        None => true,
                        Some((bd, bk, _)) => d.total_cmp(&bd).then_with(|| key.cmp(&bk)).is_lt(),
                    };
                    if better {
                        best_free = Some((d, key, w));
                    }
                }
                if let Some((_, _, w)) = best_free {
                    vertices[w].pos = ev.pos;
                    vertices[w].snapped = true;
                    moved_in_pass.insert(w);
                    split_vertices_in_pass.insert(w);
                    chosen_v = Some(w);
                }
            }

            // 3. Otherwise insert a fresh derived crossing vertex.
            let v_idx = match chosen_v {
                Some(w) => w,
                None => {
                    let idx = vertices.len();
                    if active_existing.len() + derived_counter + 5 > max_vertices {
                        return Err("Internal constraints exceed meshing vertex budget".into());
                    }
                    vertices.push(ArrangementVertex {
                        pos: ev.pos,
                        kind: FeatureKind::Line,
                        is_authored_anchor: false,
                        is_free_end: false,
                        is_interior_curve_sample: false,
                        is_derived_crossing: true,
                        source_order: next_source_order,
                        vertex_index: derived_counter,
                        snapped: false,
                    });
                    derived_counter += 1;
                    new_grid.insert(idx, ev.pos);
                    idx
                }
            };

            let pv = vertices[v_idx].pos;
            if v_idx != e_i.u && v_idx != e_i.v {
                let d_i = bi - ai;
                let t_i = ((pv - ai).dot(d_i) / d_i.length_squared().max(1e-30)).clamp(0.0, 1.0);
                edge_splits.entry(ev.seg_i).or_default().push((t_i, v_idx));
                any_change = true;
            }
            if v_idx != e_j.u && v_idx != e_j.v {
                let d_j = bj - aj;
                let t_j = ((pv - aj).dot(d_j) / d_j.length_squared().max(1e-30)).clamp(0.0, 1.0);
                edge_splits.entry(ev.seg_j).or_default().push((t_j, v_idx));
                any_change = true;
            }
        }
    }

    if !any_change {
        return Ok(false);
    }

    apply_edge_splits(source_paths, &working_edges, &edge_splits);
    apply_vertex_remap(source_paths, &vertex_remap)?;
    Ok(true)
}

/// Apply recorded `(t, split_vertex)` entries on working edges back onto `source_paths`.
fn apply_edge_splits(
    source_paths: &mut [SourceSegmentChain],
    working_edges: &[WorkingEdge],
    edge_splits: &BTreeMap<usize, Vec<(f64, usize)>>,
) {
    if edge_splits.is_empty() {
        return;
    }
    let mut split_map: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (&e_idx, list) in edge_splits {
        let e = &working_edges[e_idx];
        let mut sorted: Vec<(f64, usize)> = list
            .iter()
            .copied()
            .filter(|&(_, w)| w != e.u && w != e.v)
            .collect();
        if sorted.is_empty() {
            continue;
        }
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut verts = Vec::with_capacity(sorted.len());
        for (_, w) in sorted {
            if verts.last().copied() != Some(w) {
                verts.push(w);
            }
        }
        if !verts.is_empty() {
            split_map.insert((e.u, e.v), verts);
        }
    }
    if split_map.is_empty() {
        return;
    }

    for sp in source_paths.iter_mut() {
        let mut new_verts = Vec::with_capacity(sp.verts.len());
        for pair in sp.verts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if new_verts.last().copied() != Some(a) {
                new_verts.push(a);
            }
            if a == b {
                continue;
            }
            let key = (a.min(b), a.max(b));
            if let Some(mids) = split_map.get(&key) {
                if a < b {
                    for &w in mids {
                        if new_verts.last().copied() != Some(w) {
                            new_verts.push(w);
                        }
                    }
                } else {
                    for &w in mids.iter().rev() {
                        if new_verts.last().copied() != Some(w) {
                            new_verts.push(w);
                        }
                    }
                }
            }
            if new_verts.last().copied() != Some(b) {
                new_verts.push(b);
            }
        }
        sp.verts = new_verts;
    }
}

/// Independent sorted-`EdgeGrid` verification confirming zero proper crossings, zero endpoint-on-interior
/// touches, and zero positive-length collinear overlaps remain across all atomic edges.
fn verify_zero_crossings(
    vertices: &[ArrangementVertex],
    edges: &[WorkingEdge],
) -> Result<bool, String> {
    if edges.len() < 2 {
        return Ok(true);
    }
    let seg_coords: Vec<(DVec2, DVec2)> = edges
        .iter()
        .map(|e| (vertices[e.u].pos, vertices[e.v].pos))
        .collect();
    let grid = EdgeGrid::new(&seg_coords, 2.0 * EPS_SNAP_M);
    let pairs = grid.try_candidate_pairs(&seg_coords, 1e-11, MAX_CANDIDATE_SEGMENT_PAIRS)?;
    let adj = build_adjacency(vertices.len(), edges);

    for (i, j) in pairs {
        let e_i = &edges[i];
        let e_j = &edges[j];
        let a = vertices[e_i.u].pos;
        let b = vertices[e_i.v].pos;
        let c = vertices[e_j.u].pos;
        let d = vertices[e_j.v].pos;

        let shared = e_i.u == e_j.u || e_i.u == e_j.v || e_i.v == e_j.u || e_i.v == e_j.v;

        let r = b - a;
        let s = d - c;
        let len_r = r.length();
        let len_s = s.length();
        if len_r <= 1e-15 || len_s <= 1e-15 {
            return Ok(false);
        }
        let cross = r.perp_dot(s);
        let sin_theta = cross.abs() / (len_r * len_s);

        if sin_theta <= PARALLEL_SIN_TOL {
            // Check for positive-length collinear overlap within EXACT_COINCIDENCE_M.
            let dir = r / len_r;
            let perp_c = (c - a).perp_dot(dir).abs();
            let perp_d = (d - a).perp_dot(dir).abs();
            if perp_c <= EXACT_COINCIDENCE_M && perp_d <= EXACT_COINCIDENCE_M {
                let u0 = (c - a).dot(dir);
                let u1 = (d - a).dot(dir);
                let ov = u0.max(u1).min(len_r) - u0.min(u1).max(0.0);
                if ov > MIN_COLLINEAR_OVERLAP_M {
                    return Ok(false);
                }
            }
        }

        if shared {
            continue;
        }

        // Reject any unsplit physical <= EXACT_COINCIDENCE_M endpoint-on-segment touch.
        let unsplit_touch = (!adj[e_j.u].contains(&e_i.u)
            && !adj[e_j.u].contains(&e_i.v)
            && point_segment_distance(c, a, b) <= EXACT_COINCIDENCE_M)
            || (!adj[e_j.v].contains(&e_i.u)
                && !adj[e_j.v].contains(&e_i.v)
                && point_segment_distance(d, a, b) <= EXACT_COINCIDENCE_M)
            || (!adj[e_i.u].contains(&e_j.u)
                && !adj[e_i.u].contains(&e_j.v)
                && point_segment_distance(a, c, d) <= EXACT_COINCIDENCE_M)
            || (!adj[e_i.v].contains(&e_j.u)
                && !adj[e_i.v].contains(&e_j.v)
                && point_segment_distance(b, c, d) <= EXACT_COINCIDENCE_M);
        if unsplit_touch {
            return Ok(false);
        }

        if sin_theta > PARALLEL_SIN_TOL && canonical_segment_intersection(a, b, c, d).is_some() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Finalize and compact the converged PSLG into a `PlanarArrangement`.
#[allow(clippy::too_many_arguments)]
fn finalize_pslg(
    vertices: &[ArrangementVertex],
    source_paths: &[SourceSegmentChain],
    line_restore: &[LineRestore],
    outer_segment_names: Vec<String>,
    hole_edge_names: Vec<Vec<String>>,
    line_ids: Vec<String>,
    outer_seg_count: usize,
    hole_count: usize,
    line_count: usize,
    passes: usize,
) -> Result<PlanarArrangement, String> {
    let flip_dir = |d: EdgeDirection| match d {
        EdgeDirection::Forward => EdgeDirection::Reverse,
        EdgeDirection::Reverse => EdgeDirection::Forward,
    };
    let restore_prov = |source: SourceId, segment_idx: usize, direction: EdgeDirection| match source
    {
        SourceId::Line(canon_l) => {
            let lr = line_restore[canon_l];
            let (orig_seg, flip) = lr.map_segment(segment_idx);
            EdgeProvenance {
                source: SourceId::Line(lr.orig_idx),
                segment_idx: orig_seg,
                direction: if flip { flip_dir(direction) } else { direction },
            }
        }
        other => EdgeProvenance {
            source: other,
            segment_idx,
            direction,
        },
    };

    // 1. Compact active vertices in ascending original index order (deterministic).
    let mut used = BTreeSet::new();
    for sp in source_paths {
        for &v in &sp.verts {
            used.insert(v);
        }
    }
    let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
    let mut compact_verts: Vec<ArrangementVertex> = Vec::with_capacity(used.len());
    for old_v in used {
        let new_v = compact_verts.len();
        remap.insert(old_v, new_v);
        compact_verts.push(vertices[old_v].clone());
    }

    // 2. Build canonical undirected atomic edges `(u < v)` with sorted provenance.
    let mut edge_prov: BTreeMap<(usize, usize), Vec<EdgeProvenance>> = BTreeMap::new();
    for sp in source_paths {
        for pair in sp.verts.windows(2) {
            let a = remap[&pair[0]];
            let b = remap[&pair[1]];
            if a == b {
                continue;
            }
            let (u, v, direction) = if a < b {
                (a, b, EdgeDirection::Forward)
            } else {
                (b, a, EdgeDirection::Reverse)
            };
            edge_prov.entry((u, v)).or_default().push(restore_prov(
                sp.source,
                sp.segment_idx,
                direction,
            ));
        }
    }

    let mut edges: Vec<AtomicEdge> = Vec::with_capacity(edge_prov.len());
    let mut edge_lookup: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for ((u, v), mut provenance) in edge_prov {
        provenance.sort();
        provenance.dedup();
        let idx = edges.len();
        edge_lookup.insert((u, v), idx);
        edges.push(AtomicEdge { u, v, provenance });
    }

    // 3. Reconstruct directed atomic edge chains per source.
    let mut outer_chains: Vec<Vec<DirectedAtomicEdge>> = vec![Vec::new(); outer_seg_count];
    let mut hole_chains: Vec<Vec<Vec<DirectedAtomicEdge>>> = hole_edge_names
        .iter()
        .map(|names| vec![Vec::new(); names.len()])
        .collect();
    let mut line_seg_chains: Vec<BTreeMap<usize, Vec<DirectedAtomicEdge>>> =
        vec![BTreeMap::new(); line_count];

    for sp in source_paths {
        let mut dir_edges = Vec::new();
        for pair in sp.verts.windows(2) {
            let a = remap[&pair[0]];
            let b = remap[&pair[1]];
            if a == b {
                continue;
            }
            let (key, direction) = if a < b {
                ((a, b), EdgeDirection::Forward)
            } else {
                ((b, a), EdgeDirection::Reverse)
            };
            let edge_idx = edge_lookup[&key];
            dir_edges.push(DirectedAtomicEdge {
                edge_idx,
                direction,
            });
        }
        match sp.source {
            SourceId::Outer => outer_chains[sp.segment_idx] = dir_edges,
            SourceId::Hole(h) => hole_chains[h][sp.segment_idx] = dir_edges,
            SourceId::Line(canon_l) => {
                let lr = line_restore[canon_l];
                let (orig_seg, flip) = lr.map_segment(sp.segment_idx);
                if flip {
                    dir_edges.reverse();
                    for de in &mut dir_edges {
                        de.direction = flip_dir(de.direction);
                    }
                }
                line_seg_chains[lr.orig_idx].insert(orig_seg, dir_edges);
            }
        }
    }

    let line_chains: Vec<Vec<DirectedAtomicEdge>> = line_seg_chains
        .into_iter()
        .map(|segs| segs.into_values().flatten().collect())
        .collect();

    // 4. Reconstruct post-arrangement outer and hole cycles directly from their atomic chains.
    let outer_cycle = assemble_closed_cycle(&edges, &outer_chains)?;
    let mut hole_cycles = Vec::with_capacity(hole_count);
    for hc in &hole_chains {
        hole_cycles.push(assemble_closed_cycle(&edges, hc)?);
    }

    // Verify every line chain is non-empty and connected.
    for lc in &line_chains {
        if lc.is_empty() {
            return Err("Internal line collapsed to zero length during arrangement".into());
        }
        for pair in lc.windows(2) {
            let (_, end_a) = edge_ends(&edges, pair[0]);
            let (start_b, _) = edge_ends(&edges, pair[1]);
            if end_a != start_b {
                return Err("Disconnected internal constraint after arrangement".into());
            }
        }
    }

    // 5. Compute `junction_vertices`: vertices incident to >= 1 `SourceId::Line(_)` atomic edge
    //    AND >= 1 atomic edge from a distinct `SourceId`.
    let mut incident_sources: Vec<BTreeSet<SourceId>> = vec![BTreeSet::new(); compact_verts.len()];
    for e in &edges {
        for prov in &e.provenance {
            incident_sources[e.u].insert(prov.source);
            incident_sources[e.v].insert(prov.source);
        }
    }
    let junction_vertices: BTreeSet<usize> = incident_sources
        .iter()
        .enumerate()
        .filter_map(|(v, sources)| {
            let has_line = sources.iter().any(|s| matches!(s, SourceId::Line(_)));
            (has_line && sources.len() >= 2).then_some(v)
        })
        .collect();

    Ok(PlanarArrangement {
        vertices: compact_verts,
        edges,
        outer_cycle,
        outer_chains,
        outer_segment_names,
        hole_cycles,
        hole_chains,
        hole_edge_names,
        line_chains,
        line_ids,
        junction_vertices,
        passes,
    })
}

#[inline]
fn edge_ends(edges: &[AtomicEdge], de: DirectedAtomicEdge) -> (usize, usize) {
    let e = &edges[de.edge_idx];
    match de.direction {
        EdgeDirection::Forward => (e.u, e.v),
        EdgeDirection::Reverse => (e.v, e.u),
    }
}

fn assemble_closed_cycle(
    edges: &[AtomicEdge],
    seg_chains: &[Vec<DirectedAtomicEdge>],
) -> Result<Vec<usize>, String> {
    let mut cycle = Vec::new();
    let mut last_end = None;
    for chain in seg_chains {
        if chain.is_empty() {
            return Err("Degenerate contour segment after arrangement".into());
        }
        for &de in chain {
            let (a, b) = edge_ends(edges, de);
            if let Some(prev_end) = last_end
                && prev_end != a
            {
                return Err("Disconnected contour cycle after arrangement".into());
            }
            cycle.push(a);
            last_end = Some(b);
        }
    }
    if cycle.len() < 3 || last_end != cycle.first().copied() {
        return Err("Post-arrangement contour does not form a closed cycle".into());
    }
    Ok(cycle)
}

/// Check that moving `v_idx` to `new_pos` keeps every incident segment non-degenerate,
/// non-inverted, and keeps every source polyline containing `v_idx` simple (no self-intersection
/// or 180° double-back).
fn move_preserves_polyline_simplicity(
    source_paths: &[SourceSegmentChain],
    vertices: &[ArrangementVertex],
    v_idx: usize,
    new_pos: DVec2,
) -> bool {
    let old_pos = vertices[v_idx].pos;
    // Collect distinct SourceIds referencing `v_idx`.
    let mut affected_sources = BTreeSet::new();
    for sp in source_paths {
        if sp.verts.contains(&v_idx) {
            affected_sources.insert(sp.source);
        }
    }

    for src in affected_sources {
        let mut segs: Vec<(usize, usize)> = Vec::new();
        for sp in source_paths {
            if sp.source == src {
                for pair in sp.verts.windows(2) {
                    if pair[0] != pair[1] {
                        segs.push((pair[0], pair[1]));
                    }
                }
            }
        }
        let pos_of = |w: usize| if w == v_idx { new_pos } else { vertices[w].pos };
        let n = segs.len();
        let closed = n >= 3 && segs[0].0 == segs[n - 1].1;

        for (i, &(a, b)) in segs.iter().enumerate() {
            if a != v_idx && b != v_idx {
                continue;
            }
            let other = if a == v_idx { b } else { a };
            let p_other = vertices[other].pos;
            let new_vec = p_other - new_pos;
            let old_vec = p_other - old_pos;
            if new_vec.length() < 1e-9 || new_vec.dot(old_vec) <= 0.0 {
                return false;
            }

            let pa = pos_of(a);
            let pb = pos_of(b);

            // Check 180° double-back with adjacent segments of the same polyline.
            if i + 1 < n || closed {
                let next_i = (i + 1) % n;
                let (na, nb) = segs[next_i];
                let d1 = pb - pa;
                let d2 = pos_of(nb) - pos_of(na);
                if d1.perp_dot(d2).abs() < 1e-12 && d1.dot(d2) < 0.0 {
                    return false;
                }
            }
            if i > 0 || closed {
                let prev_i = (i + n - 1) % n;
                let (pa_prev, pb_prev) = segs[prev_i];
                let d1 = pos_of(pb_prev) - pos_of(pa_prev);
                let d2 = pb - pa;
                if d1.perp_dot(d2).abs() < 1e-12 && d1.dot(d2) < 0.0 {
                    return false;
                }
            }

            // Check intersection against non-adjacent segments of the same polyline.
            for (j, &(c, d)) in segs.iter().enumerate() {
                if j == i
                    || j == i + 1
                    || i == j + 1
                    || (closed && ((i == 0 && j == n - 1) || (j == 0 && i == n - 1)))
                {
                    continue;
                }
                if segs_intersect_inclusive(pa, pb, pos_of(c), pos_of(d)) {
                    return false;
                }
            }
        }
    }
    true
}

fn segs_intersect_inclusive(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let eps = 1e-12;
    if a.min(b).x > c.max(d).x + eps
        || c.min(d).x > a.max(b).x + eps
        || a.min(b).y > c.max(d).y + eps
        || c.min(d).y > a.max(b).y + eps
    {
        return false;
    }
    let cross = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    cross(a, b, c) * cross(a, b, d) <= eps * eps && cross(c, d, a) * cross(c, d, b) <= eps * eps
}

/// Canonical, permutation- and reversal-invariant exact `f64` segment-segment intersection.
/// Returns `Some(p)` iff segments `(a, b)` and `(c, d)` are non-parallel (`|sin θ| > 1e-12`)
/// and intersect at `(t, u) in [0, 1]^2` (within `1e-12` parameter tolerance).
fn canonical_segment_intersection(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Option<DVec2> {
    let cmp_pt = |p: DVec2, q: DVec2| p.x.total_cmp(&q.x).then_with(|| p.y.total_cmp(&q.y));
    let orient = |p: DVec2, q: DVec2| if cmp_pt(p, q).is_le() { (p, q) } else { (q, p) };

    let s1 = orient(a, b);
    let s2 = orient(c, d);
    let ((p0, p1), (q0, q1)) = if cmp_pt(s1.0, s2.0).then_with(|| cmp_pt(s1.1, s2.1)).is_le() {
        (s1, s2)
    } else {
        (s2, s1)
    };

    let r = p1 - p0;
    let s = q1 - q0;
    let denom = r.perp_dot(s);
    let len_prod = r.length() * s.length();
    if denom.abs() <= PARALLEL_SIN_TOL * len_prod {
        return None;
    }

    let qp = q0 - p0;
    let t = qp.perp_dot(s) / denom;
    let u = qp.perp_dot(r) / denom;
    let eps_t = 1e-12;
    if t < -eps_t || t > 1.0 + eps_t || u < -eps_t || u > 1.0 + eps_t {
        return None;
    }

    let tc = t.clamp(0.0, 1.0);
    let uc = u.clamp(0.0, 1.0);
    let p_a = p0 + r * tc;
    let p_b = q0 + s * uc;
    let p = (p_a + p_b) * 0.5;
    if p_a.distance(p_b) > EXACT_COINCIDENCE_M {
        return None;
    }
    Some(p)
}

fn point_segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let d = b - a;
    let len2 = d.length_squared();
    if len2 <= 1e-30 {
        return p.distance(a);
    }
    let t = ((p - a).dot(d) / len2).clamp(0.0, 1.0);
    p.distance(a + d * t)
}

fn unsigned_angle_deg(a: DVec2, b: DVec2) -> f64 {
    let cross = a.perp_dot(b).abs();
    let dot = a.dot(b);
    cross.atan2(dot).to_degrees()
}

fn poly_aabb(poly: &[DVec2]) -> (DVec2, DVec2) {
    let mut lo = DVec2::splat(f64::INFINITY);
    let mut hi = DVec2::splat(f64::NEG_INFINITY);
    for &p in poly {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (lo, hi)
}

#[inline]
fn point_in_aabb(p: DVec2, (lo, hi): (DVec2, DVec2)) -> bool {
    p.x >= lo.x - 1e-12 && p.x <= hi.x + 1e-12 && p.y >= lo.y - 1e-12 && p.y <= hi.y + 1e-12
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_square() -> (Vec<DVec2>, Vec<String>) {
        (
            vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(1.0, 0.0),
                DVec2::new(1.0, 1.0),
                DVec2::new(0.0, 1.0),
            ],
            vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
        )
    }

    fn straight_line(id: &str, pts: Vec<DVec2>, closed: bool) -> InternalLine {
        let tangents = vec![DVec2::ZERO; pts.len()];
        InternalLine {
            id: id.into(),
            points: pts,
            tangents,
            closed,
            group: None,
        }
    }

    fn cw_rect_hole(prefix: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> Hole {
        Hole {
            points: vec![
                DVec2::new(x0, y0),
                DVec2::new(x0, y1),
                DVec2::new(x1, y1),
                DVec2::new(x1, y0),
            ],
            edges: vec![
                format!("{prefix}_left"),
                format!("{prefix}_top"),
                format!("{prefix}_right"),
                format!("{prefix}_bottom"),
            ],
        }
    }

    fn chain_length(arr: &PlanarArrangement, chain: &[DirectedAtomicEdge]) -> f64 {
        chain
            .iter()
            .map(|&de| {
                let (a, b) = arr.edge_vertices(de);
                arr.vertices[a].pos.distance(arr.vertices[b].pos)
            })
            .sum()
    }

    fn find_vertex_near(arr: &PlanarArrangement, target: DVec2, tol: f64) -> Option<usize> {
        arr.vertices
            .iter()
            .enumerate()
            .find(|(_, v)| v.pos.distance(target) <= tol)
            .map(|(i, _)| i)
    }

    #[test]
    fn x_crossing_and_triple_crossing_exact_intersections_and_junctions() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        // Three lines crossing at (0.5, 0.5) with tiny 1e-15 roundoff offset on the 3rd line.
        let lines = vec![
            straight_line("h", vec![DVec2::new(0.1, 0.5), DVec2::new(0.9, 0.5)], false),
            straight_line("v", vec![DVec2::new(0.5, 0.1), DVec2::new(0.5, 0.9)], false),
            straight_line(
                "diag",
                vec![DVec2::new(0.2, 0.2 + 1e-15), DVec2::new(0.8, 0.8 + 1e-15)],
                false,
            ),
        ];

        let arr = PlanarArrangement::build(&outer, &names, &[], &lines, &settings)
            .expect("triple crossing should arrange cleanly");

        // Exact clustered crossing vertex at (0.5, 0.5).
        let center_verts: Vec<usize> = arr
            .vertices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.pos.distance(DVec2::new(0.5, 0.5)) < 1e-9)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            center_verts.len(),
            1,
            "triple crossing must merge to 1 vertex"
        );
        let cx = center_verts[0];
        assert!(arr.vertices[cx].pos.distance(DVec2::new(0.5, 0.5)) < 1e-12);
        assert!(arr.vertices[cx].is_derived_crossing);

        // Only the interior crossing vertex is in junction_vertices (ordinary outer corners are NOT).
        assert_eq!(arr.junction_vertices.len(), 1);
        assert!(arr.junction_vertices.contains(&cx));

        // Every outer vertex stays bit-identical to input.
        for &p in &outer {
            let v = find_vertex_near(&arr, p, 0.0).expect("outer corner must stay bit-identical");
            assert_eq!(arr.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr.vertices[v].pos.y.to_bits(), p.y.to_bits());
            assert!(!arr.junction_vertices.contains(&v));
        }

        // Line lengths preserved to machine precision.
        assert!((chain_length(&arr, &arr.line_chains[0]) - 0.8).abs() < 1e-12);
        assert!((chain_length(&arr, &arr.line_chains[1]) - 0.8).abs() < 1e-12);
        let expected_diag = (DVec2::new(0.8, 0.8) - DVec2::new(0.2, 0.2)).length();
        assert!((chain_length(&arr, &arr.line_chains[2]) - expected_diag).abs() < 1e-12);
    }

    #[test]
    fn t_junctions_on_outer_and_hole_rim_preserve_contours() {
        let (outer, names) = unit_square();
        let hole = cw_rect_hole("h0", 0.6, 0.4, 0.8, 0.6);
        let settings = MeshingSettings::default();
        // Line runs from left outer edge (0.0, 0.5) to hole left rim (0.6, 0.5).
        let lines = vec![straight_line(
            "bridge",
            vec![DVec2::new(0.0, 0.5), DVec2::new(0.6, 0.5)],
            false,
        )];

        let arr = PlanarArrangement::build(
            &outer,
            &names,
            std::slice::from_ref(&hole),
            &lines,
            &settings,
        )
        .expect("T-junction on outer and hole rim should succeed");

        let v_outer_t =
            find_vertex_near(&arr, DVec2::new(0.0, 0.5), 1e-12).expect("outer T-junction vertex");
        let v_hole_t =
            find_vertex_near(&arr, DVec2::new(0.6, 0.5), 1e-12).expect("hole T-junction vertex");

        assert!(arr.junction_vertices.contains(&v_outer_t));
        assert!(arr.junction_vertices.contains(&v_hole_t));
        assert_eq!(arr.junction_vertices.len(), 2);

        // Outer "left" edge (index 3) is split into 2 atomic edges passing through v_outer_t.
        let left_verts = arr.chain_vertices(&arr.outer_chains[3]);
        assert_eq!(left_verts.len(), 3);
        assert_eq!(left_verts[1], v_outer_t);

        // Hole "h0_left" edge (index 0) is split into 2 atomic edges passing through v_hole_t.
        let hole_left_verts = arr.chain_vertices(&arr.hole_chains[0][0]);
        assert_eq!(hole_left_verts.len(), 3);
        assert_eq!(hole_left_verts[1], v_hole_t);

        // Outer and hole vertices remain bit-identical.
        for &p in outer.iter().chain(&hole.points) {
            let v = find_vertex_near(&arr, p, 0.0).expect("contour vertex must remain exact");
            assert_eq!(arr.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr.vertices[v].pos.y.to_bits(), p.y.to_bits());
        }

        // Post-arrangement winding classification.
        assert!(arr.is_material(DVec2::new(0.2, 0.2)));
        assert!(!arr.is_material(DVec2::new(0.7, 0.5))); // inside hole
        assert!(!arr.is_material(DVec2::new(-0.1, 0.5))); // outside outer
    }

    #[test]
    fn three_line_five_degree_acute_wedge_does_not_collapse() {
        // Spec §7.2 / §8.3 Step 1: L1 at 0°, L2 at 5° crossing at A, L3 at 135° crossing
        // L1 at B (120 µm from A) and L2 at C (~110.8 µm from A, 9.65 µm < EPS_SNAP_M off L1).
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        let apex = DVec2::new(0.5, 0.5);
        let dir1 = DVec2::new(1.0, 0.0);
        let ang2 = 5.0_f64.to_radians();
        let dir2 = DVec2::new(ang2.cos(), ang2.sin());
        let ang3 = 135.0_f64.to_radians();
        let dir3 = DVec2::new(ang3.cos(), ang3.sin());
        let b_pt = apex + DVec2::new(120e-6, 0.0);

        // Analytical crossing C = L2 ∩ L3.
        let t_c = 120e-6 / (ang2.cos() + ang2.sin());
        let c_pt = apex + dir2 * t_c;
        assert!(
            (c_pt.y - apex.y) < EPS_SNAP_M,
            "test setup invariant: C must lie within EPS_SNAP_M of L1 (got {:.3e})",
            c_pt.y - apex.y
        );
        assert!(b_pt.distance(c_pt) > EPS_SNAP_M);

        let lines = vec![
            straight_line("l1", vec![apex - dir1 * 0.2, apex + dir1 * 0.2], false),
            straight_line("l2", vec![apex - dir2 * 0.2, apex + dir2 * 0.2], false),
            straight_line("l3", vec![b_pt - dir3 * 0.2, b_pt + dir3 * 0.2], false),
        ];

        let arr = PlanarArrangement::build(&outer, &names, &[], &lines, &settings)
            .expect("5-degree three-line wedge must arrange without collapsing");

        let va = find_vertex_near(&arr, apex, 1e-12).expect("vertex A missing");
        let vb = find_vertex_near(&arr, b_pt, 1e-12).expect("vertex B missing");
        let vc = find_vertex_near(&arr, c_pt, 1e-12).expect("vertex C missing (wedge collapsed!)");
        assert_ne!(va, vb);
        assert_ne!(va, vc);
        assert_ne!(vb, vc);

        // Verify all 3 wedge triangle edges (A,B), (A,C), (B,C) exist intact.
        let has_edge = |u: usize, v: usize| {
            let (lo, hi) = (u.min(v), u.max(v));
            arr.edges.iter().any(|e| e.u == lo && e.v == hi)
        };
        assert!(has_edge(va, vb), "missing wedge edge A-B");
        assert!(has_edge(va, vc), "missing wedge edge A-C");
        assert!(has_edge(vb, vc), "missing wedge edge B-C");
        assert!(arr.junction_vertices.contains(&va));
        assert!(arr.junction_vertices.contains(&vb));
        assert!(arr.junction_vertices.contains(&vc));
    }

    #[test]
    fn fifteen_degree_curved_crossing_does_not_zip() {
        // Spec §7.2 / §8.3 Step 1: two curved lines crossing at ~15° with interior curve samples
        // lying within 25–35 µm of the crossing apex (perpendicular distance < EPS_SNAP_M).
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        // Build two curved lines crossing near (0.5, 0.5) at ~15°.
        // Gently curved cubics that produce multiple interior curve samples via curves::flatten.
        let line1 = InternalLine {
            id: "curve1".into(),
            points: vec![DVec2::new(0.15, 0.50), DVec2::new(0.85, 0.50)],
            tangents: vec![DVec2::new(0.20, 0.04), DVec2::new(0.20, -0.04)],
            closed: false,
            group: None,
        };
        let ang = 15.0_f64.to_radians();
        let (s, c) = ang.sin_cos();
        let rot = |p: DVec2| {
            let d = p - DVec2::new(0.5, 0.5);
            DVec2::new(0.5 + c * d.x - s * d.y, 0.5 + s * d.x + c * d.y)
        };
        let rot_v = |v: DVec2| DVec2::new(c * v.x - s * v.y, s * v.x + c * v.y);

        // Shift curve2 slightly so a flattened sample of curve1 sits within ~25–35 µm of the apex
        // (and < EPS_SNAP_M perpendicular to curve2).
        let samples1 = line1.samples().unwrap();
        assert!(
            samples1.len() >= 10,
            "curved line1 should flatten into interior curve samples"
        );
        let mid_idx = samples1.len() / 2;
        let sample_near_apex = samples1[mid_idx];
        let seg_dir = (samples1[mid_idx + 1] - samples1[mid_idx]).normalize();
        // Place curve2 so it crosses curve1 30 µm ahead of `sample_near_apex`.
        let target_apex = sample_near_apex + seg_dir * 30e-6;
        let shift = target_apex - rot(DVec2::new(0.5, 0.5));

        let line2 = InternalLine {
            id: "curve2".into(),
            points: vec![
                rot(DVec2::new(0.15, 0.50)) + shift,
                rot(DVec2::new(0.85, 0.50)) + shift,
            ],
            tangents: vec![
                rot_v(DVec2::new(0.20, 0.03)),
                rot_v(DVec2::new(0.20, -0.03)),
            ],
            closed: false,
            group: None,
        };
        let samples2 = line2.samples().unwrap();
        assert!(samples2.len() >= 10);

        let arr = PlanarArrangement::build(&outer, &names, &[], &[line1, line2], &settings)
            .expect("15-degree curved crossing must arrange without zipping");

        // Every interior curve sample of both lines must remain at its exact original coordinates
        // (zero drift / zero curve zipping).
        for &p in &samples1[1..samples1.len() - 1] {
            let v = find_vertex_near(&arr, p, 0.0)
                .expect("curve1 interior sample must not move or zip");
            assert_eq!(arr.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr.vertices[v].pos.y.to_bits(), p.y.to_bits());
            assert!(!arr.vertices[v].snapped);
        }
        for &p in &samples2[1..samples2.len() - 1] {
            let v = find_vertex_near(&arr, p, 0.0)
                .expect("curve2 interior sample must not move or zip");
            assert_eq!(arr.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr.vertices[v].pos.y.to_bits(), p.y.to_bits());
            assert!(!arr.vertices[v].snapped);
        }

        // Exactly one junction vertex (the single crossing apex).
        assert_eq!(
            arr.junction_vertices.len(),
            1,
            "15-degree curved crossing should produce exactly 1 crossing vertex, got {}",
            arr.junction_vertices.len()
        );
        let jv = *arr.junction_vertices.iter().next().unwrap();
        assert!(arr.vertices[jv].is_derived_crossing);
    }

    #[test]
    fn collinear_curve_sample_projects_once_onto_outer_and_never_line_to_line() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        // A slightly bowed closed shape whose bottom side has a tiny 4 µm outward bow along y = 0
        // (producing interior curve samples <= EPS_SNAP_M outside Outer).
        // With tangent y = -5e-6 on a straight horizontal span, Bézier bow is ~3.75 µm < 10 µm,
        // wait: curves::flatten only subdivides if control point distance > FLATNESS_M (0.25 mm).
        // So to get an interior curve sample within 4 µm of Outer, we construct a flat curve
        // with a 3-point outer edge or a multi-sample curve whose chord lies 4 µm off Outer.
        let mut curved_outer = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.25, 0.0),
            DVec2::new(0.50, 0.0),
            DVec2::new(0.75, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(0.0, 1.0),
        ];
        // Slight outward circular arc on bottom (radius huge, chord bow ~ 0.005 m so curves::flatten subdivides).
        let arc = curves::flatten(
            [
                DVec2::new(0.0, 0.0),
                DVec2::new(0.33, -0.02),
                DVec2::new(0.67, -0.02),
                DVec2::new(1.0, 0.0),
            ],
            curves::FLATNESS_M,
        )
        .unwrap();
        assert!(arc.len() >= 5);
        curved_outer.clear();
        let mut curved_names = Vec::new();
        for &p in &arc[..arc.len() - 1] {
            curved_outer.push(p);
            curved_names.push("hem".into());
        }
        curved_outer.push(DVec2::new(1.0, 0.0));
        curved_names.push("right".into());
        curved_outer.push(DVec2::new(1.0, 1.0));
        curved_names.push("top".into());
        curved_outer.push(DVec2::new(0.0, 1.0));
        curved_names.push("left".into());

        // Internal line with the SAME curved hem shifted outward by 3 µm (< EPS_SNAP_M):
        // its interior curve samples bow 3 µm outside the outer contour and must project once onto Outer.
        let shifted_hem = InternalLine {
            id: "hem_line".into(),
            points: vec![DVec2::new(0.0, -3e-6), DVec2::new(1.0, -3e-6)],
            tangents: vec![DVec2::new(0.33, -0.02), DVec2::new(0.33, 0.02)],
            closed: false,
            group: None,
        };

        let arr =
            PlanarArrangement::build(&curved_outer, &curved_names, &[], &[shifted_hem], &settings)
                .expect("collinear curved line 3 µm off Outer must project cleanly onto Outer");

        // Outer vertices remain bit-identical.
        for &p in &curved_outer {
            let v = find_vertex_near(&arr, p, 0.0).expect("outer vertex must not move");
            assert_eq!(arr.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr.vertices[v].pos.y.to_bits(), p.y.to_bits());
        }
        // Every vertex of shifted_hem must now lie on Outer (0 distance to outer_cycle segments).
        let outer_pts = arr.outer_cycle_positions();
        for v in arr.chain_vertices(&arr.line_chains[0]) {
            let p = arr.vertices[v].pos;
            let min_d = (0..outer_pts.len())
                .map(|i| {
                    point_segment_distance(p, outer_pts[i], outer_pts[(i + 1) % outer_pts.len()])
                })
                .fold(f64::INFINITY, f64::min);
            assert!(
                min_d <= 1e-12,
                "projected curve sample must lie on Outer, got {min_d:.3e}"
            );
        }

        // Now verify interior curve samples NEVER snap Line-to-Line:
        // c1 is horizontal at y = 0.5; c2 is an arc with endpoints 100 mm above c1 whose bottom
        // tangent apex passes 5 µm (< EPS_SNAP_M) above c1 with interior curve samples near the apex.
        // At t = 0.5, cubic y(0.5) = 0.6 + 0.75 * ty. To place y(0.5) = 0.5 + 5e-6:
        // ty = (0.5 + 5e-6 - 0.6) / 0.75 = (-0.1 + 5e-6) / 0.75.
        let c1 = straight_line(
            "c1",
            vec![DVec2::new(0.2, 0.5), DVec2::new(0.8, 0.5)],
            false,
        );
        let ty = (-0.1 + 5e-6) / 0.75;
        let c2 = InternalLine {
            id: "c2".into(),
            points: vec![DVec2::new(0.2, 0.6), DVec2::new(0.8, 0.6)],
            tangents: vec![DVec2::new(0.2, ty), DVec2::new(0.2, -ty)],
            closed: false,
            group: None,
        };
        let s2 = c2.samples().unwrap();
        assert!(s2.len() >= 9, "arc c2 should have interior curve samples");
        let min_y_s2 = s2[1..s2.len() - 1]
            .iter()
            .map(|p| p.y)
            .fold(f64::INFINITY, f64::min);
        assert!(
            min_y_s2 > 0.5 && (min_y_s2 - 0.5) < EPS_SNAP_M,
            "test setup: an interior curve sample of c2 must lie strictly within (0, EPS_SNAP_M) of c1, got {:.3e}",
            min_y_s2 - 0.5
        );

        let arr_ll = PlanarArrangement::build(&outer, &names, &[], &[c1, c2], &settings)
            .expect("near-tangent curved line 5 µm from another line must arrange cleanly");
        // Every interior curve sample of c2 must stay at its exact original position (zero Line-to-Line snap).
        for &p in &s2[1..s2.len() - 1] {
            let v = find_vertex_near(&arr_ll, p, 0.0)
                .expect("Line-to-Line interior curve sample must never move");
            assert_eq!(arr_ll.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr_ll.vertices[v].pos.y.to_bits(), p.y.to_bits());
            assert!(!arr_ll.vertices[v].snapped);
        }
        assert!(arr_ll.junction_vertices.is_empty());
    }

    #[test]
    fn unconnected_near_miss_snapping_priority_and_snap_bend_convergence() {
        // (a) 0.4 µm near-miss at 12° and 50 nm T-approach onto Line 1.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        let l1 = straight_line(
            "l1",
            vec![DVec2::new(0.1, 0.5), DVec2::new(0.9, 0.5)],
            false,
        );
        let ang12 = 12.0_f64.to_radians();
        let l2 = straight_line(
            "l2",
            vec![
                DVec2::new(0.4, 0.5 + 4e-7),
                DVec2::new(0.4 + 0.2 * ang12.cos(), 0.5 + 4e-7 + 0.2 * ang12.sin()),
            ],
            false,
        );
        let l3 = straight_line(
            "l3",
            vec![DVec2::new(0.6, 0.5 - 5e-8), DVec2::new(0.6, 0.2)],
            false,
        );
        let arr = PlanarArrangement::build(&outer, &names, &[], &[l1, l2, l3], &settings)
            .expect("sub-micron T-approaches must snap cleanly");
        assert!(find_vertex_near(&arr, DVec2::new(0.4, 0.5), 1e-12).is_some());
        assert!(find_vertex_near(&arr, DVec2::new(0.6, 0.5), 1e-12).is_some());

        // (b) Line vertex within EPS_SNAP_M of TWO distinct Outer vertices (12 µm short outer edge):
        // must snap strictly to the single closest Outer vertex without merging the two Outer vertices.
        let short_outer = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.5, 0.0),
            DVec2::new(0.5 + 12e-6, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(0.0, 1.0),
        ];
        let short_names = vec![
            "b0".into(),
            "b_short".into(),
            "b1".into(),
            "right".into(),
            "top".into(),
            "left".into(),
        ];
        // Line starts at (0.5 + 5e-6, 1e-6): dist to (0.5, 0) is ~5.1 µm, dist to (0.5+12e-6, 0) is ~7.1 µm.
        let near_two = straight_line(
            "near_two",
            vec![DVec2::new(0.5 + 5e-6, 1e-6), DVec2::new(0.5, 0.5)],
            false,
        );
        let arr_b =
            PlanarArrangement::build(&short_outer, &short_names, &[], &[near_two], &settings)
                .expect("snapping near two outer vertices must not merge outer vertices");
        // Both outer vertices remain exact and distinct.
        let o1 = find_vertex_near(&arr_b, DVec2::new(0.5, 0.0), 0.0).unwrap();
        let o2 = find_vertex_near(&arr_b, DVec2::new(0.5 + 12e-6, 0.0), 0.0).unwrap();
        assert_ne!(o1, o2);
        // Line starts at the closer outer vertex o1.
        let l_verts = arr_b.chain_vertices(&arr_b.line_chains[0]);
        assert_eq!(l_verts[0], o1);

        // (c) Snap-bend convergence case: snapping L2's start down by 9 µm onto L1 bends L2
        // across L3 (which sits 6 µm below L2's original position).
        let lb1 = straight_line(
            "lb1",
            vec![DVec2::new(0.1, 0.5), DVec2::new(0.9, 0.5)],
            false,
        );
        let lb2 = straight_line(
            "lb2",
            vec![DVec2::new(0.2, 0.5 + 9e-6), DVec2::new(0.8, 0.6)],
            false,
        );
        let lb3 = straight_line(
            "lb3",
            vec![
                DVec2::new(0.25, 0.5 - 0.1),
                DVec2::new(0.25, 0.5 + 3e-6 + (0.05 / 0.6) * (0.1 - 9e-6)),
            ],
            false,
        );
        // Make lb3 actually cross the post-snap position of lb2 while staying clear pre-snap:
        // At x = 0.25 (t = 1/12 along lb2):
        //   pre-snap y_lb2(0.25) = 0.5 + 9e-6 + (0.1 - 9e-6) / 12 = 0.508341583...
        //   post-snap y_lb2(0.25) = 0.5 + 0.1 / 12 = 0.508333333... (shifted down by 8.25 µm!)
        // Place lb3 horizontally at y = 0.508337 from x = 0.23 to x = 0.27 (below pre-snap by 4.6 µm,
        // crossed by post-snap at x ≈ 0.250022!).
        let _ = lb3;
        let lb3_horiz = straight_line(
            "lb3",
            vec![DVec2::new(0.23, 0.508337), DVec2::new(0.27, 0.508337)],
            false,
        );
        let arr_c =
            PlanarArrangement::build(&outer, &names, &[], &[lb1, lb2, lb3_horiz], &settings)
                .expect("snap-bend newly exposed crossing must converge cleanly");
        assert!(arr_c.passes <= MAX_ARRANGE_ITERS);
        // lb2 must be split at its newly exposed crossing with lb3.
        assert!(
            arr_c.line_chains[1].len() >= 2,
            "lb2 should split at newly exposed crossing with lb3"
        );
        assert!(
            arr_c.line_chains[2].len() >= 2,
            "lb3 should split at newly exposed crossing with lb2"
        );
    }

    #[test]
    fn determinism_across_runs_and_input_orderings() {
        let (outer, names) = unit_square();
        let hole = cw_rect_hole("h0", 0.7, 0.7, 0.85, 0.85);
        let settings = MeshingSettings::default();

        let l1 = straight_line(
            "l1",
            vec![DVec2::new(0.0, 0.3), DVec2::new(1.0, 0.3)],
            false,
        );
        let l2 = straight_line(
            "l2",
            vec![DVec2::new(0.3, 0.0), DVec2::new(0.3, 1.0)],
            false,
        );
        let l3 = straight_line(
            "l3",
            vec![DVec2::new(0.1, 0.1), DVec2::new(0.6, 0.6)],
            false,
        );

        // 1. Repeated runs must be bit-for-bit identical.
        let a1 = PlanarArrangement::build(
            &outer,
            &names,
            std::slice::from_ref(&hole),
            &[l1.clone(), l2.clone(), l3.clone()],
            &settings,
        )
        .unwrap();
        let a2 = PlanarArrangement::build(
            &outer,
            &names,
            std::slice::from_ref(&hole),
            &[l1.clone(), l2.clone(), l3.clone()],
            &settings,
        )
        .unwrap();

        assert_eq!(a1.vertices.len(), a2.vertices.len());
        for (v1, v2) in a1.vertices.iter().zip(&a2.vertices) {
            assert_eq!(v1.pos.x.to_bits(), v2.pos.x.to_bits());
            assert_eq!(v1.pos.y.to_bits(), v2.pos.y.to_bits());
        }
        assert_eq!(a1.edges, a2.edges);
        assert_eq!(a1.junction_vertices, a2.junction_vertices);

        // 2. Permuted line order AND reversed open line must yield the exact same geometric
        //    vertex coordinates (bit-for-bit) and undirected edge geometry.
        let l3_rev = straight_line(
            "l3",
            vec![DVec2::new(0.6, 0.6), DVec2::new(0.1, 0.1)],
            false,
        );
        let a_perm =
            PlanarArrangement::build(&outer, &names, &[hole], &[l3_rev, l1, l2], &settings)
                .unwrap();

        let sorted_coords = |a: &PlanarArrangement| -> Vec<(u64, u64)> {
            let mut v: Vec<(u64, u64)> = a
                .vertices
                .iter()
                .map(|v| (v.pos.x.to_bits(), v.pos.y.to_bits()))
                .collect();
            v.sort_unstable();
            v
        };
        assert_eq!(
            sorted_coords(&a1),
            sorted_coords(&a_perm),
            "permuted/reversed lines must yield bit-identical vertex coordinates"
        );
        assert_eq!(a1.edges.len(), a_perm.edges.len());
        assert_eq!(a1.junction_vertices.len(), a_perm.junction_vertices.len());
    }

    #[test]
    fn junction_angle_floor_rejects_material_and_metric_acute_crossings() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        // (a) 0.5° crossing between two internal lines in material space.
        let ang_half = 0.5_f64.to_radians();
        let c = DVec2::new(0.5, 0.5);
        let d_half = DVec2::new(ang_half.cos(), ang_half.sin());
        let err = PlanarArrangement::build(
            &outer,
            &names,
            &[],
            &[
                straight_line(
                    "line_alpha",
                    vec![c - DVec2::X * 0.3, c + DVec2::X * 0.3],
                    false,
                ),
                straight_line("line_beta", vec![c - d_half * 0.3, c + d_half * 0.3], false),
            ],
            &settings,
        )
        .expect_err("0.5-degree material crossing must be rejected");
        assert!(
            err.contains("line_alpha"),
            "error must name line_alpha: {err}"
        );
        assert!(
            err.contains("line_beta"),
            "error must name line_beta: {err}"
        );
        assert!(err.contains("0.50"), "error must report angle: {err}");
        assert!(
            err.contains("material"),
            "error must mention material space: {err}"
        );

        // (b) 0.5° crossing against a semantic outer edge "armhole" (never leaking "@part_...").
        let outer_arm = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.5, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(0.0, 1.0),
        ];
        let names_arm = vec![
            "armhole".into(),
            "armhole".into(),
            "right".into(),
            "top".into(),
            "left".into(),
        ];
        let err_outer = PlanarArrangement::build(
            &outer_arm,
            &names_arm,
            &[],
            &[straight_line(
                "dart_guide",
                vec![DVec2::new(0.2, 0.0), DVec2::new(0.2, 0.0) + d_half * 0.5],
                false,
            )],
            &settings,
        )
        .expect_err("0.5-degree outer-edge junction must be rejected");
        assert!(
            err_outer.contains("armhole"),
            "error must name semantic outer edge: {err_outer}"
        );
        assert!(
            err_outer.contains("dart_guide"),
            "error must name internal line: {err_outer}"
        );
        assert!(
            !err_outer.contains("@part_"),
            "error must never leak @part_: {err_outer}"
        );

        // (c) 3.0° material crossing (>= 2.0°) perpendicular to anisotropy = 4.0 axis -> ~0.75° metric (< 1.0°).
        let aniso_settings = MeshingSettings {
            anisotropy: 4.0,
            axis_degrees: 0.0,
            ..MeshingSettings::default()
        };
        let ang_93 = 93.0_f64.to_radians();
        let d_93 = DVec2::new(ang_93.cos(), ang_93.sin());
        let err_met = PlanarArrangement::build(
            &outer,
            &names,
            &[],
            &[
                straight_line(
                    "vert_a",
                    vec![c - DVec2::Y * 0.3, c + DVec2::Y * 0.3],
                    false,
                ),
                straight_line("vert_b", vec![c - d_93 * 0.3, c + d_93 * 0.3], false),
            ],
            &aniso_settings,
        )
        .expect_err(
            "0.75-degree metric crossing must be rejected even though material angle is 3.0°",
        );
        assert!(
            err_met.contains("vert_a"),
            "error must name vert_a: {err_met}"
        );
        assert!(
            err_met.contains("vert_b"),
            "error must name vert_b: {err_met}"
        );
        assert!(
            err_met.contains("metric"),
            "error must mention metric space: {err_met}"
        );

        // (d) 2.5° crossing under isotropic metric succeeds.
        let ang_25 = 2.5_f64.to_radians();
        let d_25 = DVec2::new(ang_25.cos(), ang_25.sin());
        PlanarArrangement::build(
            &outer,
            &names,
            &[],
            &[
                straight_line("ok_a", vec![c - DVec2::X * 0.3, c + DVec2::X * 0.3], false),
                straight_line("ok_b", vec![c - d_25 * 0.3, c + d_25 * 0.3], false),
            ],
            &settings,
        )
        .expect("2.5-degree isotropic crossing should succeed");
    }

    #[test]
    fn hole_rejection_matrix_and_allowed_closed_shapes() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        // 1. Hole outside panel.
        assert!(
            PlanarArrangement::build(
                &outer,
                &names,
                &[cw_rect_hole("out", 1.2, 0.2, 1.4, 0.4)],
                &[],
                &settings
            )
            .is_err()
        );

        // 2. Hole crossing outer contour.
        assert!(
            PlanarArrangement::build(
                &outer,
                &names,
                &[cw_rect_hole("cross", 0.8, 0.2, 1.2, 0.4)],
                &[],
                &settings
            )
            .is_err()
        );

        // 3. Hole sharing an edge with outer contour.
        assert!(
            PlanarArrangement::build(
                &outer,
                &names,
                &[cw_rect_hole("share_out", 0.2, 0.0, 0.4, 0.3)],
                &[],
                &settings
            )
            .is_err()
        );

        // 4a. Hole pinching outer contour at an outer edge midpoint.
        let pinch_mid = Hole {
            points: vec![
                DVec2::new(0.5, 0.0),
                DVec2::new(0.4, 0.3),
                DVec2::new(0.6, 0.3),
            ],
            edges: vec!["p0".into(), "p1".into(), "p2".into()],
        };
        assert!(
            PlanarArrangement::build(&outer, &names, &[pinch_mid], &[], &settings).is_err(),
            "hole touching outer edge at single vertex must be rejected"
        );

        // 4b. Hole pinching outer contour at an outer corner.
        let pinch_corner = Hole {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.1, 0.3),
                DVec2::new(0.3, 0.1),
            ],
            edges: vec!["c0".into(), "c1".into(), "c2".into()],
        };
        assert!(
            PlanarArrangement::build(&outer, &names, &[pinch_corner], &[], &settings).is_err(),
            "hole touching outer corner must be rejected"
        );

        // 5. Two overlapping holes.
        assert!(
            PlanarArrangement::build(
                &outer,
                &names,
                &[
                    cw_rect_hole("a", 0.2, 0.2, 0.5, 0.5),
                    cw_rect_hole("b", 0.4, 0.4, 0.7, 0.7),
                ],
                &[],
                &settings
            )
            .is_err()
        );

        // 6. Nested holes.
        assert!(
            PlanarArrangement::build(
                &outer,
                &names,
                &[
                    cw_rect_hole("big", 0.1, 0.1, 0.9, 0.9),
                    cw_rect_hole("small", 0.3, 0.3, 0.7, 0.7),
                ],
                &[],
                &settings
            )
            .is_err()
        );

        // 7. Two holes sharing an edge.
        assert!(
            PlanarArrangement::build(
                &outer,
                &names,
                &[
                    cw_rect_hole("left_h", 0.2, 0.2, 0.5, 0.6),
                    cw_rect_hole("right_h", 0.5, 0.3, 0.8, 0.5),
                ],
                &[],
                &settings
            )
            .is_err()
        );

        // 8a. Two holes touching at a single shared corner (pinch vertex).
        assert!(
            PlanarArrangement::build(
                &outer,
                &names,
                &[
                    cw_rect_hole("h1", 0.2, 0.2, 0.5, 0.5),
                    cw_rect_hole("h2", 0.5, 0.5, 0.8, 0.8),
                ],
                &[],
                &settings
            )
            .is_err()
        );

        // 8b. Two holes touching corner-to-edge (pinch vertex).
        let h_edge_pinch = Hole {
            points: vec![
                DVec2::new(0.5, 0.4),
                DVec2::new(0.7, 0.5),
                DVec2::new(0.7, 0.3),
            ],
            edges: vec!["e0".into(), "e1".into(), "e2".into()],
        };
        assert!(
            PlanarArrangement::build(
                &outer,
                &names,
                &[cw_rect_hole("h1", 0.2, 0.2, 0.5, 0.6), h_edge_pinch],
                &[],
                &settings
            )
            .is_err()
        );

        // 9. Two disjoint holes separated by 5 µm (< EPS_SNAP_M) must NOT merge or move!
        let h_near_a = cw_rect_hole("na", 0.2, 0.2, 0.5, 0.6);
        let h_near_b = cw_rect_hole("nb", 0.5 + 5e-6, 0.2, 0.8, 0.6);
        let arr_5um = PlanarArrangement::build(
            &outer,
            &names,
            &[h_near_a.clone(), h_near_b.clone()],
            &[],
            &settings,
        )
        .expect("5 µm separated holes must remain disjoint and valid");
        for &p in h_near_a.points.iter().chain(&h_near_b.points) {
            let v = find_vertex_near(&arr_5um, p, 0.0).expect("hole vertex must not move");
            assert_eq!(arr_5um.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr_5um.vertices[v].pos.y.to_bits(), p.y.to_bits());
        }

        // 10. Allowed closed internal shapes:
        //     - sharing full edge and partial edge with each other,
        //     - touching at a vertex,
        //     - overlapping,
        //     - sharing an edge with Outer,
        //     - sharing an edge with a Hole rim (staying outside hole interior).
        let hole = cw_rect_hole("cut", 0.7, 0.7, 0.9, 0.9);
        let closed_shapes = vec![
            // Shares bottom edge with Outer.
            straight_line(
                "s_outer",
                vec![
                    DVec2::new(0.1, 0.0),
                    DVec2::new(0.4, 0.0),
                    DVec2::new(0.4, 0.3),
                    DVec2::new(0.1, 0.3),
                ],
                true,
            ),
            // Shares partial edge with s_outer along x = 0.4.
            straight_line(
                "s_adj",
                vec![
                    DVec2::new(0.4, 0.05),
                    DVec2::new(0.6, 0.05),
                    DVec2::new(0.6, 0.25),
                    DVec2::new(0.4, 0.25),
                ],
                true,
            ),
            // Overlaps s_adj and touches s_outer corner (0.4, 0.3).
            straight_line(
                "s_overlap",
                vec![
                    DVec2::new(0.4, 0.3),
                    DVec2::new(0.5, 0.2),
                    DVec2::new(0.65, 0.35),
                    DVec2::new(0.5, 0.45),
                ],
                true,
            ),
            // Shares edge with hole left rim (0.7, 0.7)..(0.7, 0.9), staying outside hole.
            straight_line(
                "s_hole_rim",
                vec![
                    DVec2::new(0.55, 0.7),
                    DVec2::new(0.7, 0.7),
                    DVec2::new(0.7, 0.9),
                    DVec2::new(0.55, 0.9),
                ],
                true,
            ),
        ];
        let arr_ok = PlanarArrangement::build(&outer, &names, &[hole], &closed_shapes, &settings)
            .expect("edge-sharing, touching, and overlapping closed internal shapes must succeed");
        assert_eq!(arr_ok.line_chains.len(), 4);
        assert!(
            !arr_ok.junction_vertices.is_empty(),
            "shared/touching closed shapes must populate junction_vertices"
        );
    }

    #[test]
    fn lines_outside_fabric_or_crossing_hole_interior_or_bowtie_are_rejected() {
        let (outer, names) = unit_square();
        let hole = cw_rect_hole("h0", 0.3, 0.3, 0.7, 0.7);
        let settings = MeshingSettings::default();

        // Completely outside outer contour.
        let err1 = PlanarArrangement::build(
            &outer,
            &names,
            &[],
            &[straight_line(
                "outside",
                vec![DVec2::new(1.2, 0.2), DVec2::new(1.5, 0.8)],
                false,
            )],
            &settings,
        )
        .expect_err("line outside fabric must fail");
        assert!(
            err1.contains("inside the fabric"),
            "unexpected error: {err1}"
        );

        // Protruding 15 µm (> EPS_SNAP_M) outside outer contour.
        let err2 = PlanarArrangement::build(
            &outer,
            &names,
            &[],
            &[straight_line(
                "protrude",
                vec![DVec2::new(0.5, 0.5), DVec2::new(1.0 + 15e-6, 0.5)],
                false,
            )],
            &settings,
        )
        .expect_err("line protruding > EPS_SNAP_M outside fabric must fail");
        assert!(
            err2.contains("inside the fabric"),
            "unexpected error: {err2}"
        );

        // Passing across a hole interior.
        let err3 = PlanarArrangement::build(
            &outer,
            &names,
            &[hole],
            &[straight_line(
                "across_hole",
                vec![DVec2::new(0.1, 0.5), DVec2::new(0.9, 0.5)],
                false,
            )],
            &settings,
        )
        .expect_err("line passing across hole interior must fail");
        assert!(
            err3.contains("inside the fabric"),
            "unexpected error: {err3}"
        );

        // Self-intersecting bowtie internal line.
        let err4 = PlanarArrangement::build(
            &outer,
            &names,
            &[],
            &[straight_line(
                "bowtie",
                vec![
                    DVec2::new(0.2, 0.2),
                    DVec2::new(0.8, 0.8),
                    DVec2::new(0.8, 0.2),
                    DVec2::new(0.2, 0.8),
                ],
                false,
            )],
            &settings,
        )
        .expect_err("self-intersecting internal line must be rejected");
        assert!(
            err4.contains("intersects itself"),
            "unexpected error: {err4}"
        );
    }

    #[test]
    fn early_vertex_budget_and_zero_crossing_verifier_work() {
        let (outer, names) = unit_square();
        // 10x10 lattice produces 144 vertices; budget of 64 must fail fast.
        let small_budget = MeshingSettings {
            max_vertices: 64,
            ..MeshingSettings::default()
        };
        let mut lines = Vec::new();
        for i in 1..=10 {
            let t = i as f64 / 11.0;
            lines.push(straight_line(
                &format!("h{i}"),
                vec![DVec2::new(0.0, t), DVec2::new(1.0, t)],
                false,
            ));
            lines.push(straight_line(
                &format!("v{i}"),
                vec![DVec2::new(t, 0.0), DVec2::new(t, 1.0)],
                false,
            ));
        }
        let err = PlanarArrangement::build(&outer, &names, &[], &lines, &small_budget)
            .expect_err("exceeding max_vertices must fail fast");
        assert!(err.contains("vertex budget"), "unexpected error: {err}");

        // Direct test of verify_zero_crossings on an unsplit X-crossing.
        let verts = vec![
            ArrangementVertex {
                pos: DVec2::new(0.0, 0.0),
                kind: FeatureKind::Line,
                is_authored_anchor: true,
                is_free_end: true,
                is_interior_curve_sample: false,
                is_derived_crossing: false,
                source_order: 1,
                vertex_index: 0,
                snapped: false,
            },
            ArrangementVertex {
                pos: DVec2::new(1.0, 1.0),
                kind: FeatureKind::Line,
                is_authored_anchor: true,
                is_free_end: true,
                is_interior_curve_sample: false,
                is_derived_crossing: false,
                source_order: 1,
                vertex_index: 1,
                snapped: false,
            },
            ArrangementVertex {
                pos: DVec2::new(0.0, 1.0),
                kind: FeatureKind::Line,
                is_authored_anchor: true,
                is_free_end: true,
                is_interior_curve_sample: false,
                is_derived_crossing: false,
                source_order: 2,
                vertex_index: 0,
                snapped: false,
            },
            ArrangementVertex {
                pos: DVec2::new(1.0, 0.0),
                kind: FeatureKind::Line,
                is_authored_anchor: true,
                is_free_end: true,
                is_interior_curve_sample: false,
                is_derived_crossing: false,
                source_order: 2,
                vertex_index: 1,
                snapped: false,
            },
        ];
        let unsplit = vec![
            WorkingEdge {
                u: 0,
                v: 1,
                priority: 1,
                best_source_order: 1,
                best_segment_idx: 0,
                provenance: vec![],
            },
            WorkingEdge {
                u: 2,
                v: 3,
                priority: 1,
                best_source_order: 2,
                best_segment_idx: 0,
                provenance: vec![],
            },
        ];
        assert!(
            !verify_zero_crossings(&verts, &unsplit).unwrap(),
            "post-pass verifier must detect unsplit crossing"
        );
    }

    #[test]
    fn quilting_lattice_10x10_exact_counts_and_chains() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        let mut lines = Vec::new();
        for i in 1..=10 {
            let t = i as f64 / 11.0;
            lines.push(straight_line(
                &format!("h{i}"),
                vec![DVec2::new(0.0, t), DVec2::new(1.0, t)],
                false,
            ));
            lines.push(straight_line(
                &format!("v{i}"),
                vec![DVec2::new(t, 0.0), DVec2::new(t, 1.0)],
                false,
            ));
        }
        let arr = PlanarArrangement::build(&outer, &names, &[], &lines, &settings)
            .expect("10x10 quilting lattice should arrange cleanly");

        // 100 crossings + 40 outline T-junctions + 4 corners = 144 vertices.
        assert_eq!(arr.vertices.len(), 144);
        // 20 lines * 11 atomic edges + 4 outer edges * 11 atomic edges = 264 atomic edges.
        assert_eq!(arr.edges.len(), 264);
        // 100 crossings + 40 T-junctions = 140 junction vertices (excluding the 4 ordinary outer corners).
        assert_eq!(arr.junction_vertices.len(), 140);
        for &corner in &outer {
            let cv = find_vertex_near(&arr, corner, 0.0).unwrap();
            assert!(!arr.junction_vertices.contains(&cv));
        }
        for lc in &arr.line_chains {
            assert_eq!(lc.len(), 11);
            assert!((chain_length(&arr, lc) - 1.0).abs() < 1e-12);
        }
        assert!(
            arr.passes <= 2,
            "clean lattice should converge in <= 2 passes"
        );
    }

    #[test]
    fn mutual_equal_priority_near_miss_does_not_oscillate() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        // True mutual near-miss: both free ends sit within 6 µm of each other's segment,
        // while staying > EPS_SNAP_M apart from each other's endpoint (testing Step 2's
        // equal-priority mutual-oscillation tie-break).
        let a1 = straight_line(
            "a1",
            vec![DVec2::new(0.5, 0.5 + 6e-6), DVec2::new(0.8, 0.5 + 6e-6)],
            false,
        );
        let a2 = straight_line(
            "a2",
            vec![DVec2::new(0.5 + 15e-6, 0.5), DVec2::new(0.2, 0.5)],
            false,
        );
        assert!(a1.points[0].distance(a2.points[0]) > EPS_SNAP_M);
        assert!(point_segment_distance(a1.points[0], a2.points[0], a2.points[1]) <= EPS_SNAP_M);
        assert!(point_segment_distance(a2.points[0], a1.points[0], a1.points[1]) <= EPS_SNAP_M);

        let arr = PlanarArrangement::build(&outer, &names, &[], &[a1, a2], &settings)
            .expect("mutual equal-priority near-miss must converge without oscillation");
        assert!(arr.passes <= MAX_ARRANGE_ITERS);
    }

    #[test]
    fn hole_splitting_panel_into_two_islands_rejected() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        // Hole spans from x = 0.0 to x = 1.0 across the middle, disconnecting top and bottom halves.
        let split_hole = cw_rect_hole("split", 0.0, 0.4, 1.0, 0.6);
        assert!(
            PlanarArrangement::build(&outer, &names, &[split_hole], &[], &settings).is_err(),
            "hole splitting panel into two islands must be rejected"
        );
    }

    #[test]
    fn boundary_edge_sharing_outer_and_partial_collinear_line_chains() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        // Open polyline enters from interior, runs collinearly along bottom edge (0.2..0.7, 0.0),
        // then turns back into the interior.
        let l = straight_line(
            "l_share",
            vec![
                DVec2::new(0.2, 0.3),
                DVec2::new(0.2, 0.0),
                DVec2::new(0.7, 0.0),
                DVec2::new(0.7, 0.3),
            ],
            false,
        );
        let arr = PlanarArrangement::build(&outer, &names, &[], &[l], &settings)
            .expect("line partially sharing outer edge must succeed");

        // Bottom edge (outer_chains[0]) splits into 3 atomic edges: (0..0.2), (0.2..0.7), (0.7..1.0).
        assert_eq!(arr.outer_chains[0].len(), 3);
        let shared_edge_idx = arr.outer_chains[0][1].edge_idx;
        let prov = &arr.edges[shared_edge_idx].provenance;
        assert!(prov.iter().any(|p| p.source == SourceId::Outer));
        assert!(prov.iter().any(|p| p.source == SourceId::Line(0)));

        // Total line length preserved to machine precision (0.3 + 0.5 + 0.3 = 1.1 m).
        assert!((chain_length(&arr, &arr.line_chains[0]) - 1.1).abs() < 1e-12);
        // Both endpoints of the shared stretch are junction vertices.
        let v_a = find_vertex_near(&arr, DVec2::new(0.2, 0.0), 1e-12).unwrap();
        let v_b = find_vertex_near(&arr, DVec2::new(0.7, 0.0), 1e-12).unwrap();
        assert!(arr.junction_vertices.contains(&v_a));
        assert!(arr.junction_vertices.contains(&v_b));
    }

    #[test]
    fn post_arrangement_winding_number_concave_polygon() {
        // Concave L-shaped panel: [0,1]x[0,1] minus [0.5,1]x[0.5,1].
        let outer = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 0.5),
            DVec2::new(0.5, 0.5),
            DVec2::new(0.5, 1.0),
            DVec2::new(0.0, 1.0),
        ];
        let names: Vec<String> = (0..6).map(|i| format!("e{i}")).collect();
        let hole = cw_rect_hole("h", 0.1, 0.1, 0.3, 0.3);
        let settings = MeshingSettings::default();

        // Valid crossing inside L-shape.
        let ok_lines = vec![
            straight_line(
                "ok1",
                vec![DVec2::new(0.0, 0.4), DVec2::new(1.0, 0.4)],
                false,
            ),
            straight_line(
                "ok2",
                vec![DVec2::new(0.4, 0.0), DVec2::new(0.4, 1.0)],
                false,
            ),
        ];
        let arr = PlanarArrangement::build(
            &outer,
            &names,
            std::slice::from_ref(&hole),
            &ok_lines,
            &settings,
        )
        .expect("concave L-shape with hole and crossing lines must succeed");

        assert!(arr.is_material(DVec2::new(0.75, 0.25)));
        assert!(arr.is_material(DVec2::new(0.25, 0.75)));
        assert!(!arr.is_material(DVec2::new(0.75, 0.75))); // concave exterior bay
        assert!(!arr.is_material(DVec2::new(0.2, 0.2))); // inside hole

        // Line touching the reflex corner (0.5, 0.5) from strictly inside the L-shape succeeds.
        let touch_reflex = straight_line(
            "touch_reflex",
            vec![DVec2::new(0.25, 0.75), DVec2::new(0.75, 0.25)],
            false,
        );
        let arr_reflex = PlanarArrangement::build(
            &outer,
            &names,
            std::slice::from_ref(&hole),
            &[touch_reflex],
            &settings,
        )
        .expect("line touching reflex corner from inside material must succeed");
        let v_reflex = find_vertex_near(&arr_reflex, DVec2::new(0.5, 0.5), 1e-12).unwrap();
        assert!(arr_reflex.junction_vertices.contains(&v_reflex));

        // Line bridging across the concave exterior bay through (0.6, 0.6) must be rejected.
        let bridge_bay = straight_line(
            "bad_bridge",
            vec![DVec2::new(0.3, 0.9), DVec2::new(0.9, 0.3)],
            false,
        );
        let err = PlanarArrangement::build(&outer, &names, &[hole], &[bridge_bay], &settings)
            .expect_err("line crossing concave exterior bay must be rejected");
        assert!(err.contains("inside the fabric"), "unexpected error: {err}");
    }

    #[test]
    fn quilting_lattice_100x100_scales_with_exact_counts() {
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default(); // max_vertices = 20_000
        let mut lines = Vec::with_capacity(200);
        for i in 1..=100 {
            let t = i as f64 / 101.0;
            lines.push(straight_line(
                &format!("h{i}"),
                vec![DVec2::new(0.0, t), DVec2::new(1.0, t)],
                false,
            ));
            lines.push(straight_line(
                &format!("v{i}"),
                vec![DVec2::new(t, 0.0), DVec2::new(t, 1.0)],
                false,
            ));
        }
        let arr = PlanarArrangement::build(&outer, &names, &[], &lines, &settings).expect(
            "100x100 quilting lattice (10,000 crossings) must arrange inside default budget",
        );

        // 10,000 interior crossings + 400 outline T-junctions + 4 corners = 10,404 vertices.
        assert_eq!(arr.vertices.len(), 10_404);
        // 200 lines * 101 atomic edges + 4 outer edges * 101 atomic edges = 20,604 atomic edges.
        assert_eq!(arr.edges.len(), 20_604);
        // 10,400 junction vertices (excluding the 4 ordinary outer corners).
        assert_eq!(arr.junction_vertices.len(), 10_400);
        assert!(arr.passes <= 2);
    }

    #[test]
    fn four_line_remap_cycle_terminates_without_hanging() {
        // Review Finding 1 reproducer: 4 straight lines on [0,1]^2 where Step 1 merges
        // L0/L3 at w1 and L1/L2 at w2 (12.04 µm apart, snapped=false), and naive Step 3
        // remaps w2 -> w1 and w1 -> w2 in the same pass, causing an infinite loop.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        let lines = vec![
            straight_line(
                "l0",
                vec![DVec2::new(0.20, 0.500000), DVec2::new(0.500000, 0.500000)],
                false,
            ),
            straight_line(
                "l1",
                vec![DVec2::new(0.20, 0.500008), DVec2::new(0.500009, 0.500008)],
                false,
            ),
            straight_line(
                "l2",
                vec![DVec2::new(0.500009, 0.500008), DVec2::new(0.75, 0.500008)],
                false,
            ),
            straight_line(
                "l3",
                vec![DVec2::new(0.500000, 0.500000), DVec2::new(0.75, 0.500000)],
                false,
            ),
        ];
        // Must terminate promptly and converge cleanly (never hang).
        let arr = PlanarArrangement::build(&outer, &names, &[], &lines, &settings)
            .expect("4-line remap-cycle reproducer must converge cleanly without hanging");
        assert!(arr.passes <= MAX_ARRANGE_ITERS);
        assert_eq!(arr.line_chains.len(), 4);

        // Defensive cycle-safety check on apply_vertex_remap itself: a cyclic map must return
        // an explicit Err rather than looping forever.
        let mut dummy_paths = vec![SourceSegmentChain {
            source: SourceId::Line(0),
            segment_idx: 0,
            source_order: 1,
            kind: FeatureKind::Line,
            verts: vec![0, 1],
        }];
        let mut cyclic = BTreeMap::new();
        cyclic.insert(0usize, 1usize);
        cyclic.insert(1usize, 0usize);
        let err = apply_vertex_remap(&mut dummy_paths, &cyclic)
            .expect_err("cyclic vertex remap must return Err rather than hang");
        assert!(err.contains("Cycle"), "unexpected error: {err}");
    }

    #[test]
    fn exact_zero_offset_curved_outer_sharing_via_outline_to_shape() {
        // Review Finding 2a: exact 0.0 m curved contour sharing from shapes2d::outline_to_shape
        // must converge and keep the Outer contour bit-identical.
        use crate::garment::{polygon::PolygonPattern, shapes2d};

        // Smooth closed 4-corner curved panel with mirrored handles so outline_to_shape
        // emits the exact cubic curves at 0.0 m offset.
        let mut curves_map = BTreeMap::new();
        let p0 = DVec2::new(0.0, 0.0);
        let p1 = DVec2::new(1.0, 0.0);
        let p2 = DVec2::new(1.0, 1.0);
        let p3 = DVec2::new(0.0, 1.0);
        let t0 = DVec2::new(0.15, -0.15);
        let t1 = DVec2::new(0.15, 0.15);
        let t2 = DVec2::new(-0.15, 0.15);
        let t3 = DVec2::new(-0.15, -0.15);
        curves_map.insert("e0".into(), [p0 + t0, p1 - t1]);
        curves_map.insert("e1".into(), [p1 + t1, p2 - t2]);
        curves_map.insert("e2".into(), [p2 + t2, p3 - t3]);
        curves_map.insert("e3".into(), [p3 + t3, p0 - t0]);

        let poly = PolygonPattern {
            points: vec![p0, p1, p2, p3],
            edges: vec!["e0".into(), "e1".into(), "e2".into(), "e3".into()],
            subdivisions: 0,
            meshing: None,
            curves: curves_map,
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };

        let mut outer = Vec::new();
        let mut outer_names = Vec::new();
        for k in 0..poly.points.len() {
            let pts = poly.edge_points(k).unwrap();
            assert!(pts.len() >= 5, "curved edge should flatten to >= 5 samples");
            for &p in &pts[..pts.len() - 1] {
                outer.push(p);
                outer_names.push(poly.edges[k].clone());
            }
        }

        let exact_shape = shapes2d::outline_to_shape("exact_outline".into(), &poly).unwrap();
        let settings = MeshingSettings::default();
        let arr = PlanarArrangement::build(&outer, &outer_names, &[], &[exact_shape], &settings)
            .expect("exact 0.0 m curved outer sharing from outline_to_shape must converge");

        for &p in &outer {
            let v = find_vertex_near(&arr, p, 0.0)
                .expect("outer contour vertex must remain bit-identical");
            assert_eq!(arr.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr.vertices[v].pos.y.to_bits(), p.y.to_bits());
        }
        assert_eq!(arr.outer_cycle.len(), outer.len());
    }

    #[test]
    fn curve_sample_coincident_with_outer_vertex_has_no_zero_length_edge() {
        // Review Finding 2b: a curve sample of a curved Line landing on (within <= 1e-12 m of)
        // an Outer vertex must deduplicate cleanly onto the Outer vertex without creating a
        // zero-length edge.
        let settings = MeshingSettings::default();
        let curved_line = InternalLine {
            id: "arc_touch".into(),
            points: vec![DVec2::new(0.2, 0.4), DVec2::new(0.8, 0.4)],
            tangents: vec![DVec2::new(0.2, 0.3), DVec2::new(0.2, -0.3)],
            closed: false,
            group: None,
        };
        let samples = curved_line.samples().unwrap();
        assert!(samples.len() >= 9);
        let mid_sample = samples[samples.len() / 2];

        // Place a reflex-like / indented Outer vertex at `mid_sample` (exact 0.0 m) and also
        // shifted by 5e-13 m (within EXACT_COINCIDENCE_M = 1e-12 m), staying above the curve.
        for offset in [0.0, 5e-13] {
            let outer_v = mid_sample + DVec2::new(0.0, offset);
            let outer = vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(1.0, 0.0),
                DVec2::new(1.0, 1.0),
                outer_v,
                DVec2::new(0.0, 1.0),
            ];
            let names = vec![
                "bottom".into(),
                "right".into(),
                "top_r".into(),
                "top_l".into(),
                "left".into(),
            ];
            let arr = PlanarArrangement::build(
                &outer,
                &names,
                &[],
                std::slice::from_ref(&curved_line),
                &settings,
            )
            .expect("curve sample within 1e-12 m of Outer vertex must arrange cleanly");

            let ov_idx =
                find_vertex_near(&arr, outer_v, 0.0).expect("outer vertex must stay bit-identical");
            assert_eq!(arr.vertices[ov_idx].pos.x.to_bits(), outer_v.x.to_bits());
            assert_eq!(arr.vertices[ov_idx].pos.y.to_bits(), outer_v.y.to_bits());
            assert!(arr.junction_vertices.contains(&ov_idx));
            for e in &arr.edges {
                let len = arr.vertices[e.u].pos.distance(arr.vertices[e.v].pos);
                assert!(len > 1e-12, "found degenerate edge of length {len:.3e}");
            }
        }
    }

    #[test]
    fn disjoint_curved_lines_80nm_apart_do_not_snap_or_create_junctions() {
        // Review Finding 2c: two disjoint curved lines whose interior curve samples pass 80 nm
        // (8e-8 m <= EPS_MERGE_M = 1e-7 m) apart must NOT snap Line-to-Line and must produce
        // zero junction vertices.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        // Two opposite-curving arcs whose apices are 80 nm apart while endpoints are 20 cm apart.
        let c_top = InternalLine {
            id: "c_top".into(),
            points: vec![DVec2::new(0.2, 0.6), DVec2::new(0.8, 0.6)],
            tangents: vec![DVec2::new(0.2, -0.1 / 0.75), DVec2::new(0.2, 0.1 / 0.75)],
            closed: false,
            group: None,
        };
        let s_top = c_top.samples().unwrap();
        let min_top_y = s_top[1..s_top.len() - 1]
            .iter()
            .map(|p| p.y)
            .fold(f64::INFINITY, f64::min);

        let c_bot = InternalLine {
            id: "c_bot".into(),
            points: vec![DVec2::new(0.2, 0.4), DVec2::new(0.8, 0.4)],
            tangents: vec![
                DVec2::new(0.2, (min_top_y - 8e-8 - 0.4) / 0.75),
                DVec2::new(0.2, -(min_top_y - 8e-8 - 0.4) / 0.75),
            ],
            closed: false,
            group: None,
        };
        let s_bot = c_bot.samples().unwrap();
        let max_bot_y = s_bot[1..s_bot.len() - 1]
            .iter()
            .map(|p| p.y)
            .fold(f64::NEG_INFINITY, f64::max);
        let gap = min_top_y - max_bot_y;
        assert!(
            gap > 0.0 && gap <= EPS_MERGE_M,
            "test setup: expected 0 < gap <= EPS_MERGE_M (100 nm), got {gap:.3e}"
        );

        let arr = PlanarArrangement::build(&outer, &names, &[], &[c_top, c_bot], &settings)
            .expect("disjoint curved lines 80 nm apart must arrange cleanly");
        assert!(
            arr.junction_vertices.is_empty(),
            "disjoint curved lines 80 nm apart must produce 0 junction vertices, got {:?}",
            arr.junction_vertices
        );
        for &p in s_top[1..s_top.len() - 1]
            .iter()
            .chain(&s_bot[1..s_bot.len() - 1])
        {
            let v = find_vertex_near(&arr, p, 0.0)
                .expect("interior curve sample must stay bit-identical");
            assert_eq!(arr.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr.vertices[v].pos.y.to_bits(), p.y.to_bits());
            assert!(!arr.vertices[v].snapped);
        }
    }

    #[test]
    fn five_degree_wedge_dist_bc_under_10um_straight_curved_and_pass1_snap() {
        // Review Findings 3a & 3b(i): 5° wedge with B at 80 µm from apex A (so dist(B, C) ≈ 9.1 µm
        // <= EPS_SNAP_M) must not collapse:
        // (a) straight legs across a pass-1 snap (where B is created in Pass 0 and C in Pass 1),
        // (b) curved leg having an interior curve sample within 9 µm of C.
        let settings = MeshingSettings::default();
        let ang2 = 5.0_f64.to_radians();
        let dir1 = DVec2::new(1.0, 0.0);
        let dir2 = DVec2::new(ang2.cos(), ang2.sin());
        let ang3 = 135.0_f64.to_radians();
        let dir3 = DVec2::new(ang3.cos(), ang3.sin());

        // --- (a) Straight-leg 5° wedge with B at 80 µm and C created on Pass 1 ---
        let (outer, names) = unit_square();
        let apex0 = DVec2::new(0.5, 0.5);
        let b0 = apex0 + dir1 * 80e-6;
        let t_c = 80e-6 / (ang2.cos() + ang2.sin());
        let c0 = apex0 + dir2 * t_c;
        let dist_bc = b0.distance(c0);
        assert!(
            dist_bc < EPS_SNAP_M,
            "test setup: dist(B, C) must be < EPS_SNAP_M, got {dist_bc:.3e}"
        );
        let l1_s = straight_line("l1", vec![apex0 - dir1 * 0.2, apex0 + dir1 * 0.2], false);
        let l2_s = straight_line("l2", vec![apex0 - dir2 * 0.2, apex0 + dir2 * 0.2], false);
        let l3_s = straight_line("l3", vec![b0 - dir3 * 0.2, b0 + dir3 * 0.2], false);
        let arr_a1 =
            PlanarArrangement::build(&outer, &names, &[], &[l1_s.clone(), l2_s, l3_s], &settings)
                .expect("straight 5° wedge with B at 80 µm must not collapse");
        let va1 = find_vertex_near(&arr_a1, apex0, 1e-12).expect("A missing");
        let vb1 = find_vertex_near(&arr_a1, b0, 1e-12).expect("B missing");
        let vc1 = find_vertex_near(&arr_a1, c0, 1e-12).expect("C missing");
        assert_ne!(va1, vb1);
        assert_ne!(va1, vc1);
        assert_ne!(vb1, vc1);

        // (a2) Explicit Pass-1 crossing C (9.1 µm from Pass-0 derived crossing B):
        // L1 (0°) and L3 (135° through B = (0.5 + 80 µm, 0.5)) cross at B in Pass 0.
        // L3 ends 1.5 µm past C at q_tip2, coinciding with the middle immovable interior curve
        // sample of downward-opening cubic arch l_cap2 (so L3 merges there in Pass 0 Step 1
        // without moving). L2 runs 110 µm from apex0 at 5° with its right tip shifted 6 µm along
        // -n_rail (30° rail normal) so it misses L3 in Pass 0, while l_rail starts 6 µm along
        // +n_rail (12 µm > EPS_SNAP_M away) and snaps onto l_wall_l/l_wall_r in Pass 0 Step 2.
        // In Pass 1 Step 2, L2's right tip snaps +6 µm * n_rail onto l_rail at p_right2_final,
        // swinging L2 across L3 at exact C (9.1 µm from Pass-0 derived crossing B) in Pass 1 Step 3.
        let q_tip2 = c0 + dir3 * 1.5e-6;
        // Symmetric downward-opening cubic arch whose middle interior curve sample sits at exact
        // q_tip2 (immovable!): in Pass 0 Step 1, q_tip2 merges onto that immovable curve sample
        // without moving (zero pivot of L3, so L3 passes through exact b0 and c0), and Step 2
        // never drags the immovable curve sample toward pre-snap L2. Every other point of the
        // arch lies strictly below y = q_tip2.y, so pre-snap L2 misses it completely in Pass 0.
        let l_cap2 = InternalLine {
            id: "l_cap2".into(),
            points: vec![
                DVec2::new(q_tip2.x - 0.0005, q_tip2.y - 0.02),
                DVec2::new(q_tip2.x + 0.0005, q_tip2.y - 0.02),
            ],
            tangents: vec![
                DVec2::new(0.0001, 0.02 / 0.75),
                DVec2::new(0.0001, -0.02 / 0.75),
            ],
            closed: false,
            group: None,
        };
        let cap_samples = l_cap2.samples().unwrap();
        let cap_mid = cap_samples[cap_samples.len() / 2];
        assert!(
            cap_mid.distance(q_tip2) < 1e-12,
            "test setup: arch apex curve sample must coincide with q_tip2"
        );
        let l3_p1 = straight_line("l3_p1", vec![b0 - dir3 * 0.05, q_tip2], false);
        // 30° rail through p_right2_final with normal n_rail = (0.5, -0.866) pointing down-right:
        // - p_right2_pre starts 6 µm up-left (-n_rail), so pre-snap L2 passes ~3.7 µm above c0
        //   and misses L3 completely in Pass 0.
        // - l_rail starts 6 µm down-right (+n_rail), 12 µm (> EPS_SNAP_M) from p_right2_pre, and
        //   never crosses L2. Its distant endpoints (±0.01 along 30°) snap onto l_wall_l/l_wall_r
        //   in Pass 0 Step 2, moving l_rail onto p_right2_final.
        // - In Pass 1 Step 2, p_right2_pre snaps +6 µm * n_rail onto exact p_right2_final (meeting
        //   l_rail at 25°), swinging L2 across L3 at exact c0 (9.1 µm from Pass-0 crossing b0).
        let p_right2_final = apex0 + dir2 * 110e-6;
        let rail_ang = 30.0_f64.to_radians();
        let t_rail = DVec2::new(rail_ang.cos(), rail_ang.sin());
        let n_rail = DVec2::new(rail_ang.sin(), -rail_ang.cos());
        let p_right2_pre = p_right2_final - n_rail * 6e-6;
        let l2_p1 = straight_line("l2_p1", vec![apex0, p_right2_pre], false);
        let l_wall_l = straight_line(
            "l_wall_l",
            vec![
                p_right2_final - t_rail * 0.02,
                p_right2_final - t_rail * 0.005,
            ],
            false,
        );
        let l_wall_r = straight_line(
            "l_wall_r",
            vec![
                p_right2_final + t_rail * 0.005,
                p_right2_final + t_rail * 0.02,
            ],
            false,
        );
        let l_rail = straight_line(
            "l_rail",
            vec![
                p_right2_final + n_rail * 6e-6 - t_rail * 0.01,
                p_right2_final + n_rail * 6e-6 + t_rail * 0.01,
            ],
            false,
        );
        let arr_p1 = PlanarArrangement::build(
            &outer,
            &names,
            &[],
            &[l1_s, l3_p1, l_cap2, l_wall_l, l_wall_r, l_rail, l2_p1],
            &settings,
        )
        .expect("5° wedge with Pass-1 crossing C at 9.1 µm from Pass-0 B must not collapse");
        assert!(
            arr_p1.passes >= 2,
            "test setup: expected >= 2 passes so C is created on Pass 1, got {}",
            arr_p1.passes
        );
        let va_p1 = find_vertex_near(&arr_p1, apex0, 1e-10).expect("Pass-1 wedge vertex A missing");
        let vb_p1 = find_vertex_near(&arr_p1, b0, 1e-10).expect("Pass-1 wedge vertex B missing");
        let vc_p1 = find_vertex_near(&arr_p1, c0, 1e-10)
            .expect("Pass-1 wedge vertex C missing (bound to Pass-0 derived crossing B!)");
        assert_ne!(va_p1, vb_p1);
        assert_ne!(va_p1, vc_p1);
        assert_ne!(vb_p1, vc_p1);
    }

    #[test]
    fn five_degree_wedge_with_curved_leg_does_not_bind_crossing_to_curve_sample() {
        // Review Finding 3b(i): 5° wedge with B at 80 µm from apex A (dist(B, C) ≈ 9.1 µm) whose
        // curved leg has an interior curve sample within 9 µm of C must not zip C onto the sample.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        let ang2 = 5.0_f64.to_radians();
        let t_c = 80e-6 / (ang2.cos() + ang2.sin());

        let curved_l1 = InternalLine {
            id: "curved_l1".into(),
            points: vec![DVec2::new(0.2, 0.5), DVec2::new(0.8, 0.5)],
            tangents: vec![DVec2::new(0.2, 0.02), DVec2::new(0.2, -0.02)],
            closed: false,
            group: None,
        };
        let s_l1 = curved_l1.samples().unwrap();
        assert!(s_l1.len() >= 9);
        let mid_idx = s_l1.len() / 2;
        let sample_s = s_l1[mid_idx];
        let seg_dir1 = (s_l1[mid_idx] - s_l1[mid_idx - 1]).normalize();
        let rot = |v: DVec2, rad: f64| {
            let (si, co) = rad.sin_cos();
            DVec2::new(co * v.x - si * v.y, si * v.x + co * v.y)
        };
        let seg_len = s_l1[mid_idx].distance(s_l1[mid_idx - 1]);
        assert!(seg_len > 100e-6);
        let apex_c = sample_s - seg_dir1 * 73.56e-6;
        let dir2_c = rot(seg_dir1, 5.0_f64.to_radians());
        let dir3_c = rot(seg_dir1, 135.0_f64.to_radians());
        let b_c = apex_c + seg_dir1 * 80e-6;
        let c_c = apex_c + dir2_c * t_c;
        assert!(
            sample_s.distance(c_c) < 9e-6,
            "test setup: curve sample s must lie within 9 µm of C, got {:.3e}",
            sample_s.distance(c_c)
        );

        let l2_c = straight_line(
            "l2_c",
            vec![apex_c - dir2_c * 0.15, apex_c + dir2_c * 0.15],
            false,
        );
        let l3_c = straight_line(
            "l3_c",
            vec![b_c - dir3_c * 0.15, b_c + dir3_c * 0.15],
            false,
        );
        let arr_c =
            PlanarArrangement::build(&outer, &names, &[], &[curved_l1, l2_c, l3_c], &settings)
                .expect("curved-leg 5° wedge must arrange without zipping");

        // Curve sample `sample_s` must NOT have C bound to it and must remain untouched!
        let vs = find_vertex_near(&arr_c, sample_s, 0.0).expect("curve sample s must not move");
        assert_eq!(arr_c.vertices[vs].pos.x.to_bits(), sample_s.x.to_bits());
        assert_eq!(arr_c.vertices[vs].pos.y.to_bits(), sample_s.y.to_bits());
        let vc_c = find_vertex_near(&arr_c, c_c, 1e-10)
            .expect("crossing C must keep its own vertex (not bind to curve sample s)");
        assert_ne!(vc_c, vs);
        assert!(
            !arr_c.junction_vertices.contains(&vs),
            "untouched curve sample s must not become a junction vertex"
        );
    }

    #[test]
    fn mid_segment_t_junction_five_degree_wedge_and_exact_touch_not_snapped() {
        // Review Findings 4a & 4b:
        // (a) L2 starts at a mid-segment T-junction A (1 µm off L1 -> snaps in same pass) and goes
        //     at 5° to an authored anchor C 80 µm away (6.97 µm <= EPS_SNAP_M from L1): C must NOT
        //     snap flat onto L1.
        // (b) Exact dist == 0.0 T-junction on L1 must NOT mark A as `snapped = true` in Step 2,
        //     and must still keep C from collapsing onto L1.
        // (c) 3-line mid-segment T-junction 5° wedge where L3 starts at authored anchor B on L1
        //     (80 µm from A) and crosses L2 at C (9.1 µm from B) preserves all 3 distinct vertices.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();
        let ang5 = 5.0_f64.to_radians();
        let dir5 = DVec2::new(ang5.cos(), ang5.sin());

        let l1 = straight_line(
            "l1",
            vec![DVec2::new(0.2, 0.5), DVec2::new(0.8, 0.5)],
            false,
        );

        // (a) Same-pass T-junction at A (1 µm above L1), C at 80 µm along 5° (6.97 µm above L1).
        let a_near = DVec2::new(0.5, 0.5 + 1e-6);
        let c_anchor = DVec2::new(0.5, 0.5) + dir5 * 80e-6;
        assert!(c_anchor.y - 0.5 < EPS_SNAP_M);
        let l2_near = straight_line(
            "l2_near",
            vec![a_near, c_anchor, DVec2::new(0.7, 0.6)],
            false,
        );
        let arr_a =
            PlanarArrangement::build(&outer, &names, &[], &[l1.clone(), l2_near], &settings)
                .expect("mid-segment T-junction 5° wedge must not collapse");
        let vc_a = find_vertex_near(&arr_a, c_anchor, 1e-12)
            .expect("authored anchor C 6.97 µm above L1 must NOT collapse onto L1");
        assert!(!arr_a.vertices[vc_a].snapped);

        // (b) Exact dist == 0.0 T-junction at A = (0.5, 0.5): A must NOT be marked snapped.
        let a_exact = DVec2::new(0.5, 0.5);
        let l2_exact = straight_line(
            "l2_exact",
            vec![a_exact, c_anchor, DVec2::new(0.7, 0.6)],
            false,
        );
        let arr_b =
            PlanarArrangement::build(&outer, &names, &[], &[l1.clone(), l2_exact], &settings)
                .expect("exact mid-segment T-junction 5° wedge must succeed");
        let va_b = find_vertex_near(&arr_b, a_exact, 0.0).expect("exact T-junction A missing");
        assert!(
            !arr_b.vertices[va_b].snapped,
            "dist == 0.0 T-junction must NOT be marked snapped in Step 2"
        );
        let vc_b = find_vertex_near(&arr_b, c_anchor, 1e-12)
            .expect("authored anchor C must remain at exact 5° position");
        assert!(!arr_b.vertices[vc_b].snapped);

        // (c) 3-line mid-segment T-junction 5° wedge with B at 80 µm (authored anchor on L1).
        let ang3 = 135.0_f64.to_radians();
        let dir3 = DVec2::new(ang3.cos(), ang3.sin());
        let b_pt = DVec2::new(0.5 + 80e-6, 0.5);
        let t_c = 80e-6 / (ang5.cos() + ang5.sin());
        let c_pt = a_exact + dir5 * t_c;
        let l2_full = straight_line("l2_full", vec![a_exact, a_exact + dir5 * 0.2], false);
        let l3_t = straight_line("l3_t", vec![b_pt, b_pt + dir3 * 0.1], false);
        let arr_c = PlanarArrangement::build(&outer, &names, &[], &[l1, l2_full, l3_t], &settings)
            .expect("3-line mid-segment T-junction 5° wedge must not collapse");
        let va_c = find_vertex_near(&arr_c, a_exact, 1e-12).expect("A missing");
        let vb_c = find_vertex_near(&arr_c, b_pt, 1e-12).expect("B missing");
        let vc_c = find_vertex_near(&arr_c, c_pt, 1e-12).expect("C missing");
        assert_ne!(va_c, vb_c);
        assert_ne!(va_c, vc_c);
        assert_ne!(vb_c, vc_c);
    }

    #[test]
    fn crossing_8_5um_from_reflex_outer_corner_keeps_own_vertex_and_passes_angle_floor() {
        // Review Finding 3b(ii): two internal lines crossing 8.49 µm (< EPS_SNAP_M) from a reflex
        // Outer corner must keep their own derived crossing vertex (never pulled onto the corner)
        // and pass the 2.0° angle floor.
        let outer = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 0.5),
            DVec2::new(0.5, 0.5),
            DVec2::new(0.5, 1.0),
            DVec2::new(0.0, 1.0),
        ];
        let names: Vec<String> = (0..6).map(|i| format!("e{i}")).collect();
        let settings = MeshingSettings::default();

        let reflex = DVec2::new(0.5, 0.5);
        let cross_pt = DVec2::new(0.5 - 6e-6, 0.5 - 6e-6);
        let dist = reflex.distance(cross_pt);
        assert!(
            (dist - 8.485e-6).abs() < 1e-7 && dist < EPS_SNAP_M,
            "test setup: crossing must be ~8.5 µm from reflex corner, got {dist:.3e}"
        );

        // L1 passes through cross_pt sloping -0.5° downward to the right, and L2 passes through
        // cross_pt tilted 5° off vertical (so neither line's endpoints lie within EPS_SNAP_M of
        // Outer, and they cross cleanly at 84.5° at cross_pt). If cross_pt is erroneously pulled
        // onto the reflex corner (0.5, 0.5), L1's right arm meets the horizontal Outer edge e2 at
        // ~0.5° < 2.0° and falsely trips the junction-angle floor.
        let dy = 0.4 * 0.5_f64.to_radians().tan();
        let l1 = straight_line(
            "horiz_near_reflex",
            vec![
                cross_pt + DVec2::new(-0.4, dy),
                cross_pt + DVec2::new(0.4, -dy),
            ],
            false,
        );
        let dx2 = 0.4 * 5.0_f64.to_radians().tan();
        let l2 = straight_line(
            "vert_near_reflex",
            vec![
                cross_pt + DVec2::new(dx2, -0.4),
                cross_pt + DVec2::new(-dx2, 0.4),
            ],
            false,
        );

        let arr = PlanarArrangement::build(&outer, &names, &[], &[l1, l2], &settings).expect(
            "crossing 8.5 µm from reflex corner must keep its own vertex and pass angle floor",
        );
        let vr = find_vertex_near(&arr, reflex, 0.0).expect("reflex corner missing");
        let vp = find_vertex_near(&arr, cross_pt, 1e-12)
            .expect("crossing must keep its own vertex at cross_pt");
        assert_ne!(vr, vp);
        assert!(arr.vertices[vp].is_derived_crossing);
        assert!(arr.junction_vertices.contains(&vp));
        assert!(!arr.junction_vertices.contains(&vr));
    }

    #[test]
    fn edge_grid_and_vertex_grid_huge_spans_do_not_overflow_or_loop() {
        // Review Finding 5: EdgeGrid::new, EdgeGrid::query_aabb, and VertexGrid::query_radius
        // must not overflow i64 or loop excessively on huge coordinate spans or radii.
        let segs_huge = vec![
            (DVec2::new(-1e15, -1e15), DVec2::new(1e15, 1e15)),
            (DVec2::new(0.0, 0.0), DVec2::new(1.0, 1.0)),
        ];
        let eg = EdgeGrid::new(&segs_huge, 1e-5);
        let mut out = Vec::new();
        eg.query_aabb(DVec2::new(-1e15, -1e15), DVec2::new(1e15, 1e15), &mut out);
        assert_eq!(out, vec![0, 1]);

        // Extreme f64 coordinates where hi - lo overflows f64 and x1 - x0 overflows i64.
        let segs_extreme = vec![
            (DVec2::new(-1e300, -1e300), DVec2::new(1e300, 1e300)),
            (DVec2::new(0.0, 0.0), DVec2::new(1e-3, 1e-3)),
        ];
        let eg_ext = EdgeGrid::new(&segs_extreme, 1e-5);
        eg_ext.query_aabb(
            DVec2::new(-1e308, -1e308),
            DVec2::new(1e308, 1e308),
            &mut out,
        );
        assert_eq!(out, vec![0, 1]);

        // Small-cell EdgeGrid queried with huge AABB.
        let segs_small = vec![
            (DVec2::new(0.0, 0.0), DVec2::new(1e-3, 0.0)),
            (DVec2::new(0.0, 1e-3), DVec2::new(1e-3, 1e-3)),
        ];
        let eg_small = EdgeGrid::new(&segs_small, 1e-5);
        eg_small.query_aabb(DVec2::new(-1e15, -1e15), DVec2::new(1e15, 1e15), &mut out);
        assert_eq!(out, vec![0, 1]);

        // VertexGrid queried with huge radius (1e9 / 2e-5 = 5e13 cells per axis without a cap).
        let vg = VertexGrid::from_vertices(
            &[
                (0, DVec2::new(0.0, 0.0)),
                (1, DVec2::new(10.0, -5.0)),
                (2, DVec2::new(1e15, 1e15)),
            ],
            2.0 * EPS_SNAP_M,
        );
        vg.query_radius(DVec2::ZERO, 1e9, &mut out);
        assert!(out.contains(&0) && out.contains(&1));
        vg.query_radius(DVec2::ZERO, 1e308, &mut out);
        assert_eq!(out, vec![0, 1, 2]);
    }

    #[test]
    fn endpoint_on_segment_within_exact_coincidence_splits_line_and_outer_edges() {
        // Review Round 2 Blocking 1: a vertex at 5e-13 m (<= EXACT_COINCIDENCE_M = 1e-12 m,
        // skipped by Step 2) from a segment interior must be explicitly split in Step 3 even when
        // its dimensionless parameter |u| > 1e-12 causes canonical_segment_intersection to miss it.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        // (a) Line endpoint 5e-13 m above L1 interior (|s| = 0.05 -> u = -1e-11 < -1e-12).
        let l1 = straight_line(
            "l1",
            vec![DVec2::new(0.2, 0.5), DVec2::new(0.8, 0.5)],
            false,
        );
        let l2 = straight_line(
            "l2",
            vec![DVec2::new(0.5, 0.5 + 5e-13), DVec2::new(0.5, 0.55)],
            false,
        );
        let arr = PlanarArrangement::build(&outer, &names, &[], &[l1, l2], &settings)
            .expect("endpoint 5e-13 m from L1 interior must arrange cleanly");
        assert_eq!(
            arr.line_chains[0].len(),
            2,
            "L1 must be split into 2 atomic edges at x = 0.5"
        );
        let l1_verts = arr.chain_vertices(&arr.line_chains[0]);
        let l2_verts = arr.chain_vertices(&arr.line_chains[1]);
        let jv = l1_verts[1];
        assert!(
            l2_verts.contains(&jv),
            "L2 must share the split vertex on L1"
        );
        assert!(
            arr.vertices[jv].pos.distance(DVec2::new(0.5, 0.5)) <= EXACT_COINCIDENCE_M,
            "junction vertex must sit at (0.5, 0.5), got {:?}",
            arr.vertices[jv].pos
        );
        assert!(
            arr.junction_vertices.contains(&jv),
            "split vertex at x = 0.5 must be recorded in junction_vertices"
        );

        // (b) Line endpoint 5e-13 m above Outer bottom edge interior: Outer must split without bending.
        let l_outer = straight_line(
            "l_outer",
            vec![DVec2::new(0.5, 5e-13), DVec2::new(0.5, 0.05)],
            false,
        );
        let arr_o = PlanarArrangement::build(&outer, &names, &[], &[l_outer], &settings)
            .expect("endpoint 5e-13 m from Outer edge interior must arrange cleanly");
        assert_eq!(
            arr_o.outer_chains[0].len(),
            2,
            "Outer bottom edge must be split into 2 atomic edges at x = 0.5"
        );
        let outer_bot_verts = arr_o.chain_vertices(&arr_o.outer_chains[0]);
        let jv_o = outer_bot_verts[1];
        assert!(
            arr_o.chain_vertices(&arr_o.line_chains[0]).contains(&jv_o),
            "L must share the split vertex on Outer bottom edge"
        );
        assert_eq!(
            arr_o.vertices[jv_o].pos.y, 0.0,
            "Outer edge must not be bent off y = 0.0"
        );
        assert!(
            arr_o.junction_vertices.contains(&jv_o),
            "Outer T-junction must be recorded in junction_vertices"
        );

        // (c) Exact dist == 0.0 on Outer bottom edge: splits Outer and stays not snapped.
        let l_outer_exact = straight_line(
            "l_outer_exact",
            vec![DVec2::new(0.5, 0.0), DVec2::new(0.5, 0.05)],
            false,
        );
        let arr_oe = PlanarArrangement::build(&outer, &names, &[], &[l_outer_exact], &settings)
            .expect("exact dist == 0.0 endpoint on Outer must arrange cleanly");
        assert_eq!(arr_oe.outer_chains[0].len(), 2);
        let jv_oe = arr_oe.chain_vertices(&arr_oe.outer_chains[0])[1];
        assert!(
            !arr_oe.vertices[jv_oe].snapped,
            "dist == 0.0 endpoint must stay not snapped"
        );
        assert!(arr_oe.junction_vertices.contains(&jv_oe));

        // (d) Direct verify_zero_crossings check: unsplit 5e-13 m touch must be rejected.
        let mk_v = |pos: DVec2, so: usize, vi: usize| ArrangementVertex {
            pos,
            kind: FeatureKind::Line,
            is_authored_anchor: true,
            is_free_end: true,
            is_interior_curve_sample: false,
            is_derived_crossing: false,
            source_order: so,
            vertex_index: vi,
            snapped: false,
        };
        let raw_verts = vec![
            mk_v(DVec2::new(0.2, 0.5), 1, 0),
            mk_v(DVec2::new(0.8, 0.5), 1, 1),
            mk_v(DVec2::new(0.5, 0.5 + 5e-13), 2, 0),
            mk_v(DVec2::new(0.5, 0.55), 2, 1),
        ];
        let raw_edges = vec![
            WorkingEdge {
                u: 0,
                v: 1,
                priority: FeatureKind::Line.priority(),
                best_source_order: 1,
                best_segment_idx: 0,
                provenance: vec![EdgeProvenance {
                    source: SourceId::Line(0),
                    segment_idx: 0,
                    direction: EdgeDirection::Forward,
                }],
            },
            WorkingEdge {
                u: 2,
                v: 3,
                priority: FeatureKind::Line.priority(),
                best_source_order: 2,
                best_segment_idx: 0,
                provenance: vec![EdgeProvenance {
                    source: SourceId::Line(1),
                    segment_idx: 0,
                    direction: EdgeDirection::Forward,
                }],
            },
        ];
        assert!(
            !verify_zero_crossings(&raw_verts, &raw_edges).unwrap(),
            "verify_zero_crossings must reject an unsplit <= 1e-12 m endpoint-on-segment touch"
        );
    }

    #[test]
    fn immovable_vertices_within_exact_coincidence_split_line_without_moving() {
        // Review Round 2 Blocking 1 (immovable vertices): an Outer reflex corner, Hole corner,
        // or interior curve sample <= 1e-12 m from a Line segment interior must split the Line
        // edge at that immovable vertex without moving it, and record it in junction_vertices.
        let settings = MeshingSettings::default();
        let l1 = straight_line(
            "l1",
            vec![DVec2::new(0.2, 0.5), DVec2::new(0.8, 0.5)],
            false,
        );

        // (a) V-shaped Outer reflex corner at (0.5, 0.5 + 5e-13) above L1.
        let reflex = DVec2::new(0.5, 0.5 + 5e-13);
        let outer_reflex = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(0.6, 0.6),
            reflex,
            DVec2::new(0.4, 0.6),
            DVec2::new(0.0, 1.0),
        ];
        let names_reflex: Vec<String> = (0..outer_reflex.len()).map(|i| format!("e{i}")).collect();
        let arr_r = PlanarArrangement::build(
            &outer_reflex,
            &names_reflex,
            &[],
            std::slice::from_ref(&l1),
            &settings,
        )
        .expect("Outer reflex corner 5e-13 m from L1 interior must arrange cleanly");
        assert_eq!(
            arr_r.line_chains[0].len(),
            2,
            "L1 must be split at reflex corner"
        );
        let vr = find_vertex_near(&arr_r, reflex, 0.0)
            .expect("Outer reflex corner must stay bit-identical");
        assert_eq!(arr_r.vertices[vr].pos.x.to_bits(), reflex.x.to_bits());
        assert_eq!(arr_r.vertices[vr].pos.y.to_bits(), reflex.y.to_bits());
        assert!(arr_r.chain_vertices(&arr_r.line_chains[0]).contains(&vr));
        assert!(arr_r.junction_vertices.contains(&vr));

        // (b) Diamond Hole corner at (0.5, 0.5 + 5e-13) above L1.
        let (outer, names) = unit_square();
        let hole_tip = DVec2::new(0.5, 0.5 + 5e-13);
        let diamond_hole = Hole {
            points: vec![
                DVec2::new(0.45, 0.6),
                DVec2::new(0.5, 0.65),
                DVec2::new(0.55, 0.6),
                hole_tip,
            ],
            edges: vec!["h0".into(), "h1".into(), "h2".into(), "h3".into()],
        };
        let arr_h = PlanarArrangement::build(
            &outer,
            &names,
            &[diamond_hole],
            std::slice::from_ref(&l1),
            &settings,
        )
        .expect("Hole corner 5e-13 m from L1 interior must arrange cleanly");
        assert_eq!(
            arr_h.line_chains[0].len(),
            2,
            "L1 must be split at Hole corner"
        );
        let vh =
            find_vertex_near(&arr_h, hole_tip, 0.0).expect("Hole corner must stay bit-identical");
        assert_eq!(arr_h.vertices[vh].pos.x.to_bits(), hole_tip.x.to_bits());
        assert_eq!(arr_h.vertices[vh].pos.y.to_bits(), hole_tip.y.to_bits());
        assert!(arr_h.chain_vertices(&arr_h.line_chains[0]).contains(&vh));
        assert!(arr_h.junction_vertices.contains(&vh));

        // (c) Interior curve sample 5e-13 m above straight L1 (steep enough so chords at the apex
        //     meet horizontal L1 at > 2.0°).
        let curved = InternalLine {
            id: "curved_touch".into(),
            points: vec![DVec2::new(0.35, 0.65), DVec2::new(0.65, 0.65)],
            tangents: vec![DVec2::new(0.1, -0.15 / 0.75), DVec2::new(0.1, 0.15 / 0.75)],
            closed: false,
            group: None,
        };
        let c_samples = curved.samples().unwrap();
        let mid_s = c_samples[c_samples.len() / 2];
        let l_under = straight_line(
            "l_under",
            vec![
                DVec2::new(0.2, mid_s.y - 5e-13),
                DVec2::new(0.8, mid_s.y - 5e-13),
            ],
            false,
        );
        let arr_c = PlanarArrangement::build(&outer, &names, &[], &[curved, l_under], &settings)
            .expect("interior curve sample 5e-13 m from Line interior must arrange cleanly");
        let vs = find_vertex_near(&arr_c, mid_s, 0.0)
            .expect("interior curve sample must stay bit-identical");
        assert_eq!(arr_c.vertices[vs].pos.x.to_bits(), mid_s.x.to_bits());
        assert_eq!(arr_c.vertices[vs].pos.y.to_bits(), mid_s.y.to_bits());
        assert_eq!(
            arr_c.line_chains[1].len(),
            2,
            "straight line must be split at interior curve sample"
        );
        assert!(arr_c.chain_vertices(&arr_c.line_chains[1]).contains(&vs));
        assert!(arr_c.junction_vertices.contains(&vs));

        // (d) Hole corner 5e-13 m from Outer edge interior must be rejected (never bend Outer/Hole).
        let hole_near_outer = Hole {
            points: vec![
                DVec2::new(0.45, 0.1),
                DVec2::new(0.5, 0.15),
                DVec2::new(0.55, 0.1),
                DVec2::new(0.5, 5e-13),
            ],
            edges: vec!["ho0".into(), "ho1".into(), "ho2".into(), "ho3".into()],
        };
        let err = PlanarArrangement::build(&outer, &names, &[hole_near_outer], &[], &settings)
            .expect_err("Hole corner 5e-13 m from Outer edge must be rejected");
        assert!(
            err.contains("Hole"),
            "unexpected error for Hole touching Outer within 1e-12 m: {err}"
        );
    }

    #[test]
    fn disjoint_curved_lines_half_nm_apart_aligned_stay_untouched() {
        // Review Round 2 Blocking 2 (aligned): two disjoint curved lines whose horizontal chords
        // at t in [3/8, 4/8] are aligned and separated by 0.5 nm (5e-10 m, strictly above
        // EXACT_COINCIDENCE_M = 1e-12 m and below the old 1e-9 m threshold), with endpoints > 3 cm
        // apart, must arrange cleanly with zero junction vertices and bit-identical samples.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        // Exact quadratic y(t) = y_peak ± A*(t - 15/32)^2 degree-elevated to cubic over x in [0.2, 0.8].
        // With A = 0.08, curves::flatten stops at depth 4 (16 chords, 17 samples), so chord 7 covers
        // [7/16, 8/16] and is strictly horizontal because y(7/16) == y(8/16).
        let a = 0.08;
        let dx = 0.6 / 3.0;
        let y_chord_top = 0.5 + a / 1024.0;
        let c_top = InternalLine {
            id: "c_top".into(),
            points: vec![
                DVec2::new(0.2, 0.5 + a * (15.0_f64 / 32.0).powi(2)),
                DVec2::new(0.8, 0.5 + a * (17.0_f64 / 32.0).powi(2)),
            ],
            tangents: vec![
                DVec2::new(dx, -2.0 * a * (15.0 / 32.0) / 3.0),
                DVec2::new(dx, 2.0 * a * (17.0 / 32.0) / 3.0),
            ],
            closed: false,
            group: None,
        };
        let y_peak_bot = y_chord_top - 5e-10 + a / 1024.0;
        let c_bot = InternalLine {
            id: "c_bot".into(),
            points: vec![
                DVec2::new(0.2, y_peak_bot - a * (15.0_f64 / 32.0).powi(2)),
                DVec2::new(0.8, y_peak_bot - a * (17.0_f64 / 32.0).powi(2)),
            ],
            tangents: vec![
                DVec2::new(dx, 2.0 * a * (15.0 / 32.0) / 3.0),
                DVec2::new(dx, -2.0 * a * (17.0 / 32.0) / 3.0),
            ],
            closed: false,
            group: None,
        };
        let s_top = c_top.samples().unwrap();
        let s_bot = c_bot.samples().unwrap();
        assert_eq!(
            s_top.len(),
            17,
            "test setup: expected 16 chords (17 samples)"
        );
        assert_eq!(
            s_bot.len(),
            17,
            "test setup: expected 16 chords (17 samples)"
        );
        assert!((s_top[7].y - s_top[8].y).abs() < 1e-15);
        assert!((s_bot[7].y - s_bot[8].y).abs() < 1e-15);
        let gap = s_top[7].y - s_bot[7].y;
        assert!(
            (gap - 5e-10).abs() < 1e-14,
            "test setup: expected 0.5 nm horizontal chord gap, got {gap:.3e}"
        );

        let arr_aligned = PlanarArrangement::build(&outer, &names, &[], &[c_top, c_bot], &settings)
            .expect("aligned disjoint curved lines 0.5 nm apart must arrange cleanly");
        assert!(
            arr_aligned.junction_vertices.is_empty(),
            "aligned 0.5 nm disjoint curves must have 0 junction vertices, got {:?}",
            arr_aligned.junction_vertices
        );
        for &p in s_top[1..s_top.len() - 1]
            .iter()
            .chain(&s_bot[1..s_bot.len() - 1])
        {
            let v = find_vertex_near(&arr_aligned, p, 0.0)
                .expect("aligned interior curve sample must stay bit-identical");
            assert_eq!(arr_aligned.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr_aligned.vertices[v].pos.y.to_bits(), p.y.to_bits());
            assert!(!arr_aligned.vertices[v].snapped);
        }
    }

    #[test]
    fn disjoint_curved_lines_half_nm_apart_staggered_stay_untouched() {
        // Review Round 2 Blocking 2 (staggered): same 0.5 nm horizontal-chord disjoint curved lines
        // with c_top shifted 1 mm horizontally so c_top's interior sample falls 1 mm inside c_bot's
        // horizontal chord at perp = 5e-10 m (hitting Case A's old 1e-9 m interior-split thresholds).
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        let a = 0.08;
        let dx = 0.6 / 3.0;
        let x_shift = 1e-3;
        let y_chord_top = 0.5 + a / 1024.0;
        let c_top = InternalLine {
            id: "c_top".into(),
            points: vec![
                DVec2::new(0.2 + x_shift, 0.5 + a * (15.0_f64 / 32.0).powi(2)),
                DVec2::new(0.8 + x_shift, 0.5 + a * (17.0_f64 / 32.0).powi(2)),
            ],
            tangents: vec![
                DVec2::new(dx, -2.0 * a * (15.0 / 32.0) / 3.0),
                DVec2::new(dx, 2.0 * a * (17.0 / 32.0) / 3.0),
            ],
            closed: false,
            group: None,
        };
        let y_peak_bot = y_chord_top - 5e-10 + a / 1024.0;
        let c_bot = InternalLine {
            id: "c_bot".into(),
            points: vec![
                DVec2::new(0.2, y_peak_bot - a * (15.0_f64 / 32.0).powi(2)),
                DVec2::new(0.8, y_peak_bot - a * (17.0_f64 / 32.0).powi(2)),
            ],
            tangents: vec![
                DVec2::new(dx, 2.0 * a * (15.0 / 32.0) / 3.0),
                DVec2::new(dx, -2.0 * a * (17.0 / 32.0) / 3.0),
            ],
            closed: false,
            group: None,
        };
        let s_top = c_top.samples().unwrap();
        let s_bot = c_bot.samples().unwrap();
        assert_eq!(s_top.len(), 17);
        assert_eq!(s_bot.len(), 17);
        assert!((s_top[7].y - s_top[8].y).abs() < 1e-15);
        assert!((s_bot[7].y - s_bot[8].y).abs() < 1e-15);
        assert!(((s_top[7].y - s_bot[7].y) - 5e-10).abs() < 1e-14);

        let arr_staggered =
            PlanarArrangement::build(&outer, &names, &[], &[c_top, c_bot], &settings)
                .expect("staggered disjoint curved lines 0.5 nm apart must arrange cleanly");
        assert!(
            arr_staggered.junction_vertices.is_empty(),
            "staggered 0.5 nm disjoint curves must have 0 junction vertices, got {:?}",
            arr_staggered.junction_vertices
        );
        for &p in s_top[1..s_top.len() - 1]
            .iter()
            .chain(&s_bot[1..s_bot.len() - 1])
        {
            let v = find_vertex_near(&arr_staggered, p, 0.0)
                .expect("staggered interior curve sample must stay bit-identical");
            assert_eq!(arr_staggered.vertices[v].pos.x.to_bits(), p.x.to_bits());
            assert_eq!(arr_staggered.vertices[v].pos.y.to_bits(), p.y.to_bits());
            assert!(!arr_staggered.vertices[v].snapped);
        }
    }

    #[test]
    fn two_holes_with_parallel_edges_half_nm_apart_arrange_cleanly() {
        // Review Round 2 Blocking 2: two Holes with parallel edges 0.5 nm (5e-10 m > 1e-12 m)
        // apart must arrange cleanly without false non-convergence (aligned and staggered),
        // while staggered Holes 5e-13 m (<= 1e-12 m) apart must be rejected as touching.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        for y_shift in [0.0, 1e-3] {
            let h0 = cw_rect_hole("h0", 0.2, 0.3, 0.5, 0.7);
            let h1 = cw_rect_hole("h1", 0.5 + 5e-10, 0.3 + y_shift, 0.8, 0.7 + y_shift);
            let arr =
                PlanarArrangement::build(&outer, &names, &[h0.clone(), h1.clone()], &[], &settings)
                    .unwrap_or_else(|e| {
                        panic!(
                            "two holes 0.5 nm apart (y_shift={y_shift}) must arrange cleanly: {e}"
                        )
                    });
            assert_eq!(arr.hole_cycles.len(), 2);
            for &p in h0.points.iter().chain(&h1.points) {
                let v =
                    find_vertex_near(&arr, p, 0.0).expect("hole vertex must remain bit-identical");
                assert_eq!(arr.vertices[v].pos.x.to_bits(), p.x.to_bits());
                assert_eq!(arr.vertices[v].pos.y.to_bits(), p.y.to_bits());
            }
        }

        // Contrast: staggered holes separated by 5e-13 m <= EXACT_COINCIDENCE_M must be rejected.
        let h0 = cw_rect_hole("h0", 0.2, 0.3, 0.5, 0.7);
        let h1 = cw_rect_hole("h1", 0.5 + 5e-13, 0.301, 0.8, 0.701);
        let err = PlanarArrangement::build(&outer, &names, &[h0, h1], &[], &settings)
            .expect_err("holes separated by 5e-13 m <= EXACT_COINCIDENCE_M must be rejected");
        assert!(
            err.contains("Hole"),
            "unexpected error for touching holes: {err}"
        );
    }

    #[test]
    fn step2_colocated_split_dedup_does_not_close_open_u_shape_into_pinch_loop() {
        // Review Round 2 Medium 3: when v1 (from open U-shaped line L_a) merges into v2 (from
        // earlier-source L_b) on a shared Step-2 split, L_a's other endpoint v3 (50 nm away) must
        // NOT also merge into v2 and close L_a into a pinch loop.
        let (outer, names) = unit_square();
        let settings = MeshingSettings::default();

        let l_base = straight_line(
            "l_base",
            vec![DVec2::new(0.2, 0.5), DVec2::new(0.8, 0.5)],
            false,
        );
        // L_b (earlier source_order) sits 6 µm below l_base (so > 10 µm from L_a's endpoints,
        // bypassing Step 1 and snapping onto l_base at (0.5, 0.5) in Step 2).
        let l_b = straight_line(
            "l_b",
            vec![DVec2::new(0.5, 0.3), DVec2::new(0.5, 0.5 - 6e-6)],
            false,
        );
        // Open U-shape L_a whose two endpoints are 50 nm apart horizontally and 6 µm above l_base.
        let l_a = straight_line(
            "l_a",
            vec![
                DVec2::new(0.5 - 2.5e-8, 0.5 + 6e-6),
                DVec2::new(0.4, 0.7),
                DVec2::new(0.6, 0.7),
                DVec2::new(0.5 + 2.5e-8, 0.5 + 6e-6),
            ],
            false,
        );

        let arr = PlanarArrangement::build(&outer, &names, &[], &[l_base, l_b, l_a], &settings)
            .expect("open U-shape snapping near L_b on l_base must arrange cleanly");
        let la_verts = arr.chain_vertices(&arr.line_chains[2]);
        assert!(la_verts.len() >= 4, "L_a must keep its 4+ chain vertices");
        assert_ne!(
            la_verts.first(),
            la_verts.last(),
            "open U-shape L_a must NOT be closed into a pinch loop (start == end == {:?})",
            la_verts.first()
        );
        let unique: BTreeSet<usize> = la_verts.iter().copied().collect();
        assert_eq!(
            unique.len(),
            la_verts.len(),
            "open U-shape L_a must remain a simple open polyline with distinct vertices"
        );
    }

    #[test]
    fn outline_and_hole_narrow_corners_are_excluded_from_junction_angle_floor() {
        let settings = MeshingSettings::default();
        // Narrow 0.10° top slit with two small crossing lines at (0.075, 0.075).
        let slit_outer = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.3, 0.0),
            DVec2::new(0.3, 0.3),
            DVec2::new(0.1501, 0.3),
            DVec2::new(0.15, 0.18),
            DVec2::new(0.1499, 0.3),
            DVec2::new(0.0, 0.3),
        ];
        let slit_names: Vec<String> = ["bottom", "right", "top_r", "s1", "s2", "top_l", "left"]
            .into_iter()
            .map(String::from)
            .collect();
        let l_h = straight_line(
            "h",
            vec![DVec2::new(0.05, 0.075), DVec2::new(0.10, 0.075)],
            false,
        );
        let l_v = straight_line(
            "v",
            vec![DVec2::new(0.075, 0.05), DVec2::new(0.075, 0.10)],
            false,
        );
        let arr = PlanarArrangement::build(
            &slit_outer,
            &slit_names,
            &[],
            &[l_h.clone(), l_v.clone()],
            &settings,
        )
        .expect("0.10° outline slit corner must not trigger junction angle floor");
        assert_eq!(arr.junction_vertices.len(), 1);

        // Narrow 0.10° dart-like CW hole with crossing lines elsewhere.
        let (sq_outer, sq_names) = unit_square();
        let dart_hole = Hole {
            points: vec![
                DVec2::new(0.7, 0.2),
                DVec2::new(0.6999, 0.5),
                DVec2::new(0.7, 0.8),
                DVec2::new(0.7001, 0.5),
            ],
            edges: ["d0", "d1", "d2", "d3"]
                .into_iter()
                .map(String::from)
                .collect(),
        };
        let arr_hole =
            PlanarArrangement::build(&sq_outer, &sq_names, &[dart_hole], &[l_h, l_v], &settings)
                .expect("narrow dart-like hole corner must not trigger junction angle floor");
        assert_eq!(arr_hole.junction_vertices.len(), 1);

        // A line collinear with one slit edge `s1` meeting `s2` at 0.10° MUST be rejected and
        // name the internal line (`z_collinear`) alongside `s2`.
        let collinear = straight_line(
            "z_collinear",
            vec![DVec2::new(0.1501, 0.3), DVec2::new(0.15, 0.18)],
            false,
        );
        let err = PlanarArrangement::build(&slit_outer, &slit_names, &[], &[collinear], &settings)
            .expect_err("line collinear with s1 meeting s2 at 0.10° must be rejected");
        assert!(
            err.contains("z_collinear") && err.contains("s2"),
            "error must name the internal line and meeting edge: {err}"
        );
    }
}
