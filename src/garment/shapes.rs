//! Small CPU drafting operations. Curves are flattened only for booleans.
use super::{
    domain::{Hole, area},
    meshing::MeshingSettings,
    polygon::PolygonPattern,
};
use glam::DVec2;
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::single::SingleFloatOverlay,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub enum Primitive {
    Rectangle,
    Ellipse,
    Sector,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorAxis {
    X,
    Y,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub enum BooleanOp {
    Union,
    Difference,
    Intersection,
}

pub fn primitive(
    kind: Primitive,
    size: DVec2,
    sweep_degrees: f64,
    meshing: MeshingSettings,
) -> Result<PolygonPattern, String> {
    if !size.is_finite() || size.min_element() < 0.005 || size.max_element() > 10. {
        return Err("Dimensions must be between 5 mm and 10 m".into());
    }
    let mut points = vec![];
    let mut controls = vec![];
    if kind == Primitive::Rectangle {
        points = vec![
            DVec2::ZERO,
            DVec2::new(size.x, 0.),
            size,
            DVec2::new(0., size.y),
        ];
    } else {
        let sweep = if kind == Primitive::Ellipse {
            360.
        } else {
            sweep_degrees
        };
        if !sweep.is_finite() || !(5. ..=355.).contains(&sweep) && kind == Primitive::Sector {
            return Err("Arc angle must be between 5° and 355°".into());
        }
        let count = (sweep / 90.).ceil() as usize;
        let step = sweep.to_radians() / count as f64;
        let center = size * 0.5;
        let pos = |a: f64| center + size * 0.5 * DVec2::new(a.cos(), a.sin());
        let tangent = |a: f64| size * 0.5 * DVec2::new(-a.sin(), a.cos());
        for i in 0..count {
            let a = i as f64 * step;
            let b = a + step;
            let k = 4. / 3. * (step / 4.).tan();
            points.push(pos(a));
            controls.push((i, [pos(a) + k * tangent(a), pos(b) - k * tangent(b)]));
        }
        if kind == Primitive::Sector {
            points.extend([pos(sweep.to_radians()), center]);
        }
    }
    let edges: Vec<_> = (0..points.len())
        .map(|i| format!("edge_{}", i + 1))
        .collect();
    let curves = controls
        .into_iter()
        .map(|(i, c)| (edges[i].clone(), c))
        .collect();
    Ok(PolygonPattern {
        points,
        edges,
        curves,
        subdivisions: 0,
        meshing: Some(meshing),
        holes: vec![],
        lines: vec![],
        target_lengths: Default::default(),
        seam_allowances: Default::default(),
        notches: Default::default(),
        corner_treatments: Default::default(),
    })
}

fn reverse_contour(points: &mut [DVec2], edges: &mut Vec<String>) {
    let n = points.len();
    points.reverse();
    *edges = (0..n).map(|i| edges[(2 * n - 2 - i) % n].clone()).collect();
}
/// Maximum distance from a flattened boundary polyline at which an internal-line authored point
/// counts as touching that boundary for arclength-based re-attachment (1 nm: captures zero-gap,
/// mirrored, and rounded touches while leaving near-misses and gapped v0.2.8 lines untouched).
pub(crate) const CURVE_TOUCH_TOL_M: f64 = 1e-9;

/// Boundary-identity + arclength-fraction record of an internal-line point touching an outer edge.
#[derive(Clone, Debug)]
pub(crate) struct EdgeTouchAttachment {
    pub line_id: String,
    pub point_idx: usize,
    pub edge: String,
    pub fraction: f64,
}

/// Flatten an outer boundary edge by name using `PolygonPattern::edge_points`.
pub(crate) fn edge_polyline_by_name(
    poly: &PolygonPattern,
    edge: &str,
) -> Result<Vec<DVec2>, String> {
    let idx = poly
        .edges
        .iter()
        .position(|e| e == edge)
        .ok_or_else(|| format!("Boundary '{edge}' not found"))?;
    poly.edge_points(idx)
}

/// Project `q` onto polyline `pts`, returning `(min_distance_m, arclength_m, total_length_m)`.
pub(crate) fn project_onto_polyline(pts: &[DVec2], q: DVec2) -> (f64, f64, f64) {
    let mut total = 0.0_f64;
    let mut best_dist = f64::INFINITY;
    let mut best_along = 0.0_f64;
    for pair in pts.windows(2) {
        let a = pair[0];
        let d = pair[1] - a;
        let seg_len = d.length();
        if seg_len > 0.0 {
            let t = ((q - a).dot(d) / (seg_len * seg_len)).clamp(0.0, 1.0);
            let proj = a + d * t;
            let dist = q.distance(proj);
            if dist < best_dist {
                best_dist = dist;
                best_along = total + t * seg_len;
            }
            total += seg_len;
        }
    }
    if best_dist.is_infinite()
        && let Some(&p0) = pts.first()
    {
        best_dist = q.distance(p0);
    }
    (best_dist, best_along, total)
}

/// Record every internal-line authored point touching any outer edge selected by `edge_filter`.
/// When `include_corners` is `false`, points already sitting on either fixed endpoint of an edge
/// (`<= 1e-12 m`) are omitted so unmoved corners stay bit-identical.
pub(crate) fn capture_edge_attachments(
    poly: &PolygonPattern,
    edge_filter: impl Fn(&str) -> bool,
    include_corners: bool,
) -> Result<Vec<EdgeTouchAttachment>, String> {
    if poly.lines.is_empty() {
        return Ok(Vec::new());
    }
    let mut best_per_point: BTreeMap<(String, usize), (f64, EdgeTouchAttachment)> = BTreeMap::new();
    for (i, edge) in poly.edges.iter().enumerate() {
        if !edge_filter(edge) {
            continue;
        }
        let pts = poly.edge_points(i)?;
        if pts.len() < 2 {
            continue;
        }
        let a = pts[0];
        let b = pts[pts.len() - 1];
        for line in &poly.lines {
            for (pi, &q) in line.points.iter().enumerate() {
                if !include_corners && (q.distance(a) <= 1e-12 || q.distance(b) <= 1e-12) {
                    continue;
                }
                let (dist, along, total) = project_onto_polyline(&pts, q);
                if dist <= CURVE_TOUCH_TOL_M && total > 0.0 {
                    let fraction = if q.distance(a) <= 1e-12 {
                        0.0
                    } else if q.distance(b) <= 1e-12 {
                        1.0
                    } else {
                        (along / total).clamp(0.0, 1.0)
                    };
                    let key = (line.id.clone(), pi);
                    let replace = best_per_point
                        .get(&key)
                        .is_none_or(|(prev_d, _)| dist < *prev_d);
                    if replace {
                        best_per_point.insert(
                            key,
                            (
                                dist,
                                EdgeTouchAttachment {
                                    line_id: line.id.clone(),
                                    point_idx: pi,
                                    edge: edge.clone(),
                                    fraction,
                                },
                            ),
                        );
                    }
                }
            }
        }
    }
    Ok(best_per_point.into_values().map(|(_, att)| att).collect())
}

/// Evaluate a point on CCW outer polyline `pts` at arclength `fraction` in `[0, 1]`, nudging by
/// at most 1 ULP outward if floating-point `lerp` rounds strictly inside `(a, b)` so `domain::intersects`
/// consistently recognizes the zero-gap boundary junction (`cross(a, b, pt) <= 0.0`, `dist <= 1 ULP`).
pub(crate) fn outer_arclength_point(pts: &[DVec2], fraction: f64) -> DVec2 {
    if pts.is_empty() {
        return DVec2::ZERO;
    }
    if fraction <= 0.0 {
        return pts[0];
    }
    if fraction >= 1.0 {
        return pts[pts.len() - 1];
    }
    let length: f64 = pts.windows(2).map(|p| p[0].distance(p[1])).sum();
    let mut remaining = length * fraction;
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let d = a.distance(b);
        if remaining <= d {
            let p = a.lerp(b, remaining / d.max(1e-30));
            let ab = b - a;
            if ab.perp_dot(p - a) <= 0.0 {
                return p;
            }
            // Pick the closest immediate 1-ULP neighbor on or outside `(a, b)` (never moving
            // more than 1 ULP in x or y from `p`).
            let xs = [p.x.next_down(), p.x, p.x.next_up()];
            let ys = [p.y.next_down(), p.y, p.y.next_up()];
            let mut best: Option<(f64, DVec2)> = None;
            for &cx in &xs {
                for &cy in &ys {
                    let cand = DVec2::new(cx, cy);
                    let cross = ab.perp_dot(cand - a);
                    if cross <= 0.0 {
                        let dist = cand.distance_squared(p);
                        if best.is_none_or(|(bd, _)| dist < bd) {
                            best = Some((dist, cand));
                        }
                    }
                }
            }
            return best.map_or(p, |(_, c)| c);
        }
        remaining -= d;
    }
    pts[pts.len() - 1]
}

/// True iff `q` already lies within `1e-12 m` of CCW polyline `pts` and on or outside its
/// closest segment (`(b - a).perp_dot(q - a) <= 0.0`), so `domain::intersects` recognizes the
/// zero-gap boundary junction without modifying `q`'s bits.
pub(crate) fn point_on_polyline_outward(pts: &[DVec2], q: DVec2) -> bool {
    let mut best: Option<(f64, DVec2, DVec2)> = None;
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let ab = b - a;
        let len2 = ab.length_squared();
        let t = if len2 > 0.0 {
            ((q - a).dot(ab) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = q.distance(a + ab * t);
        if best.is_none_or(|(bd, _, _)| d < bd) {
            best = Some((d, a, b));
        }
    }
    best.is_some_and(|(d, a, b)| d <= 1e-12 && (b - a).perp_dot(q - a) <= 0.0)
}

/// Internal-line point touching the outer contour captured before an edit that may merge/delete
/// outer edges or change internal-line anchor counts (`CleanUpPoints`, `OptimizeCurvePoints`,
/// `Dimensions`).
#[derive(Clone, Debug)]
pub(crate) struct OutlineTouch {
    pub line_id: String,
    pub point_idx: usize,
    pub old_pos: DVec2,
    pub was_start: bool,
    pub was_end: bool,
    pub closed: bool,
}

/// Capture internal-line authored points touching any outer edge selected by `edge_filter`,
/// recording endpoint roles so post-edit anchor indices can be mapped after line simplification.
pub(crate) fn capture_outline_touches(
    poly: &PolygonPattern,
    edge_filter: impl Fn(&str) -> bool,
    include_corners: bool,
) -> Result<Vec<OutlineTouch>, String> {
    let atts = capture_edge_attachments(poly, edge_filter, include_corners)?;
    let mut out = Vec::with_capacity(atts.len());
    for att in atts {
        if let Some(line) = poly.lines.iter().find(|l| l.id == att.line_id)
            && let Some(&old_pos) = line.points.get(att.point_idx)
        {
            out.push(OutlineTouch {
                line_id: att.line_id,
                point_idx: att.point_idx,
                old_pos,
                was_start: att.point_idx == 0,
                was_end: !line.closed && att.point_idx + 1 == line.points.len(),
                closed: line.closed,
            });
        }
    }
    Ok(out)
}

/// Re-attach captured [`OutlineTouch`] points onto the post-edit outer contour, mapping anchor
/// indices if line simplification changed `line.points.len()`. Points already cleanly on the
/// post-edit outline (`<= 1e-12 m` and `cross <= 0.0`) keep their exact bits.
pub(crate) fn reattach_outline_touches(
    poly: &mut PolygonPattern,
    touches: &[OutlineTouch],
    shift: DVec2,
    max_snap_dist: Option<f64>,
) -> Result<Vec<String>, String> {
    if touches.is_empty() {
        return Ok(Vec::new());
    }
    let mut edge_polylines: Vec<Vec<DVec2>> = Vec::with_capacity(poly.edges.len());
    for i in 0..poly.edges.len() {
        edge_polylines.push(poly.edge_points(i)?);
    }
    let mut touched_lines: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for touch in touches {
        let Some(line) = poly.lines.iter_mut().find(|l| l.id == touch.line_id) else {
            continue;
        };
        if line.points.is_empty() {
            continue;
        }
        let expected = touch.old_pos + shift;
        let idx = if touch.point_idx < line.points.len()
            && line.points[touch.point_idx].distance(expected) <= 1e-9
        {
            Some(touch.point_idx)
        } else if !touch.closed && touch.was_start {
            Some(0)
        } else if !touch.closed && touch.was_end {
            Some(line.points.len() - 1)
        } else {
            line.points
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.distance(expected).total_cmp(&b.distance(expected)))
                .and_then(|(i, p)| (p.distance(expected) <= 2e-3).then_some(i))
        };
        let Some(pi) = idx else {
            continue;
        };
        let cur_pt = line.points[pi];
        let mut best: Option<(usize, f64, f64, f64)> = None;
        for (ei, pts) in edge_polylines.iter().enumerate() {
            let (dist, along, total) = project_onto_polyline(pts, cur_pt);
            if total > 0.0 && best.is_none_or(|(_, bd, _, _)| dist < bd) {
                best = Some((ei, dist, along, total));
            }
        }
        let Some((ei, dist, along, total)) = best else {
            continue;
        };
        let pts = &edge_polylines[ei];
        if point_on_polyline_outward(pts, cur_pt) {
            continue;
        }
        if max_snap_dist.is_some_and(|limit| dist > limit) {
            return Err(format!(
                "Boundary edit breaks internal line '{}': detached from the outline",
                touch.line_id
            ));
        }
        let frac = if cur_pt.distance(pts[0]) <= 1e-12 {
            0.0
        } else if cur_pt.distance(pts[pts.len() - 1]) <= 1e-12 {
            1.0
        } else {
            (along / total).clamp(0.0, 1.0)
        };
        let new_pt = outer_arclength_point(pts, frac);
        if new_pt != cur_pt {
            line.points[pi] = new_pt;
            touched_lines.insert(touch.line_id.clone());
        }
    }
    for line_id in &touched_lines {
        if let Some(line) = poly.lines.iter().find(|l| &l.id == line_id)
            && let Err(e) = line.samples()
        {
            return Err(format!(
                "Boundary edit breaks internal line '{line_id}': {e}"
            ));
        }
    }
    Ok(touched_lines.into_iter().collect())
}

/// Re-attach recorded internal-line points onto mapped post-edit outer edges by arclength
/// fraction. Returns the sorted list of internal-line IDs whose points were updated.
pub(crate) fn reattach_edge_attachments(
    poly: &mut PolygonPattern,
    attachments: &[EdgeTouchAttachment],
    map_edge: impl Fn(&str, f64) -> Option<(String, f64)>,
    skip_point: impl Fn(&str, usize) -> bool,
) -> Result<Vec<String>, String> {
    if attachments.is_empty() {
        return Ok(Vec::new());
    }
    let mut cache: BTreeMap<String, Vec<DVec2>> = BTreeMap::new();
    let mut touched_lines: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for att in attachments {
        if skip_point(&att.line_id, att.point_idx) {
            continue;
        }
        let Some((target_edge, target_frac)) = map_edge(&att.edge, att.fraction) else {
            continue;
        };
        let pts = if let Some(cached) = cache.get(&target_edge) {
            cached
        } else {
            let flat = edge_polyline_by_name(poly, &target_edge)?;
            cache.entry(target_edge.clone()).or_insert(flat)
        };
        let new_pt = outer_arclength_point(pts, target_frac);
        if let Some(line) = poly.lines.iter_mut().find(|l| l.id == att.line_id)
            && att.point_idx < line.points.len()
            && line.points[att.point_idx] != new_pt
        {
            line.points[att.point_idx] = new_pt;
            touched_lines.insert(att.line_id.clone());
        }
    }
    for line_id in &touched_lines {
        if let Some(line) = poly.lines.iter().find(|l| &l.id == line_id)
            && let Err(e) = line.samples()
        {
            return Err(format!(
                "Boundary edit breaks internal line '{line_id}': {e}"
            ));
        }
    }
    Ok(touched_lines.into_iter().collect())
}

/// Re-attach recorded internal-line points onto their post-edit outer edges by projecting each
/// already-transformed point onto the same named edge's re-flattened polyline and snapping it to
/// the resulting material arclength (preserving exact affine-scaled position under anisotropic
/// scaling where arclength fraction changes).
pub(crate) fn reattach_edge_attachments_projected(
    poly: &mut PolygonPattern,
    attachments: &[EdgeTouchAttachment],
) -> Result<Vec<String>, String> {
    if attachments.is_empty() {
        return Ok(Vec::new());
    }
    let mut cache: BTreeMap<String, Vec<DVec2>> = BTreeMap::new();
    let mut touched_lines: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for att in attachments {
        let pts = if let Some(cached) = cache.get(&att.edge) {
            cached
        } else {
            let flat = edge_polyline_by_name(poly, &att.edge)?;
            cache.entry(att.edge.clone()).or_insert(flat)
        };
        if let Some(line) = poly.lines.iter_mut().find(|l| l.id == att.line_id)
            && att.point_idx < line.points.len()
        {
            let cur_pt = line.points[att.point_idx];
            if point_on_polyline_outward(pts, cur_pt) {
                continue;
            }
            let (_, along, total) = project_onto_polyline(pts, cur_pt);
            let frac = if total > 0.0 {
                (along / total).clamp(0.0, 1.0)
            } else {
                att.fraction
            };
            let new_pt = outer_arclength_point(pts, frac);
            if new_pt != cur_pt {
                line.points[att.point_idx] = new_pt;
                touched_lines.insert(att.line_id.clone());
            }
        }
    }
    for line_id in &touched_lines {
        if let Some(line) = poly.lines.iter().find(|l| &l.id == line_id)
            && let Err(e) = line.samples()
        {
            return Err(format!(
                "Boundary edit breaks internal line '{line_id}': {e}"
            ));
        }
    }
    Ok(touched_lines.into_iter().collect())
}

/// Reflect material geometry, restoring contour winding without renaming edges.
/// Internal path parameter directions remain unchanged; contour directions reverse.
pub fn mirror(poly: &mut PolygonPattern, axis: MirrorAxis, size: DVec2) {
    let edge_attachments = if !poly.lines.is_empty() {
        capture_edge_attachments(poly, |_| true, false).unwrap_or_default()
    } else {
        Vec::new()
    };
    let reflect = |p: &mut DVec2| match axis {
        MirrorAxis::X => p.x = size.x - p.x,
        MirrorAxis::Y => p.y = size.y - p.y,
    };
    for p in &mut poly.points {
        reflect(p);
    }
    for c in poly.curves.values_mut() {
        for p in c.iter_mut() {
            reflect(p);
        }
        c.swap(0, 1);
    }
    let old_edges = poly.edges.clone();
    reverse_contour(&mut poly.points, &mut poly.edges);
    if !poly.corner_treatments.is_empty() {
        let n = old_edges.len();
        let mut remapped = BTreeMap::new();
        for (k, edge) in old_edges.iter().enumerate() {
            if let Some(&treatment) = poly.corner_treatments.get(edge) {
                remapped.insert(old_edges[(k + n - 1) % n].clone(), treatment.reversed());
            }
        }
        for h in &poly.holes {
            let m = h.edges.len();
            for (k, edge) in h.edges.iter().enumerate() {
                if let Some(&treatment) = poly.corner_treatments.get(edge) {
                    remapped.insert(h.edges[(k + m - 1) % m].clone(), treatment.reversed());
                }
            }
        }
        poly.corner_treatments = remapped;
    }
    for h in &mut poly.holes {
        for p in &mut h.points {
            reflect(p);
        }
        reverse_contour(&mut h.points, &mut h.edges);
    }
    for line in &mut poly.lines {
        for p in &mut line.points {
            reflect(p);
        }
        for t in &mut line.tangents {
            match axis {
                MirrorAxis::X => t.x = -t.x,
                MirrorAxis::Y => t.y = -t.y,
            }
        }
    }
    // Re-attach internal-line points that touched an outer edge before mirroring whenever
    // re-flattening a reflected Bézier or `size - p` 1-ULP rounding on a slanted edge moved the
    // point off or strictly inside the reflected outer polyline.
    if !edge_attachments.is_empty() {
        let mut cache: BTreeMap<String, Vec<DVec2>> = BTreeMap::new();
        for att in &edge_attachments {
            let pts = if let Some(cached) = cache.get(&att.edge) {
                cached
            } else if let Ok(flat) = edge_polyline_by_name(poly, &att.edge) {
                cache.entry(att.edge.clone()).or_insert(flat)
            } else {
                continue;
            };
            if let Some(line) = poly.lines.iter_mut().find(|l| l.id == att.line_id)
                && att.point_idx < line.points.len()
                && !point_on_polyline_outward(pts, line.points[att.point_idx])
            {
                line.points[att.point_idx] =
                    outer_arclength_point(pts, (1.0 - att.fraction).clamp(0.0, 1.0));
            }
        }
    }
    // Mirroring reverses every contour direction, outer edges and hole rims
    // alike, so a notch's arclength fraction is measured from the other end.
    for notches in poly.notches.values_mut() {
        for notch in notches {
            notch.at = 1.0 - notch.at;
        }
    }
    if let Some(settings) = &mut poly.meshing {
        settings.axis_degrees = match axis {
            MirrorAxis::X => 180. - settings.axis_degrees,
            MirrorAxis::Y => -settings.axis_degrees,
        };
    }
}

pub fn boolean(
    a: &PolygonPattern,
    b: &PolygonPattern,
    op: BooleanOp,
) -> Result<Vec<PolygonPattern>, String> {
    let contours = |p: &PolygonPattern| -> Result<Vec<Vec<[f64; 2]>>, String> {
        let mut out = vec![
            p.outer_points()?
                .into_iter()
                .map(|p| p.to_array())
                .collect(),
        ];
        out.extend(
            p.holes
                .iter()
                .map(|h| h.points.iter().map(|p| p.to_array()).collect()),
        );
        Ok(out)
    };
    let a_paths = contours(a)?;
    let b_paths = contours(b)?;
    if a_paths
        .iter()
        .chain(&b_paths)
        .flatten()
        .any(|p| p.iter().any(|v| !v.is_finite() || v.abs() > 1000.))
    {
        return Err("Boolean operation requires finite coordinates within ±1000 m".into());
    }
    let rule = match op {
        BooleanOp::Union => OverlayRule::Union,
        BooleanOp::Difference => OverlayRule::Difference,
        BooleanOp::Intersection => OverlayRule::Intersect,
    };
    let result = a_paths.overlay(&b_paths, rule, FillRule::EvenOdd);
    if result.is_empty() {
        return Err("Empty result: no changes applied".into());
    }
    if result.len() > 32 {
        return Err("Boolean operation supports at most 32 resulting pieces".into());
    }
    let mut out = vec![];
    for shape in result {
        let mut contours = shape
            .into_iter()
            .map(|p| p.into_iter().map(DVec2::from_array).collect::<Vec<_>>());
        let mut points = contours.next().ok_or("Invalid boolean result")?;
        if area(&points) < 0. {
            points.reverse();
        }
        let mut holes = vec![];
        for (i, mut points) in contours.enumerate() {
            if area(&points) > 0. {
                points.reverse();
            }
            holes.push(Hole {
                edges: (0..points.len())
                    .map(|j| format!("hole_{}_edge_{}", i + 1, j + 1))
                    .collect(),
                points,
            });
        }
        out.push(PolygonPattern {
            edges: (0..points.len())
                .map(|i| format!("edge_{}", i + 1))
                .collect(),
            points,
            curves: BTreeMap::new(),
            subdivisions: 0,
            meshing: Some(a.meshing_settings()),
            holes,
            lines: vec![],
            target_lengths: Default::default(),
            seam_allowances: Default::default(),
            notches: Default::default(),
            corner_treatments: Default::default(),
        });
    }
    Ok(out)
}
