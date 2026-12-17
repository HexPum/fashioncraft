//! Named material contours, holes and internal sewing paths.
use super::markings::{CornerTreatment, Notch};
use super::meshing::{self, MeshingSettings};
use crate::model::{Hinge, Material, Mesh, Triangle};
use glam::{DMat2, DVec2};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolygonPattern {
    /// Counterclockwise in the numerical (u,v) plane; v is displayed downward.
    pub points: Vec<DVec2>,
    /// Name of the directed edge i -> (i+1)%n; names survive refinement.
    pub edges: Vec<String>,
    pub subdivisions: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meshing: Option<MeshingSettings>,
    /// Two cubic control points per named edge; absent entries are straight.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub curves: BTreeMap<String, [DVec2; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<super::domain::Hole>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<super::domain::InternalLine>,
    /// Required length of each named boundary, keyed by the stable boundary
    /// identifier, in metres. A target is a 2D specification to compare against;
    /// it is never enforced while loading a document and never touches the 3D
    /// side. Empty maps serialise to nothing, so historical files are unchanged.
    #[serde(
        default,
        deserialize_with = "deserialize_target_lengths",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub target_lengths: BTreeMap<String, f64>,
    /// Per-boundary seam allowance in metres, keyed by the stable boundary id.
    /// Draft data only: the cutting contour is derived on demand and never enters
    /// the mesh, the masses or the solver. Empty maps serialise to nothing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_allowances: BTreeMap<String, f64>,
    /// Notches keyed by the stable boundary id, each with a position along the
    /// sampled arclength. Draft data only, like `seam_allowances`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub notches: BTreeMap<String, Vec<Notch>>,
    /// Per-corner seam-allowance finish keyed by the outgoing boundary edge id.
    /// Absent entries use [`CornerTreatment::Miter`]; empty maps serialize to nothing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub corner_treatments: BTreeMap<String, CornerTreatment>,
}
/// Tolerant reader for stored targets. A hand-edited file can hold `null` (what a
/// non-finite float serialises to) or another unusable value. Those become `NaN`
/// so `target_length` ignores them and `target_diagnostics` reports them, instead
/// of failing the whole document load.
fn deserialize_target_lengths<'de, D>(deserializer: D) -> Result<BTreeMap<String, f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    #[allow(dead_code)]
    enum Raw {
        Number(f64),
        Text(String),
        Bool(bool),
        List(Vec<Raw>),
        Map(BTreeMap<String, Raw>),
        Null,
    }
    Ok(BTreeMap::<String, Raw>::deserialize(deserializer)?
        .into_iter()
        .map(|(edge, raw)| {
            (
                edge,
                match raw {
                    Raw::Number(value) => value,
                    _ => f64::NAN,
                },
            )
        })
        .collect())
}
pub struct MeshedPolygon {
    pub mesh: Mesh,
    pub boundaries: BTreeMap<String, Vec<usize>>,
    /// Compacted `mesh.uv` vertex indices that are interior crossings or T-junctions involving
    /// an internal line (empty on legacy Fast Path A/B panels).
    pub junction_vertices: BTreeSet<usize>,
}
fn cross(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b - a).perp_dot(c - a)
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
    cross(a, b, c) * cross(a, b, d) <= eps * eps && cross(c, d, a) * cross(c, d, b) <= eps * eps
}
pub(crate) struct ValidatedOutline {
    points: Vec<DVec2>,
    segments: Vec<String>,
    owner_names: Vec<String>,
    owners: Vec<usize>,
    domain: super::domain::ValidatedDomain,
}
impl PolygonPattern {
    /// Structural outer-contour preconditions shared by `build` and by the
    /// public marking helpers. A hand-edited polygon can reach
    /// `cutting_contour`, `named_boundary` or `closed_boundary` without ever
    /// compiling, so those entrypoints must reject a mismatched point/edge list
    /// here rather than index it.
    pub(crate) fn validate_outer_structure(&self) -> Result<(), String> {
        let n = self.points.len();
        if !(3..=4096).contains(&n)
            || self.edges.len() != n
            || self.points.iter().any(|p| !p.is_finite())
        {
            return Err(
                "Polygon outline requires 3..=4096 finite points and one edge name per point"
                    .into(),
            );
        }
        Ok(())
    }

