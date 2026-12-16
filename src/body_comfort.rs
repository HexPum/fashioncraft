//! Body comfort: the pressure a garment puts on the avatar, read from the OGC contact energy.
//!
//! For every avatar vertex `i` the module sums the normal contact reaction
//! `F_i = −∂E_contact/∂x_i` of the cloth–avatar contacts of an OGC detection at the current
//! drape (the same canonical contacts, radii and stiffness the VBD solver uses; see
//! `docs/ogc.md`), projects it on the avatar's vertex normal and divides it by the vertex's
//! tributary area `A_i = ⅓ Σ_{t∋i} area(t)`: `P_i = |F_i · n_i| / A_i`, in Pa.
//!
//! The raw field is smoothed over each vertex's one ring, area weighted, and rescaled so the
//! total normal force `Σ P̃_i A_i` equals `Σ P_i A_i` exactly. A [`ComfortTracker`] then keeps
//! an exponential moving average over completed steps (the worker clock, never the frame
//! clock), seeded with the static field on the first evaluation, after a reset or a new
//! drape, so a paused or loaded garment shows its true contact pressure at once.
//!
//! Limits: OGC is a penalty-like barrier, so this is a model estimate of interface pressure,
//! not a measurement, and it is no nonintersection guarantee. It has no friction share (only
//! the normal reaction), depends on mesh resolution like the contact law itself, and its
//! anatomical zones and comfort limits are design defaults to calibrate, not clinical data.
//! The module is pure CPU: no egui, no wgpu.
use crate::{
    avatar::SurfaceMesh,
    garment::CompiledGarment,
    model::State,
    ogc::{OgcSettings, OgcWorld},
};
use glam::DVec3;
use std::collections::{BTreeSet, HashMap};

/// Pascals in a kilopascal.
pub const PA_PER_KPA: f64 = 1000.;
/// Millimetres of mercury in a kilopascal.
pub const MMHG_PER_KPA: f64 = 7.50062;
/// The comfort limit with weight 1: today's check limit (2 kPa).
pub const REFERENCE_LIMIT_PA: f64 = 2000.;
/// How far from a hotspot a garment feature can be and still be its cause, metres.
pub const ATTRIBUTION_RADIUS_M: f64 = 0.015;
/// Default EMA factor per completed step (time constant about 3.5 steps).
pub const DEFAULT_EMA_ALPHA: f64 = 0.25;
/// A hotspot is shown from this discomfort ratio on…
pub const SHOW_RATIO: f64 = 1.05;
/// …and its vertices stay part of it down to this one (hysteresis band).
pub const HIDE_RATIO: f64 = 0.95;
/// Most hotspots a report ranks.
pub const MAX_HOTSPOTS: usize = 12;
/// Smallest pressure a loaded (below-limit) contact cluster needs to be listed, Pa.
const LOADED_FLOOR_PA: f64 = 100.;

/// Anatomical sensitivity zone of an avatar vertex. Limits are design defaults: w = 2 kPa ÷
/// limit, so weight 1 matches the reference limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Zone {
    NeckClavicle,
    Axilla,
    GroinInseam,
    BustChest,
    Waistline,
    IliacHip,
    UpperThigh,
    Glute,
    /// Every other region (arms, face, lower legs…).
    Other,
}

impl Zone {
    pub const ALL: [Zone; 9] = [
        Zone::NeckClavicle,
        Zone::Axilla,
        Zone::GroinInseam,
        Zone::BustChest,
        Zone::Waistline,
        Zone::IliacHip,
        Zone::UpperThigh,
        Zone::Glute,
        Zone::Other,
    ];
    /// Machine-readable identifier of this anatomical zone.
    pub fn id(self) -> &'static str {
        match self {
            Zone::NeckClavicle => "neck_clavicle",
            Zone::Axilla => "axilla",
            Zone::GroinInseam => "groin_inseam",
            Zone::BustChest => "bust_chest",
            Zone::Waistline => "waistline",
            Zone::IliacHip => "iliac_hip",
            Zone::UpperThigh => "upper_thigh",
            Zone::Glute => "glute",
            Zone::Other => "other",
        }
    }
    /// English name, as the inspector shows it.
    pub fn label(self) -> &'static str {
        match self {
            Zone::NeckClavicle => "Neck & clavicle",
            Zone::Axilla => "Axilla",
            Zone::GroinInseam => "Anterior groin & inseam",
            Zone::BustChest => "Bust / chest",
            Zone::Waistline => "Waistline",
            Zone::IliacHip => "Iliac crest / hip",
            Zone::UpperThigh => "Upper thigh",
            Zone::Glute => "Glute",
            Zone::Other => "Other",
        }
    }
    /// Comfort limit, Pa.
    pub fn limit_pa(self) -> f64 {
        match self {
            Zone::NeckClavicle | Zone::Axilla | Zone::GroinInseam => 1000.,
            Zone::BustChest => 1500.,
            Zone::Waistline => 2000.,
            Zone::IliacHip | Zone::Other => 2500.,
            Zone::UpperThigh => 3000.,
            Zone::Glute => 3500.,
        }
    }
    /// Sensitivity weight w = 2 kPa ÷ limit.
    pub fn weight(self) -> f64 {
        REFERENCE_LIMIT_PA / self.limit_pa()
    }
}

/// The garment feature a hotspot is attributed to. Only panel, boundary, seam and trim IDs:
/// never vertex or triangle indices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    Seam {
        seam: String,
    },
    /// An elastic or tape line on a panel.
    Elastic {
        panel: String,
    },
    Trim {
        trim: String,
        panel: String,
    },
    /// A free edge of a panel (a strap, a hem, a neckline).
    Edge {
        panel: String,
        boundary: String,
    },
    Membrane {
        panel: String,
    },
    Unknown,
}

