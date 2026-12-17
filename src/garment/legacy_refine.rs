//! Faithful non-panicking copy of `spade` 2.15.1's legacy constrained Delaunay refinement.
//!
//! Adapted from **spade** version `2.15.1` (`src/delaunay_core/refinement.rs`,
//! `src/delaunay_core/dcel.rs`, `src/delaunay_core/dcel_operations.rs`,
//! `src/delaunay_core/triangulation_ext.rs`, `src/delaunay_core/math.rs`,
//! `src/delaunay_core/handles/handle_impls.rs`), Copyright (c) 2017 The Spade Developers,
//! licensed under `MIT OR Apache-2.0` (see `THIRD_PARTY_NOTICES.md`).
//!
//! Used exclusively by `meshing::triangulate_domain_legacy` so legacy refinement remains
//! bit-identical to `spade` 2.15.1 on every panel that does not panic in `spade`, while
//! returning `Err(...)` instead of panicking at the exact sites where `spade` 2.15.1 panics:
//! - `locate_with_hint`: `NaN` query coordinate or loop-counter exhaustion on a non-finite
//!   circumcenter (`triangulation_ext.rs:497-498, 562`).
//! - `insert_with_hint`: `spade::validate_vertex(&circumcenter)` failure (`TooSmall`,
//!   `TooLarge`, or `NAN`) at circumcenter insertion (`refinement.rs:730-732`, without
//!   `mitigate_underflow`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use spade::{AngleLimit, ConstrainedDelaunayTriangulation, Point2, Triangulation};

const OUTER_FACE: usize = 0;

#[derive(Clone, Copy)]
struct HalfEdge {
    next: usize,
    prev: usize,
    face: usize,
    origin: usize,
}

#[derive(Clone, Copy)]
struct EdgeEntry {
    entries: [HalfEdge; 2],
    is_constraint: bool,
}

#[derive(Clone, Copy)]
struct VertexEntry {
    pos: Point2<f64>,
    out_edge: Option<usize>,
}

#[derive(Clone, Copy)]
struct FaceEntry {
    adjacent_edge: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefinementHint {
    Ignore,
    ShouldRefine,
    MustRefine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LocateResult {
    OnVertex(usize),
    OnEdge(usize),
    OnFace(usize),
    OutsideOfConvexHull(usize),
    NoTriangulation,
}

#[derive(Clone, Copy)]
struct SideInfo {
    signed_side: f64,
}

impl SideInfo {
    #[inline]
    fn from_det(signed_side: f64) -> Self {
        Self { signed_side }
    }

    #[inline]
    fn is_on_left_side(self) -> bool {
        self.signed_side > 0.0
    }

    #[inline]
    fn is_on_left_side_or_on_line(self) -> bool {
        self.signed_side >= 0.0
    }

    #[inline]
    fn is_on_line(self) -> bool {
        self.signed_side.abs() == 0.0
    }

    #[inline]
    fn reversed(self) -> Self {
        Self {
            signed_side: -self.signed_side,
        }
    }
}

pub(super) struct LegacyRefinementResult {
    pub(super) excluded_faces: BTreeSet<usize>,
    pub(super) refinement_complete: bool,
}

pub(super) struct LegacyDcel {
    vertices: Vec<VertexEntry>,
    edges: Vec<EdgeEntry>,
    faces: Vec<FaceEntry>,
    last_hint: usize,
}

#[inline]
fn rev_edge(e: usize) -> usize {
    e ^ 1
}

#[inline]
fn undirected_edge(e: usize) -> usize {
    e >> 1
}

#[inline]
fn normalized_directed(u: usize) -> usize {
    u << 1
}

#[inline]
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let x = a + b;
    let b_virt = x - a;
    let a_virt = x - b_virt;
    let b_err = b - b_virt;
    let a_err = a - a_virt;
    (a_err + b_err, x)
}

#[inline]
fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let err = a.mul_add(b, -p);
    (err, p)
}

fn grow_expansion(e: &[f64], b: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(e.len() + 1);
    let mut q = b;
    for &ei in e {
        let (h, new_q) = two_sum(q, ei);
        if h != 0.0 {
            out.push(h);
        }
        q = new_q;
    }
    if q != 0.0 || out.is_empty() {
        out.push(q);
    }
    out
}

fn expansion_sum(a: &[f64], b: &[f64]) -> Vec<f64> {
    let mut acc = a.to_vec();
    for &bi in b {
        if bi != 0.0 {
            acc = grow_expansion(&acc, bi);
        }
    }
    acc
}

fn scale_expansion(e: &[f64], b: f64) -> Vec<f64> {
    if b == 0.0 {
        return vec![0.0];
    }
    let mut acc: Vec<f64> = Vec::with_capacity(e.len() * 2);
    for &ei in e {
        let (lo, hi) = two_prod(ei, b);
        if lo != 0.0 {
            acc = grow_expansion(&acc, lo);
        }
        if hi != 0.0 {
            acc = grow_expansion(&acc, hi);
        }
    }
    if acc.is_empty() {
        acc.push(0.0);
    }
    acc
}

fn orient2d_exact_expansion(u: Point2<f64>, v: Point2<f64>, w: Point2<f64>) -> Vec<f64> {
    let terms = [
        two_prod(u.x, v.y),
        two_prod(-u.y, v.x),
        two_prod(v.x, w.y),
        two_prod(-v.y, w.x),
        two_prod(w.x, u.y),
        two_prod(-w.y, u.x),
    ];
    let mut acc: Vec<f64> = Vec::with_capacity(12);
    for (lo, hi) in terms {
        if lo != 0.0 {
            acc = grow_expansion(&acc, lo);
        }
        if hi != 0.0 {
            acc = grow_expansion(&acc, hi);
        }
    }
    if acc.is_empty() {
        acc.push(0.0);
    }
    acc
}

fn orient2d_det(a: Point2<f64>, b: Point2<f64>, c: Point2<f64>) -> f64 {
    if !a.x.is_finite()
        || !a.y.is_finite()
        || !b.x.is_finite()
        || !b.y.is_finite()
        || !c.x.is_finite()
        || !c.y.is_finite()
    {
        return (a.x - c.x) * (b.y - c.y) - (a.y - c.y) * (b.x - c.x);
    }
    let detleft = (a.x - c.x) * (b.y - c.y);
    let detright = (a.y - c.y) * (b.x - c.x);
    let det = detleft - detright;
    let detsum = detleft.abs() + detright.abs();
    // Conservative Shewchuk filter guarding against both cancellation and subnormal underflow.
    const ERRBOUND: f64 = 3.330_669_073_875_471_6e-16;
    if det.is_finite() && detsum.is_finite() && det.abs() > 1e-290 && det.abs() > ERRBOUND * detsum
    {
        return det;
    }
    let max_abs = [a.x, a.y, b.x, b.y, c.x, c.y]
        .into_iter()
        .map(f64::abs)
        .fold(0.0_f64, f64::max);
    if max_abs == 0.0 {
        return 0.0;
    }
    let (mut ua, mut ub, mut uc) = (a, b, c);
    if !(1e-100..=1e100).contains(&max_abs) {
        let scale = (-max_abs.log2().floor()).exp2();
        if scale > 0.0 && scale.is_finite() {
            ua = Point2::new(ua.x * scale, ua.y * scale);
            ub = Point2::new(ub.x * scale, ub.y * scale);
            uc = Point2::new(uc.x * scale, uc.y * scale);
        }
    }
    let exp = orient2d_exact_expansion(ua, ub, uc);
    exp.last().copied().unwrap_or(0.0)
}

