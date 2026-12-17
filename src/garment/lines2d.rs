//! Internal lines built from a piece's geometry: copies of a boundary or of the whole outline
//! set off by a distance, lines leaving a boundary at an angle, and the clean-up of points that
//! sit on top of each other or on a straight line. Material metres, v growing downward.
//!
//! Drafting helpers run all the way to the outline, hole rims, or target internal lines at zero
//! gap. Trim callers that want a clearance pullback from boundary ends pass [`OUTLINE_GAP_M`]
//! explicitly via [`offset_lines_with_inset`].
use super::{
    domain::{self, InternalLine},
    polygon::PolygonPattern,
    shapes2d::{self, SMOOTH_TURN_DEGREES},
};
use glam::DVec2;

/// Default boundary-end clearance pullback (0.5 mm) kept for trim callers (topstitch, zipper,
/// piping, fray) via [`offset_lines_with_inset`].
pub const OUTLINE_GAP_M: f64 = 0.0005;

/// A named path of a piece as a polyline: a contour boundary or an internal line. `inward`
/// is +1 when the piece's material lies on the left of the path's direction (`d.perp()`),
/// −1 when it lies on the right; for internal lines both sides are material and it is +1.
pub struct Path {
    pub points: Vec<DVec2>,
    pub inward: f64,
    pub boundary: bool,
}

/// The polyline of boundary or internal line `name`.
pub fn path(polygon: &PolygonPattern, name: &str) -> Result<Path, String> {
    if let Some(k) = polygon.edges.iter().position(|e| e == name) {
        let inward = if domain::area(&polygon.points) >= 0. {
            1.
        } else {
            -1.
        };
        return Ok(Path {
            points: polygon.edge_points(k)?,
            inward,
            boundary: true,
        });
    }
    let line = polygon
        .lines
        .iter()
        .find(|l| l.id == name)
        .ok_or("Boundary or internal line not found")?;
    if line.closed {
        return Err("Pick a boundary or an open internal line".into());
    }
    Ok(Path {
        points: line.samples()?,
        inward: 1.,
        boundary: false,
    })
}

/// Every material-boundary segment: the outer contour and the hole rims ONLY (no internal lines).
fn boundary_obstacles(polygon: &PolygonPattern) -> Result<Vec<[DVec2; 2]>, String> {
    let mut out = vec![];
    let mut chain = |points: &[DVec2]| {
        let n = points.len();
        for i in 0..n {
            out.push([points[i], points[(i + 1) % n]]);
        }
    };
    chain(&polygon.outer_points()?);
    for hole in &polygon.holes {
        chain(&hole.points);
    }
    Ok(out)
}

/// Every segment an extending line stops on: the outer contour, the hole rims, and existing
/// internal lines.
fn all_obstacles(polygon: &PolygonPattern) -> Result<Vec<[DVec2; 2]>, String> {
    let mut out = boundary_obstacles(polygon)?;
    for line in &polygon.lines {
        // Closed shapes repeat their first sample at the end, so both kinds are open chains.
        let points = line.samples()?;
        for w in points.windows(2) {
            out.push([w[0], w[1]]);
        }
    }
    Ok(out)
}

fn point_to_segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-24 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn dist_to_obstacles(p: DVec2, segs: &[[DVec2; 2]]) -> f64 {
    segs.iter()
        .map(|[a, b]| point_to_segment_distance(p, *a, *b))
        .fold(f64::INFINITY, f64::min)
}