impl Cause {
    /// "centre-seam", "front · neck-left", "Elastic on front".
    pub fn label(&self) -> String {
        match self {
            Cause::Seam { seam } => seam.clone(),
            Cause::Elastic { panel } => format!("{panel} · elastic"),
            Cause::Trim { trim, .. } => trim.clone(),
            Cause::Edge { panel, boundary } => format!("{panel} · {boundary}"),
            Cause::Membrane { panel } => panel.clone(),
            Cause::Unknown => "—".into(),
        }
    }
    /// What kind of feature: "Seam", "Elastic / line", "Trim / zipper", "Strap / edge",
    /// "Fabric membrane".
    pub fn kind_label(&self) -> &'static str {
        match self {
            Cause::Seam { .. } => "Seam",
            Cause::Elastic { .. } => "Elastic / line",
            Cause::Trim { .. } => "Trim / zipper",
            Cause::Edge { .. } => "Strap / edge",
            Cause::Membrane { .. } => "Fabric membrane",
            Cause::Unknown => "No garment feature",
        }
    }
    /// The panel to select for this cause, when it has one.
    pub fn panel(&self) -> Option<&str> {
        match self {
            Cause::Elastic { panel }
            | Cause::Trim { panel, .. }
            | Cause::Edge { panel, .. }
            | Cause::Membrane { panel } => Some(panel),
            Cause::Seam { .. } | Cause::Unknown => None,
        }
    }
    /// A concentrated (line) cause: seam, elastic, trim or edge.
    pub fn is_line(&self) -> bool {
        !matches!(self, Cause::Membrane { .. } | Cause::Unknown)
    }
}

/// A trim's footprint in world space, for attribution: its ID, its panel and points on it.
#[derive(Clone, Debug)]
pub struct TrimSite {
    pub id: String,
    pub panel: String,
    pub points: Vec<DVec3>,
}

/// A connected cluster of loaded avatar vertices.
#[derive(Clone, Debug)]
pub struct Hotspot {
    /// 95th percentile of the cluster's pressure, Pa.
    pub p95_pa: f64,
    /// Highest pressure in the cluster, Pa.
    pub peak_pa: f64,
    /// 95th percentile of the discomfort ratio D = P ÷ limit.
    pub ratio: f64,
    pub zone: Zone,
    /// Limit the ratio was taken against, Pa.
    pub limit_pa: f64,
    /// Where the pressure peaks, and the body's outward normal there.
    pub anchor: DVec3,
    pub normal: DVec3,
    /// Force-weighted centre of the cluster.
    pub centroid: DVec3,
    pub area_m2: f64,
    /// Normal force on the cluster, N.
    pub force_n: f64,
    pub cause: Cause,
    /// Above the zone limit (D ≥ 1.05 at its peak).
    pub over_limit: bool,
}

/// What the load split is weighted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShareBasis {
    /// Σ max(0, P − limit)·A: only load above the zone limits counts.
    #[default]
    Discomfort,
    /// Σ P·A: nothing is above a limit, so the plain normal load is split.
    Load,
    /// No contact at all.
    None,
}

/// One evaluation of the comfort field and what it amounts to.
#[derive(Clone, Debug, Default)]
pub struct ComfortReport {
    /// EMA pressure per avatar vertex, Pa (what the map shows).
    pub pressure_pa: Vec<f64>,
    /// This evaluation's smoothed pressure per avatar vertex, before the EMA, Pa.
    pub instant_pa: Vec<f64>,
    /// Net contact force on each avatar vertex, N (vector, from this evaluation).
    pub force: Vec<DVec3>,
    /// Tributary area of each avatar vertex, m².
    pub area_m2: Vec<f64>,
    /// Outward unit normal of each avatar vertex.
    pub normal: Vec<DVec3>,
    pub zone: Vec<Zone>,
    /// Σ |F·n| over the avatar, N (this evaluation).
    pub total_normal_force_n: f64,
    pub avatar_area_m2: f64,
    /// Area under any contact pressure, and above its zone limit, m².
    pub contact_area_m2: f64,
    pub over_limit_area_m2: f64,
    /// Ranked: over-limit clusters by ratio, then loaded clusters.
    pub hotspots: Vec<Hotspot>,
    pub membrane_share: f64,
    pub line_share: f64,
    pub share_basis: ShareBasis,
    /// Pressing cloth–avatar contacts in this evaluation.
    pub contacts: usize,
    /// Whether ratios used the zone limits (otherwise the 2 kPa reference everywhere).
    pub zone_weighting: bool,
    /// Simulation time of the drape evaluated, s.
    pub time: f64,
    /// Increases with every new field, for caches downstream.
    pub generation: u64,
    /// Wall time of the evaluation, ms.
    pub compute_ms: f64,
}

impl ComfortReport {
    /// The ranked hotspot with the highest ratio.
    pub fn worst(&self) -> Option<&Hotspot> {
        self.hotspots.first()
    }
    /// Highest 95th-percentile cluster pressure, Pa (0 without hotspots).
    pub fn peak_p95_pa(&self) -> f64 {
        self.hotspots.iter().map(|h| h.p95_pa).fold(0., f64::max)
    }
    /// The limit a vertex's ratio is taken against, Pa.
    pub fn limit_pa(&self, vertex: usize) -> f64 {
        if self.zone_weighting {
            self.zone
                .get(vertex)
                .map_or(REFERENCE_LIMIT_PA, |z| z.limit_pa())
        } else {
            REFERENCE_LIMIT_PA
        }
    }
    /// Pressure at a point of avatar triangle `triangle` with barycentric weights `bary`, Pa.
    pub fn pressure_at(&self, triangle: [usize; 3], bary: [f64; 3]) -> f64 {
        triangle
            .iter()
            .zip(bary)
            .map(|(i, w)| self.pressure_pa.get(*i).copied().unwrap_or(0.) * w)
            .sum()
    }
}

