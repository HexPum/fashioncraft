//! Constrained Delaunay refinement in a constant material-space metric.
//! Contours are constraints; named edges are recovered after Steiner insertion.
use super::{
    domain::ValidatedDomain,
    planar_arrangement::{
        DirectedAtomicEdge, EdgeDirection, EdgeGrid, PlanarArrangement, winding_number,
    },
};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use spade::{
    AngleLimit, ConstrainedDelaunayTriangulation, Point2, PositionInTriangulation, Triangulation,
    handles::{FixedFaceHandle, FixedUndirectedEdgeHandle, FixedVertexHandle, InnerTag},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshingSettings {
    /// Nominal equilateral edge size. The enforced bound is on triangle area.
    pub target_edge_m: f64,
    /// Ratio of spacing along axis_degrees to spacing perpendicular to it.
    #[serde(default = "one")]
    pub anisotropy: f64,
    #[serde(default)]
    pub axis_degrees: f64,
    #[serde(default = "angle")]
    pub min_angle_degrees: f64,
    #[serde(default = "budget")]
    pub max_vertices: usize,
    /// Quad mesh: inside, an even grid of squares one target edge apart along `axis_degrees`
    /// (each square two triangles); free triangles only where the grid meets the outline,
    /// holes and internal lines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quads: bool,
    /// Zones meshed finer than the rest (3D Garment › Subdivide selected mesh).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refine: Vec<RefineZone>,
}

/// A zone of a piece meshed finer than the rest: after the piece is meshed, every triangle
/// whose centre lies in one of `triangles` (material coordinates, metres) is split along its
/// longest edge until no edge of it is longer than `edge_m`. Triangles elsewhere keep their
/// shape, except next to the zone, where splits spread just enough to keep the mesh whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefineZone {
    pub triangles: Vec<[DVec2; 3]>,
    pub edge_m: f64,
}

/// Most refined zones a piece may have.
pub const MAX_REFINE_ZONES: usize = 16;
/// Most triangles that may outline one zone.
pub const MAX_ZONE_TRIANGLES: usize = 50_000;
/// Shortest longest-edge a zone may ask for, metres.
pub const MIN_ZONE_EDGE_M: f64 = 0.002;

impl RefineZone {
    pub fn validate(&self) -> Result<(), String> {
        if self.triangles.is_empty()
            || self.triangles.len() > MAX_ZONE_TRIANGLES
            || self.triangles.iter().flatten().any(|p| !p.is_finite())
            || !self.edge_m.is_finite()
            || !(MIN_ZONE_EDGE_M..=0.5).contains(&self.edge_m)
        {
            return Err(format!(
                "A subdivided zone needs 1 to {MAX_ZONE_TRIANGLES} triangles and an edge of 2 to 500 mm"
            ));
        }
        Ok(())
    }
}
fn one() -> f64 {
    1.0
}
fn angle() -> f64 {
    25.0
}
fn budget() -> usize {
    20_000
}
impl Default for MeshingSettings {
    fn default() -> Self {
        Self {
            target_edge_m: 0.025,
            anisotropy: one(),
            axis_degrees: 0.0,
            min_angle_degrees: angle(),
            quads: false,
            max_vertices: budget(),
            refine: vec![],
        }
    }
}
impl MeshingSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !self.target_edge_m.is_finite()
            || !(0.003..=0.5).contains(&self.target_edge_m)
            || !self.anisotropy.is_finite()
            || !(1.0..=4.0).contains(&self.anisotropy)
            || !self.axis_degrees.is_finite()
            || !self.min_angle_degrees.is_finite()
            || !(15.0..=30.0).contains(&self.min_angle_degrees)
            || !(64..=100_000).contains(&self.max_vertices)
        {
            return Err("Invalid meshing settings: size 3..500 mm, anisotropy 1..4, angle 15..30 degrees, budget 64..100000".into());
        }
        if self.refine.len() > MAX_REFINE_ZONES {
            return Err(format!(
                "A piece may have {MAX_REFINE_ZONES} subdivided zones at most"
            ));
        }
        for zone in &self.refine {
            zone.validate()?;
        }
        Ok(())
    }
    pub fn to_metric(&self, p: DVec2) -> DVec2 {
        let (s, c) = self.axis_degrees.to_radians().sin_cos();
        DVec2::new(
            (c * p.x + s * p.y) / (self.target_edge_m * self.anisotropy),
            (-s * p.x + c * p.y) / self.target_edge_m,
        )
    }
    fn material_point(&self, q: DVec2) -> DVec2 {
        let (s, c) = self.axis_degrees.to_radians().sin_cos();
        let p = q * DVec2::new(self.target_edge_m * self.anisotropy, self.target_edge_m);
        DVec2::new(c * p.x - s * p.y, s * p.x + c * p.y)
    }
}
/// Least distance, in target edges, between a grid point and the outline or a constraint: a
/// closer grid point would leave a sliver against it.
const GRID_CLEARANCE: f64 = 0.45;

fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let d = b - a;
    let t = if d.length_squared() > 0. {
        ((p - a).dot(d) / d.length_squared()).clamp(0., 1.)
    } else {
        0.
    };
    p.distance(a + d * t)
}

