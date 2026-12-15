//! Optional holes and material-space sewing paths; no persisted mesh indices.
use super::{curves, polygon::PolygonPattern};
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
pub(crate) fn simple(points: &[DVec2], closed: bool) -> Result<(), String> {
    if points.iter().any(|p| !p.is_finite()) {
        return Err("Coordinate must be finite".into());
    }
    let seg = segments(points, closed);
    for (i, [a, b]) in seg.iter().copied().enumerate() {
        if a.distance(b) < 1e-6 {
            return Err("Segment is zero-length or shorter than 1 µm".into());
        }
        if closed || i + 1 < seg.len() {
            let d = seg[(i + 1) % seg.len()][1];
            if (b - a).perp_dot(d - b).abs() < 1e-12 && (b - a).dot(d - b) < 0. {
                return Err("A line cannot double back over its own segment".into());
            }
        }
        for (j, [c, d]) in seg.iter().copied().enumerate().skip(i + 1) {
            if j == i + 1 || (closed && i == 0 && j == seg.len() - 1) {
                continue;
            }
            if intersects(a, b, c, d) {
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
struct PolylineBounds {
    lo: DVec2,
    hi: DVec2,
    segs: Vec<[DVec2; 2]>,
}

impl PolylineBounds {
    fn new(points: &[DVec2], closed: bool) -> Self {
        let mut lo = DVec2::splat(f64::INFINITY);
        let mut hi = DVec2::splat(f64::NEG_INFINITY);
        for &p in points {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        Self {
            lo,
            hi,
            segs: segments(points, closed),
        }
    }

    fn overlaps(&self, other_lo: DVec2, other_hi: DVec2) -> bool {
        let eps = 1e-12;
        !(self.lo.x > other_hi.x + eps
            || other_lo.x > self.hi.x + eps
            || self.lo.y > other_hi.y + eps
            || other_lo.y > self.hi.y + eps)
    }

    fn intersects_other(&self, other: &Self) -> bool {
        if !self.overlaps(other.lo, other.hi) {
            return false;
        }
        self.segs
            .iter()
            .any(|[a, b]| other.segs.iter().any(|[c, d]| intersects(*a, *b, *c, *d)))
    }
}

pub fn validate(poly: &PolygonPattern, outer: &[DVec2]) -> Result<(), String> {
    if poly.holes.len() > MAX_HOLES_PER_PANEL || poly.lines.len() > MAX_INTERNAL_LINES_PER_PANEL {
        return Err(format!(
            "At most {MAX_HOLES_PER_PANEL} holes and {MAX_INTERNAL_LINES_PER_PANEL} internal lines are supported per panel"
        ));
    }
    let mut names: BTreeSet<_> = poly.edges.iter().map(String::as_str).collect();
    let mut contours: Vec<(&[DVec2], PolylineBounds)> =
        vec![(outer, PolylineBounds::new(outer, true))];
    let mut budget = outer.len();
    for hole in &poly.holes {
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
        simple(&hole.points, true)?;
        if !inside(hole.points[0], outer) {
            return Err("Hole lies outside the panel".into());
        }
        let hole_bounds = PolylineBounds::new(&hole.points, true);
        for (_, previous) in &contours {
            if hole_bounds.intersects_other(previous) {
                return Err("Holes must not touch or cross another outline".into());
            }
        }
        for (previous, prev_bounds) in contours.iter().skip(1) {
            if hole_bounds.overlaps(prev_bounds.lo, prev_bounds.hi)
                && (inside(hole.points[0], previous) || inside(previous[0], &hole.points))
            {
                return Err("Holes must not nest or overlap".into());
            }
        }
        contours.push((&hole.points, hole_bounds));
    }
    let mut paths: Vec<PolylineBounds> = Vec::with_capacity(poly.lines.len());
    for line in &poly.lines {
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
        if line.closed {
            // The loop repeats its first point; check it as a closed outline.
            simple(&points[..points.len() - 1], true)?;
        } else {
            simple(&points, false)?;
        }
        let line_bounds = PolylineBounds::new(&points, false);
        if points.iter().any(|p| {
            !inside(*p, outer)
                || contours.iter().skip(1).any(|(h, hb)| {
                    p.x >= hb.lo.x - 1e-12
                        && p.x <= hb.hi.x + 1e-12
                        && p.y >= hb.lo.y - 1e-12
                        && p.y <= hb.hi.y + 1e-12
                        && inside(*p, h)
                })
        }) {
            return Err("The internal line must stay inside the fabric".into());
        }
        if contours
            .iter()
            .any(|(_, c)| line_bounds.intersects_other(c))
            || paths.iter().any(|p| line_bounds.intersects_other(p))
        {
            return Err(
                "An internal line must not touch or cross an outline or another line".into(),
            );
        }
        paths.push(line_bounds);
    }
    if budget > MAX_PANEL_SAMPLES {
        return Err("Outline and internal-line sampling budget exceeded".into());
    }
    Ok(())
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