/// Settings of a tracker update that change the report, not the contact field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComfortOptions {
    /// EMA factor per completed step, 0–1 (1 shows each step's field as it is).
    pub alpha: f64,
    /// Ratios against each zone's limit instead of the 2 kPa reference.
    pub zone_weighting: bool,
}

impl Default for ComfortOptions {
    fn default() -> Self {
        Self {
            alpha: DEFAULT_EMA_ALPHA,
            zone_weighting: true,
        }
    }
}

/// What a tracker evaluates: the garment at a drape on an avatar, with the scene's contact
/// settings.
#[derive(Clone, Copy)]
pub struct ComfortInput<'a> {
    pub garment: &'a CompiledGarment,
    pub state: &'a State,
    pub avatar: &'a SurfaceMesh,
    pub contact: &'a OgcSettings,
}

// ---------------------------------------------------------------------------------------
// Contact forces
// ---------------------------------------------------------------------------------------

/// An OGC world of the garment (moving) and the avatar (fixed), with the same local seam
/// exclusions and inert vertices as [`crate::vbd::VbdSolver`].
pub fn contact_world(
    garment: &CompiledGarment,
    cloth: &[DVec3],
    avatar: &SurfaceMesh,
) -> Result<OgcWorld, String> {
    let n = garment.mesh.uv.len();
    if cloth.len() != n {
        return Err("Cloth positions do not match the garment".into());
    }
    avatar.validate()?;
    let mut x = cloth.to_vec();
    x.extend_from_slice(&avatar.vertices);
    let mut faces: Vec<_> = garment.mesh.triangles.iter().map(|t| t.vertices).collect();
    faces.extend(avatar.triangles.iter().map(|t| t.map(|i| i + n)));
    let excluded: BTreeSet<[usize; 2]> = garment.contact_exclusions().collect();
    let mut world = OgcWorld::new(&x, faces, n, excluded)?;
    world.set_inert(garment.inert.clone())?;
    Ok(world)
}

/// Each fabric's own collision distance on its vertices (the largest of its triangles'),
/// the scene's radius elsewhere; as [`crate::vbd::VbdSolver`] sets them.
pub fn cloth_radii(garment: &CompiledGarment, radius: f64) -> Vec<f64> {
    let mut out: Vec<Option<f64>> = vec![None; garment.mesh.uv.len()];
    for t in &garment.mesh.triangles {
        if let Some(d) = garment.materials[t.material].collision_distance {
            for v in t.vertices {
                out[v] = Some(out[v].map_or(d, |c| c.max(d)));
            }
        }
    }
    out.into_iter().map(|d| d.unwrap_or(radius)).collect()
}

/// Net contact force (N) the cloth puts on each fixed (avatar) vertex of `world` with the
/// moving vertices at `cloth`: −∂E/∂x of every pressing cloth–avatar contact of a fresh
/// detection. Cloth self-contact is left out. Returns the forces and the pressing contacts.
pub fn avatar_contact_forces(
    world: &mut OgcWorld,
    garment: &CompiledGarment,
    cloth: &[DVec3],
    settings: &OgcSettings,
) -> Result<(Vec<DVec3>, usize), String> {
    let n = world.moving;
    let radii = cloth_radii(garment, settings.radius);
    world.set_cloth_radius(if radii.iter().all(|r| *r == settings.radius) {
        vec![]
    } else {
        radii
    })?;
    let x = world.positions(cloth);
    let query = world.max_radius(settings.radius);
    let set = world.detect(&x, query, settings)?;
    let mut force = vec![DVec3::ZERO; x.len() - n];
    let mut pressing = 0;
    for (i, c) in set.contacts.iter().enumerate() {
        let vertices = &c.vertices[..c.count];
        if !vertices.iter().any(|v| *v >= n) || !vertices.iter().any(|v| *v < n) {
            continue;
        }
        let r = set.radius(i, settings.radius);
        let e = c.value(&x, r, settings.stiffness);
        if e.is_nan() || e <= 0. || !e.is_finite() {
            continue;
        }
        let mut gradients = [DVec3::ZERO; 4];
        for (g, &v) in gradients.iter_mut().zip(vertices) {
            if v >= n {
                *g = c.block(&x, v, r, settings.stiffness).1;
            }
        }
        if gradients.iter().any(|g| !g.is_finite()) {
            continue;
        }
        pressing += 1;
        for (g, &v) in gradients.iter().zip(vertices) {
            if v >= n {
                force[v - n] -= *g;
            }
        }
    }
    Ok((force, pressing))
}

// ---------------------------------------------------------------------------------------
// Avatar geometry
// ---------------------------------------------------------------------------------------

/// Tributary area of each vertex, ⅓ of its triangles' areas, m².
pub fn vertex_areas(mesh: &SurfaceMesh) -> Vec<f64> {
    let mut area = vec![0.; mesh.vertices.len()];
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.vertices[i]);
        let third = (b - a).cross(c - a).length() / 6.;
        for i in t {
            area[*i] += third;
        }
    }
    area
}

/// Area-weighted unit vertex normals, turned outward when the mesh encloses a negative
/// signed volume (inward winding).
pub fn vertex_normals(mesh: &SurfaceMesh) -> Vec<DVec3> {
    let mut normals = vec![DVec3::ZERO; mesh.vertices.len()];
    let mut volume = 0.;
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.vertices[i]);
        let n = (b - a).cross(c - a);
        volume += a.dot(b.cross(c));
        for i in t {
            normals[*i] += n;
        }
    }
    let sign = if volume < 0. { -1. } else { 1. };
    normals
        .into_iter()
        .map(|n| n.normalize_or_zero() * sign)
        .collect()
}

/// The distinct neighbours of each vertex along triangle edges.
pub fn one_rings(mesh: &SurfaceMesh) -> Vec<Vec<u32>> {
    let mut rings: Vec<Vec<u32>> = vec![Vec::new(); mesh.vertices.len()];
    for t in &mesh.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            rings[a].push(b as u32);
            rings[b].push(a as u32);
        }
    }
    for r in &mut rings {
        r.sort_unstable();
        r.dedup();
    }
    rings
}

