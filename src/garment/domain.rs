//! Optional holes and material-space sewing paths; no persisted mesh indices.
use super::{
    curves,
    meshing::MeshingSettings,
    planar_arrangement::{EPS_SNAP_M, EdgeGrid, MAX_CANDIDATE_SEGMENT_PAIRS, PlanarArrangement},
    polygon::PolygonPattern,
};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Most holes supported on a single panel.
pub const MAX_HOLES_PER_PANEL: usize = 256;
/// Most internal lines supported on a single panel (e.g. quilted pieces).
pub const MAX_INTERNAL_LINES_PER_PANEL: usize = 512;
/// Most anchor points supported on a single internal line.
pub const MAX_INTERNAL_LINE_POINTS: usize = 512;
/// Most flattened sample points produced by a single internal line.
pub const MAX_LINE_SAMPLES: usize = 4096;
/// Most combined outline, hole, and internal-line sample points on a single panel.
pub const MAX_PANEL_SAMPLES: usize = 32_768;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hole {
    /// Clockwise, with one stable directed boundary name per segment.
    pub points: Vec<DVec2>,
    pub edges: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InternalLine {
    pub id: String,
    pub points: Vec<DVec2>,
    /// Symmetric pen tangents at each anchor, in material metres.
    pub tangents: Vec<DVec2>,
    /// A closed internal shape (rectangle, ellipse): the last anchor joins back to the first.
    /// Absent in older documents, which only have open lines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    /// Lines sharing a group name are selected and moved together. Absent when ungrouped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}
impl InternalLine {
    /// Flattened path. A closed shape returns its loop with the first point repeated at the
    /// end, so consecutive pairs cover every segment including the closing one.
    pub fn samples(&self) -> Result<Vec<DVec2>, String> {
        if self.closed && self.points.len() < 3 {
            return Err("A closed internal shape needs at least 3 points".into());
        }
        if !(2..=MAX_INTERNAL_LINE_POINTS).contains(&self.points.len())
            || self.tangents.len() != self.points.len()
            || self
                .points
                .iter()
                .chain(&self.tangents)
                .any(|p| !p.is_finite())
        {
            return Err(format!(
                "Internal line requires 2..{MAX_INTERNAL_LINE_POINTS} finite points and matching finite tangents"
            ));
        }
        let mut out = vec![self.points[0]];
        let n = self.points.len();
        let spans = if self.closed { n } else { n - 1 };
        for i in 0..spans {
            let j = (i + 1) % n;
            let samples = curves::flatten(
                [
                    self.points[i],
                    self.points[i] + self.tangents[i],
                    self.points[j] - self.tangents[j],
                    self.points[j],
                ],
                curves::FLATNESS_M,
            )?;
            out.extend_from_slice(&samples[1..]);
            if out.len() > MAX_LINE_SAMPLES {
                return Err("Internal line exceeds the sampling budget".into());
            }
        }
        Ok(out)
    }
}
pub fn area(points: &[DVec2]) -> f64 {
    (0..points.len())
        .map(|i| points[i].perp_dot(points[(i + 1) % points.len()]))
        .sum::<f64>()
        * 0.5
}
pub fn inside(p: DVec2, points: &[DVec2]) -> bool {
    let mut yes = false;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            yes = !yes;
        }
    }
    yes
}
fn cmp_point(a: DVec2, b: DVec2) -> std::cmp::Ordering {
    let norm = |x: f64| if x == 0.0 { 0.0 } else { x };
    norm(a.x)
        .total_cmp(&norm(b.x))
        .then_with(|| norm(a.y).total_cmp(&norm(b.y)))
}
fn orient_seg(a: DVec2, b: DVec2) -> (DVec2, DVec2) {
    if cmp_point(a, b).is_le() {
        (a, b)
    } else {
        (b, a)
    }
}
fn intersects(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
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
fn segments(points: &[DVec2], closed: bool) -> Vec<[DVec2; 2]> {
    let mut out: Vec<_> = points.windows(2).map(|p| [p[0], p[1]]).collect();
    if closed && !points.is_empty() {
        out.push([*points.last().unwrap(), points[0]]);
    }
    out
}
/// Exact historical double-back predicate used for holes and internal lines: rejects sharp
/// turn-backs (`(b - a) · (d - b) < 0`) when `|(b - a) × (d - b)| < 1e-12 m²`.
pub(crate) fn is_double_back(a: DVec2, b: DVec2, d: DVec2) -> bool {
    (b - a).perp_dot(d - b).abs() < 1e-12 && (b - a).dot(d - b) < 0.0
}

/// Format one or two offending semantic edge names in deterministic order.
fn format_edge_names(a: &str, b: Option<&str>) -> String {
    match b {
        Some(b) if b != a => {
            let (first, second) = if a <= b { (a, b) } else { (b, a) };
            format!("'{first}', '{second}'")
        }
        _ => format!("'{a}'"),
    }
}

/// Exact historical outer-contour simplicity check matching `PolygonPattern::validate_for_build`:
/// finite points, at least 3 vertices, every edge `>= 1 µm`, and no non-adjacent self-intersection
/// at `eps = 1e-12 m` (no adjacent double-back rejection on the outer contour).
pub(crate) fn simple_outline(points: &[DVec2]) -> Result<(), String> {
    simple_outline_named(points, &[])
}

pub(crate) fn simple_outline_named(points: &[DVec2], edge_names: &[String]) -> Result<(), String> {
    if points.len() < 3 || points.iter().any(|p| !p.is_finite()) {
        return Err("Polygon outline requires at least 3 finite points".into());
    }
    let n = points.len();
    let has_names = edge_names.len() == n;
    for i in 0..n {
        let (a, b) = (points[i], points[(i + 1) % n]);
        if a.distance(b) < 1e-6 {
            if has_names {
                return Err(format!("Zero-length polygon edge ('{}')", edge_names[i]));
            }
            return Err("Zero-length polygon edge".into());
        }
        for j in i + 1..n {
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            if intersects(a, b, points[j], points[(j + 1) % n]) {
                if has_names {
                    let names = format_edge_names(&edge_names[i], Some(&edge_names[j]));
                    return Err(format!("Self-intersecting polygon ({names})"));
                }
                return Err("Self-intersecting polygon".into());
            }
        }
    }
    Ok(())
}

pub(crate) fn simple(points: &[DVec2], closed: bool) -> Result<(), String> {
    simple_named_edges(points, closed, &[])
}

pub(crate) fn simple_named_edges(
    points: &[DVec2],
    closed: bool,
    edge_names: &[String],
) -> Result<(), String> {
    if points.iter().any(|p| !p.is_finite()) {
        return Err("Coordinate must be finite".into());
    }
    let seg = segments(points, closed);
    let has_names = edge_names.len() == seg.len();
    for (i, [a, b]) in seg.iter().copied().enumerate() {
        if a.distance(b) < 1e-6 {
            if has_names {
                return Err(format!(
                    "Segment is zero-length or shorter than 1 µm ('{}')",
                    edge_names[i]
                ));
            }
            return Err("Segment is zero-length or shorter than 1 µm".into());
        }
        if closed || i + 1 < seg.len() {
            let next = (i + 1) % seg.len();
            let d = seg[next][1];
            if is_double_back(a, b, d) {
                if has_names {
                    let names = format_edge_names(&edge_names[i], Some(&edge_names[next]));
                    return Err(format!(
                        "A line cannot double back over its own segment ({names})"
                    ));
                }
                return Err("A line cannot double back over its own segment".into());
            }
        }
        for (j, [c, d]) in seg.iter().copied().enumerate().skip(i + 1) {
            if j == i + 1 || (closed && i == 0 && j == seg.len() - 1) {
                continue;
            }
            if intersects(a, b, c, d) {
                if has_names {
                    let names = format_edge_names(&edge_names[i], Some(&edge_names[j]));
                    return Err(format!("Outline or line intersects itself ({names})"));
                }
                return Err("Outline or line intersects itself".into());
            }
        }
    }
    Ok(())
}
fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}
fn aabb_of(points: &[DVec2]) -> (DVec2, DVec2) {
    let mut lo = DVec2::splat(f64::INFINITY);
    let mut hi = DVec2::splat(f64::NEG_INFINITY);
    for &p in points {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (lo, hi)
}

fn aabb_overlaps(a_lo: DVec2, a_hi: DVec2, b_lo: DVec2, b_hi: DVec2, eps: f64) -> bool {
    !(a_lo.x > b_hi.x + eps
        || b_lo.x > a_hi.x + eps
        || a_lo.y > b_hi.y + eps
        || b_lo.y > a_hi.y + eps)
}

fn point_segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let d = b - a;
    let len_sq = d.length_squared();
    let t = if len_sq > 0.0 {
        ((p - a).dot(d) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + d * t)
}

fn disjoint_segment_distance(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> f64 {
    point_segment_distance(a, c, d)
        .min(point_segment_distance(b, c, d))
        .min(point_segment_distance(c, a, b))
        .min(point_segment_distance(d, a, b))
}

/// Result of validating a panel's material domain (outer contour, holes, internal lines).
#[derive(Clone, Debug)]
pub(crate) enum ValidatedDomain {
    /// Legacy disjoint (`eps = 1e-12 m`) with no `<= EPS_SNAP_M` near-miss involving a `Line`.
    LegacyDisjoint,
    /// Legacy disjoint (`eps = 1e-12 m`) with a `<= EPS_SNAP_M` `Line` near-miss. Validation
    /// accepts this identically to v0.2.8 / `71da698`; meshing tries the unmodified legacy
    /// triangulation first and builds the fallback arrangement only if legacy triangulation fails
    /// or yields a degenerate material triangle (`area <= 1e-14 m²`).
    LegacyDisjointWithFallback { outer_segment_names: Vec<String> },
    /// Legacy disjointness failed (touching/crossing/shared-edge lines); arrangement validated.
    Arranged(Box<PlanarArrangement>),
}

/// Shared crate-internal validation and arrangement entry point used by `domain::validate`,
/// `PolygonPattern::validate_for_build`, `grading::apply::check`, and `meshing::triangulate_domain`.
///
/// `reserved_outer_names` preserves duplicate-name rejection against semantic outer edge IDs
/// (`poly.edges`), while `outer_segment_names` (length `outer.len()`) supplies the semantic edge
/// name per flattened outer chord so arrangement errors never leak synthetic `"@part_i_j"` labels.
pub(crate) fn validate_and_arrange_raw(
    outer: &[DVec2],
    reserved_outer_names: &[String],
    outer_segment_names: &[String],
    holes: &[Hole],
    lines: &[InternalLine],
    settings: &MeshingSettings,
) -> Result<ValidatedDomain, String> {
    settings.validate()?;
    if holes.len() > MAX_HOLES_PER_PANEL || lines.len() > MAX_INTERNAL_LINES_PER_PANEL {
        return Err(format!(
            "At most {MAX_HOLES_PER_PANEL} holes and {MAX_INTERNAL_LINES_PER_PANEL} internal lines are supported per panel"
        ));
    }
    if outer.len() < 3 || outer.iter().any(|p| !p.is_finite()) {
        return Err("Polygon outline requires at least 3 finite points".into());
    }
    if outer_segment_names.len() != outer.len() {
        return Err("Outer segment names must match outer contour length".into());
    }
    let mut names: BTreeSet<&str> = BTreeSet::new();
    for name in reserved_outer_names {
        if !name_ok(name) || !names.insert(name.as_str()) {
            return Err("Invalid/duplicate polygon edge name".into());
        }
    }
    simple_outline_named(outer, outer_segment_names)?;
    if area(outer) <= 1e-8 {
        return Err("Polygon must have positive signed area in (u,v)".into());
    }
    let mut budget = outer.len();

    let mut hole_aabbs: Vec<(DVec2, DVec2)> = Vec::with_capacity(holes.len());
    for hole in holes {
        budget += hole.points.len();
        if budget > MAX_PANEL_SAMPLES {
            return Err("Outline and internal-line sampling budget exceeded".into());
        }
        if !(3..=4096).contains(&hole.points.len())
            || hole.edges.len() != hole.points.len()
            || area(&hole.points) >= -1e-8
        {
            return Err("Invalid hole: a clockwise outline and named edges are required".into());
        }
        for name in &hole.edges {
            if !name_ok(name) || !names.insert(name) {
                return Err("Duplicate or invalid boundary name".into());
            }
        }
        simple_named_edges(&hole.points, true, &hole.edges)?;
        if !inside(hole.points[0], outer) {
            return Err("Hole lies outside the panel".into());
        }
        hole_aabbs.push(aabb_of(&hole.points));
    }

    // Holes must stay strictly disjoint from the outer contour and from each other (O(S log S)).
    if !holes.is_empty() {
        let mut contour_segs: Vec<(DVec2, DVec2)> =
            Vec::with_capacity(outer.len() + holes.iter().map(|h| h.points.len()).sum::<usize>());
        let mut contour_tags: Vec<usize> = Vec::with_capacity(contour_segs.capacity());
        for i in 0..outer.len() {
            contour_segs.push((outer[i], outer[(i + 1) % outer.len()]));
            contour_tags.push(0);
        }
        for (h_idx, hole) in holes.iter().enumerate() {
            let m = hole.points.len();
            for i in 0..m {
                contour_segs.push((hole.points[i], hole.points[(i + 1) % m]));
                contour_tags.push(1 + h_idx);
            }
        }
        let grid = EdgeGrid::new(&contour_segs, 2.0 * EPS_SNAP_M);
        for (i, j) in grid.try_candidate_pairs(&contour_segs, 2e-12, MAX_CANDIDATE_SEGMENT_PAIRS)? {
            if contour_tags[i] == contour_tags[j] {
                continue;
            }
            let (a, b) = contour_segs[i];
            let (c, d) = contour_segs[j];
            if intersects(a, b, c, d) {
                return Err("Holes must not touch or cross another outline".into());
            }
        }
        for i in 0..holes.len() {
            for j in i + 1..holes.len() {
                if aabb_overlaps(
                    hole_aabbs[i].0,
                    hole_aabbs[i].1,
                    hole_aabbs[j].0,
                    hole_aabbs[j].1,
                    1e-12,
                ) && (inside(holes[j].points[0], &holes[i].points)
                    || inside(holes[i].points[0], &holes[j].points))
                {
                    return Err("Holes must not nest or overlap".into());
                }
            }
        }
    }

    if lines.is_empty() {
        if budget > MAX_PANEL_SAMPLES {
            return Err("Outline and internal-line sampling budget exceeded".into());
        }
        return Ok(ValidatedDomain::LegacyDisjoint);
    }

    let mut line_samples: Vec<Vec<DVec2>> = Vec::with_capacity(lines.len());
    for line in lines {
        if !name_ok(&line.id) || !names.insert(&line.id) {
            return Err("Duplicate or invalid internal-line name".into());
        }
        if line.group.as_deref().is_some_and(|g| !name_ok(g)) {
            return Err("Invalid internal-line group name".into());
        }
        let points = line.samples()?;
        budget += points.len();
        if budget > MAX_PANEL_SAMPLES {
            return Err("Outline and internal-line sampling budget exceeded".into());
        }
        let simple_res = if line.closed {
            // The loop repeats its first point; check it as a closed outline.
            simple(&points[..points.len() - 1], true)
        } else {
            simple(&points, false)
        };
        simple_res.map_err(|e| format!("{e} ('{}')", line.id))?;
        if outer.len() < 3 {
            return Err(format!(
                "The internal line must stay inside the fabric ('{}')",
                line.id
            ));
        }
        line_samples.push(points);
    }
    if budget > MAX_PANEL_SAMPLES {
        return Err("Outline and internal-line sampling budget exceeded".into());
    }

    // Check exact legacy disjointness predicate (all line samples strictly inside outer and
    // outside every hole, zero intersects at eps = 1e-12 m), pruned with sorted-bucket EdgeGrid.
    let mut legacy_disjoint = true;
    'samples: for points in &line_samples {
        for &p in points {
            if !inside(p, outer)
                || holes.iter().enumerate().any(|(h_idx, h)| {
                    let (hlo, hhi) = hole_aabbs[h_idx];
                    p.x >= hlo.x - 1e-12
                        && p.x <= hhi.x + 1e-12
                        && p.y >= hlo.y - 1e-12
                        && p.y <= hhi.y + 1e-12
                        && inside(p, &h.points)
                })
            {
                legacy_disjoint = false;
                break 'samples;
            }
        }
    }

    let mut has_line_near_miss = false;
    if legacy_disjoint {
        let line_tag_start = 1 + holes.len();
        let total_segs = outer.len()
            + holes.iter().map(|h| h.points.len()).sum::<usize>()
            + line_samples
                .iter()
                .map(|p| p.len().saturating_sub(1))
                .sum::<usize>();
        let mut all_segs: Vec<(DVec2, DVec2)> = Vec::with_capacity(total_segs);
        let mut all_tags: Vec<usize> = Vec::with_capacity(total_segs);
        for i in 0..outer.len() {
            all_segs.push((outer[i], outer[(i + 1) % outer.len()]));
            all_tags.push(0);
        }
        for (h_idx, hole) in holes.iter().enumerate() {
            let m = hole.points.len();
            for i in 0..m {
                all_segs.push((hole.points[i], hole.points[(i + 1) % m]));
                all_tags.push(1 + h_idx);
            }
        }
        // Canonically orient internal-line segments before the legacy intersection and near-miss
        // check so reversing an internal line cannot flip the `LegacyDisjoint` / `Arranged`
        // classification by 1 ULP in `intersects` or `point_segment_distance`. Outer-contour and
        // hole segments stay in authored winding order, preserving `71da698` bit-identity across
        // all 65 historical bit-identity records.
        for (l_idx, pts) in line_samples.iter().enumerate() {
            for w in pts.windows(2) {
                all_segs.push(orient_seg(w[0], w[1]));
                all_tags.push(line_tag_start + l_idx);
            }
        }
        let grid = EdgeGrid::new(&all_segs, 2.0 * EPS_SNAP_M);
        for (i, j) in
            grid.try_candidate_pairs(&all_segs, EPS_SNAP_M, MAX_CANDIDATE_SEGMENT_PAIRS)?
        {
            let ti = all_tags[i];
            let tj = all_tags[j];
            if ti == tj || (ti < line_tag_start && tj < line_tag_start) {
                continue;
            }
            let (a, b) = all_segs[i];
            let (c, d) = all_segs[j];
            if intersects(a, b, c, d) {
                legacy_disjoint = false;
                break;
            }
            if !has_line_near_miss && disjoint_segment_distance(a, b, c, d) <= EPS_SNAP_M {
                has_line_near_miss = true;
            }
        }
    }

    if legacy_disjoint && !has_line_near_miss {
        Ok(ValidatedDomain::LegacyDisjoint)
    } else if legacy_disjoint {
        Ok(ValidatedDomain::LegacyDisjointWithFallback {
            outer_segment_names: outer_segment_names.to_vec(),
        })
    } else {
        let arrangement =
            PlanarArrangement::build(outer, outer_segment_names, holes, lines, settings)?;
        Ok(ValidatedDomain::Arranged(Box::new(arrangement)))
    }
}

pub fn validate(poly: &PolygonPattern, outer: &[DVec2]) -> Result<(), String> {
    if outer.is_empty() {
        // Preserve historical empty-outer behavior checked by `domain_validate_does_not_panic_on_empty_outer`.
        poly.meshing_settings().validate()?;
        if poly.holes.len() > MAX_HOLES_PER_PANEL || poly.lines.len() > MAX_INTERNAL_LINES_PER_PANEL
        {
            return Err(format!(
                "At most {MAX_HOLES_PER_PANEL} holes and {MAX_INTERNAL_LINES_PER_PANEL} internal lines are supported per panel"
            ));
        }
        let mut names: BTreeSet<&str> = BTreeSet::new();
        for name in &poly.edges {
            if !name_ok(name) || !names.insert(name.as_str()) {
                return Err("Invalid/duplicate polygon edge name".into());
            }
        }
        let mut budget = 0usize;
        for hole in &poly.holes {
            budget += hole.points.len();
            if budget > MAX_PANEL_SAMPLES {
                return Err("Outline and internal-line sampling budget exceeded".into());
            }
            if !(3..=4096).contains(&hole.points.len())
                || hole.edges.len() != hole.points.len()
                || area(&hole.points) >= -1e-8
            {
                return Err(
                    "Invalid hole: a clockwise outline and named edges are required".into(),
                );
            }
            for name in &hole.edges {
                if !name_ok(name) || !names.insert(name) {
                    return Err("Duplicate or invalid boundary name".into());
                }
            }
            simple_named_edges(&hole.points, true, &hole.edges)?;
            if !inside(hole.points[0], outer) {
                return Err("Hole lies outside the panel".into());
            }
        }
        if let Some(line) = poly.lines.first() {
            if !name_ok(&line.id) || !names.insert(&line.id) {
                return Err("Duplicate or invalid internal-line name".into());
            }
            if line.group.as_deref().is_some_and(|g| !name_ok(g)) {
                return Err("Invalid internal-line group name".into());
            }
            let points = line.samples()?;
            budget += points.len();
            if budget > MAX_PANEL_SAMPLES {
                return Err("Outline and internal-line sampling budget exceeded".into());
            }
            let simple_res = if line.closed {
                simple(&points[..points.len() - 1], true)
            } else {
                simple(&points, false)
            };
            simple_res.map_err(|e| format!("{e} ('{}')", line.id))?;
            return Err(format!(
                "The internal line must stay inside the fabric ('{}')",
                line.id
            ));
        }
        return Ok(());
    }
    let outer_segment_names = {
        let mut names = Vec::with_capacity(outer.len());
        let mut matched = poly.points.len() == poly.edges.len() && !poly.points.is_empty();
        if matched {
            for i in 0..poly.points.len() {
                match poly.edge_points(i) {
                    Ok(pts) if pts.len() >= 2 => {
                        for _ in 0..pts.len() - 1 {
                            names.push(poly.edges[i].clone());
                        }
                    }
                    _ => {
                        matched = false;
                        break;
                    }
                }
            }
        }
        if matched && names.len() == outer.len() {
            names
        } else if poly.edges.len() == outer.len() {
            poly.edges.clone()
        } else {
            (0..outer.len()).map(|k| format!("@outer_{k}")).collect()
        }
    };
    validate_and_arrange_raw(
        outer,
        &poly.edges,
        &outer_segment_names,
        &poly.holes,
        &poly.lines,
        &poly.meshing_settings(),
    )
    .map(|_| ())
}
impl PolygonPattern {
    pub fn outer_points(&self) -> Result<Vec<DVec2>, String> {
        let mut out = vec![];
        for i in 0..self.points.len() {
            let p = self.edge_points(i)?;
            out.extend_from_slice(&p[..p.len() - 1]);
        }
        Ok(out)
    }
    /// All selectable sewing paths, including hole rims and internal lines.
    pub fn paths(&self) -> Result<Vec<(String, Vec<DVec2>)>, String> {
        let mut out = vec![];
        for (i, name) in self.edges.iter().enumerate() {
            out.push((name.clone(), self.edge_points(i)?));
        }
        for hole in &self.holes {
            for (i, name) in hole.edges.iter().enumerate() {
                out.push((
                    name.clone(),
                    vec![hole.points[i], hole.points[(i + 1) % hole.points.len()]],
                ));
            }
        }
        for line in &self.lines {
            out.push((line.id.clone(), line.samples()?));
        }
        Ok(out)
    }
    pub fn translate_material(&mut self, delta: DVec2) {
        for p in self
            .points
            .iter_mut()
            .chain(self.curves.values_mut().flatten())
        {
            *p += delta;
        }
        for hole in &mut self.holes {
            for p in &mut hole.points {
                *p += delta;
            }
        }
        for line in &mut self.lines {
            for p in &mut line.points {
                *p += delta;
            }
        }
    }
}