/// Parameter `t` along `a → b` where it crosses `c → d`, if it does (non-parallel).
fn crossing(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Option<f64> {
    const PARAM_EPS: f64 = 1e-12;
    let r = b - a;
    let s = d - c;
    let scale = r.length() * s.length();
    let denominator = r.perp_dot(s);
    if scale < 1e-24 || denominator.abs() <= 1e-12 * scale {
        return None;
    }
    let t = (c - a).perp_dot(s) / denominator;
    let u = (c - a).perp_dot(r) / denominator;
    ((-PARAM_EPS..=1.0 + PARAM_EPS).contains(&t) && (-PARAM_EPS..=1.0 + PARAM_EPS).contains(&u))
        .then_some(t.clamp(0.0, 1.0))
}

/// Whether `p` is on material: inside the outline and outside every hole.
fn on_material(polygon: &PolygonPattern, p: DVec2) -> Result<bool, String> {
    Ok(domain::inside(p, &polygon.outer_points()?)
        && !polygon.holes.iter().any(|h| domain::inside(p, &h.points)))
}

fn cumulative(points: &[DVec2]) -> Vec<f64> {
    let mut out = vec![0.];
    for w in points.windows(2) {
        out.push(out.last().unwrap() + w[0].distance(w[1]));
    }
    out
}

/// The point at arclength `s` along a polyline and the direction of the segment it lies on.
pub fn point_at(points: &[DVec2], s: f64) -> (DVec2, DVec2) {
    let lengths = cumulative(points);
    let total = *lengths.last().unwrap();
    let s = s.clamp(0., total);
    let i = (0..points.len() - 1)
        .find(|&i| lengths[i + 1] >= s && lengths[i + 1] > lengths[i])
        .unwrap_or(points.len() - 2);
    let span = (lengths[i + 1] - lengths[i]).max(1e-15);
    let t = ((s - lengths[i]) / span).clamp(0., 1.);
    (
        points[i].lerp(points[i + 1], t),
        (points[i + 1] - points[i]).normalize_or_zero(),
    )
}

/// The part of `points` between arclengths `s0 < s1`.
fn sub_polyline(points: &[DVec2], s0: f64, s1: f64) -> Vec<DVec2> {
    let lengths = cumulative(points);
    let mut out = vec![point_at(points, s0).0];
    for (p, s) in points.iter().zip(&lengths) {
        if *s > s0 + 1e-12 && *s < s1 - 1e-12 {
            out.push(*p);
        }
    }
    out.push(point_at(points, s1).0);
    out.dedup_by(|a, b| a.distance(*b) < 1e-9);
    out
}

/// Keep the stretch of `points` that is on material around arclength `keep`, cut where it
/// meets the outer contour or a hole rim (crossing existing internal lines freely), pulling back
/// cut ends by `end_inset_m` (zero for drafting lines; [`OUTLINE_GAP_M`] for trim callers). With
/// `extend`, both ends are first prolonged along their end directions so the line runs up to the
/// outline or hole rim.
fn fit_to_material(
    polygon: &PolygonPattern,
    points: &[DVec2],
    keep: f64,
    extend: bool,
    end_inset_m: f64,
) -> Result<Vec<DVec2>, String> {
    if !end_inset_m.is_finite() || end_inset_m < 0.0 {
        return Err("End inset must be a finite non-negative length".into());
    }
    let mut line = points.to_vec();
    let mut keep = keep;
    if extend {
        let outline = polygon.outer_points()?;
        let (lo, hi) = outline.iter().fold(
            (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        let reach = (hi - lo).length() * 2. + 1.;
        let n = line.len();
        let head = (line[0] - line[1]).normalize_or_zero();
        let tail = (line[n - 1] - line[n - 2]).normalize_or_zero();
        line.insert(0, line[0] + head * reach);
        line.push(line[n] + tail * reach);
        keep += reach;
    }
    let lengths = cumulative(&line);
    let total = *lengths.last().unwrap();
    let boundary = boundary_obstacles(polygon)?;
    let mut raw: Vec<(f64, bool)> = vec![(0.0, false), (total, false)];
    for (i, w) in line.windows(2).enumerate() {
        let seg_len = lengths[i + 1] - lengths[i];
        for [c, d] in &boundary {
            if let Some(t) = crossing(w[0], w[1], *c, *d) {
                let s = (lengths[i] + t * seg_len).clamp(0.0, total);
                raw.push((s, true));
            }
        }
    }
    raw.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut stops: Vec<(f64, bool)> = Vec::with_capacity(raw.len());
    for (s, is_hit) in raw {
        if let Some(last) = stops.last_mut()
            && (s - last.0).abs() <= 1e-9
        {
            last.1 |= is_hit;
            if (s - total).abs() <= 1e-12 {
                last.0 = total;
            }
        } else {
            stops.push((s, is_hit));
        }
    }
    if stops.len() < 2 {
        return Err("The line would leave the fabric".into());
    }
    let interval_on_material = |k: usize| -> Result<bool, String> {
        let mid = (stops[k].0 + stops[k + 1].0) * 0.5;
        let p = point_at(&line, mid).0;
        Ok(dist_to_obstacles(p, &boundary) > 1e-9 && on_material(polygon, p)?)
    };
    let mut chosen: Option<usize> = None;
    if let Some(m) = stops.iter().position(|(s, _)| (*s - keep).abs() <= 1e-9) {
        let left = (m > 0).then(|| m - 1);
        let right = (m + 1 < stops.len()).then_some(m);
        for cand in [left, right].into_iter().flatten() {
            if interval_on_material(cand)? {
                chosen = Some(cand);
                break;
            }
        }
    } else if let Some(k) =
        (0..stops.len() - 1).find(|&k| keep >= stops[k].0 && keep <= stops[k + 1].0)
        && interval_on_material(k)?
    {
        chosen = Some(k);
    }
    let Some(k) = chosen else {
        return Err("The line would leave the fabric".into());
    };
    let mut before = stops[k].0;
    let mut after = stops[k + 1].0;
    if stops[k].1 {
        before += end_inset_m;
    }
    if stops[k + 1].1 {
        after -= end_inset_m;
    }
    if after - before < 0.002 {
        return Err("The line would be shorter than 2 mm".into());
    }
    Ok(sub_polyline(&line, before, after))
}

/// Forward ray-cast from `start` along unit `direction` against `boundary_obstacles(polygon)`.
/// Rejects rays that leave material or run collinearly along an outer/hole boundary symmetrically.
fn ray_to_boundary(
    polygon: &PolygonPattern,
    start: DVec2,
    direction: DVec2,
) -> Result<f64, String> {
    let outline = polygon.outer_points()?;
    let (lo, hi) = outline.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let reach = (hi - lo).length() * 2. + 1.;
    let far = start + direction * reach;
    let boundary = boundary_obstacles(polygon)?;
    let mut t_hit: Option<f64> = None;
    for [c, d] in &boundary {
        if let Some(t) = crossing(start, far, *c, *d) {
            let dist = t * reach;
            if dist > 1e-9 {
                t_hit = Some(t_hit.map_or(dist, |m| m.min(dist)));
            }
        }
    }
    let Some(t_hit) = t_hit else {
        return Err("The line would leave the fabric".into());
    };
    let probe = start + direction * (t_hit.min(1e-3) * 0.5);
    if dist_to_obstacles(probe, &boundary) <= 1e-9 || !on_material(polygon, probe)? {
        return Err("The line would leave the fabric".into());
    }
    Ok(t_hit)
}

/// Unit normal of each polyline vertex, mitred at corners, on the side `side` (+1 = left).
fn vertex_normals(points: &[DVec2], closed: bool, side: f64) -> Vec<DVec2> {
    let n = points.len();
    let left = |i: usize| {
        let j = (i + 1) % n;
        (points[j] - points[i]).normalize_or_zero().perp() * side
    };
    (0..n)
        .map(|i| {
            let (incoming, outgoing) = match (closed, i) {
                (false, 0) => (left(0), left(0)),
                (false, _) if i == n - 1 => (left(n - 2), left(n - 2)),
                _ => (left((i + n - 1) % n), left(i)),
            };
            let sum = incoming + outgoing;
            // Mitre: the offset corner stays at the same distance from both segments.
            sum / (1. + incoming.dot(outgoing)).max(0.25)
        })
        .collect()
}

/// Copies of boundary or open internal line `name`, `distance_m`, 2·`distance_m`, … into the
/// piece (`reverse`: the other side), each cut at zero gap where it meets the outer contour or a
/// hole rim and, with `extend`, prolonged up to it (crossing existing internal lines freely).
pub fn offset_lines(
    polygon: &PolygonPattern,
    name: &str,
    count: u32,
    distance_m: f64,
    reverse: bool,
    extend: bool,
) -> Result<Vec<Vec<DVec2>>, String> {
    offset_lines_with_inset(polygon, name, count, distance_m, reverse, extend, 0.0)
}

/// Like [`offset_lines`], pulling back ends cut by the outer contour or a hole rim by
/// `end_inset_m` (used by trim callers to keep [`OUTLINE_GAP_M`] clearance from boundary ends).
pub fn offset_lines_with_inset(
    polygon: &PolygonPattern,
    name: &str,
    count: u32,
    distance_m: f64,
    reverse: bool,
    extend: bool,
    end_inset_m: f64,
) -> Result<Vec<Vec<DVec2>>, String> {
    if !(1..=50).contains(&count) || !distance_m.is_finite() || distance_m < 0.001 {
        return Err("Use 1 to 50 copies at least 1 mm apart".into());
    }
    let path = path(polygon, name)?;
    let side = if reverse { -path.inward } else { path.inward };
    let normals = vertex_normals(&path.points, false, side);
    (1..=count)
        .map(|k| {
            let d = distance_m * k as f64;
            let moved: Vec<DVec2> = path
                .points
                .iter()
                .zip(&normals)
                .map(|(p, n)| *p + *n * d)
                .collect();
            let middle = cumulative(&moved).last().copied().unwrap_or(0.0) * 0.5;
            fit_to_material(polygon, &moved, middle, extend, end_inset_m)
        })
        .collect()
}

/// Closed rings `distance_m`, 2·`distance_m`, … inside the whole outline.
pub fn offset_outline(
    polygon: &PolygonPattern,
    count: u32,
    distance_m: f64,
) -> Result<Vec<Vec<DVec2>>, String> {
    if !(1..=50).contains(&count) || !distance_m.is_finite() || distance_m < 0.001 {
        return Err("Use 1 to 50 copies at least 1 mm apart".into());
    }
    let ring = polygon.outer_points()?;
    let side = if domain::area(&ring) >= 0. { 1. } else { -1. };
    let normals = vertex_normals(&ring, true, side);
    (1..=count)
        .map(|k| {
            let d = distance_m * k as f64;
            let inset: Vec<DVec2> = ring
                .iter()
                .zip(&normals)
                .map(|(p, n)| *p + *n * d)
                .collect();
            if domain::area(&inset) * domain::area(&ring) <= 0. || domain::area(&inset).abs() < 1e-6
            {
                return Err("The piece is too small for that distance".into());
            }
            Ok(inset)
        })
        .collect()
}

/// A straight line leaving boundary or open internal line `name` at arclength `at_m` from its
/// start, turned `angle_degrees` from the path direction towards the material (90° is
/// perpendicular). It is `length_m` long, or runs up to the outline when `length_m` is `None`.
pub fn perpendicular_line(
    polygon: &PolygonPattern,
    name: &str,
    at_m: f64,
    angle_degrees: f64,
    length_m: Option<f64>,
    reverse: bool,
) -> Result<[DVec2; 2], String> {
    if !(1.0..=179.0).contains(&angle_degrees) {
        return Err("The angle must be between 1° and 179°".into());
    }
    if length_m.is_some_and(|l| !l.is_finite() || l < 0.002) {
        return Err("The line must be at least 2 mm long".into());
    }
    let path = path(polygon, name)?;
    let total = *cumulative(&path.points).last().unwrap();
    if !at_m.is_finite() || !(0.0..=total).contains(&at_m) {
        return Err("The position must lie on the segment".into());
    }
    let (p, t) = point_at(&path.points, at_m);
    let side = if reverse { -path.inward } else { path.inward };
    let a = angle_degrees.to_radians();
    let direction = t * a.cos() + t.perp() * side * a.sin();
    let start = p;
    let room = ray_to_boundary(polygon, start, direction)?;
    let length = match length_m {
        None => {
            if room < 0.002 {
                return Err("The line would be shorter than 2 mm".into());
            }
            room
        }
        Some(l) if l <= room + 1e-9 => l.min(room),
        Some(_) => return Err("The line would leave the fabric; shorten it or extend it".into()),
    };
    Ok([start, start + direction * length])
}

/// An open internal line through a polyline: at most 64 anchors, smooth where the polyline
/// bends gently, sharp at corners.
pub fn line_from_polyline(id: String, points: &[DVec2]) -> Result<InternalLine, String> {
    let points = thin_open(points, 64);
    if points.len() < 2 {
        return Err("The line is too short".into());
    }
    let n = points.len();
    let tangents = (0..n)
        .map(|i| {
            if i == 0 || i == n - 1 {
                return DVec2::ZERO;
            }
            let (a, p, b) = (points[i - 1], points[i], points[i + 1]);
            if (p - a).angle_to(b - p).abs().to_degrees() < SMOOTH_TURN_DEGREES {
                (b - a) / 6.
            } else {
                DVec2::ZERO
            }
        })
        .collect();
    Ok(InternalLine {
        id,
        points,
        tangents,
        closed: false,
        group: None,
    })
}

/// Like [`line_from_polyline`], ensuring cubic smoothing never bows any span outside `polygon`'s
/// material (falling back to straight chords on any span whose smoothed curve would leave the
/// fabric or cross a hole rim).
pub fn line_from_polyline_inside(
    polygon: &PolygonPattern,
    id: String,
    points: &[DVec2],
) -> Result<InternalLine, String> {
    let mut line = line_from_polyline(id, points)?;
    let boundary = boundary_obstacles(polygon)?;
    let spans = line.points.len().saturating_sub(1);
    loop {
        let mut changed = false;
        for i in 0..spans {
            if line.tangents[i] == DVec2::ZERO && line.tangents[i + 1] == DVec2::ZERO {
                continue;
            }
            let p0 = line.points[i];
            let p3 = line.points[i + 1];
            let c1 = p0 + line.tangents[i];
            let c2 = p3 - line.tangents[i + 1];
            let samples = super::curves::flatten([p0, c1, c2, p3], super::curves::FLATNESS_M)?;
            let mut leaves_material = false;
            for q in &samples[1..samples.len().saturating_sub(1)] {
                if dist_to_obstacles(*q, &boundary) <= 1e-9 || !on_material(polygon, *q)? {
                    leaves_material = true;
                    break;
                }
            }
            if !leaves_material {
                for (si, w) in samples.windows(2).enumerate() {
                    let mid = (w[0] + w[1]) * 0.5;
                    if dist_to_obstacles(mid, &boundary) <= 1e-9 || !on_material(polygon, mid)? {
                        leaves_material = true;
                        break;
                    }
                    let allow_start = i == 0 && si == 0;
                    let allow_end = i + 1 == spans && si + 2 == samples.len();
                    for [c, d] in &boundary {
                        if let Some(t) = crossing(w[0], w[1], *c, *d) {
                            let at_allowed_start = allow_start && t <= 1e-9;
                            let at_allowed_end = allow_end && t >= 1.0 - 1e-9;
                            if !at_allowed_start && !at_allowed_end {
                                leaves_material = true;
                                break;
                            }
                        }
                    }
                    if leaves_material {
                        break;
                    }
                }
            }
            if leaves_material {
                // First try clamping this span's handles to 1/3 of the shorter adjacent chord
                // (for strongly uneven spacing such as an extended offset end); if that already
                // matches or still bows outside the fabric, fall back to a straight chord.
                let clamp_at = |idx: usize, tangents: &mut [DVec2]| -> bool {
                    if idx == 0 || idx + 1 >= line.points.len() {
                        return false;
                    }
                    let max_len = (line.points[idx] - line.points[idx - 1])
                        .length()
                        .min((line.points[idx + 1] - line.points[idx]).length())
                        / 3.0;
                    let len = tangents[idx].length();
                    if len > max_len + 1e-15 && len > 0.0 {
                        tangents[idx] *= max_len / len;
                        true
                    } else {
                        false
                    }
                };
                let c0 = clamp_at(i, &mut line.tangents);
                let c1 = clamp_at(i + 1, &mut line.tangents);
                if !c0 && !c1 {
                    line.tangents[i] = DVec2::ZERO;
                    line.tangents[i + 1] = DVec2::ZERO;
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    Ok(line)
}

/// A closed internal shape through a ring (see [`shapes2d`]).
pub fn shape_from_ring(id: String, ring: &[DVec2]) -> Result<InternalLine, String> {
    shapes2d::shape_from_ring(id, ring)
}

/// Visvalingam–Whyatt thinning of an open polyline to at most `max` points; the ends stay,
/// and points that change the line less than 1 µm² are always dropped.
fn thin_open(points: &[DVec2], max: usize) -> Vec<DVec2> {
    let mut out = points.to_vec();
    loop {
        let n = out.len();
        if n <= 2 {
            break;
        }
        let weight = |i: usize| ((out[i] - out[i - 1]).perp_dot(out[i + 1] - out[i - 1])).abs();
        let least = (1..n - 1)
            .min_by(|x, y| weight(*x).total_cmp(&weight(*y)))
            .unwrap();
        if n <= max.max(2) && weight(least) > 1e-12 {
            break;
        }
        out.remove(least);
    }
    out
}

/// Contour points to remove from an outline: each point that starts a boundary shorter than
/// `overlap_m` (the boundary goes with it and its neighbour runs on to the next point), and,
/// when `straight_degrees` is set, each point between two straight boundaries that turn
/// less than that. `keep` says which boundaries must keep their name and length (sewn ones).
/// Indices are returned in decreasing order, never leaving fewer than three points.
pub fn removable_points(
    polygon: &PolygonPattern,
    overlap_m: f64,
    straight_degrees: Option<f64>,
    keep: impl Fn(&str) -> bool,
) -> Vec<usize> {
    let mut points = polygon.points.clone();
    let mut edges = polygon.edges.clone();
    let mut removed = vec![];
    let mut index: Vec<usize> = (0..points.len()).collect();
    let mut k = 0;
    while k < points.len() && points.len() > 3 {
        let n = points.len();
        let next = (k + 1) % n;
        let previous = (k + n - 1) % n;
        let curved = |e: &String| polygon.curves.contains_key(e);
        let overlapping = points[k].distance(points[next]) < overlap_m && !keep(&edges[k]);
        let straight = straight_degrees.is_some_and(|limit| {
            !curved(&edges[k])
                && !curved(&edges[previous])
                && !keep(&edges[k])
                && !keep(&edges[previous])
                && (points[k] - points[previous])
                    .angle_to(points[next] - points[k])
                    .abs()
                    .to_degrees()
                    < limit
        });
        if overlapping || straight {
            removed.push(index[k]);
            points.remove(k);
            edges.remove(k);
            index.remove(k);
        } else {
            k += 1;
        }
    }
    removed.sort_unstable_by(|a, b| b.cmp(a));
    removed
}

/// Anchors of an internal line closer than `overlap_m` to the previous kept anchor, in
/// decreasing order; an open line keeps at least two anchors, a closed one three.
pub fn removable_line_points(line: &InternalLine, overlap_m: f64) -> Vec<usize> {
    let minimum = if line.closed { 3 } else { 2 };
    let mut kept = vec![0];
    let mut removed = vec![];
    for i in 1..line.points.len() {
        let last = line.points[*kept.last().unwrap()];
        let is_end = !line.closed && i == line.points.len() - 1;
        if line.points[i].distance(last) < overlap_m && line.points.len() - removed.len() > minimum
        {
            if is_end {
                // Keep the end anchor; drop the one before it instead.
                let previous = kept.pop().unwrap();
                if previous == 0 {
                    kept.push(previous);
                    kept.push(i);
                    continue;
                }
                removed.push(previous);
                kept.push(i);
            } else {
                removed.push(i);
            }
        } else {
            kept.push(i);
        }
    }
    if line.closed
        && line.points.len() - removed.len() > minimum
        && let Some(&last) = kept.last()
        && last != 0
        && line.points[last].distance(line.points[0]) < overlap_m
    {
        removed.push(last);
    }
    removed.sort_unstable_by(|a, b| b.cmp(a));
    removed.dedup();
    removed
}

/// Where internal line `name` reaches if one end is carried on straight, along its end
/// direction, up to the first thing it meets (the outline, a hole or another internal line) at
/// zero gap. `at_start` picks the first end.
pub fn extended_end(polygon: &PolygonPattern, name: &str, at_start: bool) -> Result<DVec2, String> {
    let line = polygon
        .lines
        .iter()
        .find(|l| l.id == name)
        .ok_or("Internal line not found")?;
    if line.closed {
        return Err("A closed shape has no ends to extend".into());
    }
    let samples = line.samples()?;
    let n = samples.len();
    let (end, before) = if at_start {
        (samples[0], samples[1])
    } else {
        (samples[n - 1], samples[n - 2])
    };
    let direction = (end - before).normalize_or_zero();
    if direction == DVec2::ZERO {
        return Err("The line's end has no direction".into());
    }
    let mut others = polygon.clone();
    others.lines.retain(|l| l.id != name);
    let outline = polygon.outer_points()?;
    let (lo, hi) = outline.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let reach = (hi - lo).length() * 2. + 1.;
    let far = end + direction * reach;
    let boundary = boundary_obstacles(polygon)?;
    let mut nearest: Option<f64> = None;
    for [c, d] in all_obstacles(&others)? {
        if let Some(t) = crossing(end, far, c, d)
            && t * reach > 1e-6
        {
            nearest = Some(nearest.map_or(t, |m: f64| m.min(t)));
        }
    }
    let Some(nearest) = nearest else {
        if dist_to_obstacles(end, &boundary) <= 1e-6 {
            return Err("This end already reaches the outline".into());
        }
        return Err("Nothing to extend the line to".into());
    };
    let distance = nearest * reach;
    let probe = end + direction * (distance.min(1e-3) * 0.5);
    if distance < 1e-5
        || dist_to_obstacles(probe, &boundary) <= 1e-9
        || !on_material(polygon, probe)?
    {
        return Err("This end already reaches the outline".into());
    }
    Ok(end + direction * distance)
}