/// Raw pressure P_i = |F_i · n_i| / A_i, Pa (zero where the area is zero).
pub fn raw_pressure(force: &[DVec3], normals: &[DVec3], area: &[f64]) -> Vec<f64> {
    force
        .iter()
        .zip(normals)
        .zip(area)
        .map(|((f, n), a)| if *a > 0. { f.dot(*n).abs() / a } else { 0. })
        .collect()
}

/// One-ring area-weighted smoothing, P̃_i = (A_i P_i + ½ Σ_j A_j P_j) / (A_i + ½ Σ_j A_j),
/// rescaled so Σ P̃·A equals Σ P·A (the total normal force) exactly.
pub fn smooth_pressure(pressure: &[f64], area: &[f64], rings: &[Vec<u32>]) -> Vec<f64> {
    let mut out: Vec<f64> = (0..pressure.len())
        .map(|i| {
            let (mut num, mut den) = (area[i] * pressure[i], area[i]);
            for &j in &rings[i] {
                let j = j as usize;
                num += 0.5 * area[j] * pressure[j];
                den += 0.5 * area[j];
            }
            if den > 0. { num / den } else { 0. }
        })
        .collect();
    let before: f64 = pressure.iter().zip(area).map(|(p, a)| p * a).sum();
    let after: f64 = out.iter().zip(area).map(|(p, a)| p * a).sum();
    if after > 0. && before > 0. {
        let scale = before / after;
        for p in &mut out {
            *p *= scale;
        }
    }
    out
}

/// The sensitivity zone of each avatar vertex, from its normalised height above the feet,
/// its distance from the body's sagittal plane and its outward normal (y up, front +z).
/// A coarse geometric classification for design defaults, not landmark detection; meshes
/// shorter than 0.8 m (props, test shapes) are all `Other`.
pub fn classify_zones(mesh: &SurfaceMesh, normals: &[DVec3]) -> Vec<Zone> {
    // Body vertices: leave out huge triangles (a floor) when bounding the body.
    let mut body = vec![false; mesh.vertices.len()];
    for t in &mesh.triangles {
        let p = t.map(|i| mesh.vertices[i]);
        let longest = (0..3)
            .map(|k| p[k].distance(p[(k + 1) % 3]))
            .fold(0., f64::max);
        if longest < 0.5 {
            for i in t {
                body[*i] = true;
            }
        }
    }
    let (mut lo, mut hi, mut sum_x, mut count) = (f64::MAX, f64::MIN, 0., 0_usize);
    for (p, _) in mesh.vertices.iter().zip(&body).filter(|(_, b)| **b) {
        lo = lo.min(p.y);
        hi = hi.max(p.y);
        sum_x += p.x;
        count += 1;
    }
    let height = hi - lo;
    if count == 0 || height < 0.8 {
        return vec![Zone::Other; mesh.vertices.len()];
    }
    let cx = sum_x / count as f64;
    mesh.vertices
        .iter()
        .zip(normals)
        .zip(&body)
        .map(|((p, n), b)| {
            if !b {
                return Zone::Other;
            }
            let h = (p.y - lo) / height;
            let dx = (p.x - cx).abs() / height;
            // Normal component towards the midline (positive on inner thighs).
            let inward = -n.x * (p.x - cx).signum();
            zone_of(h, dx, n.z, n.y, inward)
        })
        .collect()
}

fn zone_of(h: f64, dx: f64, nz: f64, ny: f64, inward: f64) -> Zone {
    let torso = dx < 0.115;
    if (0.80..0.875).contains(&h) && dx < 0.13 {
        Zone::NeckClavicle
    } else if (0.69..0.78).contains(&h) && (0.065..0.13).contains(&dx) && ny.abs() < 0.75 {
        Zone::Axilla
    } else if (0.44..0.53).contains(&h) && ((dx < 0.05 && nz > 0.2) || (dx < 0.09 && inward > 0.4))
    {
        Zone::GroinInseam
    } else if (0.68..0.80).contains(&h) && torso && nz > 0.35 {
        Zone::BustChest
    } else if (0.44..0.58).contains(&h) && dx < 0.12 && nz < -0.35 {
        Zone::Glute
    } else if (0.58..0.645).contains(&h) && torso {
        Zone::Waistline
    } else if (0.50..0.58).contains(&h) && dx < 0.13 {
        Zone::IliacHip
    } else if (0.34..0.50).contains(&h) && dx < 0.13 {
        Zone::UpperThigh
    } else {
        Zone::Other
    }
}

// ---------------------------------------------------------------------------------------
// Attribution
// ---------------------------------------------------------------------------------------

/// Priority of a feature kind when several are within the attribution radius.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    Seam = 0,
    Elastic = 1,
    Trim = 2,
    Edge = 3,
}

struct Feature {
    a: DVec3,
    b: DVec3,
    priority: Priority,
    cause: usize,
}

/// Garment features near which a hotspot is attributed, in a uniform grid of
/// [`ATTRIBUTION_RADIUS_M`] cells; cloth vertices for the membrane fallback.
#[derive(Default)]
pub struct FeatureIndex {
    causes: Vec<Cause>,
    features: Vec<Feature>,
    cells: HashMap<[i32; 3], Vec<u32>>,
    points: HashMap<[i32; 3], Vec<(DVec3, u32)>>,
}

fn cell(p: DVec3) -> [i32; 3] {
    (p / ATTRIBUTION_RADIUS_M).floor().as_ivec3().to_array()
}

fn segment_distance(p: DVec3, a: DVec3, b: DVec3) -> f64 {
    let d = b - a;
    let len2 = d.length_squared();
    let t = if len2 > 0. {
        ((p - a).dot(d) / len2).clamp(0., 1.)
    } else {
        0.
    };
    p.distance(a + d * t)
}