/// Insert an even grid of points, one unit apart in the metric (one target edge along the
/// mesh axis), inside the material: inside the outline, outside the holes, and clear of every
/// outline and constraint segment.
fn seed_grid(
    cdt: &mut ConstrainedDelaunayTriangulation<Point2<f64>>,
    outline: &[DVec2],
    metric: &[DVec2],
    holes: &[super::domain::Hole],
    paths: &[(String, Vec<DVec2>)],
    settings: &MeshingSettings,
) -> Result<(), String> {
    let mut segments: Vec<[DVec2; 2]> = (0..metric.len())
        .map(|i| [metric[i], metric[(i + 1) % metric.len()]])
        .collect();
    for (_, path) in paths {
        for pair in path.windows(2) {
            segments.push([settings.to_metric(pair[0]), settings.to_metric(pair[1])]);
        }
    }
    let lo = metric
        .iter()
        .copied()
        .fold(DVec2::splat(f64::INFINITY), DVec2::min);
    let hi = metric
        .iter()
        .copied()
        .fold(DVec2::splat(f64::NEG_INFINITY), DVec2::max);
    for y in (lo.y.floor() as i64)..=(hi.y.ceil() as i64) {
        for x in (lo.x.floor() as i64)..=(hi.x.ceil() as i64) {
            let q = DVec2::new(x as f64, y as f64);
            let p = settings.material_point(q);
            if !super::domain::inside(p, outline)
                || holes.iter().any(|h| super::domain::inside(p, &h.points))
                || segments
                    .iter()
                    .any(|[a, b]| segment_distance(q, *a, *b) < GRID_CLEARANCE)
            {
                continue;
            }
            if cdt.num_vertices() + 1 > settings.max_vertices {
                return Err("The quad grid exceeds the meshing vertex budget".into());
            }
            cdt.insert(Point2::new(q.x, q.y))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// A refined zone ready for point queries: its triangles bucketed on a grid.
struct Zone {
    triangles: Vec<[DVec2; 3]>,
    edge_m: f64,
    cell: f64,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

impl Zone {
    fn new(zone: &RefineZone) -> Self {
        let size = zone
            .triangles
            .iter()
            .map(|t| (t[1] - t[0]).abs().max(t[2] - t[0]).max_element())
            .fold(0., f64::max);
        let cell = size.max(1e-4);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, t) in zone.triangles.iter().enumerate() {
            let lo = t[0].min(t[1]).min(t[2]);
            let hi = t[0].max(t[1]).max(t[2]);
            for x in (lo.x / cell).floor() as i64..=(hi.x / cell).floor() as i64 {
                for y in (lo.y / cell).floor() as i64..=(hi.y / cell).floor() as i64 {
                    grid.entry((x, y)).or_default().push(i);
                }
            }
        }
        Self {
            triangles: zone.triangles.clone(),
            edge_m: zone.edge_m,
            cell,
            grid,
        }
    }
    fn contains(&self, p: DVec2) -> bool {
        let key = (
            (p.x / self.cell).floor() as i64,
            (p.y / self.cell).floor() as i64,
        );
        self.grid.get(&key).is_some_and(|list| {
            list.iter().any(|i| {
                let [a, b, c] = self.triangles[*i];
                let (d1, d2, d3) = (
                    (b - a).perp_dot(p - a),
                    (c - b).perp_dot(p - b),
                    (a - c).perp_dot(p - c),
                );
                let tolerance = -1e-12;
                (d1 >= tolerance && d2 >= tolerance && d3 >= tolerance)
                    || (d1 <= -tolerance && d2 <= -tolerance && d3 <= -tolerance)
            })
        })
    }
}

fn edge_key(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

/// Split the triangles `too_big` asks for along their longest edge, by longest-edge
/// propagation (Rivara): when that edge is not also the longest of the triangle across it,
/// that neighbour is split first, along its own longest edge, and so on, so every split
/// halves an edge shared by two triangles that both have it as their longest (or one on the
/// outline). The mesh stays whole, its smallest angle is at least half of the smallest it had,
/// and triangles away from the split ones keep their vertices. New vertices go after the
/// existing ones, each at the middle of the edge it splits (so on the outline when the edge
/// is). Winding is kept.
pub fn refine_longest_edge(
    uv: &mut Vec<DVec2>,
    faces: &mut Vec<[usize; 3]>,
    too_big: impl Fn([DVec2; 3]) -> bool,
    max_vertices: usize,
) -> Result<(), String> {
    refine_longest_edge_with_splits(uv, faces, too_big, max_vertices, None)
}

fn refine_longest_edge_with_splits(
    uv: &mut Vec<DVec2>,
    faces: &mut Vec<[usize; 3]>,
    too_big: impl Fn([DVec2; 3]) -> bool,
    max_vertices: usize,
    mut splits: Option<&mut HashMap<(usize, usize), usize>>,
) -> Result<(), String> {
    let mut edges: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (f, t) in faces.iter().enumerate() {
        for k in 0..3 {
            edges
                .entry(edge_key(t[k], t[(k + 1) % 3]))
                .or_default()
                .push(f);
        }
    }
    // Edges in a strict order (length, then vertices), so a longest-edge path cannot cycle.
    let longest = |uv: &[DVec2], t: [usize; 3]| {
        (0..3)
            .map(|k| edge_key(t[k], t[(k + 1) % 3]))
            .max_by(|x, y| {
                uv[x.0]
                    .distance_squared(uv[x.1])
                    .total_cmp(&uv[y.0].distance_squared(uv[y.1]))
                    .then(x.cmp(y))
            })
            .unwrap()
    };
    let corners = |uv: &[DVec2], t: [usize; 3]| t.map(|i| uv[i]);
    let mut stack: Vec<usize> = (0..faces.len())
        .filter(|f| too_big(corners(uv, faces[*f])))
        .collect();
    while let Some(f) = stack.pop() {
        if !too_big(corners(uv, faces[f])) {
            continue;
        }
        // Walk the longest-edge path from f to the edge to split.
        let mut current = f;
        let mut walked = 0;
        let edge = loop {
            let e = longest(uv, faces[current]);
            let across = edges[&e].iter().copied().find(|g| *g != current);
            match across {
                Some(g) if longest(uv, faces[g]) != e => current = g,
                _ => break e,
            }
            walked += 1;
            if walked > faces.len() {
                return Err("Mesh subdivision did not converge".into());
            }
        };
        if uv.len() >= max_vertices {
            return Err(
                "Subdividing there exceeds the meshing vertex budget; select a smaller zone".into(),
            );
        }
        let middle = uv.len();
        uv.push((uv[edge.0] + uv[edge.1]) * 0.5);
        if let Some(ref mut map) = splits {
            map.insert(edge, middle);
        }
        let sharing = edges.remove(&edge).unwrap_or_default();
        for g in sharing {
            let t = faces[g];
            let k = (0..3)
                .find(|k| edge_key(t[*k], t[(*k + 1) % 3]) == edge)
                .expect("the split edge is the triangle's");
            let (p, q, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let new = faces.len();
            faces[g] = [p, middle, c];
            faces.push([middle, q, c]);
            edges.entry(edge_key(p, middle)).or_default().push(g);
            edges.entry(edge_key(middle, q)).or_default().push(new);
            edges
                .entry(edge_key(middle, c))
                .or_default()
                .extend([g, new]);
            if let Some(owners) = edges.get_mut(&edge_key(q, c)) {
                for owner in owners.iter_mut().filter(|o| **o == g) {
                    *owner = new;
                }
            }
            stack.extend([g, new]);
        }
        stack.push(f);
    }
    Ok(())
}

pub struct TriangulatedContour {
    pub uv: Vec<DVec2>,
    pub faces: Vec<[usize; 3]>,
    pub boundaries: BTreeMap<String, Vec<usize>>,
    /// Compacted `uv` vertex indices that are interior crossings or T-junctions involving an
    /// internal line. Always empty on legacy Fast Path A/B panels.
    pub junction_vertices: BTreeSet<usize>,
}

#[derive(Debug, Serialize)]
pub struct MeshQuality {
    pub triangles: usize,
    pub min_angle_degrees: f64,
    pub min_metric_angle_degrees: f64,
    pub median_edge_m: f64,
    pub max_edge_m: f64,
    pub max_triangle_area_m2: f64,
    pub max_metric_triangle_area: f64,
}
pub fn quality(triangles: &[crate::model::Triangle], settings: &MeshingSettings) -> MeshQuality {
    let mut result = MeshQuality {
        triangles: triangles.len(),
        min_angle_degrees: 180.0,
        min_metric_angle_degrees: 180.0,
        median_edge_m: 0.0,
        max_edge_m: 0.0,
        max_triangle_area_m2: 0.0,
        max_metric_triangle_area: 0.0,
    };
    let mut lengths = vec![];
    for t in triangles {
        let metric = t.rest.map(|p| settings.to_metric(p));
        result.max_triangle_area_m2 = result.max_triangle_area_m2.max(t.area);
        result.max_metric_triangle_area = result.max_metric_triangle_area.max(
            (metric[1] - metric[0])
                .perp_dot(metric[2] - metric[0])
                .abs()
                * 0.5,
        );
        for i in 0..3 {
            let a = t.rest[(i + 1) % 3] - t.rest[i];
            let b = t.rest[(i + 2) % 3] - t.rest[i];
            lengths.push(a.length());
            result.min_angle_degrees = result
                .min_angle_degrees
                .min(a.angle_to(b).abs().to_degrees());
            let a = metric[(i + 1) % 3] - metric[i];
            let b = metric[(i + 2) % 3] - metric[i];
            result.min_metric_angle_degrees = result
                .min_metric_angle_degrees
                .min(a.angle_to(b).abs().to_degrees());
        }
    }
    lengths.sort_by(f64::total_cmp);
    if !lengths.is_empty() {
        result.median_edge_m = lengths[lengths.len() / 2];
        result.max_edge_m = *lengths.last().unwrap();
    }
    result
}

/// The caller validates the simple CCW contour before entering this routine.
pub fn triangulate(
    points: &[DVec2],
    names: &[String],
    settings: &MeshingSettings,
) -> Result<TriangulatedContour, String> {
    triangulate_boundary_only(points, names, names, settings)
}

/// Boundary-only triangulation (`holes.is_empty() && lines.is_empty()`), preserving bit-identical
/// legacy meshing for every valid panel and falling back to `PlanarArrangement` only if legacy
/// constraint insertion or refinement fails and the arrangement produces a valid mesh.
pub(crate) fn triangulate_boundary_only(
    points: &[DVec2],
    names: &[String],
    outer_semantic_names: &[String],
    settings: &MeshingSettings,
) -> Result<TriangulatedContour, String> {
    match triangulate_domain_legacy_inner(points, names, outer_semantic_names, &[], &[], settings) {
        Ok(contour) => Ok(contour),
        Err(legacy_err) => {
            let arranged =
                PlanarArrangement::build(points, outer_semantic_names, &[], &[], settings)
                    .and_then(|arr| triangulate_arrangement(names, &arr, settings));
            match arranged {
                Ok(arr_mesh) => Ok(arr_mesh),
                Err(_) => Err(legacy_err),
            }
        }
    }
}

/// Internal constraints do not delimit material. With holes/lines, refine the
/// hull then select faces by the validated material domain, never by crossing
/// an arbitrary constraint. Boundary-only and legacy-disjoint inputs keep the old path.
pub fn triangulate_domain(
    points: &[DVec2],
    names: &[String],
    holes: &[super::domain::Hole],
    lines: &[super::domain::InternalLine],
    settings: &MeshingSettings,
) -> Result<TriangulatedContour, String> {
    let domain =
        super::domain::validate_and_arrange_raw(points, names, names, holes, lines, settings)?;
    triangulate_validated(points, names, names, holes, lines, settings, domain)
}

fn collect_degenerate_material_vertices(
    mesh: &TriangulatedContour,
    check_ogc: bool,
) -> Option<(BTreeSet<usize>, [usize; 3])> {
    let mut first = None;
    let mut verts = BTreeSet::new();
    for &tri in &mesh.faces {
        let [a, b, c] = tri;
        let pa = mesh.uv[a];
        let pb = mesh.uv[b];
        let pc = mesh.uv[c];
        let area = (pb - pa).perp_dot(pc - pa) * 0.5;
        if area <= 1e-14
            || (check_ogc
                && crate::ogc::initial_face_is_degenerate(
                    pa.extend(0.0),
                    pb.extend(0.0),
                    pc.extend(0.0),
                ))
        {
            if first.is_none() {
                first = Some(tri);
            }
            verts.extend(tri);
        }
    }
    first.map(|tri| (verts, tri))
}

fn has_legacy_degenerate_triangle(mesh: &TriangulatedContour) -> bool {
    mesh.faces.iter().any(|&[a, b, c]| {
        let pa = mesh.uv[a];
        let pb = mesh.uv[b];
        let pc = mesh.uv[c];
        (pb - pa).perp_dot(pc - pa) * 0.5 <= 1e-14
    })
}

fn has_ogc_degenerate_triangle(mesh: &TriangulatedContour) -> bool {
    mesh.faces.iter().any(|&[a, b, c]| {
        let pa = mesh.uv[a];
        let pb = mesh.uv[b];
        let pc = mesh.uv[c];
        crate::ogc::initial_face_is_degenerate(pa.extend(0.0), pb.extend(0.0), pc.extend(0.0))
    })
}

/// Format a degenerate-triangle refusal naming the incident semantic lines or boundaries.
pub(crate) fn format_degenerate_triangle_error<'a>(
    verts: &BTreeSet<usize>,
    fallback_tri: [usize; 3],
    uv: &[DVec2],
    named_chains: impl Iterator<Item = (&'a str, &'a [usize])>,
) -> String {
    let mut names: BTreeSet<&'a str> = BTreeSet::new();
    for (name, chain) in named_chains {
        if !name.is_empty() && chain.iter().any(|v| verts.contains(v)) {
            names.insert(name);
        }
    }
    if !names.is_empty() {
        let list = names
            .into_iter()
            .map(|n| format!("'{n}'"))
            .collect::<Vec<_>>()
            .join(", ");
        return format!("Degenerate polygon triangle near {list}");
    }
    let c = (uv[fallback_tri[0]] + uv[fallback_tri[1]] + uv[fallback_tri[2]]) / 3.0;
    format!("Degenerate polygon triangle at ({:.4}, {:.4}) m", c.x, c.y)
}

pub(crate) fn triangulate_validated(
    points: &[DVec2],
    names: &[String],
    outer_semantic_names: &[String],
    holes: &[super::domain::Hole],
    lines: &[super::domain::InternalLine],
    settings: &MeshingSettings,
    validated: ValidatedDomain,
) -> Result<TriangulatedContour, String> {
    triangulate_validated_with_ogc_fallback(
        points,
        names,
        outer_semantic_names,
        holes,
        lines,
        settings,
        validated,
        true,
    )
    .map(|(contour, _)| contour)
}

/// Triangulate a validated domain, returning `(contour, used_ogc_arrangement_rescue)`.
///
/// `used_ogc_arrangement_rescue` is `true` iff `validated` was `LegacyDisjointWithFallback`,
/// the legacy mesh compiled (`area > 1e-14`), OGC refused it, `allow_ogc_arrangement_rescue` was
/// `true`, and the arrangement succeeded and replaced the legacy mesh.
#[allow(clippy::too_many_arguments)]
pub(crate) fn triangulate_validated_with_ogc_fallback(
    points: &[DVec2],
    names: &[String],
    outer_semantic_names: &[String],
    holes: &[super::domain::Hole],
    lines: &[super::domain::InternalLine],
    settings: &MeshingSettings,
    validated: ValidatedDomain,
    allow_ogc_arrangement_rescue: bool,
) -> Result<(TriangulatedContour, bool), String> {
    match validated {
        ValidatedDomain::LegacyDisjoint => {
            let mesh = match triangulate_domain_legacy_inner(
                points,
                names,
                outer_semantic_names,
                holes,
                lines,
                settings,
            ) {
                Ok(mesh) => mesh,
                Err(legacy_err) => {
                    let arranged = PlanarArrangement::build(
                        points,
                        outer_semantic_names,
                        holes,
                        lines,
                        settings,
                    )
                    .and_then(|arr| triangulate_arrangement(names, &arr, settings));
                    return match arranged {
                        Ok(arr_mesh) => Ok((arr_mesh, false)),
                        Err(_) => Err(legacy_err),
                    };
                }
            };
            if let Some((verts, tri)) = collect_degenerate_material_vertices(&mesh, false) {
                return Err(format_degenerate_triangle_error(
                    &verts,
                    tri,
                    &mesh.uv,
                    mesh.boundaries
                        .iter()
                        .filter(|(k, _)| !k.starts_with("@part_"))
                        .map(|(k, v)| (k.as_str(), v.as_slice())),
                ));
            }
            Ok((mesh, false))
        }
        ValidatedDomain::LegacyDisjointWithFallback {
            outer_segment_names,
        } => match triangulate_domain_legacy_inner(
            points,
            names,
            &outer_segment_names,
            holes,
            lines,
            settings,
        ) {
            Ok(legacy_mesh) if !has_legacy_degenerate_triangle(&legacy_mesh) => {
                if !has_ogc_degenerate_triangle(&legacy_mesh) || !allow_ogc_arrangement_rescue {
                    // 1. Legacy mesh accepted by OGC (or garment-level legacy retry): keep unchanged.
                    Ok((legacy_mesh, false))
                } else {
                    // 2. Legacy mesh refused by OGC: use the arrangement if it succeeds;
                    // 3. Otherwise keep the unmodified legacy mesh identically to 71da698.
                    let arranged = PlanarArrangement::build(
                        points,
                        &outer_segment_names,
                        holes,
                        lines,
                        settings,
                    )
                    .and_then(|arrangement| triangulate_arrangement(names, &arrangement, settings));
                    match arranged {
                        Ok(arr_mesh) => Ok((arr_mesh, true)),
                        Err(_) => Ok((legacy_mesh, false)),
                    }
                }
            }
            // 4. Legacy meshing itself failed (triangulator Err or `area <= 1e-14` rejected by
            //    `PolygonPattern::build` on 71da698): run arrangement and surface its error if
            //    that fails too.
            _ => {
                let arrangement =
                    PlanarArrangement::build(points, &outer_segment_names, holes, lines, settings)?;
                let arr_mesh = triangulate_arrangement(names, &arrangement, settings)?;
                Ok((arr_mesh, false))
            }
        },
        ValidatedDomain::Arranged(arrangement) => {
            let arr_mesh = triangulate_arrangement(names, &arrangement, settings)?;
            Ok((arr_mesh, false))
        }
    }
}

fn poly_aabb(points: &[DVec2]) -> (DVec2, DVec2) {
    let mut lo = DVec2::splat(f64::INFINITY);
    let mut hi = DVec2::splat(f64::NEG_INFINITY);
    for &p in points {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (lo, hi)
}

#[inline]
fn point_in_aabb(p: DVec2, (lo, hi): (DVec2, DVec2)) -> bool {
    p.x >= lo.x - 1e-12 && p.x <= hi.x + 1e-12 && p.y >= lo.y - 1e-12 && p.y <= hi.y + 1e-12
}

/// Insert an even quad-mode metric grid inside the post-arrangement material domain, clear of
/// every post-arrangement atomic segment by `GRID_CLEARANCE`.
fn seed_grid_arrangement(
    cdt: &mut ConstrainedDelaunayTriangulation<Point2<f64>>,
    outer_poly: &[DVec2],
    outer_bb: (DVec2, DVec2),
    hole_polys: &[(Vec<DVec2>, (DVec2, DVec2))],
    metric_segments: &[(DVec2, DVec2)],
    outer_metric_bounds: (DVec2, DVec2),
    settings: &MeshingSettings,
) -> Result<(), String> {
    let (outer_metric_lo, outer_metric_hi) = outer_metric_bounds;
    let grid = EdgeGrid::new(metric_segments, GRID_CLEARANCE.max(1.0));
    let mut candidates = Vec::new();
    let pad = DVec2::splat(GRID_CLEARANCE);
    for y in (outer_metric_lo.y.floor() as i64)..=(outer_metric_hi.y.ceil() as i64) {
        for x in (outer_metric_lo.x.floor() as i64)..=(outer_metric_hi.x.ceil() as i64) {
            let q = DVec2::new(x as f64, y as f64);
            let p = settings.material_point(q);
            if !point_in_aabb(p, outer_bb)
                || winding_number(p, outer_poly) != 1
                || hole_polys
                    .iter()
                    .any(|(hp, hbb)| point_in_aabb(p, *hbb) && winding_number(p, hp) != 0)
            {
                continue;
            }
            grid.query_aabb(q - pad, q + pad, &mut candidates);
            if candidates.iter().any(|&idx| {
                let (a, b) = metric_segments[idx];
                segment_distance(q, a, b) < GRID_CLEARANCE
            }) {
                continue;
            }
            if cdt.num_vertices() + 1 > settings.max_vertices {
                return Err("The quad grid exceeds the meshing vertex budget".into());
            }
            cdt.insert(Point2::new(q.x, q.y))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Walk constrained directed edges in `cdt` from `start` to `target` along the straight line
/// connecting them in metric space, recovering every Steiner vertex inserted along the edge.
fn walk_constrained_edge(
    cdt: &ConstrainedDelaunayTriangulation<Point2<f64>>,
    start: FixedVertexHandle,
    target: FixedVertexHandle,
) -> Result<Vec<usize>, String> {
    let p_start = cdt.vertex(start).position();
    let p_target = cdt.vertex(target).position();
    let start_v = DVec2::new(p_start.x, p_start.y);
    let target_v = DVec2::new(p_target.x, p_target.y);
    let delta = target_v - start_v;
    let total_len = delta.length();
    if total_len <= 0.0 {
        return Err("Missing internal constraint segment".into());
    }
    let dir = delta / total_len;

    let mut chain = vec![start.index()];
    let mut cur = start;
    let mut prev: Option<FixedVertexHandle> = None;
    let max_steps = cdt.num_vertices().saturating_add(1);

    for _ in 0..max_steps {
        if cur == target {
            return Ok(chain);
        }
        let cur_pos = cdt.vertex(cur).position();
        let cur_v = DVec2::new(cur_pos.x, cur_pos.y);
        let cur_proj = (cur_v - start_v).dot(dir);

        let mut best: Option<(f64, FixedVertexHandle)> = None;
        for edge in cdt.vertex(cur).out_edges() {
            if !edge.is_constraint_edge() {
                continue;
            }
            let nxt = edge.to();
            let nxt_fix = nxt.fix();
            if prev == Some(nxt_fix) {
                continue;
            }
            let nxt_pos = nxt.position();
            let nxt_v = DVec2::new(nxt_pos.x, nxt_pos.y);
            let step = nxt_v - cur_v;
            let step_len = step.length();
            if step_len <= 0.0 {
                continue;
            }
            let nxt_proj = (nxt_v - start_v).dot(dir);
            if nxt_proj <= cur_proj {
                continue;
            }
            let align = (step / step_len).dot(dir);
            if align > 1.0 - 1e-9 && best.is_none_or(|(best_align, _)| align > best_align) {
                best = Some((align, nxt_fix));
            }
        }
        let Some((_, next_handle)) = best else {
            return Err("Missing internal constraint segment".into());
        };
        prev = Some(cur);
        cur = next_handle;
        chain.push(cur.index());
    }
    Err("Missing internal constraint segment".into())
}

fn expand_split_edge(
    a: usize,
    b: usize,
    splits: &HashMap<(usize, usize), usize>,
    out: &mut Vec<usize>,
) {
    if let Some(&mid) = splits.get(&edge_key(a, b)) {
        expand_split_edge(a, mid, splits, out);
        expand_split_edge(mid, b, splits, out);
    } else {
        out.push(b);
    }
}

fn assemble_atomic_chain(
    dir_edges: &[DirectedAtomicEdge],
    atomic_chains: &[Vec<usize>],
    missing_err: &str,
) -> Result<Vec<usize>, String> {
    let mut chain: Vec<usize> = Vec::new();
    for de in dir_edges {
        let seg = &atomic_chains[de.edge_idx];
        if seg.len() < 2 {
            return Err(missing_err.into());
        }
        let mut iter_forward = seg.iter().copied();
        let mut iter_reverse = seg.iter().rev().copied();
        let first = match de.direction {
            EdgeDirection::Forward => iter_forward.next().ok_or_else(|| missing_err.to_string())?,
            EdgeDirection::Reverse => iter_reverse.next().ok_or_else(|| missing_err.to_string())?,
        };
        if chain.is_empty() {
            chain.push(first);
        } else if chain.last().copied() != Some(first) {
            return Err("Disconnected internal constraint".into());
        }
        match de.direction {
            EdgeDirection::Forward => chain.extend(iter_forward),
            EdgeDirection::Reverse => chain.extend(iter_reverse),
        }
    }
    if chain.len() < 2 {
        return Err(missing_err.into());
    }
    Ok(chain)
}

// The material-only Ruppert Delaunay refinement helpers below (`MaterialRefinementHint`,
// `is_encroaching_edge`, `split_arrangement_constraint`, `refine_arrangement_material`) are
// adapted from `spade` 2.15.1 (`src/delaunay_core/refinement.rs`: `RefinementHint`,
// `is_encroaching_edge`, `resolve_encroachment`, `refine`), Copyright (c) 2017 The Spade
// Developers, licensed under MIT OR Apache-2.0 (see `THIRD_PARTY_NOTICES.md`).
// Adapted here for `triangulate_arrangement` to classify faces strictly by `outer` + `holes`
// (ignoring open/closed internal lines), use an adaptive exact in-circle predicate, mitigate
// coordinate underflow, and return explicit meshing errors instead of silently skipping splits.

/// Adapted from `spade` 2.15.1 `RefinementHint` (`src/delaunay_core/refinement.rs`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum MaterialRefinementHint {
    Ignore,
    ShouldRefine,
    MustRefine,
}

/// Adapted from `spade` 2.15.1 `is_encroaching_edge` (`src/delaunay_core/refinement.rs`).
fn is_encroaching_edge(a: Point2<f64>, b: Point2<f64>, q: Point2<f64>) -> bool {
    let mid = Point2::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y));
    let r2 = a.distance_2(b) * 0.25;
    q.distance_2(mid) < r2
}

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let x = a + b;
    let b_virt = x - a;
    let a_virt = x - b_virt;
    let b_err = b - b_virt;
    let a_err = a - a_virt;
    (a_err + b_err, x)
}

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

/// Exact sign of the 4x4 lifted in-circle determinant for CCW `(v1, v2, v3)` using
/// non-overlapping IEEE-754 floating-point expansions (Shewchuk 1997).
///
/// Precondition: every input coordinate must lie in Spade's valid domain (`0.0` or
/// `|x| in [2^-142, 2^201]`, i.e., `spade::validate_vertex(&pt).is_ok()`), which
/// `refine_arrangement_material` guarantees via `spade::mitigate_underflow` and
/// `spade::validate_vertex`. Outside that range, subnormal rescaling can overflow.
fn in_circumcircle_ccw_exact(
    mut v1: Point2<f64>,
    mut v2: Point2<f64>,
    mut v3: Point2<f64>,
    mut p: Point2<f64>,
) -> bool {
    for pt in [v1, v2, v3, p] {
        debug_assert!(
            spade::validate_vertex(&pt).is_ok(),
            "in_circumcircle_ccw_exact requires Spade-valid coordinates [2^-142, 2^201] or 0.0: {pt:?}"
        );
    }
    let max_abs = [v1.x, v1.y, v2.x, v2.y, v3.x, v3.y, p.x, p.y]
        .into_iter()
        .map(f64::abs)
        .fold(0.0_f64, f64::max);
    if max_abs == 0.0 || !max_abs.is_finite() {
        return false;
    }
    // Exact power-of-two scaling keeps degree-4 products strictly within normal IEEE-754 range.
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

/// Adaptive-precision in-circle predicate for CCW triangle `(v1, v2, v3)`: returns `true` iff `p`
/// lies strictly inside the circumcircle of `(v1, v2, v3)`. Uses a fast `f64` filter with
/// Shewchuk's error bound and falls back to exact expansion arithmetic near co-circularity.
///
/// Precondition: every input coordinate must lie in Spade's valid domain (`0.0` or
/// `|x| in [2^-142, 2^201]`, i.e., `spade::validate_vertex(&pt).is_ok()`), which
/// `refine_arrangement_material` guarantees via `spade::mitigate_underflow` and
/// `spade::validate_vertex`. Outside that range, degree-4 error-bound products can underflow.
fn in_circumcircle_ccw(v1: Point2<f64>, v2: Point2<f64>, v3: Point2<f64>, p: Point2<f64>) -> bool {
    for pt in [v1, v2, v3, p] {
        debug_assert!(
            spade::validate_vertex(&pt).is_ok(),
            "in_circumcircle_ccw requires Spade-valid coordinates [2^-142, 2^201] or 0.0: {pt:?}"
        );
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
    if det.is_finite() && errbound.is_finite() && det.abs() > errbound {
        return det > 0.0;
    }
    in_circumcircle_ccw_exact(v1, v2, v3, p)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SplitPlacement {
    OnEdge,
    OnFace,
}

fn classify_split_candidate(
    cdt: &ConstrainedDelaunayTriangulation<Point2<f64>>,
    encroached_edge: FixedUndirectedEdgeHandle,
    left_face: Option<FixedFaceHandle<InnerTag>>,
    right_face: Option<FixedFaceHandle<InnerTag>>,
    v0: FixedVertexHandle,
    pos: Point2<f64>,
) -> Option<SplitPlacement> {
    if spade::validate_vertex(&pos).is_err() {
        return None;
    }
    let segment = cdt.directed_edge(encroached_edge.as_directed());
    // Require `pos` to stay strictly inside the union of the two triangles incident to `segment`
    // (using Spade's exact adaptive orientation predicate), preventing flipped faces and
    // guaranteeing `(v0, pos)` and `(pos, v1)` cannot intersect any constraint.
    if !segment.is_outer_edge()
        && (!segment.next().side_query(pos).is_on_left_side()
            || !segment.prev().side_query(pos).is_on_left_side())
    {
        return None;
    }
    let rev = segment.rev();
    if !rev.is_outer_edge()
        && (!rev.next().side_query(pos).is_on_left_side()
            || !rev.prev().side_query(pos).is_on_left_side())
    {
        return None;
    }
    match cdt.locate_with_hint(pos, v0) {
        PositionInTriangulation::OnEdge(e) if e.as_undirected() == encroached_edge => {
            Some(SplitPlacement::OnEdge)
        }
        PositionInTriangulation::OnFace(f) if Some(f) == left_face || Some(f) == right_face => {
            Some(SplitPlacement::OnFace)
        }
        _ => None,
    }
}

fn format_encroached_split_error(
    arrangement: &PlanarArrangement,
    handle_to_arr: &BTreeMap<usize, usize>,
    settings: &MeshingSettings,
    endpoints: [FixedVertexHandle; 2],
    orig: [Option<[usize; 2]>; 2],
    positions: [Point2<f64>; 2],
    reason: &str,
) -> String {
    let mut arr_verts: BTreeSet<usize> = BTreeSet::new();
    for h_idx in [endpoints[0].index(), endpoints[1].index()]
        .into_iter()
        .chain(orig[0].into_iter().flatten())
        .chain(orig[1].into_iter().flatten())
    {
        if let Some(&av) = handle_to_arr.get(&h_idx) {
            arr_verts.insert(av);
        }
    }
    let mid_mat = settings.material_point(DVec2::new(
        (positions[0].x + positions[1].x) * 0.5,
        (positions[0].y + positions[1].y) * 0.5,
    ));
    let mut line_names: BTreeSet<&str> = BTreeSet::new();
    let mut all_names: BTreeSet<&str> = BTreeSet::new();
    for e in &arrangement.edges {
        let touches_vert = arr_verts.contains(&e.u) || arr_verts.contains(&e.v);
        let near_mid = point_to_seg_dist(
            mid_mat,
            arrangement.vertices[e.u].pos,
            arrangement.vertices[e.v].pos,
        ) <= 1e-5;
        if touches_vert || near_mid {
            for &prov in &e.provenance {
                let name = arrangement.semantic_name(prov);
                if !name.is_empty() {
                    if matches!(
                        prov.source,
                        crate::garment::planar_arrangement::SourceId::Line(_)
                    ) {
                        line_names.insert(name);
                    }
                    all_names.insert(name);
                }
            }
        }
    }
    let chosen = if !line_names.is_empty() {
        line_names
    } else {
        all_names
    };
    if chosen.is_empty() {
        format!("Delaunay refinement failed to split encroached constraint edge: {reason}")
    } else {
        let list = chosen
            .into_iter()
            .map(|n| format!("'{n}'"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "Delaunay refinement failed to split encroached constraint edge near {list}: {reason}"
        )
    }
}

/// Adapted from `spade` 2.15.1 `resolve_encroachment` (`src/delaunay_core/refinement.rs`,
/// Copyright (c) 2017 The Spade Developers, MIT OR Apache-2.0).
/// Returns `Ok(false)` only for stale edge handles already split earlier in the loop; returns
/// `Err(...)` instead of silently skipping if an encroached constraint edge cannot be split.
#[allow(clippy::too_many_arguments)]
fn split_arrangement_constraint(
    cdt: &mut ConstrainedDelaunayTriangulation<Point2<f64>>,
    arrangement: &PlanarArrangement,
    handle_to_arr: &BTreeMap<usize, usize>,
    settings: &MeshingSettings,
    encroached_segments: &mut VecDeque<FixedUndirectedEdgeHandle>,
    skinny_faces: &mut VecDeque<FixedFaceHandle<InnerTag>>,
    constraint_edge_map: &mut BTreeMap<usize, [usize; 2]>,
    encroached_edge: FixedUndirectedEdgeHandle,
) -> Result<bool, String> {
    if !cdt.is_constraint_edge(encroached_edge) {
        return Ok(false);
    }
    let segment = cdt.directed_edge(encroached_edge.as_directed());
    let [v0_h, v1_h] = segment.vertices();
    let v0 = v0_h.fix();
    let v1 = v1_h.fix();
    let p0 = v0_h.position();
    let p1 = v1_h.position();

    let v0_orig = constraint_edge_map.get(&v0.index()).copied();
    let v1_orig = constraint_edge_map.get(&v1.index()).copied();
    let split_err = |reason: &str| {
        format_encroached_split_error(
            arrangement,
            handle_to_arr,
            settings,
            [v0, v1],
            [v0_orig, v1_orig],
            [p0, p1],
            reason,
        )
    };
    let (w0, w1) = match (v0_orig, v1_orig) {
        (None, None) => (0.5, 0.5),
        _ => {
            let half_len = segment.length_2().sqrt() * 0.5;
            if half_len <= 0.0 || !half_len.is_finite() {
                return Err(split_err("degenerate edge length"));
            }
            let nearest_pow2 = half_len.log2().round().exp2();
            let other_w = 0.5 * nearest_pow2 / half_len;
            let orig_w = 1.0 - other_w;
            if v0_orig.is_none() {
                (orig_w, other_w)
            } else {
                (other_w, orig_w)
            }
        }
    };
    let raw_pos = Point2::new(p0.x * w0 + p1.x * w1, p0.y * w0 + p1.y * w1);
    if !raw_pos.x.is_finite() || !raw_pos.y.is_finite() {
        return Err(split_err("non-finite midpoint"));
    }

    let left_face = segment.face().fix().as_inner();
    let right_face = segment.rev().face().fix().as_inner();
    let primary = spade::mitigate_underflow(raw_pos);
    let (final_pos, placement) = if let Some(loc) =
        classify_split_candidate(cdt, encroached_edge, left_face, right_face, v0, primary)
    {
        (primary, loc)
    } else {
        // Rounding near a sliver or micro-dent can push the midpoint onto or across a neighbor
        // edge. Try an FMA evaluation and the 8 immediate IEEE-754 1-ULP neighbors, choosing
        // deterministically by `OnEdge` preference then distance to the exact segment `(p0, p1)`.
        let dx = p1.x - p0.x;
        let dy = p1.y - p0.y;
        let fma_pos =
            spade::mitigate_underflow(Point2::new(dx.mul_add(w1, p0.x), dy.mul_add(w1, p0.y)));
        let xs = [primary.x.next_down(), primary.x, primary.x.next_up()];
        let ys = [primary.y.next_down(), primary.y, primary.y.next_up()];
        let mut best: Option<(Point2<f64>, SplitPlacement, f64, f64)> = None;
        let mut consider = |cand: Point2<f64>| {
            let cand = spade::mitigate_underflow(cand);
            if !cand.x.is_finite() || !cand.y.is_finite() {
                return;
            }
            let Some(loc) =
                classify_split_candidate(cdt, encroached_edge, left_face, right_face, v0, cand)
            else {
                return;
            };
            let cross = ((cand.x - p0.x) * dy - (cand.y - p0.y) * dx).abs();
            let d2 = cand.distance_2(primary);
            let better = match best {
                None => true,
                Some((_, best_loc, best_cross, best_d2)) => {
                    let rank = |l: SplitPlacement| usize::from(l != SplitPlacement::OnEdge);
                    (rank(loc), cross.to_bits(), d2.to_bits())
                        < (rank(best_loc), best_cross.to_bits(), best_d2.to_bits())
                }
            };
            if better {
                best = Some((cand, loc, cross, d2));
            }
        };
        consider(fma_pos);
        for &cx in &xs {
            for &cy in &ys {
                if cx.to_bits() == primary.x.to_bits() && cy.to_bits() == primary.y.to_bits() {
                    continue;
                }
                consider(Point2::new(cx, cy));
            }
        }
        let Some((cand, loc, _, _)) = best else {
            return Err(split_err("no valid split position"));
        };
        (cand, loc)
    };

    let (new_v, new_edges): (FixedVertexHandle, Vec<FixedUndirectedEdgeHandle>) = match placement {
        SplitPlacement::OnEdge => {
            let v = cdt
                .insert_with_hint(final_pos, v0)
                .map_err(|e| split_err(&e.to_string()))?;
            let mut edges = Vec::with_capacity(2);
            if let Some(e1) = cdt.get_edge_from_neighbors(v0, v) {
                edges.push(e1.as_undirected().fix());
            }
            if let Some(e2) = cdt.get_edge_from_neighbors(v, v1) {
                edges.push(e2.as_undirected().fix());
            }
            if edges.len() != 2 {
                return Err(split_err("failed to recover split constraint sub-edges"));
            }
            (v, edges)
        }
        SplitPlacement::OnFace => {
            cdt.remove_constraint_edge(encroached_edge);
            let v = match cdt.insert_with_hint(final_pos, v0) {
                Ok(v) => v,
                Err(e) => {
                    let _ = cdt.try_add_constraint(v0, v1);
                    return Err(split_err(&e.to_string()));
                }
            };
            if !cdt.can_add_constraint(v0, v) || !cdt.can_add_constraint(v, v1) {
                return Err(split_err("failed to restore split constraint sub-edges"));
            }
            let mut edges = Vec::with_capacity(2);
            for de in cdt.try_add_constraint(v0, v) {
                edges.push(de.as_undirected());
            }
            for de in cdt.try_add_constraint(v, v1) {
                edges.push(de.as_undirected());
            }
            if edges.len() < 2 {
                return Err(split_err("failed to restore split constraint sub-edges"));
            }
            (v, edges)
        }
    };

    let orig = v0_orig.or(v1_orig).unwrap_or([v0.index(), v1.index()]);
    constraint_edge_map.insert(new_v.index(), orig);

    skinny_faces.extend(
        cdt.vertex(new_v)
            .out_edges()
            .filter_map(|e| e.face().fix().as_inner()),
    );
    encroached_segments.extend(
        cdt.vertex(new_v)
            .out_edges()
            .filter(|e| !e.is_outer_edge())
            .map(|e| e.next().as_undirected())
            .filter(|e| e.is_constraint_edge())
            .map(|e| e.fix()),
    );
    for e in new_edges {
        encroached_segments.push_back(e);
    }
    Ok(true)
}

/// Optional Y-slab index for `winding_number` on dense polygons (`poly.len() > 32`): buckets each
/// segment across every horizontal slab overlapped by `[min(a.y, b.y), max(a.y, b.y)]` with a
/// 1-slab margin, yielding winding numbers mathematically identical to scanning the full polygon.
struct SlabPolygon<'a> {
    poly: &'a [DVec2],
    bb: (DVec2, DVec2),
    slabs: Option<(f64, f64, Vec<Vec<usize>>)>,
}

impl<'a> SlabPolygon<'a> {
    const SLAB_COUNT: usize = 64;

    fn new(poly: &'a [DVec2], bb: (DVec2, DVec2)) -> Self {
        let span = bb.1.y - bb.0.y;
        let inv_h = Self::SLAB_COUNT as f64 / span;
        let slabs = if poly.len() > 32 && span > 0.0 && span.is_finite() && inv_h.is_finite() {
            let mut buckets = vec![Vec::new(); Self::SLAB_COUNT];
            let max_idx = (Self::SLAB_COUNT - 1) as isize;
            for i in 0..poly.len() {
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                let y_lo = a.y.min(b.y);
                let y_hi = a.y.max(b.y);
                let s_lo =
                    (((y_lo - bb.0.y) * inv_h).floor() as isize - 1).clamp(0, max_idx) as usize;
                let s_hi =
                    (((y_hi - bb.0.y) * inv_h).ceil() as isize + 1).clamp(0, max_idx) as usize;
                for bucket in &mut buckets[s_lo..=s_hi] {
                    bucket.push(i);
                }
            }
            Some((bb.0.y, inv_h, buckets))
        } else {
            None
        };
        Self { poly, bb, slabs }
    }

    fn winding_number(&self, q: DVec2) -> i32 {
        let Some((y_min, inv_h, buckets)) = &self.slabs else {
            return winding_number(q, self.poly);
        };
        let max_idx = (buckets.len() - 1) as isize;
        let s = (((q.y - y_min) * inv_h).floor() as isize).clamp(0, max_idx) as usize;
        let n = self.poly.len();
        let mut w = 0;
        for &i in &buckets[s] {
            let a = self.poly[i];
            let b = self.poly[(i + 1) % n];
            if a.y <= q.y {
                if b.y > q.y && (b - a).perp_dot(q - a) > 0.0 {
                    w += 1;
                }
            } else if b.y <= q.y && (b - a).perp_dot(q - a) < 0.0 {
                w -= 1;
            }
        }
        w
    }
}

/// Cached `material_face` classifier for `triangulate_arrangement`.
/// Each face slot stores `(vertex_indices, is_material)`. Because refinement only inserts vertices
/// (never moving or deleting handles), matching `vertex_indices` guarantees identical positions and
/// an identical classification with O(1) lookup on repeat visits.
struct MaterialFaceClassifier<'a> {
    settings: &'a MeshingSettings,
    outer: SlabPolygon<'a>,
    holes: Vec<SlabPolygon<'a>>,
    cache: Vec<([usize; 3], bool)>,
}

impl<'a> MaterialFaceClassifier<'a> {
    fn new(
        settings: &'a MeshingSettings,
        outer_poly: &'a [DVec2],
        outer_bb: (DVec2, DVec2),
        hole_polys: &'a [(Vec<DVec2>, (DVec2, DVec2))],
    ) -> Self {
        let outer = SlabPolygon::new(outer_poly, outer_bb);
        let holes = hole_polys
            .iter()
            .map(|(hp, hbb)| SlabPolygon::new(hp, *hbb))
            .collect();
        Self {
            settings,
            outer,
            holes,
            cache: Vec::new(),
        }
    }

    fn eval_positions(&self, p: [Point2<f64>; 3]) -> bool {
        let q = self.settings.material_point(DVec2::new(
            (p[0].x + p[1].x + p[2].x) / 3.0,
            (p[0].y + p[1].y + p[2].y) / 3.0,
        ));
        point_in_aabb(q, self.outer.bb)
            && self.outer.winding_number(q) == 1
            && !self
                .holes
                .iter()
                .any(|hole| point_in_aabb(q, hole.bb) && hole.winding_number(q) != 0)
    }

    fn is_material(
        &mut self,
        face: spade::handles::FaceHandle<'_, InnerTag, Point2<f64>, (), spade::CdtEdge<()>, ()>,
    ) -> bool {
        let verts = face.vertices();
        let key = verts.map(|v| v.fix().index());
        let idx = face.fix().index();
        if let Some(&(cached_key, cached_val)) = self.cache.get(idx)
            && cached_key == key
        {
            return cached_val;
        }
        let val = self.eval_positions(verts.map(|v| v.position()));
        if idx >= self.cache.len() {
            self.cache.resize(idx + 1, ([usize::MAX; 3], false));
        }
        self.cache[idx] = (key, val);
        val
    }
}

/// Domain-aware Ruppert Delaunay refinement for `triangulate_arrangement`, adapted from `spade`
/// 2.15.1 `refine` (`src/delaunay_core/refinement.rs`, Copyright (c) 2017 The Spade Developers,
/// MIT OR Apache-2.0).
/// Classifies triangles strictly by `outer` + `holes` (never counting open/closed internal line
/// constraint crossings as Spade's `exclude_outer_faces(true)` does), so empty space outside the
/// outline (such as narrow V slits) or inside holes never drives refinement or receives Steiner
/// vertices, while a material face whose circumcenter falls on or across a boundary edge still
/// runs the encroachment check so encroached boundary constraints are split.
#[allow(clippy::too_many_arguments)]
fn refine_arrangement_material(
    cdt: &mut ConstrainedDelaunayTriangulation<Point2<f64>>,
    arrangement: &PlanarArrangement,
    handle_to_arr: &BTreeMap<usize, usize>,
    settings: &MeshingSettings,
    classifier: &mut MaterialFaceClassifier<'_>,
    max_area: f64,
    angle_limit: AngleLimit,
    max_additional_vertices: usize,
) -> Result<bool, String> {
    let ratio_limit = angle_limit.radius_to_shortest_edge_limit();
    let ratio_limit_sq = ratio_limit * ratio_limit;

    let mut legalize_edges_buffer: Vec<spade::handles::FixedDirectedEdgeHandle> =
        Vec::with_capacity(20);
    let mut visited_edges: BTreeSet<FixedUndirectedEdgeHandle> = BTreeSet::new();
    let mut forcibly_split_segments_buffer: Vec<FixedUndirectedEdgeHandle> = Vec::with_capacity(5);
    let mut revisit_after_split: Option<FixedFaceHandle<InnerTag>> = None;
    let mut split_succeeded_for_revisit = false;
    let mut constraint_edge_map: BTreeMap<usize, [usize; 2]> = BTreeMap::new();

    let mut encroached_segments: VecDeque<FixedUndirectedEdgeHandle> = cdt
        .undirected_edges()
        .filter(|e| e.is_constraint_edge())
        .map(|e| e.fix())
        .collect();
    let mut skinny_faces: VecDeque<FixedFaceHandle<InnerTag>> = cdt.fixed_inner_faces().collect();

    let max_allowed_vertices = cdt.num_vertices().saturating_add(max_additional_vertices);
    let mut refinement_complete = true;

    'main_loop: loop {
        if cdt.num_vertices() >= max_allowed_vertices {
            refinement_complete = false;
            break;
        }

        // Step 1: forcibly split segments encroached by a candidate circumcenter.
        if let Some(seg) = forcibly_split_segments_buffer.pop() {
            if split_arrangement_constraint(
                cdt,
                arrangement,
                handle_to_arr,
                settings,
                &mut encroached_segments,
                &mut skinny_faces,
                &mut constraint_edge_map,
                seg,
            )? {
                split_succeeded_for_revisit = true;
            }
            if forcibly_split_segments_buffer.is_empty()
                && let Some(revisit) = revisit_after_split.take()
                && split_succeeded_for_revisit
            {
                skinny_faces.push_back(revisit);
            }
            continue;
        }

        // Step 2: check constraint edges for encroachment from adjacent material faces only.
        if let Some(seg_candidate) = encroached_segments.pop_front() {
            if !cdt.is_constraint_edge(seg_candidate) {
                continue;
            }
            let mut encroached = false;
            for de_fix in seg_candidate.directed_edges() {
                let edge = cdt.directed_edge(de_fix);
                let Some(face) = edge.face().as_inner() else {
                    continue;
                };
                if !classifier.is_material(face) {
                    continue;
                }
                if let Some(opp) = edge.opposite_position()
                    && is_encroaching_edge(edge.from().position(), edge.to().position(), opp)
                {
                    encroached = true;
                    break;
                }
            }
            if encroached {
                let _ = split_arrangement_constraint(
                    cdt,
                    arrangement,
                    handle_to_arr,
                    settings,
                    &mut encroached_segments,
                    &mut skinny_faces,
                    &mut constraint_edge_map,
                    seg_candidate,
                )?;
            }
            continue;
        }

        // Step 3: refine skinny or oversized material faces only.
        if let Some(face_fix) = skinny_faces.pop_front() {
            let face = cdt.face(face_fix);
            if !classifier.is_material(face) {
                continue;
            }
            let area = face.area();
            let adj = face.adjacent_edges();
            let mut shortest_edge = adj[0];
            let mut shortest_len2 = adj[0].length_2();
            for e in &adj[1..] {
                let len2 = e.length_2();
                if len2 < shortest_len2 {
                    shortest_len2 = len2;
                    shortest_edge = *e;
                }
            }
            let (raw_circumcenter, radius2) = face.circumcircle();
            let hint = if area > max_area {
                MaterialRefinementHint::MustRefine
            } else if shortest_len2 > 0.0 && radius2 / shortest_len2 > ratio_limit_sq {
                MaterialRefinementHint::ShouldRefine
            } else {
                MaterialRefinementHint::Ignore
            };
            if hint == MaterialRefinementHint::Ignore {
                continue;
            }

            if hint == MaterialRefinementHint::ShouldRefine
                && !shortest_edge.as_undirected().is_constraint_edge()
            {
                // Skip subdividing across two sub-segments sharing an original acute input apex
                // (Miller-Pav-Walkington termination guard, matching Spade's refine).
                let orig_from = constraint_edge_map
                    .get(&shortest_edge.from().fix().index())
                    .copied();
                let orig_to = constraint_edge_map
                    .get(&shortest_edge.to().fix().index())
                    .copied();
                for a in orig_from.iter().flatten() {
                    for b in orig_to.iter().flatten() {
                        if a == b {
                            continue 'main_loop;
                        }
                    }
                }
            }

            let circumcenter = spade::mitigate_underflow(raw_circumcenter);
            if spade::validate_vertex(&circumcenter).is_err() {
                return Err("Delaunay refinement produced an invalid circumcenter".into());
            }

            let locate_hint = face.vertices()[0].fix();
            forcibly_split_segments_buffer.clear();
            revisit_after_split = None;
            split_succeeded_for_revisit = false;
            legalize_edges_buffer.clear();
            visited_edges.clear();

            // Even when `circumcenter` falls on an exterior edge or in a non-material face (e.g.
            // a near-right material triangle whose `f64` circumcenter rounds across a boundary
            // constraint), still run the cavity encroachment walk so encroached boundary segments
            // are split; gate only the actual circumcenter insertion on `circumcenter_in_material`.
            let circumcenter_in_material;
            match cdt.locate_with_hint(circumcenter, locate_hint) {
                PositionInTriangulation::OnEdge(de_fix) => {
                    let edge = cdt.directed_edge(de_fix);
                    if edge.is_constraint_edge() {
                        forcibly_split_segments_buffer.push(de_fix.as_undirected());
                        revisit_after_split = Some(face_fix);
                        continue;
                    }
                    circumcenter_in_material = edge
                        .face()
                        .as_inner()
                        .is_some_and(|f| classifier.is_material(f));
                    for e in [edge, edge.rev()] {
                        if !e.is_outer_edge() {
                            legalize_edges_buffer.push(e.next().fix());
                            legalize_edges_buffer.push(e.prev().fix());
                        }
                    }
                }
                PositionInTriangulation::OnFace(f_under) => {
                    let under = cdt.face(f_under);
                    circumcenter_in_material = classifier.is_material(under);
                    for e in under.adjacent_edges() {
                        legalize_edges_buffer.push(e.fix());
                    }
                }
                PositionInTriangulation::OutsideOfConvexHull(_)
                | PositionInTriangulation::OnVertex(_)
                | PositionInTriangulation::NoTriangulation => continue,
            }

            let mut is_encroaching = false;
            while let Some(de_fix) = legalize_edges_buffer.pop() {
                if !visited_edges.insert(de_fix.as_undirected()) {
                    continue;
                }
                let edge = cdt.directed_edge(de_fix);
                let undir = edge.as_undirected();
                if undir.is_constraint_edge() || undir.is_part_of_convex_hull() {
                    let [from, to] = undir.positions();
                    if is_encroaching_edge(from, to, circumcenter) {
                        is_encroaching = true;
                        if undir.is_constraint_edge() {
                            forcibly_split_segments_buffer.push(undir.fix());
                        }
                    }
                    continue;
                }
                let Some(opposite) = edge.rev().opposite_position() else {
                    continue;
                };
                let from = edge.from().position();
                let to = edge.to().position();
                if in_circumcircle_ccw(opposite, to, from, circumcenter) {
                    legalize_edges_buffer.push(edge.rev().next().fix());
                    legalize_edges_buffer.push(edge.rev().prev().fix());
                }
            }

            if !is_encroaching {
                if circumcenter_in_material {
                    let new_v = cdt
                        .insert_with_hint(circumcenter, locate_hint)
                        .map_err(|e| {
                            format!("Delaunay refinement failed to insert circumcenter: {e}")
                        })?;
                    skinny_faces.extend(
                        cdt.vertex(new_v)
                            .out_edges()
                            .filter_map(|e| e.face().fix().as_inner()),
                    );
                }
            } else if !forcibly_split_segments_buffer.is_empty() {
                revisit_after_split = Some(face_fix);
            }
        } else {
            break;
        }
    }

    Ok(refinement_complete)
}

fn triangulate_arrangement(
    names: &[String],
    arrangement: &PlanarArrangement,
    settings: &MeshingSettings,
) -> Result<TriangulatedContour, String> {
    settings.validate()?;
    if names.len() != arrangement.outer_chains.len() {
        return Err("Outer segment names must match outer contour length".into());
    }
    if arrangement.vertices.len().saturating_add(4) > settings.max_vertices {
        return Err("Internal constraints exceed meshing vertex budget".into());
    }

    let arr_metric: Vec<DVec2> = arrangement
        .vertices
        .iter()
        .map(|v| settings.to_metric(v.pos))
        .collect();

    let cmp_dvec2 = |a: DVec2, b: DVec2| {
        let ax = if a.x == 0.0 { 0.0 } else { a.x };
        let ay = if a.y == 0.0 { 0.0 } else { a.y };
        let bx = if b.x == 0.0 { 0.0 } else { b.x };
        let by = if b.y == 0.0 { 0.0 } else { b.y };
        ax.total_cmp(&bx).then_with(|| ay.total_cmp(&by))
    };
    let mut vert_order: Vec<usize> = (0..arrangement.vertices.len()).collect();
    vert_order
        .sort_by(|&i, &j| cmp_dvec2(arrangement.vertices[i].pos, arrangement.vertices[j].pos));

    let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
    let mut arr_handles: Vec<Option<FixedVertexHandle>> = vec![None; arrangement.vertices.len()];
    let mut handle_to_arr: BTreeMap<usize, usize> = BTreeMap::new();
    for i in vert_order {
        let q = arr_metric[i];
        let h = cdt
            .insert(Point2::new(q.x, q.y))
            .map_err(|e| e.to_string())?;
        if handle_to_arr.insert(h.index(), i).is_some() {
            return Err("Non-planar or degenerate material constraint after arrangement".into());
        }
        arr_handles[i] = Some(h);
    }
    let arr_handles: Vec<FixedVertexHandle> = arr_handles
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("Missing arrangement vertex handle")?;

    let mut edge_order: Vec<(usize, usize)> = arrangement
        .edges
        .iter()
        .map(|e| {
            if cmp_dvec2(arrangement.vertices[e.u].pos, arrangement.vertices[e.v].pos)
                != std::cmp::Ordering::Greater
            {
                (e.u, e.v)
            } else {
                (e.v, e.u)
            }
        })
        .collect();
    edge_order.sort_by(|&(u0, v0), &(u1, v1)| {
        cmp_dvec2(arrangement.vertices[u0].pos, arrangement.vertices[u1].pos)
            .then_with(|| cmp_dvec2(arrangement.vertices[v0].pos, arrangement.vertices[v1].pos))
    });

    for &(eu, ev) in &edge_order {
        let a = arr_metric[eu];
        let b = arr_metric[ev];
        let count = a.distance(b).ceil().max(1.0) as usize;
        if cdt
            .num_vertices()
            .saturating_add(count.saturating_sub(1))
            .saturating_add(4)
            > settings.max_vertices
        {
            return Err("Internal constraints exceed meshing vertex budget".into());
        }
        let mut prev = arr_handles[eu];
        for k in 1..count {
            let q = a.lerp(b, k as f64 / count as f64);
            let next = cdt
                .insert(Point2::new(q.x, q.y))
                .map_err(|err| err.to_string())?;
            if prev == next || !cdt.can_add_constraint(prev, next) {
                return Err(
                    "Non-planar or degenerate material constraint after arrangement".into(),
                );
            }
            cdt.add_constraint(prev, next);
            prev = next;
        }
        let last = arr_handles[ev];
        if prev == last || !cdt.can_add_constraint(prev, last) {
            return Err("Non-planar or degenerate material constraint after arrangement".into());
        }
        cdt.add_constraint(prev, last);
    }

    // 2-unit external frame separating the convex hull from material constraints.
    if cdt.num_vertices().saturating_add(4) > settings.max_vertices {
        return Err("Domain frame exceeds meshing vertex budget".into());
    }
    let metric_lo = arr_metric
        .iter()
        .copied()
        .fold(DVec2::splat(f64::INFINITY), DVec2::min);
    let metric_hi = arr_metric
        .iter()
        .copied()
        .fold(DVec2::splat(f64::NEG_INFINITY), DVec2::max);
    let frame_lo = metric_lo - DVec2::splat(2.0);
    let frame_hi = metric_hi + DVec2::splat(2.0);
    for p in [
        frame_lo,
        DVec2::new(frame_hi.x, frame_lo.y),
        frame_hi,
        DVec2::new(frame_lo.x, frame_hi.y),
    ] {
        cdt.insert(Point2::new(p.x, p.y))
            .map_err(|e| e.to_string())?;
    }

    let outer_poly = arrangement.outer_cycle_positions();
    let outer_bb = poly_aabb(&outer_poly);
    let hole_polys: Vec<(Vec<DVec2>, (DVec2, DVec2))> = (0..arrangement.hole_cycles.len())
        .map(|h| {
            let poly = arrangement.hole_cycle_positions(h);
            let bb = poly_aabb(&poly);
            (poly, bb)
        })
        .collect();

    if settings.quads {
        let metric_segments: Vec<(DVec2, DVec2)> = edge_order
            .iter()
            .map(|&(eu, ev)| (arr_metric[eu], arr_metric[ev]))
            .collect();
        seed_grid_arrangement(
            &mut cdt,
            &outer_poly,
            outer_bb,
            &hole_polys,
            &metric_segments,
            (metric_lo, metric_hi),
            settings,
        )?;
    }

    let max_area = if settings.quads {
        0.5 * (1.0 + 1e-9)
    } else {
        3.0_f64.sqrt() / 4.0
    };
    let mut classifier = MaterialFaceClassifier::new(settings, &outer_poly, outer_bb, &hole_polys);

    let mut complete = false;
    for _ in 0..8 {
        let max_additional = settings.max_vertices.saturating_sub(cdt.num_vertices());
        let refinement_complete = refine_arrangement_material(
            &mut cdt,
            arrangement,
            &handle_to_arr,
            settings,
            &mut classifier,
            max_area,
            AngleLimit::from_deg(settings.min_angle_degrees),
            max_additional,
        )?;
        if !refinement_complete {
            return Err(format!(
                "Delaunay refinement incomplete at {} / {} vertices; increase target size or budget",
                cdt.num_vertices(),
                settings.max_vertices
            ));
        }
        let oversized: Vec<_> = cdt
            .inner_faces()
            .filter(|f| classifier.is_material(*f) && f.area() > max_area * (1.0 + 1e-10))
            .map(|f| {
                let p = f.vertices().map(|v| v.position());
                Point2::new(
                    (p[0].x + p[1].x + p[2].x) / 3.0,
                    (p[0].y + p[1].y + p[2].y) / 3.0,
                )
            })
            .collect();
        if oversized.is_empty() {
            complete = true;
            break;
        }
        if cdt.num_vertices() + oversized.len() > settings.max_vertices {
            return Err("Delaunay area refinement exceeds vertex budget".into());
        }
        for p in oversized {
            let p = spade::mitigate_underflow(p);
            cdt.insert(p).map_err(|e| e.to_string())?;
        }
    }
    if !complete {
        return Err("Delaunay refinement did not satisfy the requested area bound".into());
    }

    // Recover every atomic edge chain topologically in O(|V| + |E_atomic|) before face removal.
    let mut raw_atomic_chains: Vec<Vec<usize>> = Vec::with_capacity(arrangement.edges.len());
    for e in &arrangement.edges {
        raw_atomic_chains.push(walk_constrained_edge(
            &cdt,
            arr_handles[e.u],
            arr_handles[e.v],
        )?);
    }

    // Filter faces by post-arrangement material membership and compact vertices.
    let raw_faces: Vec<[usize; 3]> = cdt
        .inner_faces()
        .filter(|f| classifier.is_material(*f))
        .map(|f| f.vertices().map(|v| v.index()))
        .collect();
    let used: BTreeSet<usize> = raw_faces.iter().flatten().copied().collect();
    let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
    let mut uv: Vec<DVec2> = Vec::with_capacity(used.len());
    for v in cdt.vertices() {
        let idx = v.index();
        if used.contains(&idx) {
            remap.insert(idx, uv.len());
            if let Some(&arr_idx) = handle_to_arr.get(&idx) {
                // Preserve exact material coordinates for arrangement vertices (bit-identical
                // outer/hole contour vertices and exact analytical intersections).
                uv.push(arrangement.vertices[arr_idx].pos);
            } else {
                let p = v.position();
                uv.push(settings.material_point(DVec2::new(p.x, p.y)));
            }
        }
    }
    let mut faces: Vec<[usize; 3]> = raw_faces
        .into_iter()
        .map(|f| f.map(|i| remap[&i]))
        .collect();

    let mut atomic_chains: Vec<Vec<usize>> = Vec::with_capacity(raw_atomic_chains.len());
    for chain in raw_atomic_chains {
        let mut mapped = Vec::with_capacity(chain.len());
        for cdt_v in chain {
            let &uv_idx = remap
                .get(&cdt_v)
                .ok_or_else(|| "Missing internal constraint segment".to_string())?;
            mapped.push(uv_idx);
        }
        atomic_chains.push(mapped);
    }

    let mut junction_vertices: BTreeSet<usize> = BTreeSet::new();
    for &arr_v in &arrangement.junction_vertices {
        let cdt_idx = arr_handles[arr_v].index();
        if let Some(&uv_idx) = remap.get(&cdt_idx) {
            junction_vertices.insert(uv_idx);
        }
    }

    // Finer zones (Rivara longest-edge bisection): record edge splits and expand atomic chains.
    if !settings.refine.is_empty() {
        let zones: Vec<Zone> = settings.refine.iter().map(Zone::new).collect();
        let mut splits: HashMap<(usize, usize), usize> = HashMap::new();
        refine_longest_edge_with_splits(
            &mut uv,
            &mut faces,
            |t| {
                let centre = (t[0] + t[1] + t[2]) / 3.;
                let longest = (0..3)
                    .map(|k| t[k].distance(t[(k + 1) % 3]))
                    .fold(0., f64::max);
                zones
                    .iter()
                    .any(|z| longest > z.edge_m * (1. + 1e-9) && z.contains(centre))
            },
            settings.max_vertices,
            Some(&mut splits),
        )?;
        if !splits.is_empty() {
            for chain in &mut atomic_chains {
                let mut expanded = Vec::with_capacity(chain.len());
                expanded.push(chain[0]);
                for pair in chain.windows(2) {
                    expand_split_edge(pair[0], pair[1], &splits, &mut expanded);
                }
                *chain = expanded;
            }
        }
    }

    let mut boundaries: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, dir_edges) in arrangement.outer_chains.iter().enumerate() {
        let chain =
            assemble_atomic_chain(dir_edges, &atomic_chains, "Missing refined contour edge")?;
        boundaries.insert(names[i].clone(), chain);
    }
    for (h, hole_chains) in arrangement.hole_chains.iter().enumerate() {
        for (k, dir_edges) in hole_chains.iter().enumerate() {
            let chain = assemble_atomic_chain(
                dir_edges,
                &atomic_chains,
                "Missing internal constraint segment",
            )?;
            boundaries.insert(arrangement.hole_edge_names[h][k].clone(), chain);
        }
    }
    for (l, dir_edges) in arrangement.line_chains.iter().enumerate() {
        let chain = assemble_atomic_chain(
            dir_edges,
            &atomic_chains,
            "Missing internal constraint segment",
        )?;
        boundaries.insert(arrangement.line_ids[l].clone(), chain);
    }

    let contour = TriangulatedContour {
        uv,
        faces,
        boundaries,
        junction_vertices,
    };
    if let Some((verts, tri)) = collect_degenerate_material_vertices(&contour, true) {
        return Err(format_degenerate_triangle_error(
            &verts,
            tri,
            &contour.uv,
            atomic_chains.iter().enumerate().flat_map(|(e_idx, chain)| {
                arrangement.edges[e_idx]
                    .provenance
                    .iter()
                    .map(move |&prov| (arrangement.semantic_name(prov), chain.as_slice()))
            }),
        ));
    }
    Ok(contour)
}

/// Unmodified legacy triangulation path for boundary-only and legacy-disjoint domains
/// (preserves bit-identical meshes for every valid v0.2.8 file).
pub(crate) fn triangulate_domain_legacy(
    points: &[DVec2],
    names: &[String],
    holes: &[super::domain::Hole],
    lines: &[super::domain::InternalLine],
    settings: &MeshingSettings,
) -> Result<TriangulatedContour, String> {
    triangulate_domain_legacy_inner(points, names, names, holes, lines, settings)
}

fn point_to_seg_dist(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-30 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn segs_cross_or_touch(a: DVec2, b: DVec2, c: DVec2, d: DVec2, tol: f64) -> bool {
    if point_to_seg_dist(a, c, d) <= tol
        || point_to_seg_dist(b, c, d) <= tol
        || point_to_seg_dist(c, a, b) <= tol
        || point_to_seg_dist(d, a, b) <= tol
    {
        return true;
    }
    let cross = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let c1 = cross(a, b, c);
    let c2 = cross(a, b, d);
    let c3 = cross(c, d, a);
    let c4 = cross(c, d, b);
    ((c1 > 0.0 && c2 < 0.0) || (c1 < 0.0 && c2 > 0.0))
        && ((c3 > 0.0 && c4 < 0.0) || (c3 < 0.0 && c4 > 0.0))
}

fn triangulate_domain_legacy_inner(
    points: &[DVec2],
    names: &[String],
    outer_semantic_names: &[String],
    holes: &[super::domain::Hole],
    lines: &[super::domain::InternalLine],
    settings: &MeshingSettings,
) -> Result<TriangulatedContour, String> {
    settings.validate()?;
    let metric: Vec<_> = points.iter().map(|p| settings.to_metric(*p)).collect();
    let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
    let mut handles = vec![];
    let mut handle_owner = vec![];
    for i in 0..points.len() {
        let a = metric[i];
        let b = metric[(i + 1) % points.len()];
        let count = a.distance(b).ceil().max(1.0) as usize;
        if handles.len().saturating_add(count) > settings.max_vertices {
            return Err("Contour exceeds meshing vertex budget".into());
        }
        for k in 0..count {
            let p = a.lerp(b, k as f64 / count as f64);
            handles.push(
                cdt.insert(Point2::new(p.x, p.y))
                    .map_err(|e| e.to_string())?,
            );
            handle_owner.push(i);
        }
    }
    for i in 0..handles.len() {
        let u = handles[i];
        let v = handles[(i + 1) % handles.len()];
        if u == v || !cdt.can_add_constraint(u, v) {
            let name_of = |idx: usize| -> &str {
                outer_semantic_names
                    .get(idx)
                    .or_else(|| names.get(idx))
                    .map(String::as_str)
                    .unwrap_or("")
            };
            let mut conflicting: BTreeSet<&str> = BTreeSet::new();
            let curr = name_of(handle_owner[i]);
            if !curr.is_empty() {
                conflicting.insert(curr);
            }
            let pu = cdt.vertex(u).position();
            let pv = cdt.vertex(v).position();
            let du = DVec2::new(pu.x, pu.y);
            let dv = DVec2::new(pv.x, pv.y);
            for k in 0..i {
                let hk0 = handles[k];
                let hk1 = handles[(k + 1) % handles.len()];
                let pk0 = cdt.vertex(hk0).position();
                let pk1 = cdt.vertex(hk1).position();
                let a = DVec2::new(pk0.x, pk0.y);
                let b = DVec2::new(pk1.x, pk1.y);
                let shares = u == hk0 || u == hk1 || v == hk0 || v == hk1;
                let hits = if shares {
                    let other_uv = if u == hk0 || u == hk1 { dv } else { du };
                    let other_k = if hk0 == u || hk0 == v { b } else { a };
                    point_to_seg_dist(other_uv, a, b) <= 1e-6
                        || point_to_seg_dist(other_k, du, dv) <= 1e-6
                } else {
                    segs_cross_or_touch(du, dv, a, b, 1e-6)
                };
                if hits {
                    let kn = name_of(handle_owner[k]);
                    if !kn.is_empty() {
                        conflicting.insert(kn);
                    }
                }
            }
            // Also check any outer vertex (such as a reflex corner) lying inside (u, v).
            for (k, &h) in handles.iter().enumerate() {
                if h == u || h == v {
                    continue;
                }
                let ph = cdt.vertex(h).position();
                if point_to_seg_dist(DVec2::new(ph.x, ph.y), du, dv) <= 1e-6 {
                    let prev_idx = (k + handles.len() - 1) % handles.len();
                    for idx in [handle_owner[prev_idx], handle_owner[k]] {
                        let kn = name_of(idx);
                        if !kn.is_empty() {
                            conflicting.insert(kn);
                        }
                    }
                }
            }
            let list = conflicting
                .into_iter()
                .map(|n| format!("'{n}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(if list.is_empty() {
                "Intersecting or degenerate outer contour constraints".into()
            } else {
                format!("Intersecting or degenerate outer contour constraints ({list})")
            });
        }
        cdt.add_constraint(u, v);
    }
    let mut paths: Vec<(String, Vec<DVec2>)> = vec![];
    for hole in holes {
        for (i, name) in hole.edges.iter().enumerate() {
            paths.push((
                name.clone(),
                vec![hole.points[i], hole.points[(i + 1) % hole.points.len()]],
            ));
        }
    }
    for line in lines {
        paths.push((line.id.clone(), line.samples()?));
    }
    for (path_name, path) in &paths {
        for pair in path.windows(2) {
            let a = settings.to_metric(pair[0]);
            let b = settings.to_metric(pair[1]);
            let count = a.distance(b).ceil().max(1.) as usize;
            if cdt.num_vertices().saturating_add(count.saturating_add(1)) > settings.max_vertices {
                return Err("Internal constraints exceed meshing vertex budget".into());
            }
            let mut previous = None;
            for k in 0..=count {
                // Keep shared endpoints bit-identical; rounded lerp(1) can
                // otherwise create a near-duplicate constraint vertex.
                let q = if k == count {
                    b
                } else {
                    a.lerp(b, k as f64 / count as f64)
                };
                let next = cdt
                    .insert(Point2::new(q.x, q.y))
                    .map_err(|e| e.to_string())?;
                if let Some(prev) = previous {
                    if prev == next || !cdt.can_add_constraint(prev, next) {
                        return Err(format!(
                            "Intersecting or degenerate material constraints ('{path_name}')"
                        ));
                    }
                    cdt.add_constraint(prev, next);
                }
                previous = Some(next);
            }
        }
    }
    let legacy = holes.is_empty() && lines.is_empty();
    if !legacy {
        // The material boundary must not nearly coincide with the hull during
        // full-domain refinement. Rotated/rounded collinear samples otherwise
        // form vanishing angles between hull and constraints and cause runaway
        // encroachment. An external frame separates them without moving cloth.
        if cdt.num_vertices().saturating_add(4) > settings.max_vertices {
            return Err("Domain frame exceeds meshing vertex budget".into());
        }
        let lo = metric
            .iter()
            .copied()
            .fold(DVec2::splat(f64::INFINITY), DVec2::min)
            - DVec2::splat(2.);
        let hi = metric
            .iter()
            .copied()
            .fold(DVec2::splat(f64::NEG_INFINITY), DVec2::max)
            + DVec2::splat(2.);
        for p in [lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)] {
            cdt.insert(Point2::new(p.x, p.y))
                .map_err(|e| e.to_string())?;
        }
    }
    if settings.quads {
        seed_grid(&mut cdt, points, &metric, holes, &paths, settings)?;
    }
    // Squares of the grid split into two triangles of half a unit each; free triangles stay
    // within the equilateral bound.
    let max_area = if settings.quads {
        0.5 * (1.0 + 1e-9)
    } else {
        3.0_f64.sqrt() / 4.0
    };
    let material_face = |p: [Point2<f64>; 3]| {
        if legacy {
            return true;
        }
        let q = settings.material_point(DVec2::new(
            (p[0].x + p[1].x + p[2].x) / 3.,
            (p[0].y + p[1].y + p[2].y) / 3.,
        ));
        super::domain::inside(q, points)
            && !holes.iter().any(|h| super::domain::inside(q, &h.points))
    };
    let mut dcel = super::legacy_refine::LegacyDcel::from_spade_cdt(&cdt)?;
    let mut excluded = BTreeSet::new();
    let mut complete = false;
    for _ in 0..8 {
        // Run legacy refinement through our faithful copy of Spade 2.15.1's `refine` so every
        // panel that does not panic in Spade stays bit-identical, while non-finite or invalid
        // circumcenters return `Err` at the exact locate/insertion site instead of panicking.
        let result = dcel.refine(
            legacy,
            max_area,
            AngleLimit::from_deg(settings.min_angle_degrees),
            settings.max_vertices.saturating_sub(dcel.num_vertices()),
        )?;
        if !result.refinement_complete {
            return Err(format!(
                "Delaunay refinement incomplete at {} / {} vertices; increase target size or budget",
                dcel.num_vertices(),
                settings.max_vertices
            ));
        }
        excluded = result.excluded_faces;
        // A refinement pass can leave newly formed triangles over the requested
        // area. Check the actual postcondition and seed their centroids explicitly.
        let oversized: Vec<_> = (1..dcel.num_all_faces())
            .filter_map(|f| {
                if excluded.contains(&f) {
                    return None;
                }
                let p = dcel.face_positions(f)?;
                if !material_face(p) || dcel.face_area(f)? <= max_area * (1.0 + 1e-10) {
                    return None;
                }
                Some(Point2::new(
                    (p[0].x + p[1].x + p[2].x) / 3.0,
                    (p[0].y + p[1].y + p[2].y) / 3.0,
                ))
            })
            .collect();
        if oversized.is_empty() {
            complete = true;
            break;
        }
        if dcel.num_vertices() + oversized.len() > settings.max_vertices {
            return Err("Delaunay area refinement exceeds vertex budget".into());
        }
        for p in oversized {
            dcel.insert(p)?;
        }
    }
    if !complete {
        return Err("Delaunay refinement did not satisfy the requested area bound".into());
    }
    let raw_faces: Vec<[usize; 3]> = (1..dcel.num_all_faces())
        .filter_map(|f| {
            if excluded.contains(&f) {
                return None;
            }
            let p = dcel.face_positions(f)?;
            material_face(p).then(|| dcel.face_vertices(f)).flatten()
        })
        .collect();
    let used: BTreeSet<_> = raw_faces.iter().flatten().copied().collect();
    let mut remap = BTreeMap::new();
    let mut uv = vec![];
    for (v_idx, p) in dcel.vertex_positions().enumerate() {
        if used.contains(&v_idx) {
            remap.insert(v_idx, uv.len());
            uv.push(settings.material_point(DVec2::new(p.x, p.y)));
        }
    }
    let mut faces: Vec<[usize; 3]> = raw_faces
        .into_iter()
        .map(|f| f.map(|i| remap[&i]))
        .collect();
    // Finer zones: split there, before the named edges are recovered, so their new points on
    // outlines and lines join those edges.
    if !settings.refine.is_empty() {
        let zones: Vec<Zone> = settings.refine.iter().map(Zone::new).collect();
        refine_longest_edge(
            &mut uv,
            &mut faces,
            |t| {
                let centre = (t[0] + t[1] + t[2]) / 3.;
                let longest = (0..3)
                    .map(|k| t[k].distance(t[(k + 1) % 3]))
                    .fold(0., f64::max);
                zones
                    .iter()
                    .any(|z| longest > z.edge_m * (1. + 1e-9) && z.contains(centre))
            },
            settings.max_vertices,
        )?;
    }
    let mut boundaries = BTreeMap::new();
    for i in 0..points.len() {
        let a = points[i];
        let d = points[(i + 1) % points.len()] - a;
        let mut edge: Vec<_> = uv
            .iter()
            .enumerate()
            .filter_map(|(j, p)| {
                let t = (*p - a).dot(d) / d.length_squared();
                ((-1e-9..=1.0 + 1e-9).contains(&t) && (*p - a - t * d).length() < 1e-9)
                    .then_some((t, j))
            })
            .collect();
        edge.sort_by(|a, b| a.0.total_cmp(&b.0));
        if edge.len() < 2 {
            return Err("Missing refined contour edge".into());
        }
        boundaries.insert(names[i].clone(), edge.into_iter().map(|(_, j)| j).collect());
    }
    for (name, path) in paths {
        let mut chain = vec![];
        for pair in path.windows(2) {
            let (a, d) = (pair[0], pair[1] - pair[0]);
            let mut edge: Vec<_> = uv
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let t = (*p - a).dot(d) / d.length_squared();
                    ((-1e-9..=1. + 1e-9).contains(&t) && (*p - a - t * d).length() < 1e-9)
                        .then_some((t, i))
                })
                .collect();
            edge.sort_by(|a, b| a.0.total_cmp(&b.0));
            if edge.len() < 2 {
                return Err("Missing internal constraint segment".into());
            }
            let ids: Vec<_> = edge.into_iter().map(|(_, i)| i).collect();
            if chain.is_empty() {
                chain.extend(ids);
            } else {
                if chain.last() != ids.first() {
                    return Err("Disconnected internal constraint".into());
                }
                chain.extend_from_slice(&ids[1..]);
            }
        }
        boundaries.insert(name, chain);
    }
    Ok(TriangulatedContour {
        uv,
        faces,
        boundaries,
        junction_vertices: BTreeSet::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_in_circumcircle_exact_near_cocircular_and_large_offset() {
        // Unit circle centered at (0, 0): v1=(1,0), v2=(0,1), v3=(-1,0) is CCW.
        let v1 = Point2::new(1.0, 0.0);
        let v2 = Point2::new(0.0, 1.0);
        let v3 = Point2::new(-1.0, 0.0);
        assert!(!in_circumcircle_ccw(v1, v2, v3, Point2::new(0.0, -1.0)));
        assert!(in_circumcircle_ccw(
            v1,
            v2,
            v3,
            Point2::new(0.0, (-1.0_f64).next_up())
        ));
        assert!(!in_circumcircle_ccw(
            v1,
            v2,
            v3,
            Point2::new(0.0, (-1.0_f64).next_down())
        ));

        // Large-offset near-cocircular configuration where plain f64 determinant cancels out:
        // circle centered at (1e5, 1e5) with radius 1.0.
        let c = 1e5_f64;
        let a = Point2::new(c + 1.0, c);
        let b = Point2::new(c, c + 1.0);
        let d = Point2::new(c - 1.0, c);
        let on_circle = Point2::new(c, c - 1.0);
        let just_inside = Point2::new(c, (c - 1.0).next_up());
        let just_outside = Point2::new(c, (c - 1.0).next_down());
        assert!(!in_circumcircle_ccw(a, b, d, on_circle));
        assert!(in_circumcircle_ccw(a, b, d, just_inside));
        assert!(!in_circumcircle_ccw(a, b, d, just_outside));
        assert!(!in_circumcircle_ccw_exact(a, b, d, on_circle));
        assert!(in_circumcircle_ccw_exact(a, b, d, just_inside));
        assert!(!in_circumcircle_ccw_exact(a, b, d, just_outside));

        // Extreme small coordinates (exact power-of-two rescaling path).
        let s = 1e-40_f64;
        let sa = Point2::new(s, 0.0);
        let sb = Point2::new(0.0, s);
        let sc = Point2::new(-s, 0.0);
        assert!(!in_circumcircle_ccw(sa, sb, sc, Point2::new(0.0, -s)));
        assert!(in_circumcircle_ccw(sa, sb, sc, Point2::new(0.0, -0.5 * s)));
        assert!(!in_circumcircle_ccw(sa, sb, sc, Point2::new(0.0, -1.5 * s)));
    }

    #[test]
    fn slab_polygon_winding_matches_direct_scan() {
        let n = 500usize;
        let poly: Vec<DVec2> = (0..n)
            .map(|i| {
                let t = std::f64::consts::TAU * (i as f64) / (n as f64);
                let r = 0.25 + 0.05 * (5.0 * t).sin();
                DVec2::new(r * t.cos(), r * t.sin())
            })
            .collect();
        let bb = poly_aabb(&poly);
        let slab = SlabPolygon::new(&poly, bb);
        assert!(slab.slabs.is_some());
        for ix in 0..32 {
            for iy in 0..32 {
                let q = DVec2::new(
                    bb.0.x + (bb.1.x - bb.0.x) * (ix as f64 + 0.5) / 32.0,
                    bb.0.y + (bb.1.y - bb.0.y) * (iy as f64 + 0.5) / 32.0,
                );
                assert_eq!(slab.winding_number(q), winding_number(q, &poly));
            }
        }
    }

    #[test]
    fn slab_polygon_subnormal_span_falls_back_without_overflow() {
        let poly: Vec<DVec2> = (0..33)
            .map(|i| {
                let t = std::f64::consts::TAU * (i as f64) / 33.0;
                DVec2::new(0.1 * t.cos(), 1e-310 * (1.0 + t.sin()))
            })
            .collect();
        let bb = poly_aabb(&poly);
        let slab = SlabPolygon::new(&poly, bb);
        assert!(slab.slabs.is_none());
        for q in [
            DVec2::new(0.0, 1e-310),
            DVec2::new(0.2, 1e-310),
            DVec2::new(0.0, 0.0),
        ] {
            assert_eq!(slab.winding_number(q), winding_number(q, &poly));
        }
    }
}