#[inline]
fn side_query_pts(p1: Point2<f64>, p2: Point2<f64>, q: Point2<f64>) -> SideInfo {
    SideInfo::from_det(orient2d_det(p1, p2, q))
}

#[inline]
fn is_ordered_ccw(p1: Point2<f64>, p2: Point2<f64>, q: Point2<f64>) -> bool {
    side_query_pts(p1, p2, q).is_on_left_side_or_on_line()
}

fn mul_norm2_exact(e: &[f64], pt: Point2<f64>, sign: f64) -> Vec<f64> {
    let (xlo, xhi) = two_prod(pt.x, pt.x);
    let (ylo, yhi) = two_prod(pt.y, pt.y);
    let mut r2: Vec<f64> = Vec::with_capacity(4);
    for c in [xlo, xhi, ylo, yhi] {
        if c != 0.0 {
            r2 = grow_expansion(&r2, c * sign);
        }
    }
    let mut acc: Vec<f64> = Vec::new();
    for c in r2 {
        let prod = scale_expansion(e, c);
        acc = expansion_sum(&acc, &prod);
    }
    acc
}

/// Exact adaptive-precision incircle predicate matching Spade's `contained_in_circumference`
/// (`robust::incircle(v3, v2, v1, p) < 0.0` for CCW `(v1, v2, v3)`).
fn contained_in_circumference(
    mut v1: Point2<f64>,
    mut v2: Point2<f64>,
    mut v3: Point2<f64>,
    mut p: Point2<f64>,
) -> bool {
    if !v1.x.is_finite()
        || !v1.y.is_finite()
        || !v2.x.is_finite()
        || !v2.y.is_finite()
        || !v3.x.is_finite()
        || !v3.y.is_finite()
        || !p.x.is_finite()
        || !p.y.is_finite()
    {
        return false;
    }
    let ax = v1.x - p.x;
    let ay = v1.y - p.y;
    let bx = v2.x - p.x;
    let by = v2.y - p.y;
    let cx = v3.x - p.x;
    let cy = v3.y - p.y;
    let bc = bx * cy;
    let cb = by * cx;
    let ca = cx * ay;
    let ac = cy * ax;
    let ab = ax * by;
    let ba = ay * bx;
    let a2 = ax * ax + ay * ay;
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;
    let det = a2 * (bc - cb) + b2 * (ca - ac) + c2 * (ab - ba);
    let permanent =
        (bc.abs() + cb.abs()) * a2 + (ca.abs() + ac.abs()) * b2 + (ab.abs() + ba.abs()) * c2;
    let eps = 0.5 * f64::EPSILON;
    let errbound = (10.0 + 96.0 * eps) * eps * permanent;
    if det.is_finite() && errbound.is_finite() && det.abs() > 1e-290 && det.abs() > errbound {
        return det > 0.0;
    }
    let max_abs = [v1.x, v1.y, v2.x, v2.y, v3.x, v3.y, p.x, p.y]
        .into_iter()
        .map(f64::abs)
        .fold(0.0_f64, f64::max);
    if max_abs == 0.0 {
        return false;
    }
    if !(1e-30..=1e30).contains(&max_abs) {
        let scale = (-max_abs.log2().floor()).exp2();
        if scale > 0.0 && scale.is_finite() {
            v1 = Point2::new(v1.x * scale, v1.y * scale);
            v2 = Point2::new(v2.x * scale, v2.y * scale);
            v3 = Point2::new(v3.x * scale, v3.y * scale);
            p = Point2::new(p.x * scale, p.y * scale);
        }
    }
    let t1 = mul_norm2_exact(&orient2d_exact_expansion(v2, v3, p), v1, 1.0);
    let t2 = mul_norm2_exact(&orient2d_exact_expansion(v1, v3, p), v2, -1.0);
    let t3 = mul_norm2_exact(&orient2d_exact_expansion(v1, v2, p), v3, 1.0);
    let t4 = mul_norm2_exact(&orient2d_exact_expansion(v1, v2, v3), p, -1.0);
    let sum = expansion_sum(&expansion_sum(&t1, &t2), &expansion_sum(&t3, &t4));
    sum.last().copied().unwrap_or(0.0) > 0.0
}

#[inline]
fn circumcenter_and_radius2(positions: [Point2<f64>; 3]) -> (Point2<f64>, f64) {
    let [v0, v1, v2] = positions;
    let b = Point2::new(v1.x - v0.x, v1.y - v0.y);
    let c = Point2::new(v2.x - v0.x, v2.y - v0.y);

    let d = 2.0 * (b.x * c.y - c.x * b.y);
    let len_b = b.x * b.x + b.y * b.y;
    let len_c = c.x * c.x + c.y * c.y;
    let d_inv = 1.0 / d;

    let x = (len_b * c.y - len_c * b.y) * d_inv;
    let y = (-len_b * c.x + len_c * b.x) * d_inv;
    (Point2::new(x + v0.x, y + v0.y), x * x + y * y)
}

#[inline]
fn triangle_area(positions: [Point2<f64>; 3]) -> f64 {
    let [v0, v1, v2] = positions;
    let b = Point2::new(v1.x - v0.x, v1.y - v0.y);
    let c = Point2::new(v2.x - v0.x, v2.y - v0.y);
    (b.x * c.y - b.y * c.x).abs() * 0.5
}

#[inline]
fn is_encroaching_edge(edge_from: Point2<f64>, edge_to: Point2<f64>, query: Point2<f64>) -> bool {
    let edge_center = Point2::new(
        (edge_from.x + edge_to.x) * 0.5,
        (edge_from.y + edge_to.y) * 0.5,
    );
    let radius_2 = edge_from.distance_2(edge_to) * 0.25;
    query.distance_2(edge_center) < radius_2
}

#[inline]
fn nearest_power_of_two(input: f64) -> f64 {
    input.log2().round().exp2()
}

impl LegacyDcel {
    /// Snapshot a `spade` CDT using only public handle accessors, preserving every vertex,
    /// directed-edge, undirected-edge, and face index identically.
    pub(super) fn from_spade_cdt(
        cdt: &ConstrainedDelaunayTriangulation<Point2<f64>>,
    ) -> Result<Self, String> {
        if cdt.all_vertices_on_line() {
            return Err("Delaunay refinement requires non-collinear vertices".into());
        }
        let mut vertices = Vec::with_capacity(cdt.num_vertices());
        for v in cdt.vertices() {
            vertices.push(VertexEntry {
                pos: v.position(),
                out_edge: v.out_edge().map(|e| e.index()),
            });
        }
        let mut edges = Vec::with_capacity(cdt.num_undirected_edges());
        for u in cdt.undirected_edges() {
            let d0 = u.as_directed();
            let d1 = d0.rev();
            let e0 = HalfEdge {
                next: d0.next().index(),
                prev: d0.prev().index(),
                face: d0.face().index(),
                origin: d0.from().index(),
            };
            let e1 = HalfEdge {
                next: d1.next().index(),
                prev: d1.prev().index(),
                face: d1.face().index(),
                origin: d1.from().index(),
            };
            edges.push(EdgeEntry {
                entries: [e0, e1],
                is_constraint: u.is_constraint_edge(),
            });
        }
        let mut faces = Vec::with_capacity(cdt.num_all_faces());
        for f in cdt.all_faces() {
            faces.push(FaceEntry {
                adjacent_edge: f.adjacent_edge().map(|e| e.index()),
            });
        }
        let last_hint = vertices.len().saturating_sub(1);
        Ok(Self {
            vertices,
            edges,
            faces,
            last_hint,
        })
    }

    #[inline]
    pub(super) fn num_vertices(&self) -> usize {
        self.vertices.len()
    }

    #[inline]
    pub(super) fn num_all_faces(&self) -> usize {
        self.faces.len()
    }