impl FeatureIndex {
    /// Index the garment's seams, elastic lines, trims, panel edges and cloth vertices at
    /// the positions `x`.
    pub fn new(garment: &CompiledGarment, x: &[DVec3], trims: &[TrimSite]) -> Self {
        let mut index = Self::default();
        let mut panel_of = vec![usize::MAX; x.len()];
        for (k, p) in garment.panels.iter().enumerate() {
            for v in p.vertices.clone() {
                if let Some(slot) = panel_of.get_mut(v) {
                    *slot = k;
                }
            }
        }
        let panel_cause: Vec<usize> = garment
            .panels
            .iter()
            .map(|p| {
                index.causes.push(Cause::Membrane {
                    panel: p.id.clone(),
                });
                index.causes.len() - 1
            })
            .collect();
        for seam in &garment.seams {
            index.causes.push(Cause::Seam {
                seam: seam.id.clone(),
            });
            let cause = index.causes.len() - 1;
            for side in [1., -1.] {
                let points: Vec<DVec3> = seam
                    .probes
                    .iter()
                    .map(|p| {
                        p.terms
                            .iter()
                            .filter(|(v, w)| w.signum() == side && *v < x.len())
                            .map(|(v, w)| x[*v] * w.abs())
                            .sum()
                    })
                    .collect();
                for pair in points.windows(2) {
                    index.add(pair[0], pair[1], Priority::Seam, cause);
                }
            }
        }
        let mut elastic_cause: HashMap<usize, usize> = HashMap::new();
        for line in &garment.lines {
            let [a, b] = line.vertices;
            let (Some(pa), Some(pb)) = (x.get(a), x.get(b)) else {
                continue;
            };
            let Some(panel) = garment.panels.get(panel_of[a]) else {
                continue;
            };
            let cause = *elastic_cause.entry(panel_of[a]).or_insert_with(|| {
                index.causes.push(Cause::Elastic {
                    panel: panel.id.clone(),
                });
                index.causes.len() - 1
            });
            index.add(*pa, *pb, Priority::Elastic, cause);
        }
        for trim in trims {
            index.causes.push(Cause::Trim {
                trim: trim.id.clone(),
                panel: trim.panel.clone(),
            });
            let cause = index.causes.len() - 1;
            for p in &trim.points {
                index.add(*p, *p, Priority::Trim, cause);
            }
        }
        for panel in &garment.panels {
            for (boundary, chain) in &panel.boundaries {
                index.causes.push(Cause::Edge {
                    panel: panel.id.clone(),
                    boundary: boundary.clone(),
                });
                let cause = index.causes.len() - 1;
                for pair in chain.windows(2) {
                    if let (Some(a), Some(b)) = (x.get(pair[0]), x.get(pair[1])) {
                        index.add(*a, *b, Priority::Edge, cause);
                    }
                }
            }
        }
        for (v, p) in x.iter().enumerate() {
            if let Some(&cause) = panel_cause.get(panel_of[v]) {
                index
                    .points
                    .entry(cell(*p))
                    .or_default()
                    .push((*p, cause as u32));
            }
        }
        index
    }

    fn add(&mut self, a: DVec3, b: DVec3, priority: Priority, cause: usize) {
        if !a.is_finite() || !b.is_finite() {
            return;
        }
        let k = self.features.len() as u32;
        self.features.push(Feature {
            a,
            b,
            priority,
            cause,
        });
        let r = DVec3::splat(ATTRIBUTION_RADIUS_M);
        let (lo, hi) = (cell(a.min(b) - r), cell(a.max(b) + r));
        for i in lo[0]..=hi[0] {
            for j in lo[1]..=hi[1] {
                for l in lo[2]..=hi[2] {
                    self.cells.entry([i, j, l]).or_default().push(k);
                }
            }
        }
    }

    /// The cause at point `p`: the highest-priority feature within the attribution radius
    /// (seam, elastic, trim, edge; the nearer of two of the same kind), else the panel of
    /// the nearest cloth vertex within it, else unknown.
    pub fn cause_at(&self, p: DVec3) -> &Cause {
        static UNKNOWN: Cause = Cause::Unknown;
        if let Some(list) = self.cells.get(&cell(p)) {
            let best = list
                .iter()
                .map(|&k| {
                    let f = &self.features[k as usize];
                    (f, segment_distance(p, f.a, f.b))
                })
                .filter(|(_, d)| *d <= ATTRIBUTION_RADIUS_M)
                .min_by(|(f, d), (g, e)| f.priority.cmp(&g.priority).then(d.total_cmp(e)));
            if let Some((f, _)) = best {
                return &self.causes[f.cause];
            }
        }
        let c = cell(p);
        let mut best: Option<(f64, u32)> = None;
        for i in -1..=1 {
            for j in -1..=1 {
                for l in -1..=1 {
                    for (q, cause) in self
                        .points
                        .get(&[c[0] + i, c[1] + j, c[2] + l])
                        .into_iter()
                        .flatten()
                    {
                        let d = p.distance(*q);
                        if d <= ATTRIBUTION_RADIUS_M && best.is_none_or(|(b, _)| d < b) {
                            best = Some((d, *cause));
                        }
                    }
                }
            }
        }
        best.map_or(&UNKNOWN, |(_, k)| &self.causes[k as usize])
    }
}

// ---------------------------------------------------------------------------------------
// Static evaluation and report
// ---------------------------------------------------------------------------------------

/// Avatar data that only changes with its topology or position.
struct AvatarGeometry {
    area: Vec<f64>,
    normal: Vec<DVec3>,
    rings: Vec<Vec<u32>>,
    zone: Vec<Zone>,
}

impl AvatarGeometry {
    fn new(avatar: &SurfaceMesh) -> Self {
        let normal = vertex_normals(avatar);
        Self {
            area: vertex_areas(avatar),
            zone: classify_zones(avatar, &normal),
            rings: one_rings(avatar),
            normal,
        }
    }
}