    pub fn edge_points(&self, i: usize) -> Result<Vec<DVec2>, String> {
        if !(3..=4096).contains(&self.points.len()) || self.edges.len() != self.points.len() {
            return Err(
                "Polygon outline requires 3..=4096 points and one edge name per point".into(),
            );
        }
        let a = *self
            .points
            .get(i)
            .ok_or_else(|| format!("Boundary edge {i} is outside the outline"))?;
        let b = self.points[(i + 1) % self.points.len()];
        let name = self
            .edges
            .get(i)
            .ok_or_else(|| format!("Boundary edge {i} has no name"))?;
        if let Some([c, d]) = self.curves.get(name) {
            super::curves::flatten([a, *c, *d, b], super::curves::FLATNESS_M)
        } else {
            Ok(vec![a, b])
        }
    }
    pub fn meshing_settings(&self) -> MeshingSettings {
        self.meshing.clone().unwrap_or_else(|| MeshingSettings {
            target_edge_m: 0.1 / 2.0_f64.powi(self.subdivisions as i32),
            ..Default::default()
        })
    }
    /// Stored target for a named boundary, when it is a usable specification.
    /// Unknown boundaries, non-finite values and non-positive values are treated
    /// as "no target", so a hand-edited file cannot leak a bad number into a
    /// readout or into geometry.
    pub fn target_length(&self, edge: &str) -> Option<f64> {
        if !self.edges.iter().any(|name| name == edge) {
            return None;
        }
        self.target_lengths
            .get(edge)
            .copied()
            .filter(|value| value.is_finite() && *value > 0.)
    }
    /// Reports every stored target that is not a usable specification: an
    /// unknown boundary, a non-finite value or a non-positive value. Readouts
    /// treat those entries as absent instead of trusting them.
    pub fn target_diagnostics(&self) -> Vec<String> {
        self.target_lengths
            .iter()
            .filter(|(edge, value)| {
                !self.edges.iter().any(|name| name == *edge) || !value.is_finite() || **value <= 0.
            })
            .map(|(edge, value)| format!("Ignored target length for boundary {edge}: {value}"))
            .collect()
    }
    /// Validate outer contour structure, names, curves, markings, flatness, simplicity,
    /// signed area, holes, and internal lines — everything `build` checks before meshing.
    pub(crate) fn validate_for_build(&self) -> Result<ValidatedOutline, String> {
        let n = self.points.len();
        if !(3..=4096).contains(&n)
            || self.edges.len() != n
            || self.subdivisions > 4
            || self.points.iter().any(|p| !p.is_finite())
        {
            return Err(
                "Polygon requires 3..4096 points, one edge name per point and 0..4 subdivisions"
                    .into(),
            );
        }
        let mut names = BTreeSet::new();
        for name in &self.edges {
            if name.is_empty()
                || name.len() > 80
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                || !names.insert(name)
            {
                return Err("Invalid/duplicate polygon edge name".into());
            }
        }
        if self
            .curves
            .iter()
            .any(|(name, points)| !names.contains(name) || points.iter().any(|p| !p.is_finite()))
        {
            return Err("Invalid Bézier edge name or control point".into());
        }
        self.validate_markings()?;
        let mut points = vec![];
        let mut segments = vec![];
        let mut owners = vec![];
        for i in 0..n {
            let samples = self.edge_points(i)?;
            for (j, p) in samples[..samples.len() - 1].iter().enumerate() {
                points.push(*p);
                segments.push(format!("@part_{i}_{j}"));
                owners.push(i);
            }
            if points.len() > 4096 {
                return Err("Contour subdivision budget exceeded".into());
            }
        }
        let n = points.len();
        let mut area = 0.0;
        for i in 0..n {
            let (a, b) = (points[i], points[(i + 1) % n]);
            area += a.perp_dot(b) * 0.5;
            if a.distance(b) < 1e-6 {
                return Err(format!(
                    "Zero-length polygon edge ('{}')",
                    self.edges[owners[i]]
                ));
            }
            for j in i + 1..n {
                if j == i + 1 || (i == 0 && j == n - 1) {
                    continue;
                }
                if intersects(a, b, points[j], points[(j + 1) % n]) {
                    let ea = &self.edges[owners[i]];
                    let eb = &self.edges[owners[j]];
                    let names = if ea == eb {
                        format!("'{ea}'")
                    } else if ea <= eb {
                        format!("'{ea}', '{eb}'")
                    } else {
                        format!("'{eb}', '{ea}'")
                    };
                    return Err(format!("Self-intersecting polygon ({names})"));
                }
            }
        }
        if area <= 1e-8 {
            return Err("Polygon must have positive signed area in (u,v)".into());
        }
        let owner_names: Vec<String> = owners.iter().map(|&i| self.edges[i].clone()).collect();
        let settings = self.meshing_settings();
        let domain = super::domain::validate_and_arrange_raw(
            &points,
            &self.edges,
            &owner_names,
            &self.holes,
            &self.lines,
            &settings,
        )?;
        Ok(ValidatedOutline {
            points,
            segments,
            owner_names,
            owners,
            domain,
        })
    }
    /// Run the exact geometric validation performed by [`Self::build`] prior to triangulation,
    /// returning the flattened outer contour.
    ///
    /// Note: for `LegacyDisjointWithFallback` panels (`<= 10 µm` disjoint near-misses),
    /// `validate_geometry` intentionally defers fallback planar-arrangement construction to
    /// [`Self::build`] / `GarmentTemplate::compile` so panels accepted by the legacy triangulator
    /// remain zero-overhead and bit-identical to v0.2.8. All authoring commands in
    /// `authoring::apply` run full compilation (`template.compile()`) before committing.
    pub fn validate_geometry(&self) -> Result<Vec<DVec2>, String> {
        self.validate_for_build().map(|v| v.points)
    }
    /// Internal test helper reporting which domain validation / meshing path `build` takes.
    #[doc(hidden)]
    pub fn domain_validation_kind(&self) -> Result<&'static str, String> {
        let validated = self.validate_for_build()?;
        if self.holes.is_empty() && self.lines.is_empty() {
            return Ok("boundary_only");
        }
        Ok(match validated.domain {
            super::domain::ValidatedDomain::LegacyDisjoint => "legacy_disjoint",
            super::domain::ValidatedDomain::LegacyDisjointWithFallback { .. } => {
                "legacy_disjoint_with_fallback"
            }
            super::domain::ValidatedDomain::Arranged(_) => "arranged",
        })
    }
    /// Internal test helper invoking the unmodified legacy triangulator directly for
    /// cross-platform bit-identity checks without arrangement fallback.
    #[doc(hidden)]
    pub fn build_legacy_direct(&self, m: &Material) -> Result<MeshedPolygon, String> {
        m.validate()?;
        let ValidatedOutline {
            points,
            segments,
            owners,
            ..
        } = self.validate_for_build()?;
        let settings = self.meshing_settings();
        let contour = meshing::triangulate_domain_legacy(
            &points,
            &segments,
            &self.holes,
            &self.lines,
            &settings,
        )?;
        self.assemble_meshed_polygon(m, &segments, &owners, contour)
    }
    pub fn build(&self, m: &Material) -> Result<MeshedPolygon, String> {
        self.build_with_ogc_fallback(m, true)
            .map(|(built, _)| built)
    }
    /// Internal compilation helper returning `(built, used_ogc_arrangement_rescue)`.
    ///
    /// When `allow_ogc_arrangement_rescue` is `true`, a `LegacyDisjointWithFallback` panel whose
    /// legacy mesh compiles (`area > 1e-14`) yet fails OGC tries the arrangement and uses it if
    /// it succeeds (`used_ogc_arrangement_rescue = true`), falling back to legacy if the
    /// arrangement fails. When `false` (garment-level retry), such panels keep the legacy mesh.
    pub(crate) fn build_with_ogc_fallback(
        &self,
        m: &Material,
        allow_ogc_arrangement_rescue: bool,
    ) -> Result<(MeshedPolygon, bool), String> {
        m.validate()?;
        let ValidatedOutline {
            points,
            segments,
            owner_names,
            owners,
            domain,
        } = self.validate_for_build()?;
        let settings = self.meshing_settings();
        let (contour, used_ogc_fallback) = if self.holes.is_empty() && self.lines.is_empty() {
            (
                meshing::triangulate_boundary_only(&points, &segments, &owner_names, &settings)?,
                false,
            )
        } else {
            meshing::triangulate_validated_with_ogc_fallback(
                &points,
                &segments,
                &owner_names,
                &self.holes,
                &self.lines,
                &settings,
                domain,
                allow_ogc_arrangement_rescue,
            )?
        };
        let built = self.assemble_meshed_polygon(m, &segments, &owners, contour)?;
        Ok((built, used_ogc_fallback))
    }
    fn assemble_meshed_polygon(
        &self,
        m: &Material,
        segments: &[String],
        owners: &[usize],
        contour: meshing::TriangulatedContour,
    ) -> Result<MeshedPolygon, String> {
        let meshing::TriangulatedContour {
            uv,
            faces,
            boundaries: parts,
            junction_vertices,
        } = contour;
        let mut boundaries = BTreeMap::<String, Vec<usize>>::new();
        for (part, &owner) in segments.iter().zip(owners) {
            let chain = boundaries.entry(self.edges[owner].clone()).or_default();
            let ids = &parts[part];
            if chain.is_empty() {
                chain.extend_from_slice(ids);
            } else {
                if chain.last() != ids.first() {
                    return Err("Disconnected curved boundary".into());
                }
                chain.extend_from_slice(&ids[1..]);
            }
        }
        for hole in &self.holes {
            for name in &hole.edges {
                boundaries.insert(name.clone(), parts[name].clone());
            }
        }
        for line in &self.lines {
            boundaries.insert(line.id.clone(), parts[&line.id].clone());
        }
        let count = uv.len();
        let mut mesh = Mesh {
            uv,
            triangles: vec![],
            hinges: vec![],
            rest_area: vec![0.0; count],
            masses: vec![0.0; count],
            pins: vec![None; count],
        };
        let mut edges = BTreeMap::<(usize, usize), (usize, f64)>::new();
        for vertices in faces {
            let rest = vertices.map(|i| mesh.uv[i]);
            let dm = DMat2::from_cols(rest[1] - rest[0], rest[2] - rest[0]);
            let area = dm.determinant() * 0.5;
            if area <= 1e-14 {
                let verts = BTreeSet::from(vertices);
                return Err(meshing::format_degenerate_triangle_error(
                    &verts,
                    vertices,
                    &mesh.uv,
                    boundaries.iter().map(|(k, v)| (k.as_str(), v.as_slice())),
                ));
            }
            for i in vertices {
                mesh.rest_area[i] += area / 3.0;
            }
            let [a, b, c] = vertices;
            for (a, b, c) in [(a, b, c), (b, c, a), (c, a, b)] {
                let key = (a.min(b), a.max(b));
                if let Some((d, other_area)) = edges.remove(&key) {
                    let e = mesh.uv[b] - mesh.uv[a];
                    mesh.hinges.push(Hinge {
                        vertices: [a, b, c, d],
                        weight: 3.0 * e.length_squared() / (area + other_area),
                        across: DVec2::new(-e.y, e.x).normalize(),
                        material: 0,
                        rest_angle: 0.,
                    });
                } else {
                    edges.insert(key, (c, area));
                }
            }
            mesh.triangles.push(Triangle {
                vertices,
                rest,
                inv_dm: dm.inverse(),
                area,
                material: 0,
            });
        }
        for i in 0..count {
            mesh.masses[i] = mesh.rest_area[i] * m.density;
        }
        Ok(MeshedPolygon {
            mesh,
            boundaries,
            junction_vertices,
        })
    }
}