    #[inline]
    fn num_directed_edges(&self) -> usize {
        self.edges.len() * 2
    }

    #[inline]
    fn half_edge(&self, e: usize) -> HalfEdge {
        self.edges[e >> 1].entries[e & 1]
    }

    #[inline]
    fn half_edge_mut(&mut self, e: usize) -> &mut HalfEdge {
        &mut self.edges[e >> 1].entries[e & 1]
    }

    #[inline]
    fn origin(&self, e: usize) -> usize {
        self.half_edge(e).origin
    }

    #[inline]
    fn to(&self, e: usize) -> usize {
        self.half_edge(rev_edge(e)).origin
    }

    #[inline]
    fn next(&self, e: usize) -> usize {
        self.half_edge(e).next
    }

    #[inline]
    fn prev(&self, e: usize) -> usize {
        self.half_edge(e).prev
    }

    #[inline]
    fn face(&self, e: usize) -> usize {
        self.half_edge(e).face
    }

    #[inline]
    fn is_outer_edge(&self, e: usize) -> bool {
        self.face(e) == OUTER_FACE
    }

    #[inline]
    fn ccw(&self, e: usize) -> usize {
        rev_edge(self.prev(e))
    }

    #[inline]
    fn cw(&self, e: usize) -> usize {
        self.next(rev_edge(e))
    }

    #[inline]
    fn is_constraint_edge(&self, u: usize) -> bool {
        self.edges[u].is_constraint
    }

    #[inline]
    fn is_part_of_convex_hull(&self, u: usize) -> bool {
        let d = normalized_directed(u);
        self.is_outer_edge(d) || self.is_outer_edge(rev_edge(d))
    }

    #[inline]
    fn is_fixed_edge(&self, u: usize) -> bool {
        self.is_constraint_edge(u) || self.is_part_of_convex_hull(u)
    }

    #[inline]
    fn pos(&self, v: usize) -> Point2<f64> {
        self.vertices[v].pos
    }

    #[inline]
    fn edge_positions(&self, e: usize) -> [Point2<f64>; 2] {
        [self.pos(self.origin(e)), self.pos(self.to(e))]
    }

    #[inline]
    fn undirected_positions(&self, u: usize) -> [Point2<f64>; 2] {
        self.edge_positions(normalized_directed(u))
    }

    #[inline]
    fn edge_length_2(&self, e: usize) -> f64 {
        let [p0, p1] = self.undirected_positions(undirected_edge(e));
        p0.distance_2(p1)
    }

    #[inline]
    fn opposite_position(&self, e: usize) -> Option<Point2<f64>> {
        if self.is_outer_edge(e) {
            None
        } else {
            Some(self.pos(self.origin(self.prev(e))))
        }
    }

    #[inline]
    fn side_query(&self, e: usize, q: Point2<f64>) -> SideInfo {
        side_query_pts(self.pos(self.origin(e)), self.pos(self.to(e)), q)
    }

    fn face_adjacent_edges(&self, f: usize) -> Option<[usize; 3]> {
        let e1 = self.faces.get(f)?.adjacent_edge?;
        let e0 = self.prev(e1);
        let e2 = self.next(e1);
        Some([e0, e1, e2])
    }

    pub(super) fn face_vertices(&self, f: usize) -> Option<[usize; 3]> {
        let [e0, e1, e2] = self.face_adjacent_edges(f)?;
        Some([self.origin(e0), self.origin(e1), self.origin(e2)])
    }

    pub(super) fn face_positions(&self, f: usize) -> Option<[Point2<f64>; 3]> {
        let [v0, v1, v2] = self.face_vertices(f)?;
        Some([self.pos(v0), self.pos(v1), self.pos(v2)])
    }

    pub(super) fn face_area(&self, f: usize) -> Option<f64> {
        Some(triangle_area(self.face_positions(f)?))
    }