/// The static (one-shot, no EMA) smoothed pressure field of `garment` at `cloth` on
/// `avatar`, Pa per avatar vertex, with the net contact force per vertex (N).
pub fn static_pressure(
    garment: &CompiledGarment,
    cloth: &[DVec3],
    avatar: &SurfaceMesh,
    settings: &OgcSettings,
) -> Result<(Vec<f64>, Vec<DVec3>), String> {
    let mut world = contact_world(garment, cloth, avatar)?;
    let geometry = AvatarGeometry::new(avatar);
    let (force, _) = avatar_contact_forces(&mut world, garment, cloth, settings)?;
    let raw = raw_pressure(&force, &geometry.normal, &geometry.area);
    Ok((
        smooth_pressure(&raw, &geometry.area, &geometry.rings),
        force,
    ))
}

/// Pure-CPU trim footprints in world space for [`FeatureIndex`] attribution (buttons, zippers,
/// piping, etc.), matching the viewport's comfort attribution.
pub fn trim_sites(
    template: &crate::garment::GarmentTemplate,
    garment: &CompiledGarment,
    x: &[DVec3],
) -> Vec<TrimSite> {
    let zippers = crate::garment::trims::zipper_trims(template);
    template
        .trims
        .iter()
        .chain(&zippers)
        .map(|trim| TrimSite {
            id: trim.id.clone(),
            panel: trim.panel_id.clone(),
            points: crate::garment::trims::trim_triangles(std::slice::from_ref(trim), garment, x)
                .iter()
                .flat_map(|t| t.points)
                .collect(),
        })
        .collect()
}

/// Pure-CPU static (one-shot, no EMA) [`ComfortReport`] for `garment` at `cloth` on `avatar`,
/// using the exact same OGC contact forces, one-ring smoothing, 9 anatomical sensitivity zones
/// and feature attribution as [`ComfortTracker`].
pub fn evaluate_static(
    garment: &CompiledGarment,
    cloth: &[DVec3],
    avatar: &SurfaceMesh,
    contact: &OgcSettings,
    trims: &[TrimSite],
    zone_weighting: bool,
) -> Result<ComfortReport, String> {
    let state = State {
        x: cloth.to_vec(),
        v: vec![DVec3::ZERO; cloth.len()],
        time: 0.0,
    };
    let mut tracker = ComfortTracker::default();
    let report = tracker.update(
        ComfortInput {
            garment,
            state: &state,
            avatar,
            contact,
        },
        ComfortOptions {
            alpha: 1.0,
            zone_weighting,
        },
        || trims.to_vec(),
    )?;
    Ok(report.clone())
}

fn percentile(values: &mut [f64], q: f64) -> f64 {
    if values.is_empty() {
        return 0.;
    }
    values.sort_by(f64::total_cmp);
    let rank = ((q * values.len() as f64).ceil() as usize).clamp(1, values.len());
    values[rank - 1]
}