    pub(super) fn vertex_positions(&self) -> impl Iterator<Item = Point2<f64>> + '_ {
        self.vertices.iter().map(|v| v.pos)
    }

    fn shortest_edge(&self, f: usize) -> Option<(usize, f64)> {
        let [e0, e1, e2] = self.face_adjacent_edges(f)?;
        let [l0, l1, l2] = [
            self.edge_length_2(e0),
            self.edge_length_2(e1),
            self.edge_length_2(e2),
        ];
        if l0 < l1 && l0 < l2 {
            Some((e0, l0))
        } else if l1 < l2 {
            Some((e1, l1))
        } else {
            Some((e2, l2))
        }
    }

    fn out_edges_vec(&self, v: usize) -> Vec<usize> {
        let Some(start) = self.vertices[v].out_edge else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut cur = start;
        loop {
            out.push(cur);
            cur = self.ccw(cur);
            if cur == start || out.len() > self.num_directed_edges() {
                break;
            }
        }
        out
    }

    fn convex_hull_vec(&self) -> Vec<usize> {
        let Some(start) = self.faces[OUTER_FACE].adjacent_edge else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut cur = start;
        loop {
            out.push(cur);
            cur = self.next(cur);
            if cur == start || out.len() > self.num_directed_edges() {
                break;
            }
        }
        out
    }

    fn calculate_outer_faces(&self) -> BTreeSet<usize> {
        let mut inner_faces = BTreeSet::new();
        let mut outer_faces = BTreeSet::new();

        let mut current_todo_list: Vec<usize> =
            self.convex_hull_vec().into_iter().map(rev_edge).collect();
        let mut next_todo_list = Vec::new();
        let mut return_outer_faces = true;

        loop {
            while let Some(next_edge) = current_todo_list.pop() {
                let (list, face_set) = if self.is_constraint_edge(undirected_edge(next_edge)) {
                    (&mut next_todo_list, &mut inner_faces)
                } else {
                    (&mut current_todo_list, &mut outer_faces)
                };

                let f = self.face(next_edge);
                if f != OUTER_FACE && face_set.insert(f) {
                    list.push(rev_edge(self.prev(next_edge)));
                    list.push(rev_edge(self.next(next_edge)));
                }
            }

            if next_todo_list.is_empty() {
                break;
            }
            std::mem::swap(&mut inner_faces, &mut outer_faces);
            std::mem::swap(&mut next_todo_list, &mut current_todo_list);
            return_outer_faces = !return_outer_faces;
        }

        if return_outer_faces {
            outer_faces
        } else {
            inner_faces
        }
    }

    fn walk_to_nearest_neighbor(&self, start: usize, position: Point2<f64>) -> usize {
        let start_position = self.pos(start);
        if start_position == position {
            return start;
        }
        let mut current_minimal_distance = position.distance_2(start_position);
        let mut current_minimum_vertex = start;

        while let Some(first_edge) = self.vertices[current_minimum_vertex].out_edge {
            let mut cur_edge = first_edge;
            let mut found = None;
            let mut guard = self.num_directed_edges();
            loop {
                let next_candidate = self.to(cur_edge);
                let new_distance = self.pos(next_candidate).distance_2(position);
                if new_distance < current_minimal_distance {
                    found = Some((next_candidate, new_distance));
                    break;
                }
                cur_edge = self.ccw(cur_edge);
                if cur_edge == first_edge || guard == 0 {
                    break;
                }
                guard -= 1;
            }
            if let Some((next_v, next_d)) = found {
                current_minimal_distance = next_d;
                current_minimum_vertex = next_v;
            } else {
                break;
            }
        }
        current_minimum_vertex
    }

    fn locate_with_hint(
        &mut self,
        target_position: Point2<f64>,
        hint: usize,
    ) -> Result<LocateResult, String> {
        if target_position.x.is_nan() || target_position.y.is_nan() {
            return Err(
                "Delaunay refinement encountered a degenerate face with non-finite circumcenter"
                    .into(),
            );
        }
        if self.vertices.len() < 2 {
            return Ok(match self.vertices.first() {
                Some(single) if single.pos == target_position => LocateResult::OnVertex(0),
                _ => LocateResult::NoTriangulation,
            });
        }

        let start = if hint < self.vertices.len() { hint } else { 0 };
        let closest_vertex = self.walk_to_nearest_neighbor(start, target_position);

        let Some(mut e0) = self.vertices[closest_vertex].out_edge else {
            return Err("Delaunay refinement encountered an isolated vertex".into());
        };
        let mut e0_query = self.side_query(e0, target_position);
        let mut rotate_ccw = e0_query.is_on_left_side_or_on_line();

        let mut loop_counter = self.num_directed_edges();
        loop {
            if loop_counter == 0 {
                return Err(
                    "Delaunay refinement failed to locate a degenerate circumcenter".into(),
                );
            }
            loop_counter -= 1;

            let from = self.origin(e0);
            let to = self.to(e0);
            if self.pos(from) == target_position {
                self.last_hint = from;
                return Ok(LocateResult::OnVertex(from));
            }
            if self.pos(to) == target_position {
                self.last_hint = to;
                return Ok(LocateResult::OnVertex(to));
            }

            if e0_query.is_on_line() {
                if self.is_outer_edge(e0) {
                    e0 = rev_edge(e0);
                }
                e0 = self.prev(e0);
                e0_query = self.side_query(e0, target_position);
                rotate_ccw = e0_query.is_on_left_side_or_on_line();
                continue;
            }

            let e1 = if rotate_ccw { e0 } else { rev_edge(e0) };
            let face = self.face(e1);
            if face == OUTER_FACE {
                self.last_hint = self.origin(e1);
                return Ok(LocateResult::OutsideOfConvexHull(e1));
            }

            let rotated = if rotate_ccw {
                self.ccw(e0)
            } else {
                self.cw(e0)
            };
            let rotated_query = self.side_query(rotated, target_position);
            if rotated_query.is_on_line() || rotated_query.is_on_left_side() == rotate_ccw {
                e0 = rotated;
                e0_query = rotated_query;
                continue;
            }

            let e2 = if rotate_ccw {
                self.next(e1)
            } else {
                self.prev(e1)
            };
            let e2_query = self.side_query(e2, target_position);
            if e2_query.is_on_line() {
                self.last_hint = self.to(e2);
                return Ok(LocateResult::OnEdge(e2));
            }
            if e2_query.is_on_left_side() {
                self.last_hint = self.to(e2);
                return Ok(LocateResult::OnFace(face));
            }

            e0 = rev_edge(e2);
            e0_query = e2_query.reversed();
            if !self.is_outer_edge(e0) {
                e0 = self.prev(e0);
                e0_query = self.side_query(e0, target_position);
            }
            rotate_ccw = e0_query.is_on_left_side_or_on_line();
        }
    }

    fn append_unconnected_vertex(&mut self, pos: Point2<f64>) -> usize {
        let idx = self.vertices.len();
        self.vertices.push(VertexEntry {
            pos,
            out_edge: None,
        });
        idx
    }

    fn split_half_edge(&mut self, edge_handle: usize, new_vertex_handle: usize) -> [usize; 2] {
        let v = self.origin(self.prev(edge_handle));
        let to = self.to(edge_handle);
        let edge_next = self.next(edge_handle);
        let edge_prev = self.prev(edge_handle);

        let edge_twin = rev_edge(edge_handle);
        let edge_twin_prev = self.prev(edge_twin);
        let edge_twin_face = self.face(edge_twin);

        let f1 = self.face(edge_handle);
        let nf = self.faces.len();

        let e1 = normalized_directed(self.edges.len());
        let t1 = rev_edge(e1);
        let e2 = normalized_directed(self.edges.len() + 1);
        let t2 = rev_edge(e2);

        let edge1 = HalfEdge {
            next: e2,
            prev: edge_next,
            origin: v,
            face: nf,
        };
        let twin1 = HalfEdge {
            next: edge_prev,
            prev: edge_handle,
            face: f1,
            origin: new_vertex_handle,
        };
        let edge2 = HalfEdge {
            next: edge_next,
            prev: e1,
            origin: new_vertex_handle,
            face: nf,
        };
        let twin2 = HalfEdge {
            next: edge_twin,
            prev: edge_twin_prev,
            face: edge_twin_face,
            origin: to,
        };

        self.edges.push(EdgeEntry {
            entries: [edge1, twin1],
            is_constraint: false,
        });
        self.edges.push(EdgeEntry {
            entries: [edge2, twin2],
            is_constraint: false,
        });
        self.faces.push(FaceEntry {
            adjacent_edge: Some(e2),
        });
        self.vertices[new_vertex_handle].out_edge = Some(e2);

        self.half_edge_mut(edge_twin_prev).next = t2;
        self.half_edge_mut(edge_next).prev = e2;
        self.half_edge_mut(edge_prev).prev = t1;
        self.half_edge_mut(edge_twin).prev = t2;
        self.half_edge_mut(edge_next).next = e1;
        self.half_edge_mut(edge_handle).next = t1;

        self.half_edge_mut(edge_next).face = nf;
        self.half_edge_mut(edge_twin).origin = new_vertex_handle;

        self.vertices[to].out_edge = Some(rev_edge(e2));
        self.faces[f1].adjacent_edge = Some(edge_handle);

        [edge_handle, e2]
    }

    fn split_edge(&mut self, edge_handle: usize, new_vertex_handle: usize) -> [usize; 2] {
        let edge = self.half_edge(edge_handle);
        let twin = self.half_edge(rev_edge(edge_handle));

        let f0 = edge.face;
        let f1 = twin.face;
        let f2 = self.faces.len();
        let f3 = self.faces.len() + 1;

        let e0 = edge_handle;
        let t0 = rev_edge(e0);
        let e1 = normalized_directed(self.edges.len());
        let t1 = rev_edge(e1);
        let e2 = normalized_directed(self.edges.len() + 1);
        let t2 = rev_edge(e2);
        let e3 = normalized_directed(self.edges.len() + 2);
        let t3 = rev_edge(e3);
        let ep = edge.prev;
        let en = edge.next;
        let tn = twin.next;
        let tp = twin.prev;

        let v0 = new_vertex_handle;
        let v1 = edge.origin;
        let v2 = self.half_edge(tp).origin;
        let v3 = twin.origin;
        let v4 = self.half_edge(ep).origin;

        let edge0 = HalfEdge {
            next: t3,
            prev: ep,
            origin: v1,
            face: f0,
        };
        let twin0 = HalfEdge {
            next: tn,
            prev: e1,
            origin: v0,
            face: f1,
        };
        let edge1 = HalfEdge {
            next: t0,
            prev: tn,
            origin: v2,
            face: f1,
        };
        let twin1 = HalfEdge {
            next: tp,
            prev: e2,
            origin: v0,
            face: f2,
        };
        let edge2 = HalfEdge {
            next: t1,
            prev: tp,
            origin: v3,
            face: f2,
        };
        let twin2 = HalfEdge {
            next: en,
            prev: e3,
            origin: v0,
            face: f3,
        };
        let edge3 = HalfEdge {
            next: t2,
            prev: en,
            origin: v4,
            face: f3,
        };
        let twin3 = HalfEdge {
            next: ep,
            prev: e0,
            origin: v0,
            face: f0,
        };

        *self.half_edge_mut(e0) = edge0;
        *self.half_edge_mut(t0) = twin0;
        self.edges.push(EdgeEntry {
            entries: [edge1, twin1],
            is_constraint: false,
        });
        self.edges.push(EdgeEntry {
            entries: [edge2, twin2],
            is_constraint: false,
        });
        self.edges.push(EdgeEntry {
            entries: [edge3, twin3],
            is_constraint: false,
        });

        self.half_edge_mut(en).next = e3;
        self.half_edge_mut(en).prev = t2;
        self.half_edge_mut(en).face = f3;

        self.half_edge_mut(tp).next = e2;
        self.half_edge_mut(tp).prev = t1;
        self.half_edge_mut(tp).face = f2;

        self.half_edge_mut(tn).next = e1;
        self.half_edge_mut(ep).prev = t3;

        self.vertices[new_vertex_handle].out_edge = Some(t0);
        self.vertices[v3].out_edge = Some(e2);

        self.faces[f0].adjacent_edge = Some(e0);
        self.faces[f1].adjacent_edge = Some(e1);
        self.faces.push(FaceEntry {
            adjacent_edge: Some(e2),
        });
        self.faces.push(FaceEntry {
            adjacent_edge: Some(e3),
        });

        [e0, rev_edge(e2)]
    }

    fn insert_on_edge(&mut self, edge: usize, new_vertex: usize) -> [usize; 2] {
        if self.is_outer_edge(edge) {
            let [e0, e1] = self.split_half_edge(rev_edge(edge), new_vertex);
            [rev_edge(e1), rev_edge(e0)]
        } else if self.is_outer_edge(rev_edge(edge)) {
            self.split_half_edge(edge, new_vertex)
        } else {
            self.split_edge(edge, new_vertex)
        }
    }

    fn handle_legal_edge_split(&mut self, handles: [usize; 2]) {
        for h in handles {
            self.edges[undirected_edge(h)].is_constraint = true;
        }
    }

    fn insert_into_triangle(&mut self, v: usize, f0: usize) -> Result<usize, String> {
        let Some(e0) = self.faces[f0].adjacent_edge else {
            return Err("Delaunay refinement encountered an empty face".into());
        };
        let e1 = self.half_edge(e0).next;
        let e2 = self.half_edge(e1).next;
        let e3 = normalized_directed(self.edges.len());
        let e4 = rev_edge(e3);
        let e5 = normalized_directed(self.edges.len() + 1);
        let e6 = rev_edge(e5);
        let e7 = normalized_directed(self.edges.len() + 2);
        let e8 = rev_edge(e7);

        let v0 = self.half_edge(e0).origin;
        let v1 = self.half_edge(e1).origin;
        let v2 = self.half_edge(e2).origin;

        let f1 = self.faces.len();
        let f2 = self.faces.len() + 1;

        self.faces.push(FaceEntry {
            adjacent_edge: Some(e1),
        });
        self.faces.push(FaceEntry {
            adjacent_edge: Some(e2),
        });
        self.vertices[v].out_edge = Some(e4);

        self.half_edge_mut(e0).prev = e8;
        self.half_edge_mut(e0).next = e3;
        self.half_edge_mut(e1).prev = e4;
        self.half_edge_mut(e1).next = e5;
        self.half_edge_mut(e1).face = f1;
        self.half_edge_mut(e2).prev = e6;
        self.half_edge_mut(e2).next = e7;
        self.half_edge_mut(e2).face = f2;

        let edge3 = HalfEdge {
            next: e8,
            prev: e0,
            origin: v1,
            face: f0,
        };
        let edge4 = HalfEdge {
            next: e1,
            prev: e5,
            origin: v,
            face: f1,
        };
        let edge5 = HalfEdge {
            next: e4,
            prev: e1,
            origin: v2,
            face: f1,
        };
        let edge6 = HalfEdge {
            next: e2,
            prev: e7,
            origin: v,
            face: f2,
        };
        let edge7 = HalfEdge {
            next: e6,
            prev: e2,
            origin: v0,
            face: f2,
        };
        let edge8 = HalfEdge {
            next: e0,
            prev: e3,
            origin: v,
            face: f0,
        };

        self.edges.push(EdgeEntry {
            entries: [edge3, edge4],
            is_constraint: false,
        });
        self.edges.push(EdgeEntry {
            entries: [edge5, edge6],
            is_constraint: false,
        });
        self.edges.push(EdgeEntry {
            entries: [edge7, edge8],
            is_constraint: false,
        });
        Ok(v)
    }

    fn create_new_face_adjacent_to_edge(&mut self, edge: usize, new_vertex_handle: usize) -> usize {
        let edge_entry = self.half_edge(edge);
        let edge_from = edge_entry.origin;
        let edge_to = self.to(edge);

        let new_next_norm = normalized_directed(self.edges.len());
        let new_next_rev = rev_edge(new_next_norm);
        let new_prev_norm = normalized_directed(self.edges.len() + 1);
        let new_prev_rev = rev_edge(new_prev_norm);

        let new_face = self.faces.len();

        let new_next = HalfEdge {
            next: new_prev_norm,
            prev: edge,
            face: new_face,
            origin: edge_to,
        };
        let new_next_r = HalfEdge {
            next: edge_entry.next,
            prev: new_prev_rev,
            face: edge_entry.face,
            origin: new_vertex_handle,
        };
        let new_prev = HalfEdge {
            next: edge,
            prev: new_next_norm,
            face: new_face,
            origin: new_vertex_handle,
        };
        let new_prev_r = HalfEdge {
            next: new_next_rev,
            prev: edge_entry.prev,
            face: edge_entry.face,
            origin: edge_from,
        };

        self.edges.push(EdgeEntry {
            entries: [new_next, new_next_r],
            is_constraint: false,
        });
        self.edges.push(EdgeEntry {
            entries: [new_prev, new_prev_r],
            is_constraint: false,
        });
        self.faces.push(FaceEntry {
            adjacent_edge: Some(edge),
        });
        self.vertices[new_vertex_handle].out_edge = Some(new_prev_norm);

        *self.half_edge_mut(edge) = HalfEdge {
            prev: new_prev_norm,
            next: new_next_norm,
            face: new_face,
            ..edge_entry
        };

        self.faces[edge_entry.face].adjacent_edge = Some(new_prev_rev);
        self.half_edge_mut(edge_entry.next).prev = new_next_rev;
        self.half_edge_mut(edge_entry.prev).next = new_prev_rev;

        new_vertex_handle
    }

    fn create_single_face_between_edge_and_next(&mut self, edge: usize) -> usize {
        let edge_entry = self.half_edge(edge);
        let next_entry = self.half_edge(edge_entry.next);
        let next_to = self.to(edge_entry.next);

        let new_face = self.faces.len();

        let new_inner = normalized_directed(self.edges.len());
        let new_outer = rev_edge(new_inner);

        let inner_entry = HalfEdge {
            next: edge,
            prev: edge_entry.next,
            face: new_face,
            origin: next_to,
        };
        let outer_entry = HalfEdge {
            next: next_entry.next,
            prev: edge_entry.prev,
            face: OUTER_FACE,
            origin: edge_entry.origin,
        };

        self.half_edge_mut(edge_entry.prev).next = new_outer;
        self.half_edge_mut(edge).prev = new_inner;

        self.half_edge_mut(edge_entry.next).next = new_inner;
        self.half_edge_mut(next_entry.next).prev = new_outer;

        self.half_edge_mut(edge).face = new_face;
        self.half_edge_mut(edge_entry.next).face = new_face;

        self.faces[OUTER_FACE].adjacent_edge = Some(new_outer);
        self.edges.push(EdgeEntry {
            entries: [inner_entry, outer_entry],
            is_constraint: false,
        });
        self.faces.push(FaceEntry {
            adjacent_edge: Some(new_inner),
        });

        new_outer
    }

    fn insert_outside_of_convex_hull(
        &mut self,
        convex_hull_edge: usize,
        new_vertex: usize,
    ) -> Result<usize, String> {
        let position = self.pos(new_vertex);
        if !self
            .side_query(convex_hull_edge, position)
            .is_on_left_side()
        {
            return Err("Delaunay insertion outside convex hull failed orientation check".into());
        }
        let result = self.create_new_face_adjacent_to_edge(convex_hull_edge, new_vertex);
        let ccw_walk_start = rev_edge(self.prev(convex_hull_edge));
        let cw_walk_start = rev_edge(self.next(convex_hull_edge));

        self.legalize_edge(convex_hull_edge);

        let mut current_edge = ccw_walk_start;
        loop {
            let prev = self.prev(current_edge);
            current_edge = prev;
            if self.side_query(prev, position).is_on_left_side() {
                let new_edge = self.create_single_face_between_edge_and_next(current_edge);
                self.legalize_edge(current_edge);
                current_edge = new_edge;
            } else {
                break;
            }
        }

        let mut current_edge = cw_walk_start;
        loop {
            let next = self.next(current_edge);
            if self.side_query(next, position).is_on_left_side() {
                let new_edge = self.create_single_face_between_edge_and_next(current_edge);
                self.legalize_edge(next);
                current_edge = new_edge;
            } else {
                break;
            }
        }

        Ok(result)
    }

    fn flip_cw(&mut self, u: usize) {
        let e = normalized_directed(u);
        let e_entry = self.half_edge(e);
        let en = e_entry.next;
        let ep = e_entry.prev;
        let e_face = e_entry.face;
        let e_origin = e_entry.origin;

        let t = rev_edge(e);
        let t_entry = self.half_edge(t);
        let tn = t_entry.next;
        let tp = t_entry.prev;
        let t_face = t_entry.face;
        let t_origin = t_entry.origin;

        let ep_origin = self.half_edge(ep).origin;
        let tp_origin = self.half_edge(tp).origin;

        self.half_edge_mut(en).next = e;
        self.half_edge_mut(en).prev = tp;
        self.half_edge_mut(e).next = tp;
        self.half_edge_mut(e).prev = en;
        self.half_edge_mut(e).origin = ep_origin;
        self.half_edge_mut(tp).next = en;
        self.half_edge_mut(tp).prev = e;
        self.half_edge_mut(tp).face = e_face;

        self.half_edge_mut(tn).next = t;
        self.half_edge_mut(tn).prev = ep;
        self.half_edge_mut(t).next = ep;
        self.half_edge_mut(t).prev = tn;
        self.half_edge_mut(t).origin = tp_origin;
        self.half_edge_mut(ep).next = tn;
        self.half_edge_mut(ep).prev = t;
        self.half_edge_mut(ep).face = t_face;

        self.vertices[e_origin].out_edge = Some(tn);
        self.vertices[t_origin].out_edge = Some(en);

        self.faces[e_face].adjacent_edge = Some(e);
        self.faces[t_face].adjacent_edge = Some(t);
    }

    fn legalize_vertex(&mut self, new_handle: usize) {
        let edges: Vec<usize> = self
            .out_edges_vec(new_handle)
            .into_iter()
            .filter(|&e| !self.is_outer_edge(e))
            .map(|e| self.next(e))
            .collect();
        for edge_to_legalize in edges {
            self.legalize_edge(edge_to_legalize);
        }
    }

    fn legalize_edge(&mut self, edge: usize) {
        let mut edges = Vec::with_capacity(8);
        edges.push(edge);

        while let Some(e) = edges.pop() {
            let u = undirected_edge(e);
            if !self.is_constraint_edge(u) {
                let v2 = self.opposite_position(rev_edge(e));
                let v3 = self.opposite_position(e);
                if let (Some(v2), Some(v3)) = (v2, v3) {
                    let v0 = self.pos(self.origin(e));
                    let v1 = self.pos(self.to(e));
                    if contained_in_circumference(v2, v1, v0, v3) {
                        edges.push(self.next(rev_edge(e)));
                        edges.push(self.prev(rev_edge(e)));
                        self.flip_cw(u);
                    }
                }
            }
        }
    }

    fn insert_with_hint(&mut self, pos: Point2<f64>, hint: Option<usize>) -> Result<usize, String> {
        spade::validate_vertex(&pos).map_err(|e| {
            format!("Delaunay refinement cannot insert invalid vertex position: {e}")
        })?;
        let start = hint.unwrap_or(self.last_hint);
        let loc = self.locate_with_hint(pos, start)?;
        let result = match loc {
            LocateResult::OutsideOfConvexHull(edge) => {
                let resolved = self.append_unconnected_vertex(pos);
                self.insert_outside_of_convex_hull(edge, resolved)?
            }
            LocateResult::OnFace(face) => {
                let resolved = self.append_unconnected_vertex(pos);
                let new_handle = self.insert_into_triangle(resolved, face)?;
                self.legalize_vertex(new_handle);
                new_handle
            }
            LocateResult::OnEdge(edge) => {
                let new_handle = self.append_unconnected_vertex(pos);
                let split_parts = self.insert_on_edge(edge, new_handle);
                if self.is_constraint_edge(undirected_edge(edge)) {
                    self.handle_legal_edge_split(split_parts);
                }
                self.legalize_vertex(new_handle);
                new_handle
            }
            LocateResult::OnVertex(vertex) => {
                self.vertices[vertex].pos = pos;
                vertex
            }
            LocateResult::NoTriangulation => {
                return Err("Delaunay refinement failed during vertex lookup".into());
            }
        };
        self.last_hint = result;
        Ok(result)
    }

    pub(super) fn insert(&mut self, pos: Point2<f64>) -> Result<usize, String> {
        self.insert_with_hint(pos, None)
    }

    fn validate_constructed_vertex(&self, final_position: Point2<f64>, segment: usize) -> bool {
        if spade::validate_vertex(&final_position).is_err() {
            return false;
        }
        let [v0, v1] = self.edge_positions(segment);
        if let Some(v2) = self.opposite_position(segment)
            && (is_ordered_ccw(v0, v2, final_position) || is_ordered_ccw(v2, v1, final_position))
        {
            return false;
        }
        if let Some(v3) = self.opposite_position(rev_edge(segment))
            && (is_ordered_ccw(v3, v0, final_position) || is_ordered_ccw(v1, v3, final_position))
        {
            return false;
        }
        true
    }

    fn resolve_encroachment(
        &mut self,
        encroached_segments_buffer: &mut VecDeque<usize>,
        encroached_faces_buffer: &mut VecDeque<usize>,
        constraint_edge_map: &mut BTreeMap<usize, [usize; 2]>,
        encroached_edge: usize,
        excluded_faces: &mut BTreeSet<usize>,
    ) -> Result<bool, String> {
        let segment = normalized_directed(encroached_edge);
        let v0 = self.origin(segment);
        let v1 = self.to(segment);
        let p0 = self.pos(v0);
        let p1 = self.pos(v1);

        let half = 0.5_f64;
        let v0_constraint_vertex = constraint_edge_map.get(&v0).copied();
        let v1_constraint_vertex = constraint_edge_map.get(&v1).copied();

        let (weight0, weight1) = match (v0_constraint_vertex, v1_constraint_vertex) {
            (None, None) => (half, half),
            _ => {
                let half_length = self.edge_length_2(segment).sqrt() * half;
                let nearest_pow2 = nearest_power_of_two(half_length);
                let other_vertex_weight = half * nearest_pow2 / half_length;
                let original_vertex_weight = 1.0 - other_vertex_weight;
                if v0_constraint_vertex.is_none() {
                    (original_vertex_weight, other_vertex_weight)
                } else {
                    (other_vertex_weight, original_vertex_weight)
                }
            }
        };

        let final_position = Point2::new(
            p0.x * weight0 + p1.x * weight1,
            p0.y * weight0 + p1.y * weight1,
        );
        if !self.validate_constructed_vertex(final_position, segment) {
            return Ok(false);
        }

        let is_constraint = self.is_constraint_edge(encroached_edge);
        let left_face = self.face(segment);
        let right_face = self.face(rev_edge(segment));
        let is_left_side_excluded = left_face != OUTER_FACE && excluded_faces.contains(&left_face);
        let is_right_side_excluded =
            right_face != OUTER_FACE && excluded_faces.contains(&right_face);

        let new_vertex = self.append_unconnected_vertex(final_position);
        let [e1, e2] = self.insert_on_edge(segment, new_vertex);
        self.last_hint = new_vertex;

        let original_vertices = v0_constraint_vertex
            .or(v1_constraint_vertex)
            .unwrap_or([v0, v1]);
        constraint_edge_map.insert(new_vertex, original_vertices);

        if is_constraint {
            self.handle_legal_edge_split([e1, e2]);
        }

        if is_left_side_excluded {
            let f1 = self.face(e1);
            let f2 = self.face(e2);
            if f1 == OUTER_FACE || f2 == OUTER_FACE {
                return Err(
                    "Delaunay refinement split an excluded edge onto the outer face".into(),
                );
            }
            excluded_faces.insert(f1);
            excluded_faces.insert(f2);
        }

        if is_right_side_excluded {
            let f1 = self.face(rev_edge(e1));
            let f2 = self.face(rev_edge(e2));
            if f1 == OUTER_FACE || f2 == OUTER_FACE {
                return Err(
                    "Delaunay refinement split an excluded edge onto the outer face".into(),
                );
            }
            excluded_faces.insert(f1);
            excluded_faces.insert(f2);
        }

        self.legalize_vertex(new_vertex);

        for e in self.out_edges_vec(new_vertex) {
            let f = self.face(e);
            if f != OUTER_FACE {
                encroached_faces_buffer.push_back(f);
            }
        }
        for e in self.out_edges_vec(new_vertex) {
            if !self.is_outer_edge(e) {
                let u = undirected_edge(self.next(e));
                if self.is_fixed_edge(u) {
                    encroached_segments_buffer.push_back(u);
                }
            }
        }

        encroached_segments_buffer.push_back(undirected_edge(e1));
        encroached_segments_buffer.push_back(undirected_edge(e2));

        Ok(true)
    }

    fn get_refinement_hint(
        &self,
        f: usize,
        max_area: f64,
        angle_limit: f64,
    ) -> Option<RefinementHint> {
        let positions = self.face_positions(f)?;
        if triangle_area(positions) > max_area {
            return Some(RefinementHint::MustRefine);
        }
        let (_, length2) = self.shortest_edge(f)?;
        let (_, radius2) = circumcenter_and_radius2(positions);
        let ratio2 = radius2 / length2;
        if ratio2 > angle_limit * angle_limit {
            Some(RefinementHint::ShouldRefine)
        } else {
            Some(RefinementHint::Ignore)
        }
    }

    /// Faithful copy of `spade` 2.15.1 `ConstrainedDelaunayTriangulation::refine` with
    /// `keep_constraint_edges = false`, `min_area = None`, `max_area = Some(max_area)`,
    /// returning `Err(...)` instead of panicking on a non-finite or invalid circumcenter.
    pub(super) fn refine(
        &mut self,
        exclude_outer_faces: bool,
        max_area: f64,
        angle_limit: AngleLimit,
        max_additional_vertices: usize,
    ) -> Result<LegacyRefinementResult, String> {
        let mut excluded_faces = if exclude_outer_faces {
            self.calculate_outer_faces()
        } else {
            BTreeSet::new()
        };

        let mut legalize_edges_buffer: Vec<usize> = Vec::with_capacity(20);
        let mut forcibly_split_segments_buffer: Vec<usize> = Vec::with_capacity(5);
        let mut constraint_edge_map: BTreeMap<usize, [usize; 2]> = BTreeMap::new();

        let mut encroached_segment_candidates: VecDeque<usize> = (0..self.edges.len())
            .filter(|&u| self.is_fixed_edge(u))
            .collect();
        let mut skinny_triangle_candidates: VecDeque<usize> = (1..self.faces.len()).collect();

        let max_allowed_vertices = self.vertices.len().saturating_add(max_additional_vertices);
        let radius_to_shortest_edge_limit = angle_limit.radius_to_shortest_edge_limit();
        let mut refinement_complete = true;

        'main_loop: loop {
            if self.vertices.len() >= max_allowed_vertices {
                refinement_complete = false;
                break;
            }

            // Step 1: Check for forcibly split segments.
            if let Some(forcibly_split_segment) = forcibly_split_segments_buffer.pop() {
                if !self.resolve_encroachment(
                    &mut encroached_segment_candidates,
                    &mut skinny_triangle_candidates,
                    &mut constraint_edge_map,
                    forcibly_split_segment,
                    &mut excluded_faces,
                )? {
                    skinny_triangle_candidates.pop_back();
                }
                continue;
            }

            // Step 2: Check for encroached segments.
            if let Some(segment_candidate) = encroached_segment_candidates.pop_front() {
                let d0 = normalized_directed(segment_candidate);
                for edge in [d0, rev_edge(d0)] {
                    let f = self.face(edge);
                    let is_excluded = f == OUTER_FACE || excluded_faces.contains(&f);
                    if is_excluded {
                        continue;
                    }
                    if let Some(opposite_position) = self.opposite_position(edge)
                        && is_encroaching_edge(
                            self.pos(self.origin(edge)),
                            self.pos(self.to(edge)),
                            opposite_position,
                        )
                    {
                        let _ = self.resolve_encroachment(
                            &mut encroached_segment_candidates,
                            &mut skinny_triangle_candidates,
                            &mut constraint_edge_map,
                            segment_candidate,
                            &mut excluded_faces,
                        )?;
                    }
                }
                continue;
            }

            // Step 3: Take the next skinny triangle candidate.
            if let Some(face) = skinny_triangle_candidates.pop_front() {
                if excluded_faces.contains(&face) {
                    continue;
                }

                let Some((shortest_edge, _)) = self.shortest_edge(face) else {
                    return Err("Delaunay refinement encountered an empty face".into());
                };
                let Some(refinement_hint) =
                    self.get_refinement_hint(face, max_area, radius_to_shortest_edge_limit)
                else {
                    return Err("Delaunay refinement encountered an empty face".into());
                };

                if refinement_hint == RefinementHint::Ignore {
                    continue;
                }

                if refinement_hint == RefinementHint::ShouldRefine
                    && !self.is_fixed_edge(undirected_edge(shortest_edge))
                {
                    let original_from = constraint_edge_map
                        .get(&self.origin(shortest_edge))
                        .copied();
                    let original_to = constraint_edge_map.get(&self.to(shortest_edge)).copied();
                    for from_input_vertex in original_from.iter().flatten() {
                        for to_input_vertex in original_to.iter().flatten() {
                            if from_input_vertex == to_input_vertex {
                                continue 'main_loop;
                            }
                        }
                    }
                }

                let Some(face_positions) = self.face_positions(face) else {
                    return Err("Delaunay refinement encountered an empty face".into());
                };
                let (circumcenter, _) = circumcenter_and_radius2(face_positions);
                let Some(face_verts) = self.face_vertices(face) else {
                    return Err("Delaunay refinement encountered an empty face".into());
                };
                let locate_hint = face_verts[0];

                legalize_edges_buffer.clear();

                match self.locate_with_hint(circumcenter, locate_hint)? {
                    LocateResult::OnEdge(edge) => {
                        if !circumcenter.x.is_finite() || !circumcenter.y.is_finite() {
                            return Err(
                                "Delaunay refinement encountered a degenerate face with non-finite circumcenter"
                                    .into(),
                            );
                        }
                        if self.is_constraint_edge(undirected_edge(edge)) {
                            forcibly_split_segments_buffer.push(undirected_edge(edge));
                            continue;
                        }
                        for e in [edge, rev_edge(edge)] {
                            if !self.is_outer_edge(e) {
                                legalize_edges_buffer.push(self.next(e));
                                legalize_edges_buffer.push(self.prev(e));
                            }
                        }
                    }
                    LocateResult::OnFace(face_under_circumcenter) => {
                        if !circumcenter.x.is_finite() || !circumcenter.y.is_finite() {
                            return Err(
                                "Delaunay refinement encountered a degenerate face with non-finite circumcenter"
                                    .into(),
                            );
                        }
                        if excluded_faces.contains(&face_under_circumcenter) {
                            continue;
                        }
                        let Some(adj) = self.face_adjacent_edges(face_under_circumcenter) else {
                            return Err("Delaunay refinement encountered an empty face".into());
                        };
                        legalize_edges_buffer.extend(adj);
                    }
                    LocateResult::OutsideOfConvexHull(_) => continue,
                    LocateResult::OnVertex(_) => continue,
                    LocateResult::NoTriangulation => {
                        return Err("Delaunay refinement failed during circumcenter lookup".into());
                    }
                }

                let mut is_encroaching = false;

                while let Some(edge) = legalize_edges_buffer.pop() {
                    let u = undirected_edge(edge);
                    let [from_u, to_u] = self.undirected_positions(u);
                    if self.is_fixed_edge(u) {
                        if is_encroaching_edge(from_u, to_u, circumcenter) {
                            is_encroaching = true;
                            forcibly_split_segments_buffer.push(u);
                        }
                        continue;
                    }

                    let Some(opposite) = self.opposite_position(rev_edge(edge)) else {
                        return Err(
                            "Delaunay refinement encountered a convex hull edge during flip check"
                                .into(),
                        );
                    };
                    let from = self.pos(self.origin(edge));
                    let to = self.pos(self.to(edge));
                    if contained_in_circumference(opposite, to, from, circumcenter) {
                        legalize_edges_buffer.push(self.next(rev_edge(edge)));
                        legalize_edges_buffer.push(self.prev(rev_edge(edge)));
                    }
                }

                if !is_encroaching {
                    let new_vertex = self.insert_with_hint(circumcenter, Some(locate_hint))?;
                    for e in self.out_edges_vec(new_vertex) {
                        let f = self.face(e);
                        if f != OUTER_FACE {
                            skinny_triangle_candidates.push_back(f);
                        }
                    }
                } else if !forcibly_split_segments_buffer.is_empty() {
                    skinny_triangle_candidates.push_back(face);
                }
            } else {
                break;
            }
        }

        Ok(LegacyRefinementResult {
            excluded_faces,
            refinement_complete,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spade::RefinementParameters;

    fn assert_dcel_matches_spade(
        base: &ConstrainedDelaunayTriangulation<Point2<f64>>,
        exclude_outer_faces: bool,
        max_area: f64,
        angle_deg: f64,
        max_additional: usize,
    ) {
        let mut spade_cdt = base.clone();
        let params = RefinementParameters::new()
            .exclude_outer_faces(exclude_outer_faces)
            .with_max_allowed_area(max_area)
            .with_angle_limit(AngleLimit::from_deg(angle_deg))
            .with_max_additional_vertices(max_additional);
        let spade_res = spade_cdt.refine(params);
        let spade_excluded: BTreeSet<usize> =
            spade_res.excluded_faces.iter().map(|f| f.index()).collect();

        let mut legacy = LegacyDcel::from_spade_cdt(base).expect("snapshot");
        let legacy_res = legacy
            .refine(
                exclude_outer_faces,
                max_area,
                AngleLimit::from_deg(angle_deg),
                max_additional,
            )
            .expect("legacy refine");

        assert_eq!(
            legacy_res.refinement_complete,
            spade_res.refinement_complete
        );
        assert_eq!(legacy_res.excluded_faces, spade_excluded);

        let spade_verts: Vec<(u64, u64)> = spade_cdt
            .vertices()
            .map(|v| (v.position().x.to_bits(), v.position().y.to_bits()))
            .collect();
        let legacy_verts: Vec<(u64, u64)> = legacy
            .vertex_positions()
            .map(|p| (p.x.to_bits(), p.y.to_bits()))
            .collect();
        assert_eq!(legacy_verts, spade_verts);

        let spade_faces: Vec<[usize; 3]> = spade_cdt
            .inner_faces()
            .map(|f| f.vertices().map(|v| v.index()))
            .collect();
        let legacy_faces: Vec<[usize; 3]> = (1..legacy.num_all_faces())
            .map(|f| legacy.face_vertices(f).expect("inner face"))
            .collect();
        assert_eq!(legacy_faces, spade_faces);
    }

    #[test]
    fn legacy_dcel_matches_spade_refine_bit_identically() {
        // 1. Boundary-only non-convex polygon (`exclude_outer_faces = true`).
        let mut cdt_outer = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
        let pts = [
            Point2::new(0.0, 0.0),
            Point2::new(8.0, 0.0),
            Point2::new(8.0, 3.0),
            Point2::new(4.0, 2.0),
            Point2::new(4.0, 6.0),
            Point2::new(0.0, 6.0),
        ];
        let handles: Vec<_> = pts.iter().map(|&p| cdt_outer.insert(p).unwrap()).collect();
        for i in 0..handles.len() {
            cdt_outer.add_constraint(handles[i], handles[(i + 1) % handles.len()]);
        }
        assert_dcel_matches_spade(&cdt_outer, true, 3.0_f64.sqrt() / 4.0, 25.0, 10_000);

        // 2. Framed polygon with internal constraint (`exclude_outer_faces = false`).
        let mut cdt_framed = cdt_outer.clone();
        for p in [
            Point2::new(-2.0, -2.0),
            Point2::new(10.0, -2.0),
            Point2::new(10.0, 8.0),
            Point2::new(-2.0, 8.0),
        ] {
            cdt_framed.insert(p).unwrap();
        }
        let a = cdt_framed.insert(Point2::new(1.0, 1.0)).unwrap();
        let b = cdt_framed.insert(Point2::new(7.0, 1.5)).unwrap();
        cdt_framed.add_constraint(a, b);
        assert_dcel_matches_spade(&cdt_framed, false, 3.0_f64.sqrt() / 4.0, 25.0, 10_000);
    }

    #[test]
    fn legacy_dcel_insert_rejects_unmitigated_too_small_and_non_finite() {
        let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
        for p in [
            Point2::new(-1.0, -1.0),
            Point2::new(1.0, -1.0),
            Point2::new(0.0, 1.0),
        ] {
            cdt.insert(p).unwrap();
        }
        let mut legacy = LegacyDcel::from_spade_cdt(&cdt).expect("snapshot");
        // Validates raw coordinates identically to Spade (no `mitigate_underflow`, Review L1).
        assert!(legacy.insert(Point2::new(1e-45, 0.0)).is_err());
        assert!(legacy.insert(Point2::new(f64::INFINITY, 0.0)).is_err());
        assert!(legacy.insert(Point2::new(f64::NAN, 0.0)).is_err());
    }
}