/// Connected components of the vertices `member` marks, over the one rings.
fn components(member: &[bool], rings: &[Vec<u32>]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; member.len()];
    let mut out = Vec::new();
    for start in 0..member.len() {
        if !member[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut group = Vec::new();
        while let Some(v) = stack.pop() {
            group.push(v);
            for &j in &rings[v] {
                let j = j as usize;
                if member[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        out.push(group);
    }
    out
}

/// Fill in a report's derived parts from its pressure field: areas, hotspots and shares.
fn summarise(
    report: &mut ComfortReport,
    geometry: &AvatarGeometry,
    avatar: &SurfaceMesh,
    features: &FeatureIndex,
) {
    let n = report.pressure_pa.len();
    let p = &report.pressure_pa;
    let limit: Vec<f64> = (0..n).map(|i| report.limit_pa(i)).collect();
    let ratio: Vec<f64> = (0..n).map(|i| p[i] / limit[i]).collect();
    report.avatar_area_m2 = geometry.area.iter().sum();
    report.contact_area_m2 = (0..n)
        .filter(|&i| p[i] > 0.)
        .map(|i| geometry.area[i])
        .sum();
    report.over_limit_area_m2 = (0..n)
        .filter(|&i| ratio[i] > 1.)
        .map(|i| geometry.area[i])
        .sum();
    // Causes of every loaded vertex, for the shares and the clusters' votes.
    let causes: Vec<Option<&Cause>> = (0..n)
        .map(|i| (p[i] > 0.).then(|| features.cause_at(avatar.vertices[i])))
        .collect();
    let discomfort: f64 = (0..n)
        .map(|i| (p[i] - limit[i]).max(0.) * geometry.area[i])
        .sum();
    let (basis, weight): (ShareBasis, Box<dyn Fn(usize) -> f64>) = if discomfort > 0. {
        (
            ShareBasis::Discomfort,
            Box::new(|i| (p[i] - limit[i]).max(0.) * geometry.area[i]),
        )
    } else if report.contact_area_m2 > 0. {
        (ShareBasis::Load, Box::new(|i| p[i] * geometry.area[i]))
    } else {
        (ShareBasis::None, Box::new(|_| 0.))
    };
    let (mut line, mut total) = (0., 0.);
    for (i, cause) in causes.iter().enumerate() {
        if let Some(cause) = cause {
            let w = weight(i);
            total += w;
            if cause.is_line() {
                line += w;
            }
        }
    }
    report.share_basis = basis;
    report.line_share = if total > 0. { line / total } else { 0. };
    report.membrane_share = if total > 0. {
        1. - report.line_share
    } else {
        0.
    };

    let cluster = |group: &[usize], over: bool| -> Hotspot {
        let mut pressures: Vec<f64> = group.iter().map(|&i| p[i]).collect();
        let mut ratios: Vec<f64> = group.iter().map(|&i| ratio[i]).collect();
        let peak = *group
            .iter()
            .max_by(|a, b| ratio[**a].total_cmp(&ratio[**b]))
            .expect("clusters are not empty");
        let top = group
            .iter()
            .copied()
            .max_by(|a, b| p[*a].total_cmp(&p[*b]))
            .expect("clusters are not empty");
        let force: Vec<f64> = group.iter().map(|&i| p[i] * geometry.area[i]).collect();
        let total_force: f64 = force.iter().sum();
        let centroid = if total_force > 0. {
            group
                .iter()
                .zip(&force)
                .map(|(&i, f)| avatar.vertices[i] * *f)
                .sum::<DVec3>()
                / total_force
        } else {
            avatar.vertices[top]
        };
        // The cause carrying most of the cluster's force.
        let mut votes: Vec<(&Cause, f64)> = Vec::new();
        for (&i, f) in group.iter().zip(&force) {
            if let Some(c) = causes[i] {
                match votes.iter_mut().find(|(k, _)| *k == c) {
                    Some((_, w)) => *w += f,
                    None => votes.push((c, *f)),
                }
            }
        }
        let cause = votes
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(Cause::Unknown, |(c, _)| c.clone());
        Hotspot {
            p95_pa: percentile(&mut pressures, 0.95),
            peak_pa: p[top],
            ratio: percentile(&mut ratios, 0.95),
            zone: geometry.zone[peak],
            limit_pa: limit[peak],
            anchor: avatar.vertices[top],
            normal: geometry.normal[top],
            centroid,
            area_m2: group.iter().map(|&i| geometry.area[i]).sum(),
            force_n: total_force,
            cause,
            over_limit: over,
        }
    };
    let over_member: Vec<bool> = ratio.iter().map(|r| *r >= HIDE_RATIO).collect();
    let mut over: Vec<Hotspot> = components(&over_member, &geometry.rings)
        .iter()
        .filter(|g| g.iter().any(|&i| ratio[i] >= SHOW_RATIO))
        .map(|g| cluster(g, true))
        .collect();
    over.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
    over.truncate(MAX_HOTSPOTS);
    if over.len() < MAX_HOTSPOTS {
        let peak = p.iter().copied().fold(0., f64::max);
        let floor = LOADED_FLOOR_PA.max(0.3 * peak);
        let loaded: Vec<bool> = (0..n).map(|i| !over_member[i] && p[i] >= floor).collect();
        let mut rest: Vec<Hotspot> = components(&loaded, &geometry.rings)
            .iter()
            .map(|g| cluster(g, false))
            .collect();
        rest.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
        rest.truncate(MAX_HOTSPOTS - over.len());
        over.extend(rest);
    }
    report.hotspots = over;
}

// ---------------------------------------------------------------------------------------
// Tracker
// ---------------------------------------------------------------------------------------

struct WorldCache {
    topology: TopologyKey,
    avatar_hash: u64,
    world: OgcWorld,
    geometry: AvatarGeometry,
}

/// Comfort field across completed steps: an EMA of the static field, recomputed only when the
/// drape, the avatar or the contact settings change, so camera orbits and hovering cost a
/// hash of the positions and nothing else. Lives in the viewport; does no work while the view
/// is off (nobody calls it).
#[derive(Default)]
pub struct ComfortTracker {
    cache: Option<WorldCache>,
    ema: Vec<f64>,
    previous_time: f64,
    state_hash: u64,
    settings_hash: u64,
    options: Option<ComfortOptions>,
    features: FeatureIndex,
    report: Option<ComfortReport>,
    generation: u64,
    error: Option<String>,
    /// What the failed evaluation was given (topology, avatar, drape, settings), so the same
    /// inputs are not tried again every frame.
    failed: Option<(TopologyKey, u64, u64, u64)>,
}

type TopologyKey = (usize, usize, usize, usize, usize);

fn hash_points(points: &[DVec3]) -> u64 {
    // FNV-1a over the coordinates' bits.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in points {
        for v in p.to_array() {
            h ^= v.to_bits();
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h ^ points.len() as u64
}

fn hash_settings(s: &OgcSettings, garment: &CompiledGarment) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let values = [s.radius, s.stiffness, s.relaxation, s.refresh_fraction];
    let collision = garment
        .materials
        .iter()
        .map(|m| m.collision_distance.unwrap_or(-1.));
    for v in values.into_iter().chain(collision) {
        h ^= v.to_bits();
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

impl ComfortTracker {
    /// The last report, if any evaluation succeeded.
    pub fn report(&self) -> Option<&ComfortReport> {
        self.report.as_ref()
    }
    /// Why the last evaluation failed, if it did.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    /// The cause at a point, from the garment features of the last evaluation.
    pub fn cause_at(&self, p: DVec3) -> &Cause {
        self.features.cause_at(p)
    }
    /// Forget everything: the next update seeds the EMA again.
    pub fn reset(&mut self) {
        *self = Self {
            generation: self.generation,
            ..Default::default()
        };
    }

    /// Bring the field up to `input`'s drape and return the report. A new completed step
    /// (later time) blends in with factor `options.alpha`; the first evaluation, a reset, a new
    /// garment or avatar, time zero or a time going backwards seeds the field with the static
    /// one; the same time and positions return the cached report. `trims` is only called when
    /// the field is recomputed.
    pub fn update(
        &mut self,
        input: ComfortInput<'_>,
        options: ComfortOptions,
        trims: impl FnOnce() -> Vec<TrimSite>,
    ) -> Result<&ComfortReport, String> {
        let ComfortInput {
            garment,
            state,
            avatar,
            contact,
        } = input;
        let topology = (
            garment.mesh.triangles.as_ptr() as usize,
            garment.mesh.triangles.len(),
            garment.mesh.uv.len(),
            avatar.triangles.as_ptr() as usize,
            avatar.vertices.len(),
        );
        let avatar_hash = hash_points(&avatar.vertices);
        let state_hash = hash_points(&state.x);
        let settings_hash = hash_settings(contact, garment);
        let same_world = self
            .cache
            .as_ref()
            .is_some_and(|c| c.topology == topology && c.avatar_hash == avatar_hash);
        let same_field = same_world
            && self.report.is_some()
            && state.time == self.previous_time
            && state_hash == self.state_hash
            && settings_hash == self.settings_hash;
        if same_field {
            if self.options != Some(options) {
                // Only the ratios and the ranking change: no new contact evaluation.
                let cache = self.cache.as_ref().expect("same world has a cache");
                let report = self.report.as_mut().expect("same field has a report");
                report.zone_weighting = options.zone_weighting;
                summarise(report, &cache.geometry, avatar, &self.features);
                self.options = Some(options);
            }
            return Ok(self.report.as_ref().expect("checked above"));
        }
        let inputs = (topology, avatar_hash, state_hash, settings_hash);
        if self.failed == Some(inputs)
            && let Some(e) = &self.error
        {
            return Err(e.clone());
        }
        let result = self.evaluate(input, options, trims, topology, avatar_hash, same_world);
        match result {
            Ok(()) => {
                self.error = None;
                self.failed = None;
                self.state_hash = state_hash;
                self.settings_hash = settings_hash;
                self.options = Some(options);
                Ok(self.report.as_ref().expect("evaluated"))
            }
            Err(e) => {
                self.error = Some(e.clone());
                self.failed = Some(inputs);
                self.cache = None;
                self.report = None;
                Err(e)
            }
        }
    }

    fn evaluate(
        &mut self,
        input: ComfortInput<'_>,
        options: ComfortOptions,
        trims: impl FnOnce() -> Vec<TrimSite>,
        topology: TopologyKey,
        avatar_hash: u64,
        same_world: bool,
    ) -> Result<(), String> {
        let start = std::time::Instant::now();
        let ComfortInput {
            garment,
            state,
            avatar,
            contact,
        } = input;
        if !options.alpha.is_finite() || !(0.0..=1.0).contains(&options.alpha) {
            return Err("The comfort EMA factor must be between 0 and 1".into());
        }
        let reseed_world = !same_world;
        if reseed_world {
            let topology_same = self.cache.as_ref().is_some_and(|c| c.topology == topology);
            if topology_same {
                // Same meshes, the avatar moved (posed): move the fixed geometry.
                let cache = self.cache.as_mut().expect("checked");
                cache.world.set_fixed(&state.x, &avatar.vertices)?;
                cache.geometry = AvatarGeometry::new(avatar);
                cache.avatar_hash = avatar_hash;
            } else {
                self.cache = Some(WorldCache {
                    topology,
                    avatar_hash,
                    world: contact_world(garment, &state.x, avatar)?,
                    geometry: AvatarGeometry::new(avatar),
                });
            }
        }
        let cache = self.cache.as_mut().expect("built above");
        let (force, contacts) =
            avatar_contact_forces(&mut cache.world, garment, &state.x, contact)?;
        let raw = raw_pressure(&force, &cache.geometry.normal, &cache.geometry.area);
        let instant = smooth_pressure(&raw, &cache.geometry.area, &cache.geometry.rings);
        let advance = !reseed_world
            && self.ema.len() == instant.len()
            && self.report.is_some()
            && state.time > 0.
            && state.time > self.previous_time;
        if advance {
            let a = options.alpha;
            for (e, p) in self.ema.iter_mut().zip(&instant) {
                *e = a * p + (1. - a) * *e;
            }
        } else {
            self.ema = instant.clone();
        }
        self.previous_time = state.time;
        self.features = FeatureIndex::new(garment, &state.x, &trims());
        self.generation += 1;
        let total_normal_force_n = force
            .iter()
            .zip(&cache.geometry.normal)
            .map(|(f, n)| f.dot(*n).abs())
            .sum();
        let mut report = ComfortReport {
            pressure_pa: self.ema.clone(),
            instant_pa: instant,
            force,
            area_m2: cache.geometry.area.clone(),
            normal: cache.geometry.normal.clone(),
            zone: cache.geometry.zone.clone(),
            total_normal_force_n,
            contacts,
            zone_weighting: options.zone_weighting,
            time: state.time,
            generation: self.generation,
            ..Default::default()
        };
        summarise(&mut report, &cache.geometry, avatar, &self.features);
        report.compute_ms = start.elapsed().as_secs_f64() * 1000.;
        self.report = Some(report);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_weights_follow_the_reference_limit() {
        assert_eq!(Zone::NeckClavicle.weight(), 2.);
        assert!((Zone::BustChest.weight() - 1.333).abs() < 1e-3);
        assert_eq!(Zone::Waistline.weight(), 1.);
        assert!((Zone::UpperThigh.weight() - 0.667).abs() < 1e-3);
        assert!((Zone::Glute.weight() - 0.571).abs() < 1e-3);
        assert_eq!(Zone::Other.limit_pa(), 2500.);
    }

    #[test]
    fn smoothing_keeps_the_total_force() {
        let mesh = SurfaceMesh {
            vertices: vec![
                DVec3::new(0., 0., 0.),
                DVec3::new(1., 0., 0.),
                DVec3::new(0., 1., 0.),
                DVec3::new(1., 1., 0.),
            ],
            triangles: vec![[0, 1, 2], [1, 3, 2]],
        };
        let area = vertex_areas(&mesh);
        let p = vec![100., 0., 0., 7.];
        let s = smooth_pressure(&p, &area, &one_rings(&mesh));
        let before: f64 = p.iter().zip(&area).map(|(p, a)| p * a).sum();
        let after: f64 = s.iter().zip(&area).map(|(p, a)| p * a).sum();
        assert!((before - after).abs() < 1e-12 * before);
        assert!(s[1] > 0. && s[0] < 100.);
    }
}
