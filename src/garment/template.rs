use super::polygon::PolygonPattern;
use super::seam::{BoundaryCurve, BoundaryRef, CompiledSeam, SeamSpec, Side};
use crate::{
    energy,
    model::{Material, Mesh, Pattern, Scene, State},
};
use glam::{DQuat, DVec2, DVec3, EulerRot};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
    path::Path,
};

/// Fabric properties are independent of how an individual panel is cut on the roll.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FabricProperties {
    pub warp: f64,
    pub weft: f64,
    pub shear: f64,
    pub compression_ratio: f64,
    pub compression_transition: f64,
    pub bend_warp: f64,
    pub bend_weft: f64,
    pub density: f64,
    pub thickness: f64,
    /// Distance (m) the solver keeps between this fabric and anything else; none uses the
    /// scene's collision distance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collision_distance: Option<f64>,
    /// Internal damping time, s (see `Material::internal_damping`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub internal_damping: f64,
    /// Friction coefficient; none uses the scene's (see `Material::friction`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<f64>,
}
impl Default for FabricProperties {
    fn default() -> Self {
        Self::from(&Material::default())
    }
}
impl From<&Material> for FabricProperties {
    fn from(m: &Material) -> Self {
        Self {
            warp: m.warp,
            weft: m.weft,
            shear: m.shear,
            compression_ratio: m.compression_ratio,
            compression_transition: m.compression_transition,
            bend_warp: m.bend_warp,
            bend_weft: m.bend_weft,
            density: m.density,
            thickness: m.thickness,
            collision_distance: m.collision_distance,
            internal_damping: m.internal_damping,
            friction: m.friction,
        }
    }
}
impl FabricProperties {
    pub fn bind(&self, grain_degrees: f64) -> Material {
        Material {
            warp: self.warp,
            weft: self.weft,
            shear: self.shear,
            compression_ratio: self.compression_ratio,
            compression_transition: self.compression_transition,
            bend_warp: self.bend_warp,
            bend_weft: self.bend_weft,
            density: self.density,
            thickness: self.thickness,
            grain_degrees,
            collision_distance: self.collision_distance,
            internal_damping: self.internal_damping,
            friction: self.friction,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fabric {
    pub id: String,
    pub name: String,
    pub properties: FabricProperties,
    /// Where the properties came from. Metadata only: physics never reads it and it does not
    /// invalidate a saved drape. Absent means unknown (every older document). Read leniently:
    /// provenance this build cannot read (a newer kind, a malformed value) becomes
    /// [`FabricProvenance::Unrecognized`] instead of refusing the whole document.
    #[serde(
        default,
        deserialize_with = "lenient_provenance",
        skip_serializing_if = "provenance_is_unknown"
    )]
    pub provenance: Option<FabricProvenance>,
}

fn lenient_provenance<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<FabricProvenance>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.map(|v| FabricProvenance::deserialize(v).unwrap_or(FabricProvenance::Unrecognized)))
}

fn provenance_is_unknown(provenance: &Option<FabricProvenance>) -> bool {
    matches!(provenance, None | Some(FabricProvenance::Unrecognized))
}

/// Where a fabric's physical values came from. The complete values always stay in
/// [`Fabric::properties`]; this only records their origin. Fields this build does not know are
/// ignored, so a later build can add some.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FabricProvenance {
    /// Taken from the fabric library preset `preset` (an id of `fabrics::PRESETS`).
    Preset {
        preset: String,
        /// The values differ from that preset's. Derived on save, never typed in.
        #[serde(default)]
        edited: bool,
    },
    /// Fitted from workshop measurements (`fabric_kit`).
    Measured {
        /// SHA-256 of the measurements' canonical JSON.
        measurement_sha256: String,
        /// The measurements themselves, so a file received without the sender's fabric library
        /// still says what was measured and a later fit can be run again. Kept as recorded: the
        /// stored properties stay authoritative and nothing refits on load. Absent in files
        /// written before this field existed. `Measurements` denies unknown fields, so it is
        /// part of the file format now: a new field needs a reader that accepts it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        measurements: Option<Box<crate::fabric_kit::Measurements>>,
        /// SHA-256 of the fitted properties' canonical JSON, to tell later edits apart.
        values_sha256: String,
        /// The values differ from the fitted ones. Derived on save, never typed in.
        #[serde(default)]
        edited: bool,
    },
    /// Typed in by hand.
    Custom,
    /// Provenance this build cannot read, written by a newer one or damaged. Opening says so;
    /// it is never written back, which leaves the fabric's source unknown.
    #[serde(skip)]
    Unrecognized,
}

/// Lowercase hex SHA-256 of `value`'s canonical JSON (serde_json's field order).
pub fn canonical_sha256<T: Serialize>(value: &T) -> String {
    use sha2::Digest;
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl FabricProvenance {
    /// From preset `id` of the fabric library.
    pub fn preset(id: &str) -> Self {
        Self::Preset {
            preset: id.into(),
            edited: false,
        }
    }
    /// From a fit of `measurements` that produced `properties`.
    pub fn measured(
        measurements: &crate::fabric_kit::Measurements,
        properties: &FabricProperties,
    ) -> Self {
        Self::Measured {
            measurement_sha256: canonical_sha256(measurements),
            measurements: Some(Box::new(measurements.clone())),
            values_sha256: canonical_sha256(properties),
            edited: false,
        }
    }
    /// Whether stored measurements no longer hash to `measurement_sha256` (edited by hand or
    /// damaged). Provenance without measurements always agrees.
    pub fn measurements_disagree(&self) -> bool {
        matches!(
            self,
            Self::Measured {
                measurement_sha256,
                measurements: Some(m),
                ..
            } if canonical_sha256(m) != *measurement_sha256
        )
    }
    /// Sets `edited` from `properties`: whether they still are the source's values. A preset
    /// the library no longer has counts as edited.
    pub fn refresh_edited(&mut self, properties: &FabricProperties) {
        match self {
            Self::Preset { preset, edited } => {
                *edited = !crate::fabrics::PRESETS
                    .iter()
                    .any(|p| p.id == preset && p.properties() == *properties);
            }
            Self::Measured {
                values_sha256,
                edited,
                ..
            } => *edited = canonical_sha256(properties) != *values_sha256,
            Self::Custom | Self::Unrecognized => {}
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub translation: DVec3,
    /// R = Rx * Ry * Rz (column vectors); rotates the local (u,-v,0) panel.
    pub rotation_degrees: DVec3,
}
impl Default for Placement {
    fn default() -> Self {
        Self {
            translation: DVec3::ZERO,
            rotation_degrees: DVec3::ZERO,
        }
    }
}
impl Placement {
    pub fn transform(&self, p: DVec3) -> DVec3 {
        self.rotation() * p + self.translation
    }
    /// The placement's rotation.
    pub fn rotation(&self) -> DQuat {
        let r = self.rotation_degrees * (std::f64::consts::PI / 180.0);
        DQuat::from_euler(EulerRot::XYZ, r.x, r.y, r.z)
    }
    /// The rigid motion `(q, t)` taking what this placement puts in the world to where `to`
    /// puts it: a world point `x` goes to `q * x + t`.
    pub fn motion_to(&self, to: &Placement) -> (DQuat, DVec3) {
        let q = to.rotation() * self.rotation().inverse();
        (q, to.translation - q * self.translation)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    pub id: String,
    pub name: String,
    pub pattern: Pattern,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polygon: Option<PolygonPattern>,
    pub fabric: String,
    pub grain_degrees: f64,
    pub placement: Placement,
    /// Position of the local material origin on the unified 2D drafting board.
    /// Presentation only: it never transforms rest geometry or 3D placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_2d: Option<DVec2>,
    /// Board presentation only; material coordinates and grain are unchanged.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub layout_rotation_degrees: f64,
    #[serde(default)]
    pub pins: Vec<Corner>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pin_points: Vec<DVec2>,
    /// Cutting-room data: how many to cut, on the fold or not, the cutting category and
    /// notes. Draft data only; absent in older documents and when it is the default.
    #[serde(default, skip_serializing_if = "CutInfo::is_default")]
    pub cutting: CutInfo,
}
fn is_zero(value: &f64) -> bool {
    *value == 0.
}

/// How a piece is cut, as a workshop's cutting list states it: how many as drawn (right) and
/// mirrored (left), the straight boundary it is placed on the fold along, the cutting
/// category (shell, lining, interfacing…) and free notes for the cutter. It feeds the
/// DXF-AAMA/ASTM export (`Quantity: R,L`, mirror line, `Category:`, annotations) and the 1:1
/// print. Draft data only: it never changes rest geometry, the mesh, the physics or the
/// saved drape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CutInfo {
    /// Pieces cut as drawn.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub right: u32,
    /// Pieces cut mirrored: the other half of a left/right pair.
    #[serde(default, skip_serializing_if = "is_zero_count")]
    pub left: u32,
    /// The straight outline boundary the piece is laid on the fold along, by boundary name (a
    /// rectangle names a side: top, right, bottom or left). One that no longer names a
    /// straight boundary is ignored and shown as missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fold_edge: Option<String>,
    /// What the piece is cut from in the cutting room: shell, lining, interfacing…
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// Notes for the cutter, one line each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn one() -> u32 {
    1
}
fn is_one(value: &u32) -> bool {
    *value == 1
}
fn is_zero_count(value: &u32) -> bool {
    *value == 0
}

impl Default for CutInfo {
    fn default() -> Self {
        Self {
            right: 1,
            left: 0,
            fold_edge: None,
            category: String::new(),
            notes: vec![],
        }
    }
}

impl CutInfo {
    /// Most pieces of one kind a cutting list asks for.
    pub const MAX_COUNT: u32 = 999;
    /// Longest category, characters.
    pub const MAX_CATEGORY: usize = 80;
    /// Most notes, and the longest note, characters.
    pub const MAX_NOTES: usize = 16;
    pub const MAX_NOTE: usize = 200;

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.right + self.left == 0
            || self.right > Self::MAX_COUNT
            || self.left > Self::MAX_COUNT
        {
            return Err(format!(
                "A piece is cut 1 to {} times as drawn and mirrored together",
                2 * Self::MAX_COUNT
            ));
        }
        let plain = |text: &str| !text.chars().any(char::is_control);
        if self.category.chars().count() > Self::MAX_CATEGORY || !plain(&self.category) {
            return Err(format!(
                "A cutting category is one line of at most {} characters",
                Self::MAX_CATEGORY
            ));
        }
        if self.notes.len() > Self::MAX_NOTES
            || self
                .notes
                .iter()
                .any(|n| n.chars().count() > Self::MAX_NOTE || !plain(n))
        {
            return Err(format!(
                "A piece holds at most {} cutting notes of one line and {} characters each",
                Self::MAX_NOTES,
                Self::MAX_NOTE
            ));
        }
        if self
            .fold_edge
            .as_ref()
            .is_some_and(|e| e.is_empty() || e.len() > 128)
        {
            return Err("A fold boundary needs a boundary name".into());
        }
        Ok(())
    }
}

impl Panel {
    /// The boundaries a piece can be laid on the fold along: its straight outline boundaries
    /// (a rectangle's four sides), in outline order.
    pub fn fold_candidates(&self) -> Vec<String> {
        match &self.polygon {
            Some(polygon) => polygon
                .edges
                .iter()
                .filter(|e| !polygon.curves.contains_key(*e))
                .cloned()
                .collect(),
            None => ["top", "right", "bottom", "left"]
                .map(String::from)
                .to_vec(),
        }
    }

    /// The fold line in material coordinates: the ends of the straight boundary the piece is
    /// cut on the fold along. `None` when it is not cut on the fold or the boundary is gone or
    /// curved.
    pub fn fold_line(&self) -> Option<[DVec2; 2]> {
        let edge = self.cutting.fold_edge.as_deref()?;
        match &self.polygon {
            Some(polygon) => {
                let i = polygon.edges.iter().position(|e| e == edge)?;
                if polygon.curves.contains_key(edge) {
                    return None;
                }
                let n = polygon.points.len();
                Some([polygon.points[i], polygon.points[(i + 1) % n]])
            }
            None => {
                let (w, h) = (self.pattern.width, self.pattern.height);
                let (a, b, c, d) = (
                    DVec2::ZERO,
                    DVec2::new(w, 0.),
                    DVec2::new(w, h),
                    DVec2::new(0., h),
                );
                match edge {
                    "top" => Some([a, b]),
                    "right" => Some([b, c]),
                    "bottom" => Some([c, d]),
                    "left" => Some([d, a]),
                    _ => None,
                }
            }
        }
    }
}
impl Panel {
    pub fn boundary_vertices(&self, side: Side, offset: usize) -> Vec<usize> {
        let (nx, ny) = (self.pattern.nx, self.pattern.ny);
        let vertices: Vec<_> = match side {
            Side::Top => (0..=nx).collect(),
            Side::Right => (0..=ny).map(|j| j * (nx + 1) + nx).collect(),
            Side::Bottom => (0..=nx).rev().map(|i| ny * (nx + 1) + i).collect(),
            Side::Left => (0..=ny).rev().map(|j| j * (nx + 1)).collect(),
        };
        vertices.into_iter().map(|i| i + offset).collect()
    }
    fn corner(&self, corner: Corner) -> usize {
        let (nx, ny) = (self.pattern.nx, self.pattern.ny);
        match corner {
            Corner::TopLeft => 0,
            Corner::TopRight => nx,
            Corner::BottomRight => ny * (nx + 1) + nx,
            Corner::BottomLeft => ny * (nx + 1),
        }
    }
}

/// Optional cylindrical or elliptical wrap of a panel's flat arrangement, applied in the panel's
/// local frame before its `Placement` (EXO-AV-002). Only initial positions change: rest
/// geometry, material coordinates and grain are untouched. The panel bends around an axis
/// parallel to local `y` through local `x = axis_x_m`; a positive radius curves toward local −z,
/// a negative one toward +z. With `half_width_m` the section is an ellipse whose semi-axis
/// across the panel is that and whose semi-axis in depth is the radius; the panel lies on it by
/// arc length. Beyond `max_angle_degrees` (of the ellipse's parameter) from the axis the panel
/// continues along the tangent.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelWrap {
    pub axis_x_m: f64,
    pub radius_m: f64,
    pub max_angle_degrees: f64,
    /// Semi-axis across the panel of an elliptical section; absent for a circle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub half_width_m: Option<f64>,
    /// A cone rather than a cylinder: the fraction of its radius (and half width) the section
    /// loses per metre down the panel (local −y), about the same axis, so a sleeve narrows from
    /// its cap toward the wrist round the arm; absent for none. Clamped to keep a tenth of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper_per_m: Option<f64>,
}

impl PanelWrap {
    pub fn validate(&self) -> Result<(), String> {
        if !self.axis_x_m.is_finite() || !self.radius_m.is_finite() || self.radius_m.abs() < 0.01 {
            return Err("Panel wrap needs a finite radius of at least 10 mm".into());
        }
        if !(self.max_angle_degrees > 0.0 && self.max_angle_degrees <= 180.0) {
            return Err("Panel wrap angle must be in (0°, 180°]".into());
        }
        if self
            .half_width_m
            .is_some_and(|a| !a.is_finite() || a < 0.01)
        {
            return Err("An elliptical panel wrap needs a half width of at least 10 mm".into());
        }
        if self
            .taper_per_m
            .is_some_and(|k| !k.is_finite() || !(0.0..=10.0).contains(&k))
        {
            return Err("A panel wrap's taper must be between 0 and 10 per metre".into());
        }
        Ok(())
    }

    /// How much of its radius the section keeps at local `y` (down the panel is −y).
    fn taper_scale(&self, y: f64) -> f64 {
        self.taper_per_m
            .map_or(1., |k| (1. + k * y.min(0.)).clamp(0.1, 1.))
    }

    /// Bend a local point `(u, −v, 0)` around the wrap axis.
    pub fn bend(&self, p: DVec3) -> DVec3 {
        if let Some(a) = self.half_width_m {
            return self.bend_ellipse(p, a);
        }
        let r0 = self.radius_m.abs();
        let r = r0 * self.taper_scale(p.y);
        let s = self.radius_m.signum();
        let dx = p.x - self.axis_x_m;
        let max = self.max_angle_degrees.to_radians();
        let theta = dx / r;
        let (t, rest) = if theta.abs() <= max {
            (theta, 0.0)
        } else {
            (max * theta.signum(), (theta.abs() - max) * r)
        };
        // Round the same axis (r0 below the panel's top line) whatever the taper leaves; without
        // a taper `r0 - r` is exactly zero and this is the plain cylinder, bit for bit.
        let on_arc = DVec3::new(
            self.axis_x_m + r * t.sin(),
            p.y,
            -s * ((r0 - r) + r * (1.0 - t.cos())),
        );
        let tangent = DVec3::new(t.cos(), 0.0, -s * t.sin()) * dx.signum();
        on_arc + tangent * rest + DVec3::Z * p.z
    }

    /// The ellipse `(a sin t, −s b (1 − cos t))`, walked by arc length from the axis.
    fn bend_ellipse(&self, p: DVec3, a: f64) -> DVec3 {
        const STEPS: usize = 256;
        let k = self.taper_scale(p.y);
        let b0 = self.radius_m.abs();
        let (a, b) = (a * k, b0 * k);
        let s = self.radius_m.signum();
        let dx = p.x - self.axis_x_m;
        let target = dx.abs();
        let max = self.max_angle_degrees.to_radians();
        let speed = |t: f64| (a * a * t.cos().powi(2) + b * b * t.sin().powi(2)).sqrt();
        let h = max / STEPS as f64;
        let (mut t, mut walked) = (0.0, 0.0);
        let mut rest = 0.0;
        loop {
            if t >= max - 1e-15 {
                rest = target - walked;
                t = max;
                break;
            }
            // Simpson's rule over one step.
            let segment = h / 6. * (speed(t) + 4. * speed(t + h / 2.) + speed(t + h));
            if walked + segment >= target {
                t += h * (target - walked) / segment;
                break;
            }
            walked += segment;
            t += h;
        }
        let side = if dx < 0. { -1. } else { 1. };
        let on_arc = DVec3::new(
            self.axis_x_m + side * a * t.sin(),
            p.y,
            -s * ((b0 - b) + b * (1.0 - t.cos())),
        );
        let tangent = DVec3::new(side * a * t.cos(), 0.0, -s * b * t.sin()).normalize_or_zero();
        on_arc + tangent * rest.max(0.) + DVec3::Z * p.z
    }
}

/// Archived pieces with the seams among them, as they were when archived.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchivedPieces {
    pub id: String,
    /// The pieces' ids and names when archived, in the order the archive holds them.
    pub ids: Vec<String>,
    pub names: Vec<String>,
    /// Seams between these pieces and pieces left on the board, sewn again on restore when
    /// those pieces are still there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seams: Vec<super::seam::SeamSpec>,
    /// Per-seam settings for archived crossing seams (`seams`), restored under each seam's
    /// restored id when its partner pieces are still on the board.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_folds: BTreeMap<String, SeamFold>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_zippers: BTreeMap<String, SeamZipper>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_tears: BTreeMap<String, Vec<[f64; 2]>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_strengths: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub inactive_seams: BTreeSet<String>,
    /// Middle of the board area they occupied, metres.
    pub center: DVec2,
    pub pieces: crate::authoring::clipboard::PatternClipboard,
}

/// Format tag of a native garment template. Everything FashionCraft writes uses it.
pub const TEMPLATE_FORMAT: &str = "fashioncraft-template";
/// Most panels supported in a garment template (shared by importers and validators).
pub const MAX_PANELS: usize = 1024;
/// Most seams supported in a garment template (shared by importers and sewing audit).
pub const MAX_SEAMS: usize = 4096;
/// Most total boundary segment references summed across all seams in a garment.
pub const MAX_TOTAL_SEAM_SEGMENTS: usize = 16_384;
/// Most combined outline, hole, and internal-line sample points across all panels in a garment.
pub const MAX_TOTAL_SAMPLE_POINTS: usize = 250_000;
/// Most compiled mesh vertices across all panels in a garment (checked both before and after meshing).
pub const MAX_TOTAL_VERTICES: usize = 2_000_000;
/// Most compiled mesh triangles across all panels in a garment (checked both before and after meshing).
pub const MAX_TOTAL_TRIANGLES: usize = 4_000_000;
/// Tags written by earlier builds and by upstream ClothCraft. Loose JSON documents carrying one
/// still open (read as [`TEMPLATE_FORMAT`]); nothing ever writes them, and a `.fcraft` archive
/// carrying one is refused.
pub const LEGACY_TEMPLATE_FORMATS: &[&str] = &["clothcraft-template", "marvelous-cloth-template"];

fn template_format<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let tag = String::deserialize(d)?;
    Ok(if LEGACY_TEMPLATE_FORMATS.contains(&tag.as_str()) {
        TEMPLATE_FORMAT.into()
    } else {
        tag
    })
}

/// Format the top 3 panels by count (descending, ties broken lexicographically by panel ID).
fn format_dominant_panels(mut counts: Vec<(&str, usize)>, unit: &str) -> String {
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    counts.truncate(3);
    counts
        .into_iter()
        .map(|(id, count)| format!("{id} ({count} {unit})"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_f64_estimate(value: f64) -> String {
    if (0.0..1e18).contains(&value) {
        format!("estimated {} > ", value as u64)
    } else {
        String::new()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GarmentTemplate {
    #[serde(deserialize_with = "template_format")]
    pub format: String,
    pub version: u32,
    pub name: String,
    pub fabrics: Vec<Fabric>,
    /// Optional visual metadata keyed by stable fabric ID, excluded from physics.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fabric_appearance: BTreeMap<String, super::appearance::FabricAppearance>,
    /// Nonphysical artwork placements; asset IDs are opaque, not file paths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphics: Vec<super::graphics::GraphicPlacement>,
    /// Construction annotations only; they do not create physical fasteners.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trims: Vec<super::trims::Trim>,
    pub panels: Vec<Panel>,
    pub seams: Vec<SeamSpec>,
    /// Editable two-piece relations, never a solver constraint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirror_links: Vec<MirrorLink>,
    /// Authored world holds, identified by exact material coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pin_targets: Vec<super::pins::MaterialPinTarget>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frozen_panels: Vec<super::pins::FrozenPanel>,
    /// Panels taken out of the simulation: held in place, and no contact with any cloth.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deactivated_panels: Vec<super::pins::DeactivatedPanel>,
    /// Pieces whose front face is the other side (flipped normal): only the look changes, the
    /// back colour shows where the front did.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub flipped_panels: BTreeSet<String>,
    /// Pieces taken off the board and out of the simulation, kept with the document so they
    /// can be brought back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive: Vec<ArchivedPieces>,
    /// Fold angle and strength of seams, by seam id: the two pieces meet at that angle.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_folds: BTreeMap<String, SeamFold>,
    /// Zippers on seams, by seam id: only the share of the seam the slider has closed is
    /// sewn, from the seam's start.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_zippers: BTreeMap<String, SeamZipper>,
    /// Where each piece's fabric texture sits, by piece id: the image moved this far across the
    /// piece, in its material coordinates (metres). Looks only.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub texture_offsets: BTreeMap<String, glam::DVec2>,
    /// Where each piece's island sits in the UV layout used by exports and the baked atlas, by
    /// piece id; pieces without one are placed automatically. Never the look in the editor.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub uv_layout: BTreeMap<String, super::uv_layout::UvPlacement>,
    /// Steam brushed onto the pieces: each stamp shrinks or stretches the cloth under it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steam: Vec<super::steam::SteamStamp>,
    /// Torn stretches of seams, by seam id, as shares of the seam's length: left unsewn, as a
    /// ripped seam is.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_tears: BTreeMap<String, Vec<[f64; 2]>>,
    /// Breaking strength of seams, by seam id, in newtons per metre of seam: while simulating,
    /// a stitch whose pull per metre stays above it for [`super::seam_break::BREAK_HOLD_S`]
    /// breaks, and the stretch it sewed is added to the seam's tears. Absent = never breaks.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seam_strengths: BTreeMap<String, f64>,
    /// Seams switched off, by id: kept in the document but not sewn, with their folds and
    /// zippers (Sewing › Activate all seams turns them back on).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub inactive_seams: BTreeSet<String>,
    /// Tacks: two points of the cloth held together (basting, or a button fastened to its
    /// buttonhole).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tacks: Vec<Tack>,
    /// Folds along internal lines: a rest angle and a stiffening of the crease.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line_folds: Vec<LineFold>,
    /// Elastic and tape along contour segments and internal lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line_springs: Vec<LineSpring>,
    /// Shrinkage by panel id: [warp, weft] in percent of the cut size (100 = none). Below 100
    /// the piece draws in along that grain direction, as a fabric that shrinks; its mass stays.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panel_shrink: BTreeMap<String, [f64; 2]>,
    /// Inflating pressure by panel id, Pa: each triangle is pushed along its normal (the side
    /// its winding faces) with p times its area; negative values pull. Absent = 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panel_pressure: BTreeMap<String, f64>,
    /// Panels simulated with their fabric stiffened `STRENGTHEN_FACTOR` times, to hold their
    /// shape while a garment settles; usually switched off afterwards.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub strengthened_panels: BTreeSet<String>,
    /// Panels that keep a captured 3D shape: each vertex is drawn softly to the captured shape
    /// best fitted (rotated and moved) to where the panel is going, so it moves and collides as
    /// a whole but holds its form.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solidified_panels: Vec<super::pins::FrozenPanel>,
    /// Simulation layer by panel id (absent = 0): where two pieces of different layers touch,
    /// only the higher (outer) one gives way, as if the lower lay under it unmoved. Used to
    /// settle layered garments, then usually reset to 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panel_layers: BTreeMap<String, u32>,
    /// Cylindrical arrangement wraps by panel id; absent in older documents.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panel_wraps: BTreeMap<String, PanelWrap>,
    /// Panels locked on the 2D board: they cannot be picked or box-selected there. A selection
    /// aid only, like the 2D lock of other pattern tools: nothing physical depends on it and
    /// the 3D view, the inspector and scripts can still edit a locked panel.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub locked_panels: BTreeSet<String>,
    /// Internal lines locked on the 2D board, so clicks and boxes reach only the pieces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub internal_lines_locked: bool,
    /// The authored pins hold on to the avatar: while an animation records, each pinned point
    /// moves with the spot of the skin it was nearest. Still, nothing changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pins_attached: bool,
    /// Sizes, grade rules and points of measure. The panels are the base size; other sizes
    /// are derived, and the size on show is what compiles. Absent in ungraded documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grading: Option<super::grading::Grading>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MirrorLink {
    pub a: String,
    pub b: String,
    pub axis: super::shapes::MirrorAxis,
}
/// Highest simulation layer a panel can take.
pub const MAX_LAYER: u32 = 9;
/// Elastic or tape along a contour segment or internal line of a piece.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineSpring {
    pub panel: String,
    /// A polygon edge or internal line name, or a rectangle side (top, right, bottom, left).
    pub line: String,
    pub kind: LineKind,
    /// Rest length, percent of the cut length: below 100 an elastic draws the line in.
    pub ratio: f64,
    /// Axial stiffness, N: the pull per unit of stretch beyond the rest length.
    pub strength: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    /// Gathers the line to `ratio` of its length.
    Elastic,
    /// Keeps the line from stretching (`ratio` 100).
    Tape,
    /// Draws the line in a little, as a tight seam does, so the cloth beside it puckers.
    Puckering,
}

impl LineSpring {
    pub fn elastic(panel: &str, line: &str) -> Self {
        Self {
            panel: panel.into(),
            line: line.into(),
            kind: LineKind::Elastic,
            ratio: 80.,
            strength: 20.,
        }
    }
    pub fn tape(panel: &str, line: &str) -> Self {
        Self {
            panel: panel.into(),
            line: line.into(),
            kind: LineKind::Tape,
            ratio: 100.,
            strength: 2000.,
        }
    }
    /// Puckering: the line drawn in to 92 % with a moderate pull, so the cloth beside it
    /// ripples in small puckers rather than gathering.
    pub fn puckering(panel: &str, line: &str) -> Self {
        Self {
            panel: panel.into(),
            line: line.into(),
            kind: LineKind::Puckering,
            ratio: 92.,
            strength: 40.,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if !(30.0..=100.0).contains(&self.ratio) || !(0.1..=10_000.0).contains(&self.strength) {
            return Err(
                "Elastic and tape need a ratio of 30 to 100 % and a strength of 0.1 to 10000 N"
                    .into(),
            );
        }
        if self.kind == LineKind::Tape && self.ratio != 100. {
            return Err("Tape keeps the cut length (ratio 100 %)".into());
        }
        Ok(())
    }
}

/// The angle at which a seam's two pieces meet, as a cloth tool's seam fold angle: 180° flat,
/// below 180 folding toward the side the faces' normal points to. Strength multiplies the
/// fabric's bending stiffness across the seam.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeamFold {
    pub angle: f64,
    pub strength: f64,
}

impl Default for SeamFold {
    fn default() -> Self {
        Self {
            angle: 180.,
            strength: 1.,
        }
    }
}

/// A zipper along a seam. The slider has closed its first `closed` share, from 0 (open, the
/// two sides apart) to 1 (closed all along); the tape is `width_m` wide.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeamZipper {
    pub closed: f64,
    pub width_m: f64,
}

impl Default for SeamZipper {
    fn default() -> Self {
        Self {
            closed: 1.,
            width_m: 0.012,
        }
    }
}

/// Two material points held together by a stiff zero-length spring.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tack {
    pub id: String,
    pub a: TackPoint,
    pub b: TackPoint,
}

/// A point of a piece, in its material coordinates (metres).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TackPoint {
    pub panel: String,
    pub uv: glam::DVec2,
}

/// Stiffness of a tack, N/m.
pub const TACK_STIFFNESS: f64 = 500.;
/// Prefix of the tacks that fasten a button to its buttonhole.
pub const FASTEN_PREFIX: &str = "fasten:";

impl CompiledGarment {
    /// The vertices and barycentric weights of a material point: the panel's triangle that
    /// holds `uv` (or the nearest one, its weights clamped to its edges).
    pub fn material_point(&self, panel: &str, uv: glam::DVec2) -> Option<Vec<(usize, f64)>> {
        let range = self.panels.iter().find(|r| r.id == panel)?;
        let mut best: Option<(f64, [usize; 3], [f64; 3])> = None;
        for t in &self.mesh.triangles[range.triangles.clone()] {
            let [a, b, c] = t.vertices.map(|v| self.mesh.uv[v]);
            let (e0, e1, e2) = (b - a, c - a, uv - a);
            let det = e0.perp_dot(e1);
            if det.abs() < 1e-18 {
                continue;
            }
            let wb = e2.perp_dot(e1) / det;
            let wc = e0.perp_dot(e2) / det;
            let w = [1. - wb - wc, wb, wc];
            let score = w.iter().copied().fold(f64::INFINITY, f64::min);
            if best.as_ref().is_none_or(|(s, ..)| score > *s) {
                best = Some((score, t.vertices, w));
            }
        }
        let (_, vertices, w) = best?;
        let w = w.map(|x| x.max(0.));
        let sum: f64 = w.iter().sum();
        Some(
            vertices
                .iter()
                .zip(w)
                .filter(|(_, x)| *x > 0.)
                .map(|(v, x)| (*v, x / sum))
                .collect(),
        )
    }
}

/// A fold along an internal line, as a cloth tool's fold angle and strength.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineFold {
    pub panel: String,
    pub line: String,
    /// Fold angle, degrees, 0 to 360: 180 is flat; below 180 the piece folds toward the side
    /// its normal faces, above 180 away from it.
    pub angle: f64,
    /// Bending stiffness of the crease, times the fabric's.
    pub strength: f64,
}

impl LineFold {
    pub fn new(panel: &str, line: &str) -> Self {
        Self {
            panel: panel.into(),
            line: line.into(),
            angle: 90.,
            strength: 10.,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=360.0).contains(&self.angle) || !(1.0..=1000.0).contains(&self.strength) {
            return Err("A fold needs an angle of 0 to 360° and a strength of 1 to 1000".into());
        }
        Ok(())
    }
}

/// One tension-only spring of an elastic or tape: E = ½·k·max(0, |x_a − x_b| − rest)².
#[derive(Clone, Debug)]
pub struct CompiledLine {
    pub vertices: [usize; 2],
    pub rest: f64,
    pub stiffness: f64,
}

/// Minimum relative wing altitude `|(k - p) × (q - p)| / (|k - p| · |q - p|)` (`sin α`)
/// required for a seam-fold hinge wing `(p, q, k)` in initial 3D and (when same-panel) rest 2D.
/// Sits 10+ orders of magnitude above floating-point collinearity noise (~1e-16..5.7e-14 on
/// rotated lines) and well below legitimate mesh triangles, while keeping `energy::bending`
/// gradients and local 3×3 Hessians well-conditioned in f64 even at maximum fold strength (1000).
const MIN_SEAM_FOLD_WING_SIN: f64 = 1e-3;

/// All triangles holding the edge `(a, b)`, each paired with its third vertex, in mesh order.
fn edge_triangles(mesh: &crate::model::Mesh, a: usize, b: usize) -> Vec<(usize, usize)> {
    mesh.triangles
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let v = t.vertices;
            if v.contains(&a) && v.contains(&b) {
                v.into_iter().find(|&x| x != a && x != b).map(|c| (i, c))
            } else {
                None
            }
        })
        .collect()
}

/// Relative sine of the angle of wing `(p, q, k)` if it is strictly non-flat in initial 3D
/// and (when all three vertices belong to the same panel) in rest 2D UV coordinates.
fn seam_fold_wing_sin(
    mesh: &crate::model::Mesh,
    x: &[DVec3],
    vertex_panel: &[usize],
    p: usize,
    q: usize,
    k: usize,
) -> Option<f64> {
    if p == q || k == p || k == q {
        return None;
    }
    let e3 = x[q] - x[p];
    let r3 = x[k] - x[p];
    let e3_len = e3.length();
    let r3_len = r3.length();
    if !e3_len.is_finite() || !r3_len.is_finite() || e3_len <= 1e-12 || r3_len <= 1e-12 {
        return None;
    }
    let denom3 = r3_len.max(1e-12) * e3_len;
    let cross3 = r3.cross(e3).length();
    if !cross3.is_finite() || cross3 <= MIN_SEAM_FOLD_WING_SIN * denom3 {
        return None;
    }
    let mut min_sin = cross3 / denom3;
    if vertex_panel[p] == vertex_panel[q] && vertex_panel[p] == vertex_panel[k] {
        let e2 = mesh.uv[q] - mesh.uv[p];
        let r2 = mesh.uv[k] - mesh.uv[p];
        let e2_len = e2.length();
        let r2_len = r2.length();
        if !e2_len.is_finite() || !r2_len.is_finite() || e2_len <= 1e-12 || r2_len <= 1e-12 {
            return None;
        }
        let denom2 = r2_len.max(1e-12) * e2_len;
        let cross2 = r2.perp_dot(e2).abs();
        if !cross2.is_finite() || cross2 <= MIN_SEAM_FOLD_WING_SIN * denom2 {
            return None;
        }
        min_sin = min_sin.min(cross2 / denom2);
    }
    Some(min_sin)
}

/// Select the incident triangles `(ta, tb)` and oriented hinge vertices `[p, q, c, d]` for a
/// seam-fold edge pair `(a0, a1)` / `(b0, b1)`.
///
/// Preserves the first mesh-order pair `(tas[0], tbs[0])` bit-identically whenever both wings
/// are already non-flat. If the default pair has a flat wing (e.g. on a two-sided internal line
/// at a crossing), searches the remaining incident triangle pairs — preferring consistent
/// opposite seam winding (`winds(ta, a0, a1) != winds(tb, b0, b1)`) so front normals agree in
/// `energy::bending` — and drops the hinge only when no valid pair exists.
fn select_seam_fold_hinge(
    mesh: &crate::model::Mesh,
    x: &[DVec3],
    vertex_panel: &[usize],
    a0: usize,
    a1: usize,
    b0: usize,
    b1: usize,
) -> Option<(usize, usize, [usize; 4])> {
    let tas = edge_triangles(mesh, a0, a1);
    let tbs = edge_triangles(mesh, b0, b1);
    let (Some(&(ta0, c0)), Some(&(tb0, d0))) = (tas.first(), tbs.first()) else {
        return None;
    };
    let check_pair =
        |(ta, c): (usize, usize), (_tb, d): (usize, usize)| -> Option<([usize; 4], f64)> {
            let (p, q) = if winds(&mesh.triangles[ta].vertices, a0, a1) {
                (a0, a1)
            } else {
                (a1, a0)
            };
            let sc = seam_fold_wing_sin(mesh, x, vertex_panel, p, q, c)?;
            let sd = seam_fold_wing_sin(mesh, x, vertex_panel, p, q, d)?;
            Some(([p, q, c, d], sc.min(sd)))
        };
    if let Some((verts, _)) = check_pair((ta0, c0), (tb0, d0)) {
        return Some((ta0, tb0, verts));
    }
    let mut best: Option<(bool, bool, f64, usize, usize, [usize; 4])> = None;
    for (ia, &(ta, c)) in tas.iter().enumerate() {
        let wa = winds(&mesh.triangles[ta].vertices, a0, a1);
        for (ib, &(tb, d)) in tbs.iter().enumerate() {
            if ia == 0 && ib == 0 {
                continue;
            }
            let Some((verts, min_sin)) = check_pair((ta, c), (tb, d)) else {
                continue;
            };
            let opposite_winding = wa != winds(&mesh.triangles[tb].vertices, b0, b1);
            let keep_ta = ia == 0;
            let better = match best {
                None => true,
                Some((b_opp, b_keep, b_sin, _, _, _)) => {
                    (opposite_winding, keep_ta) > (b_opp, b_keep)
                        || ((opposite_winding, keep_ta) == (b_opp, b_keep) && min_sin > b_sin)
                }
            };
            if better {
                best = Some((opposite_winding, keep_ta, min_sin, ta, tb, verts));
            }
        }
    }
    best.map(|(_, _, _, ta, tb, verts)| (ta, tb, verts))
}

/// Whether `vertices`, in winding order, run from `a` to `b`.
fn winds(vertices: &[usize; 3], a: usize, b: usize) -> bool {
    (0..3).any(|k| vertices[k] == a && vertices[(k + 1) % 3] == b)
}

/// `chain` carried on at both ends along mesh edges that continue it in a straight line
/// (within about 2.5°), stopping topologically at any vertex or edge belonging to another
/// constrained boundary or internal line (`other_constrained_vertices`, `other_constrained_edges`).
fn extend_straight(
    mesh: &crate::model::Mesh,
    panel_triangles: &[crate::model::Triangle],
    chain: &[usize],
    other_constrained_vertices: &BTreeSet<usize>,
    other_constrained_edges: &BTreeSet<[usize; 2]>,
) -> Vec<usize> {
    if chain.len() < 2 || chain.first() == chain.last() {
        return chain.to_vec();
    }
    let mut neighbours: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for t in panel_triangles {
        let [a, b, c] = t.vertices;
        for (p, q) in [(a, b), (b, c), (c, a)] {
            neighbours.entry(p).or_default().insert(q);
            neighbours.entry(q).or_default().insert(p);
        }
    }
    let carry = |mut prev: usize, mut end: usize, seen: &BTreeSet<usize>| {
        let mut more: Vec<usize> = vec![];
        if other_constrained_vertices.contains(&end) {
            return more;
        }
        for _ in 0..64 {
            let Some(dir) = (mesh.uv[end] - mesh.uv[prev]).try_normalize() else {
                break;
            };
            let next = neighbours.get(&end).and_then(|ns| {
                ns.iter().copied().find(|&w| {
                    !seen.contains(&w)
                        && !more.contains(&w)
                        && !other_constrained_edges.contains(&[end.min(w), end.max(w)])
                        && (mesh.uv[w] - mesh.uv[end])
                            .try_normalize()
                            .is_some_and(|d| d.dot(dir) > 0.999)
                })
            });
            let Some(w) = next else { break };
            more.push(w);
            if other_constrained_vertices.contains(&w) {
                break;
            }
            prev = end;
            end = w;
        }
        more
    };
    let seen: BTreeSet<usize> = chain.iter().copied().collect();
    let n = chain.len();
    let tail = carry(chain[n - 2], chain[n - 1], &seen);
    let mut head = carry(chain[1], chain[0], &seen);
    head.reverse();
    head.into_iter()
        .chain(chain.iter().copied())
        .chain(tail)
        .collect()
}

/// Allowed shrinkage, percent of the cut size.
pub const SHRINK_RANGE: std::ops::RangeInclusive<f64> = 50.0..=150.0;

/// Scale a panel's rest shape by `warp` and `weft` along its grain: rest coordinates X become
/// S·X with S = R·diag(warp, weft)·Rᵀ, so a warp fibre's rest length is `warp` times its cut
/// length. Masses are left as cut.
pub(crate) fn shrink(out: &mut CompiledGarment, range: &PanelRange, warp: f64, weft: f64) {
    let (s, c) = out.materials[range.material]
        .grain_degrees
        .to_radians()
        .sin_cos();
    let r = glam::DMat2::from_cols(glam::DVec2::new(c, s), glam::DVec2::new(-s, c));
    let scale = r * glam::DMat2::from_diagonal(glam::DVec2::new(warp, weft)) * r.transpose();
    let inverse = scale.inverse();
    for t in &mut out.mesh.triangles[range.triangles.clone()] {
        t.rest = t.rest.map(|p| scale * p);
        t.inv_dm *= inverse;
        t.area *= warp * weft;
    }
    for a in &mut out.mesh.rest_area[range.vertices.clone()] {
        *a *= warp * weft;
    }
}

/// Largest pressure magnitude on a panel, Pa.
pub const MAX_PRESSURE: f64 = 2000.;
/// Stiffness factor of a strengthened panel.
pub const STRENGTHEN_FACTOR: f64 = 10.;

/// A solidified panel's vertices and the captured shape they are drawn to.
#[derive(Clone, Debug)]
pub struct SolidGroup {
    pub vertices: Vec<usize>,
    pub reference: Vec<DVec3>,
}

#[derive(Clone, Debug)]
pub struct PanelRange {
    pub id: String,
    pub vertices: Range<usize>,
    pub triangles: Range<usize>,
    pub material: usize,
    pub boundaries: BTreeMap<String, Vec<usize>>,
}
#[derive(Clone, Debug)]
pub struct CompiledGarment {
    pub mesh: Mesh,
    pub initial_state: State,
    /// Flat arrangement before authored world targets; not material rest shape.
    pub arrangement_positions: Vec<DVec3>,
    /// Legacy constraints before adding authored world targets.
    pub legacy_pins: Vec<Option<DVec3>>,
    /// Membership remains explicit when an authored target coincides with a legacy pin.
    pub authored_holds: Vec<bool>,
    /// Vertices of deactivated panels: the solver leaves them out of every contact.
    pub inert: Vec<bool>,
    /// Simulation layer of each vertex's panel; empty when every panel is on layer 0.
    pub layers: Vec<u32>,
    /// Solidified panels: their vertices and captured reference positions.
    pub solid: Vec<SolidGroup>,
    /// Pressure on each triangle, Pa; empty when no panel has any.
    pub pressure: Vec<f64>,
    /// Elastic and tape as tension-only springs between consecutive vertices of their lines.
    pub lines: Vec<CompiledLine>,
    /// One orientation-bound material per panel, derived from shared fabric properties.
    pub materials: Vec<Material>,
    pub vertex_material: Vec<usize>,
    pub seams: Vec<CompiledSeam>,
    /// Arrangement junction vertices (interior crossings and T-junctions involving internal
    /// lines) in global garment vertex indices, populated from each arranged polygon panel's
    /// `MeshedPolygon.junction_vertices` (empty on legacy Fast Path A/B panels and panels
    /// reverted to legacy by garment-level retry; never contains ordinary outer corners).
    pub junction_vertices: BTreeSet<usize>,
    /// Additional local seam vertex-pair exclusions beyond direct `CompiledSeam::contact_exclusions()`
    /// (0D arrangement junctions and 1D multi-layer transitive stretches), sorted and deduplicated
    /// as canonical `[u, v]` (`u < v`) pairs never sharing a mesh triangle.
    pub extra_seam_exclusions: Vec<[usize; 2]>,
    pub panels: Vec<PanelRange>,
    pub warnings: Vec<String>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn unique_ids<'a>(ids: impl Iterator<Item = &'a str>, kind: &str) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !valid_id(id) || !seen.insert(id) {
            return Err(format!("Invalid or duplicate {kind} id: {id}"));
        }
    }
    Ok(())
}
impl GarmentTemplate {
    /// Every panel ID currently occupied on the board or still referenced by any entry in
    /// `self.archive` (archived pieces' own IDs and archived crossing seams' partner IDs).
    /// Panel-creating commands and importers skip these IDs so restoring an archived piece
    /// never attaches a stale crossing seam onto an unrelated replacement panel.
    pub fn reserved_panel_ids(&self) -> BTreeSet<String> {
        let mut ids: BTreeSet<String> = self.panels.iter().map(|p| p.id.clone()).collect();
        for entry in &self.archive {
            ids.extend(entry.ids.iter().cloned());
            ids.extend(entry.pieces.panel_ids().map(str::to_string));
            for seam in &entry.seams {
                for r in seam.references() {
                    ids.insert(r.panel.clone());
                }
            }
        }
        ids
    }

    /// Returns `true` if `id` is used by an active panel or still referenced by `self.archive`.
    pub fn panel_id_in_use(&self, id: &str) -> bool {
        self.panels.iter().any(|p| p.id == id)
            || self.archive.iter().any(|entry| {
                entry.ids.iter().any(|a| a == id)
                    || entry.pieces.panel_ids().any(|a| a == id)
                    || entry
                        .seams
                        .iter()
                        .any(|s| s.references().any(|r| r.panel == id))
            })
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let template: Self =
            serde_json::from_str(&fs::read_to_string(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        template.compile()?;
        Ok(template)
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.compile()?;
        fs::write(
            path,
            serde_json::to_string_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
    /// Reject hostile or overly dense garments before constrained Delaunay meshing.
    ///
    /// Bounds total flattened outline + hole + internal-line sample points across all panels and
    /// checks a conservative lower bound on compiled vertices and triangles derived from each
    /// panel's meshing density (`target_edge_m`, `anisotropy`, `quads`) and net material area.
    fn check_garment_budget(
        &self,
        max_vertices: usize,
        max_triangles: usize,
    ) -> Result<(), String> {
        let mut total_samples = 0usize;
        let mut est_vertices = 0usize;
        let mut est_triangles = 0usize;
        let mut panel_est_vertices: Vec<(&str, usize)> = Vec::with_capacity(self.panels.len());
        let mut panel_est_triangles: Vec<(&str, usize)> = Vec::with_capacity(self.panels.len());
        for panel in &self.panels {
            if let Some(polygon) = &panel.polygon {
                let settings = polygon.meshing_settings();
                if settings.validate().is_err() || polygon.validate_outer_structure().is_err() {
                    // Defer malformed settings/outlines to the panel loop so existing errors hold.
                    continue;
                }
                let mut outer = Vec::new();
                for i in 0..polygon.points.len() {
                    let samples = polygon.edge_points(i)?;
                    let added = samples.len().saturating_sub(1);
                    total_samples = total_samples.saturating_add(added);
                    if total_samples > MAX_TOTAL_SAMPLE_POINTS {
                        return Err(format!(
                            "Garment exceeds total contour/line sampling budget ({total_samples} > {MAX_TOTAL_SAMPLE_POINTS} sample points)"
                        ));
                    }
                    outer.extend_from_slice(&samples[..added]);
                    if outer.len() > 4096 {
                        return Err("Contour subdivision budget exceeded".into());
                    }
                }
                if polygon.holes.len() > super::domain::MAX_HOLES_PER_PANEL
                    || polygon.lines.len() > super::domain::MAX_INTERNAL_LINES_PER_PANEL
                {
                    return Err(format!(
                        "At most {} holes and {} internal lines are supported per panel",
                        super::domain::MAX_HOLES_PER_PANEL,
                        super::domain::MAX_INTERNAL_LINES_PER_PANEL
                    ));
                }
                for hole in &polygon.holes {
                    total_samples = total_samples.saturating_add(hole.points.len());
                    if total_samples > MAX_TOTAL_SAMPLE_POINTS {
                        return Err(format!(
                            "Garment exceeds total contour/line sampling budget ({total_samples} > {MAX_TOTAL_SAMPLE_POINTS} sample points)"
                        ));
                    }
                }
                let mut line_paths: Vec<Vec<DVec2>> = Vec::with_capacity(polygon.lines.len());
                for line in &polygon.lines {
                    let pts = line.samples()?;
                    total_samples = total_samples.saturating_add(pts.len());
                    if total_samples > MAX_TOTAL_SAMPLE_POINTS {
                        return Err(format!(
                            "Garment exceeds total contour/line sampling budget ({total_samples} > {MAX_TOTAL_SAMPLE_POINTS} sample points)"
                        ));
                    }
                    line_paths.push(pts);
                }

                // Conservative lower bound on constrained boundary vertices and triangle count.
                let mut outer_metric_verts = 0usize;
                for i in 0..outer.len() {
                    let a = settings.to_metric(outer[i]);
                    let b = settings.to_metric(outer[(i + 1) % outer.len()]);
                    let count = a.distance(b).ceil().max(1.0);
                    if !count.is_finite() || count > max_vertices as f64 {
                        let est = format_f64_estimate(count);
                        return Err(format!(
                            "Panel {} contour sampling density exceeds total garment vertex budget ({est}{max_vertices} vertices; increase target_edge_m)",
                            panel.id
                        ));
                    }
                    outer_metric_verts = outer_metric_verts.saturating_add(count as usize);
                }
                let mut constraint_metric_verts = outer_metric_verts;
                for hole in &polygon.holes {
                    let n = hole.points.len();
                    for i in 0..n {
                        let a = settings.to_metric(hole.points[i]);
                        let b = settings.to_metric(hole.points[(i + 1) % n]);
                        let count = a.distance(b).ceil().max(1.0);
                        if !count.is_finite() || count > max_vertices as f64 {
                            let est = format_f64_estimate(count);
                            return Err(format!(
                                "Panel {} hole sampling density exceeds total garment vertex budget ({est}{max_vertices} vertices; increase target_edge_m)",
                                panel.id
                            ));
                        }
                        constraint_metric_verts =
                            constraint_metric_verts.saturating_add(count as usize);
                    }
                }
                for pts in &line_paths {
                    for pair in pts.windows(2) {
                        let a = settings.to_metric(pair[0]);
                        let b = settings.to_metric(pair[1]);
                        let count = a.distance(b).ceil().max(1.0);
                        if !count.is_finite() || count > max_vertices as f64 {
                            let est = format_f64_estimate(count);
                            return Err(format!(
                                "Panel {} internal-line sampling density exceeds total garment vertex budget ({est}{max_vertices} vertices; increase target_edge_m)",
                                panel.id
                            ));
                        }
                        constraint_metric_verts =
                            constraint_metric_verts.saturating_add(count as usize);
                    }
                }

                let mut net_area_m2 = super::domain::area(&outer);
                for hole in &polygon.holes {
                    let ha = super::domain::area(&hole.points);
                    if ha < 0.0 {
                        net_area_m2 += ha;
                    }
                }
                let tri_lb = if net_area_m2 > 0.0 {
                    let cell_area =
                        settings.target_edge_m * settings.target_edge_m * settings.anisotropy;
                    let max_metric_area = if settings.quads {
                        0.5
                    } else {
                        3.0_f64.sqrt() / 4.0
                    };
                    // 0.9 factor absorbs floating-point tolerance without false positives.
                    let raw = (net_area_m2 / (cell_area * max_metric_area) * 0.9).floor();
                    if !raw.is_finite() || raw > max_triangles as f64 {
                        let est = format_f64_estimate(raw);
                        return Err(format!(
                            "Panel {} meshing density exceeds total garment triangle budget ({est}{max_triangles} triangles; increase target_edge_m)",
                            panel.id
                        ));
                    }
                    raw as usize
                } else {
                    0
                };
                // Euler lower bound: a planar triangulation with F faces and B boundary verts
                // satisfies V >= (F + B) / 2, and every metric constraint vertex is preserved.
                let vert_lb = constraint_metric_verts.max((tri_lb + outer_metric_verts) / 2);
                est_vertices = est_vertices.saturating_add(vert_lb);
                est_triangles = est_triangles.saturating_add(tri_lb);
                panel_est_vertices.push((panel.id.as_str(), vert_lb));
                panel_est_triangles.push((panel.id.as_str(), tri_lb));
            } else {
                total_samples = total_samples.saturating_add(4);
                if total_samples > MAX_TOTAL_SAMPLE_POINTS {
                    return Err(format!(
                        "Garment exceeds total contour/line sampling budget ({total_samples} > {MAX_TOTAL_SAMPLE_POINTS} sample points)"
                    ));
                }
                let nx = panel.pattern.nx;
                let ny = panel.pattern.ny;
                let verts = nx.saturating_add(1).saturating_mul(ny.saturating_add(1));
                let tris = nx.saturating_mul(ny).saturating_mul(2);
                est_vertices = est_vertices.saturating_add(verts);
                est_triangles = est_triangles.saturating_add(tris);
                panel_est_vertices.push((panel.id.as_str(), verts));
                panel_est_triangles.push((panel.id.as_str(), tris));
            }
        }
        if est_vertices > max_vertices {
            let top = format_dominant_panels(panel_est_vertices, "vertices");
            return Err(format!(
                "Garment meshing density exceeds total vertex budget (estimated {est_vertices} > {max_vertices} vertices; top panels: {top}; increase target_edge_m or reduce panel count)"
            ));
        }
        if est_triangles > max_triangles {
            let top = format_dominant_panels(panel_est_triangles, "triangles");
            return Err(format!(
                "Garment meshing density exceeds total triangle budget (estimated {est_triangles} > {max_triangles} triangles; top panels: {top}; increase target_edge_m or reduce panel count)"
            ));
        }
        Ok(())
    }
    pub fn compile(&self) -> Result<CompiledGarment, String> {
        self.compile_with_mesh_budget(MAX_TOTAL_VERTICES, MAX_TOTAL_TRIANGLES)
    }
    pub(crate) fn compile_with_mesh_budget(
        &self,
        max_vertices: usize,
        max_triangles: usize,
    ) -> Result<CompiledGarment, String> {
        self.compile_with_mesh_budget_and_ogc_flag(max_vertices, max_triangles, true)
            .map(|(compiled, _)| compiled)
    }
    /// Compile the template and report whether the returned mesh still uses the panel-level
    /// OGC arrangement rescue (`true` only when Pass 1 succeeded with at least one panel rescued
    /// and Pass 2 legacy retry was not taken). Passing `allow_ogc_arrangement_rescue = false`
    /// forces the legacy mesh for all OGC-refused `LegacyDisjointWithFallback` panels.
    pub(crate) fn compile_with_ogc_rescue_flag(
        &self,
        allow_ogc_arrangement_rescue: bool,
    ) -> Result<(CompiledGarment, bool), String> {
        self.compile_with_mesh_budget_and_ogc_flag(
            MAX_TOTAL_VERTICES,
            MAX_TOTAL_TRIANGLES,
            allow_ogc_arrangement_rescue,
        )
    }
    fn compile_with_mesh_budget_and_ogc_flag(
        &self,
        max_vertices: usize,
        max_triangles: usize,
        allow_ogc_arrangement_rescue: bool,
    ) -> Result<(CompiledGarment, bool), String> {
        // A graded garment compiles in the sizes on show; the derived template carries no
        // grading, so this does not recurse.
        if let Some(grading) = &self.grading {
            grading.validate()?;
            if let Some(sized) = super::grading::apply::view(self)? {
                return sized.compile_with_mesh_budget_and_ogc_flag(
                    max_vertices,
                    max_triangles,
                    allow_ogc_arrangement_rescue,
                );
            }
        }
        if !allow_ogc_arrangement_rescue {
            let mut ignored = false;
            return self
                .compile_with_mesh_budget_pass(max_vertices, max_triangles, false, &mut ignored)
                .map(|compiled| (compiled, false));
        }
        let mut any_ogc_fallback = false;
        match self.compile_with_mesh_budget_pass(
            max_vertices,
            max_triangles,
            true,
            &mut any_ogc_fallback,
        ) {
            Ok(compiled) => Ok((compiled, any_ogc_fallback)),
            Err(_) if any_ogc_fallback => {
                // One order-independent garment-level retry using the legacy mesh for all panels
                // that switched to arrangement solely because OGC refused their legacy mesh.
                // If both passes fail, return the second (legacy) error.
                let mut ignored = false;
                self.compile_with_mesh_budget_pass(max_vertices, max_triangles, false, &mut ignored)
                    .map(|compiled| (compiled, false))
            }
            Err(err) => Err(err),
        }
    }
    fn compile_with_mesh_budget_pass(
        &self,
        max_vertices: usize,
        max_triangles: usize,
        allow_ogc_arrangement_rescue: bool,
        any_ogc_fallback: &mut bool,
    ) -> Result<CompiledGarment, String> {
        if let Some(id) = self
            .locked_panels
            .iter()
            .find(|id| !self.panels.iter().any(|p| &p.id == *id))
        {
            return Err(format!("Locked panel {id} is not in the template"));
        }
        for (id, wrap) in &self.panel_wraps {
            if !self.panels.iter().any(|p| &p.id == id) {
                return Err(format!("Panel wrap refers to unknown panel {id}"));
            }
            wrap.validate()?;
        }
        for id in &self.flipped_panels {
            if !self.panels.iter().any(|p| &p.id == id) {
                return Err(format!("Flipped panel {id} is not in the template"));
            }
        }
        for (id, offset) in &self.texture_offsets {
            if !self.panels.iter().any(|p| &p.id == id) || !offset.is_finite() {
                return Err(format!("Texture position on unknown piece {id}"));
            }
        }
        for (id, placement) in &self.uv_layout {
            if !self.panels.iter().any(|p| &p.id == id) {
                return Err(format!("UV island of unknown piece {id}"));
            }
            placement.validate()?;
        }
        for (id, tears) in &self.seam_tears {
            if !self.seams.iter().any(|s| &s.id == id) {
                return Err(format!("Tear on unknown seam {id}"));
            }
            if tears.len() > 64
                || tears.iter().any(|[lo, hi]| {
                    !(0.0..=1.0).contains(lo) || !(0.0..=1.0).contains(hi) || hi - lo < 1e-6
                })
            {
                return Err(format!(
                    "Seam {id} needs tears within its length, each of some length"
                ));
            }
        }
        for (id, strength) in &self.seam_strengths {
            if !self.seams.iter().any(|s| &s.id == id) {
                return Err(format!("Breaking strength on unknown seam {id}"));
            }
            if !super::seam_break::STRENGTH_N_PER_M.contains(strength) {
                return Err(format!(
                    "Seam {id} needs a breaking strength of {} to {} N/m",
                    super::seam_break::STRENGTH_N_PER_M.start(),
                    super::seam_break::STRENGTH_N_PER_M.end()
                ));
            }
        }
        if self.steam.len() > super::steam::MAX_STAMPS {
            return Err("Too much steam: remove some before adding more".into());
        }
        for stamp in &self.steam {
            if !self.panels.iter().any(|p| p.id == stamp.panel) {
                return Err(format!("Steam on unknown panel {}", stamp.panel));
            }
            stamp.validate()?;
        }
        for id in &self.inactive_seams {
            if !self.seams.iter().any(|s| &s.id == id) {
                return Err(format!("Inactive seam {id} is not in the template"));
            }
        }
        for (id, fold) in &self.seam_folds {
            if !self.seams.iter().any(|s| &s.id == id) {
                return Err(format!("Fold angle refers to unknown seam {id}"));
            }
            if !(0.0..=360.0).contains(&fold.angle) || !(1.0..=1000.0).contains(&fold.strength) {
                return Err(
                    "A seam fold needs an angle of 0 to 360° and a strength of 1 to 1000".into(),
                );
            }
        }
        for (id, zipper) in &self.seam_zippers {
            if !self.seams.iter().any(|s| &s.id == id) {
                return Err(format!("Zipper refers to unknown seam {id}"));
            }
            if !(0.0..=1.0).contains(&zipper.closed) || !(0.002..=0.05).contains(&zipper.width_m) {
                return Err(
                    "A zipper needs a closed share of 0 to 100 % and a width of 2 to 50 mm".into(),
                );
            }
        }
        let mut tack_ids = BTreeSet::new();
        for tack in &self.tacks {
            if !tack_ids.insert(&tack.id) {
                return Err(format!("Two tacks are called {}", tack.id));
            }
            for p in [&tack.a, &tack.b] {
                if !self.panels.iter().any(|q| q.id == p.panel) || !p.uv.is_finite() {
                    return Err(format!("Tack {} refers to an unknown panel", tack.id));
                }
            }
        }
        let mut folds = BTreeSet::new();
        for fold in &self.line_folds {
            if !self.panels.iter().any(|p| p.id == fold.panel) {
                return Err(format!("Fold refers to unknown panel {}", fold.panel));
            }
            if !folds.insert((&fold.panel, &fold.line)) {
                return Err(format!(
                    "Line {} of {} has two folds",
                    fold.line, fold.panel
                ));
            }
            fold.validate()?;
        }
        let mut lines = BTreeSet::new();
        for spring in &self.line_springs {
            if !self.panels.iter().any(|p| p.id == spring.panel) {
                return Err(format!("Elastic refers to unknown panel {}", spring.panel));
            }
            if !lines.insert((&spring.panel, &spring.line)) {
                return Err(format!(
                    "Line {} of {} has two elastics or tapes",
                    spring.line, spring.panel
                ));
            }
            spring.validate()?;
        }
        for (id, factors) in &self.panel_shrink {
            if !self.panels.iter().any(|p| &p.id == id) {
                return Err(format!("Shrinkage refers to unknown panel {id}"));
            }
            if factors.iter().any(|f| !SHRINK_RANGE.contains(f)) {
                return Err(format!(
                    "Shrinkage goes from {} to {} %",
                    SHRINK_RANGE.start(),
                    SHRINK_RANGE.end()
                ));
            }
        }
        for (id, pressure) in &self.panel_pressure {
            if !self.panels.iter().any(|p| &p.id == id) {
                return Err(format!("Pressure refers to unknown panel {id}"));
            }
            if !pressure.is_finite() || pressure.abs() > MAX_PRESSURE {
                return Err(format!("Pressure must be within ±{MAX_PRESSURE} Pa"));
            }
        }
        for id in &self.strengthened_panels {
            if !self.panels.iter().any(|p| &p.id == id) {
                return Err(format!("Strengthened panel {id} is not in the template"));
            }
        }
        let mut solidified = BTreeSet::new();
        for s in &self.solidified_panels {
            if !self.panels.iter().any(|p| p.id == s.panel) {
                return Err(format!(
                    "Solidified panel {} is not in the template",
                    s.panel
                ));
            }
            if !solidified.insert(s.panel.as_str()) {
                return Err(format!("Panel {} is solidified twice", s.panel));
            }
            if self.frozen_panels.iter().any(|f| f.panel == s.panel)
                || self.deactivated_panels.iter().any(|d| d.panel == s.panel)
            {
                return Err(format!(
                    "Panel {} cannot be solidified while frozen or deactivated",
                    s.panel
                ));
            }
        }
        for (id, layer) in &self.panel_layers {
            if !self.panels.iter().any(|p| &p.id == id) {
                return Err(format!("Layer refers to unknown panel {id}"));
            }
            if *layer > MAX_LAYER {
                return Err(format!("Layers go from 0 to {MAX_LAYER}"));
            }
        }
        let mut deactivated = BTreeSet::new();
        for d in &self.deactivated_panels {
            if !self.panels.iter().any(|p| p.id == d.panel) {
                return Err(format!(
                    "Deactivated panel {} is not in the template",
                    d.panel
                ));
            }
            if !deactivated.insert(d.panel.as_str()) {
                return Err(format!("Panel {} is deactivated twice", d.panel));
            }
            if self.frozen_panels.iter().any(|f| f.panel == d.panel) {
                return Err(format!(
                    "Panel {} cannot be both frozen and deactivated",
                    d.panel
                ));
            }
        }
        if self.format != TEMPLATE_FORMAT || !(1..=2).contains(&self.version) {
            return Err("Unsupported garment template format/version".into());
        }
        if self.version == 1
            && (!self.pin_targets.is_empty()
                || !self.frozen_panels.is_empty()
                || !self.deactivated_panels.is_empty()
                || self
                    .panels
                    .iter()
                    .any(|p| p.polygon.is_some() || !p.pin_points.is_empty())
                || self
                    .seams
                    .iter()
                    .any(|s| s.references().any(|r| r.edge.is_some())))
        {
            return Err("Polygon geometry and material pins require template version 2".into());
        }
        // No panels is an empty project: the avatar alone, with nothing to simulate yet.
        if self.panels.len() > MAX_PANELS || self.fabrics.is_empty() || self.seams.len() > MAX_SEAMS
        {
            return Err(format!(
                "Template needs at most {MAX_PANELS} panels, a fabric and at most {MAX_SEAMS} seams"
            ));
        }
        let total_seam_segments = self.seams.iter().try_fold(0usize, |acc, s| {
            acc.checked_add(2)
                .and_then(|n| n.checked_add(s.a_tail.len()))
                .and_then(|n| n.checked_add(s.b_tail.len()))
        });
        if total_seam_segments.is_none_or(|n| n > MAX_TOTAL_SEAM_SEGMENTS) {
            return Err(format!(
                "Garment exceeds total seam segment budget ({MAX_TOTAL_SEAM_SEGMENTS} segments)"
            ));
        }
        unique_ids(self.panels.iter().map(|p| p.id.as_str()), "panel")?;
        unique_ids(self.fabrics.iter().map(|f| f.id.as_str()), "fabric")?;
        unique_ids(self.seams.iter().map(|s| s.id.as_str()), "seam")?;
        if self.graphics.len() > 4096 {
            return Err("At most 4096 graphic placements are supported".into());
        }
        unique_ids(self.graphics.iter().map(|g| g.id.as_str()), "graphic")?;
        for graphic in &self.graphics {
            graphic.validate_panel(self)?;
        }
        if self.trims.len() > 4096 {
            return Err("At most 4096 trims are supported".into());
        }
        unique_ids(self.trims.iter().map(|t| t.id.as_str()), "trim")?;
        for trim in &self.trims {
            trim.validate()?;
            if !self.panels.iter().any(|p| p.id == trim.panel_id) {
                return Err("Trim references a missing panel".into());
            }
        }
        let mut linked = std::collections::BTreeSet::new();
        for link in &self.mirror_links {
            for id in [&link.a, &link.b] {
                if !linked.insert(id)
                    || !self
                        .panels
                        .iter()
                        .any(|p| &p.id == id && p.polygon.is_some())
                {
                    return Err("Mirror links require distinct polygon panels, with at most one partner per panel".into());
                }
            }
        }
        for (id, appearance) in &self.fabric_appearance {
            if !self.fabrics.iter().any(|f| &f.id == id) {
                return Err(format!("Appearance references missing fabric {id}"));
            }
            appearance.validate()?;
        }
        for f in &self.fabrics {
            f.properties.bind(0.0).validate()?;
        }
        self.check_garment_budget(max_vertices, max_triangles)?;
        let mut out = CompiledGarment {
            arrangement_positions: vec![],
            legacy_pins: vec![],
            authored_holds: vec![],
            inert: vec![],
            layers: vec![],
            solid: vec![],
            pressure: vec![],
            lines: vec![],
            mesh: Mesh {
                uv: vec![],
                triangles: vec![],
                hinges: vec![],
                rest_area: vec![],
                masses: vec![],
                pins: vec![],
            },
            initial_state: State {
                x: vec![],
                v: vec![],
                time: 0.0,
            },
            materials: vec![],
            vertex_material: vec![],
            seams: vec![],
            junction_vertices: BTreeSet::new(),
            extra_seam_exclusions: vec![],
            panels: vec![],
            warnings: vec![],
        };
        for panel in &self.panels {
            if panel.layout_2d.is_some_and(|p| !p.is_finite())
                || !panel.layout_rotation_degrees.is_finite()
            {
                return Err("Non-finite 2D layout".into());
            }
            panel
                .cutting
                .validate()
                .map_err(|e| format!("Panel {}: {e}", panel.id))?;
            let f = self
                .fabrics
                .iter()
                .find(|f| f.id == panel.fabric)
                .ok_or_else(|| {
                    format!(
                        "Panel {} references missing fabric {}",
                        panel.id, panel.fabric
                    )
                })?;
            if !panel.placement.translation.is_finite()
                || !panel.placement.rotation_degrees.is_finite()
            {
                return Err(format!("Non-finite placement for {}", panel.id));
            }
            if panel
                .pins
                .iter()
                .enumerate()
                .any(|(i, p)| panel.pins[..i].contains(p))
            {
                return Err(format!("Duplicate pin in {}", panel.id));
            }
            let material = f.properties.bind(panel.grain_degrees);
            let (mut mesh, mut boundaries, panel_junctions) = if let Some(polygon) = &panel.polygon
            {
                if !panel.pins.is_empty() {
                    return Err("Polygon panels use pin_points, not rectangle corners".into());
                }
                if polygon.points.iter().any(|p| {
                    p.x < 0.0
                        || p.y < 0.0
                        || p.x > panel.pattern.width + 1e-9
                        || p.y > panel.pattern.height + 1e-9
                }) {
                    return Err("Polygon outside declared pattern bounds".into());
                }
                let (built, used_ogc_fallback) =
                    polygon.build_with_ogc_fallback(&material, allow_ogc_arrangement_rescue)?;
                if used_ogc_fallback {
                    *any_ogc_fallback = true;
                }
                (built.mesh, built.boundaries, built.junction_vertices)
            } else {
                (
                    panel.pattern.build(&material, Scene::Sphere)?.0,
                    BTreeMap::new(),
                    BTreeSet::new(),
                )
            };
            let vertex_start = out.mesh.uv.len();
            let tri_start = out.mesh.triangles.len();
            let total_vertices = vertex_start.saturating_add(mesh.uv.len());
            let total_triangles = tri_start.saturating_add(mesh.triangles.len());
            if total_vertices > max_vertices || total_triangles > max_triangles {
                let mut panel_counts: Vec<(&str, usize)> = out
                    .panels
                    .iter()
                    .map(|p| (p.id.as_str(), p.vertices.len()))
                    .collect();
                panel_counts.push((panel.id.as_str(), mesh.uv.len()));
                let top = format_dominant_panels(panel_counts, "vertices");
                return Err(format!(
                    "Garment exceeds total mesh budget ({total_vertices}/{max_vertices} vertices, {total_triangles}/{max_triangles} triangles; top panels: {top}; increase target_edge_m or reduce refinement)"
                ));
            }
            let material_id = out.materials.len();
            let x: Vec<_> = mesh
                .uv
                .iter()
                .map(|p| {
                    let local = DVec3::new(p.x, -p.y, 0.0);
                    let local = self
                        .panel_wraps
                        .get(&panel.id)
                        .map_or(local, |w| w.bend(local));
                    panel.placement.transform(local)
                })
                .collect();
            if x.iter().any(|p| !p.is_finite()) {
                return Err("Placement overflow".into());
            }
            mesh.pins.fill(None);
            for corner in &panel.pins {
                let i = panel.corner(*corner);
                mesh.pins[i] = Some(x[i]);
            }
            for point in &panel.pin_points {
                let i = mesh
                    .uv
                    .iter()
                    .position(|p| p.distance(*point) < 1e-9)
                    .ok_or("Pin point must coincide with a rest mesh vertex")?;
                mesh.pins[i] = Some(x[i]);
            }
            for ids in boundaries.values_mut() {
                for i in ids {
                    *i += vertex_start;
                }
            }
            out.junction_vertices
                .extend(panel_junctions.into_iter().map(|i| i + vertex_start));
            for t in &mut mesh.triangles {
                t.vertices = t.vertices.map(|i| i + vertex_start);
                t.material = material_id;
            }
            for h in &mut mesh.hinges {
                h.vertices = h.vertices.map(|i| i + vertex_start);
                h.material = material_id;
            }
            out.vertex_material
                .extend(std::iter::repeat_n(material_id, x.len()));
            out.initial_state
                .v
                .extend(std::iter::repeat_n(DVec3::ZERO, x.len()));
            out.initial_state.x.extend(x);
            out.mesh.uv.extend(mesh.uv);
            out.mesh.triangles.extend(mesh.triangles);
            out.mesh.hinges.extend(mesh.hinges);
            out.mesh.rest_area.extend(mesh.rest_area);
            out.mesh.masses.extend(mesh.masses);
            out.mesh.pins.extend(mesh.pins);
            out.materials.push(material);
            out.panels.push(PanelRange {
                id: panel.id.clone(),
                vertices: vertex_start..out.mesh.uv.len(),
                triangles: tri_start..out.mesh.triangles.len(),
                material: material_id,
                boundaries,
            });
        }
        let panel_indices: std::collections::HashMap<&str, usize> = self
            .panels
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.as_str(), i))
            .collect();
        let curve = |reference: &BoundaryRef, reverse: bool| -> Result<BoundaryCurve, String> {
            let i = *panel_indices
                .get(reference.panel.as_str())
                .ok_or_else(|| format!("Missing seam panel {}", reference.panel))?;
            let vertices = if let Some(edge) = &reference.edge {
                out.panels[i]
                    .boundaries
                    .get(edge)
                    .cloned()
                    .ok_or_else(|| format!("Unknown boundary {edge} on {}", reference.panel))?
            } else {
                if self.panels[i].polygon.is_some() {
                    return Err("Polygon seam requires a named edge".into());
                }
                self.panels[i].boundary_vertices(reference.side, out.panels[i].vertices.start)
            };
            BoundaryCurve::new(
                &out.mesh,
                vertices,
                reference.range,
                reverse ^ reference.reversed,
            )
        };
        let unsewn: BTreeSet<&str> = self
            .deactivated_panels
            .iter()
            .filter(|d| d.sewing)
            .map(|d| d.panel.as_str())
            .collect();
        let is_internal_line = |r: &BoundaryRef| -> bool {
            let Some(edge) = r.edge.as_deref() else {
                return false;
            };
            let Some(&i) = panel_indices.get(r.panel.as_str()) else {
                return false;
            };
            self.panels[i]
                .polygon
                .as_ref()
                .is_some_and(|poly| poly.lines.iter().any(|l| l.id == edge))
        };
        struct PreparedSeam {
            seam_idx: usize,
            is_suppressed: bool,
            is_active: bool,
            closed: f64,
            valid_refs: Vec<(super::seam::BoundaryKey, [f64; 2])>,
            a_keys: Vec<super::seam::BoundaryKey>,
            b_keys: Vec<super::seam::BoundaryKey>,
            curves: Option<(BoundaryCurve, BoundaryCurve)>,
        }
        let mut prepared_seams: Vec<PreparedSeam> = Vec::with_capacity(self.seams.len());
        for (seam_idx, spec) in self.seams.iter().enumerate() {
            if spec.a_tail.len() >= 128 || spec.b_tail.len() >= 128 {
                return Err("Sewing side needs 1..128 segments".into());
            }
            let closed = self.seam_zippers.get(&spec.id).map_or(1., |z| z.closed);
            let is_suppressed = spec.references().any(|r| unsewn.contains(r.panel.as_str()))
                || self.inactive_seams.contains(&spec.id);
            let is_active = !is_suppressed && closed > 1e-9;
            let mut valid_refs = Vec::new();
            let mut a_keys = Vec::new();
            let mut b_keys = Vec::new();
            let curves = if is_active {
                let mut a_parts = Vec::with_capacity(1 + spec.a_tail.len());
                for r in spec.side(false) {
                    a_parts.push(curve(r, false)?);
                    let key = super::seam::boundary_key(r);
                    valid_refs.push((key.clone(), r.range));
                    a_keys.push(key);
                }
                let mut b_parts = Vec::with_capacity(1 + spec.b_tail.len());
                for r in spec.side(true) {
                    b_parts.push(curve(r, false)?);
                    let key = super::seam::boundary_key(r);
                    valid_refs.push((key.clone(), r.range));
                    b_keys.push(key);
                }
                let a_curve = BoundaryCurve::concatenate(a_parts, false)?;
                let b_curve = BoundaryCurve::concatenate(b_parts, spec.reverse_b)?;
                if spec.reverse_b {
                    b_keys.reverse();
                }
                Some((a_curve, b_curve))
            } else if is_suppressed {
                // Inactive seams and seams touching panels deactivated with `sewing: true` stay in
                // the document without entering fatal ownership rules (Rules 1–4); reactivating
                // them re-runs validation and rejects any conflict transactionally.
                None
            } else {
                // Fully open zippers emit no compiled stitches, but still participate in fatal
                // structural ownership validation over `[0, 1]` whenever their curves build cleanly.
                let mut a_parts = Vec::with_capacity(1 + spec.a_tail.len());
                let mut a_ok = true;
                for r in spec.side(false) {
                    if let Ok(c) = curve(r, false) {
                        let key = super::seam::boundary_key(r);
                        valid_refs.push((key.clone(), r.range));
                        a_keys.push(key);
                        a_parts.push(c);
                    } else {
                        a_ok = false;
                    }
                }
                let mut b_parts = Vec::with_capacity(1 + spec.b_tail.len());
                let mut b_ok = true;
                for r in spec.side(true) {
                    if let Ok(c) = curve(r, false) {
                        let key = super::seam::boundary_key(r);
                        valid_refs.push((key.clone(), r.range));
                        b_keys.push(key);
                        b_parts.push(c);
                    } else {
                        b_ok = false;
                    }
                }
                if a_ok && b_ok {
                    match (
                        BoundaryCurve::concatenate(a_parts, false),
                        BoundaryCurve::concatenate(b_parts, spec.reverse_b),
                    ) {
                        (Ok(a_curve), Ok(b_curve)) => {
                            if spec.reverse_b {
                                b_keys.reverse();
                            }
                            Some((a_curve, b_curve))
                        }
                        _ => {
                            a_keys.clear();
                            b_keys.clear();
                            None
                        }
                    }
                } else {
                    a_keys.clear();
                    b_keys.clear();
                    None
                }
            };
            prepared_seams.push(PreparedSeam {
                seam_idx,
                is_suppressed,
                is_active,
                closed,
                valid_refs,
                a_keys,
                b_keys,
                curves,
            });
        }
        let ownership_inputs: Vec<super::seam::OwnershipSeam<'_>> = prepared_seams
            .iter()
            .filter(|prep| !prep.is_suppressed)
            .map(|prep| {
                let spec = &self.seams[prep.seam_idx];
                super::seam::OwnershipSeam {
                    seam_idx: prep.seam_idx,
                    id: &spec.id,
                    valid_refs: &prep.valid_refs,
                    a_keys: &prep.a_keys,
                    b_keys: &prep.b_keys,
                    curves: prep.curves.as_ref().map(|(a, b)| (a, b)),
                    notches: &spec.notches,
                    until: prep.closed,
                    torn: self.seam_tears.get(&spec.id).map_or(&[][..], |t| t),
                }
            })
            .collect();
        let ownership = super::seam::validate_ownership(&ownership_inputs);
        if let Some(err) = ownership.compile_error {
            return Err(err);
        }
        struct OwnedActiveSeam<'a> {
            seam_idx: usize,
            seam_id: &'a str,
            a: BoundaryCurve,
            b: BoundaryCurve,
            a_keys: Vec<super::seam::BoundaryKey>,
            b_keys: Vec<super::seam::BoundaryKey>,
            a_is_internal_line: Vec<bool>,
            b_is_internal_line: Vec<bool>,
            knots: Vec<[f64; 2]>,
            until: f64,
            torn: &'a [[f64; 2]],
        }
        let mut active_seams: Vec<OwnedActiveSeam<'_>> = Vec::with_capacity(self.seams.len());
        for prep in prepared_seams {
            if !prep.is_active {
                continue;
            }
            let Some((a_curve, b_curve)) = prep.curves else {
                continue;
            };
            let seam_idx = prep.seam_idx;
            let spec = &self.seams[seam_idx];
            let closed = prep.closed;
            let torn = self.seam_tears.get(&spec.id).map_or(&[][..], |t| t);
            let seam = CompiledSeam::compile_until_ref(spec, &a_curve, &b_curve, closed, torn)?;
            if (seam.lengths[0] - seam.lengths[1]).abs()
                > 1e-8 * seam.lengths[0].max(seam.lengths[1])
                || seam.notches.iter().any(|k| (k[0] - k[1]).abs() > 1e-8)
            {
                out.warnings.push(format!(
                    "{}: unequal total or notch-interval lengths ({:.3} / {:.3} m total); no physical gathering model",
                    seam.id, seam.lengths[0], seam.lengths[1]
                ));
            }
            let a_is_internal_line: Vec<bool> = spec.side(false).map(is_internal_line).collect();
            let mut b_is_internal_line: Vec<bool> = spec.side(true).map(is_internal_line).collect();
            if spec.reverse_b {
                b_is_internal_line.reverse();
            }
            let mut knots = Vec::with_capacity(spec.notches.len() + 2);
            knots.push([0.0, 0.0]);
            knots.extend_from_slice(&spec.notches);
            knots.push([1.0, 1.0]);
            active_seams.push(OwnedActiveSeam {
                seam_idx,
                seam_id: &spec.id,
                a: a_curve,
                b: b_curve,
                a_keys: prep.a_keys,
                b_keys: prep.b_keys,
                a_is_internal_line,
                b_is_internal_line,
                knots,
                until: closed,
                torn,
            });
            out.seams.push(seam);
        }
        // Seam folds: a hinge across the seam for each edge of its first side, from that edge's
        // triangle to the triangle at the matching place on the other side.
        let mut seam_hinges = vec![];
        for spec in &self.seams {
            let Some(fold) = self.seam_folds.get(&spec.id) else {
                continue;
            };
            if !out.seams.iter().any(|s| s.id == spec.id) {
                continue;
            }
            let a = BoundaryCurve::concatenate(
                spec.side(false)
                    .map(|r| curve(r, false))
                    .collect::<Result<_, _>>()?,
                false,
            )?;
            let b = BoundaryCurve::concatenate(
                spec.side(true)
                    .map(|r| curve(r, false))
                    .collect::<Result<_, _>>()?,
                spec.reverse_b,
            )?;
            let rest = (fold.angle - 180.).to_radians();
            let breaks = a.breakpoints();
            for w in breaks.windows(2) {
                let t = 0.5 * (w[0] + w[1]);
                let [(a0, _), (a1, _)] = a.point(t);
                let [(b0, _), (b1, _)] = b.point(t);
                let Some((ta, tb, [p, q, c, d])) = select_seam_fold_hinge(
                    &out.mesh,
                    &out.initial_state.x,
                    &out.vertex_material,
                    a0,
                    a1,
                    b0,
                    b1,
                ) else {
                    continue;
                };
                let e = out.mesh.uv[q] - out.mesh.uv[p];
                let areas = out.mesh.triangles[ta].area + out.mesh.triangles[tb].area;
                seam_hinges.push(crate::model::Hinge {
                    vertices: [p, q, c, d],
                    weight: 3. * e.length_squared() / areas * fold.strength,
                    across: glam::DVec2::new(-e.y, e.x).normalize(),
                    material: out.mesh.triangles[ta].material,
                    rest_angle: rest,
                });
            }
        }
        out.mesh.hinges.extend(seam_hinges);
        for tack in &self.tacks {
            let locate = |p: &TackPoint| {
                out.material_point(&p.panel, p.uv)
                    .ok_or_else(|| format!("Tack {} is on a missing panel", tack.id))
            };
            let mut terms: BTreeMap<usize, f64> = BTreeMap::new();
            for (v, w) in locate(&tack.a)? {
                *terms.entry(v).or_default() += w;
            }
            for (v, w) in locate(&tack.b)? {
                *terms.entry(v).or_default() -= w;
            }
            terms.retain(|_, w| w.abs() > 1e-12);
            if terms.is_empty() {
                continue;
            }
            // Exactly zero sum, as a seam's correspondence requires.
            let excess: f64 = terms.values().sum();
            if let Some(w) = terms.values_mut().next() {
                *w -= excess;
            }
            let point = super::seam::StitchPoint {
                terms: terms.into_iter().collect(),
            };
            // A tack is a one-sample seam: the solvers, the GPU and the contact exclusions
            // treat it as one, with a stiffness in N/m.
            out.seams.push(CompiledSeam {
                id: format!("tack:{}", tack.id),
                samples: vec![super::seam::StitchSample {
                    point: point.clone(),
                    weight_m: 1.,
                    span: [0., 1.],
                }],
                probes: vec![point],
                guides: vec![],
                pairs: vec![],
                weld_pairs: None,
                stiffness: TACK_STIFFNESS,
                lengths: [0.01, 0.01],
                notches: vec![],
                torn: vec![],
            });
        }
        let active_seam_curves: Vec<super::seam::exclusions::ActiveSeamCurve<'_>> = active_seams
            .iter()
            .map(|c| super::seam::exclusions::ActiveSeamCurve {
                seam_idx: c.seam_idx,
                seam_id: c.seam_id,
                a: &c.a,
                b: &c.b,
                a_keys: &c.a_keys,
                b_keys: &c.b_keys,
                a_is_internal_line: &c.a_is_internal_line,
                b_is_internal_line: &c.b_is_internal_line,
                knots: &c.knots,
                until: c.until,
                torn: c.torn,
            })
            .collect();
        let computed = super::seam::exclusions::compute_exclusions_and_welding(
            &active_seam_curves,
            &out.mesh,
            &out.junction_vertices,
            &out.seams,
        );
        if let Some(err) = computed.overflow_error {
            return Err(err);
        }
        out.extra_seam_exclusions = computed.extra_seam_exclusions;
        for (seam, weld_pairs) in out.seams.iter_mut().zip(computed.weld_pairs) {
            seam.weld_pairs = weld_pairs;
        }
        for cycle in computed.redundant_cycles {
            out.warnings
                .push(super::seam::format_redundant_cycle_warning(&cycle));
        }
        out.arrangement_positions = out.initial_state.x.clone();
        out.legacy_pins = out.mesh.pins.clone();
        out.authored_holds = vec![false; out.mesh.uv.len()];
        for (i, target) in super::pins::resolve_targets(&out, &self.pin_targets)? {
            out.authored_holds[i] = true;
            out.mesh.pins[i] = Some(target);
            out.initial_state.x[i] = target;
        }
        for (i, target) in super::pins::resolve_frozen(&out, &self.frozen_panels)? {
            out.authored_holds[i] = true;
            out.mesh.pins[i] = Some(target);
            out.initial_state.x[i] = target;
        }
        let hinge_edges: BTreeSet<[usize; 2]> = out
            .mesh
            .hinges
            .iter()
            .map(|h| {
                let [a, b, ..] = h.vertices;
                [a.min(b), a.max(b)]
            })
            .collect();
        // Own-line claims on interior mesh hinges: equal (angle, strength) merges and applies once;
        // differing angle or strength on a shared own mesh hinge is rejected.
        let mut own_folds: BTreeMap<[usize; 2], (&str, f64, f64)> = BTreeMap::new();
        // Extension-only claims keyed by line ID (unique per panel) so arithmetic means sum in a
        // fixed order independent of `self.line_folds` ordering.
        let mut ext_folds: BTreeMap<[usize; 2], BTreeMap<&str, (f64, f64)>> = BTreeMap::new();
        for fold in &self.line_folds {
            let range = out
                .panels
                .iter()
                .find(|r| r.id == fold.panel)
                .ok_or("Fold on a missing panel")?;
            let line = range.boundaries.get(&fold.line).ok_or_else(|| {
                format!("Panel {} has no internal line {}", fold.panel, fold.line)
            })?;
            let mut other_constrained_vertices: BTreeSet<usize> = BTreeSet::new();
            let mut other_constrained_edges: BTreeSet<[usize; 2]> = BTreeSet::new();
            for (id, verts) in &range.boundaries {
                if id == &fold.line {
                    continue;
                }
                other_constrained_vertices.extend(verts.iter().copied());
                for w in verts.windows(2) {
                    other_constrained_edges.insert([w[0].min(w[1]), w[0].max(w[1])]);
                }
            }
            let own_edges: BTreeSet<[usize; 2]> = line
                .windows(2)
                .map(|w| [w[0].min(w[1]), w[0].max(w[1])])
                .collect();
            // Legacy internal lines can stop just short of the outline (up to 2 mm); a fold that
            // stopped there would have to stretch the cloth at its ends. Carry it straight until
            // reaching another constrained boundary or internal line, without stepping across it.
            let chain = extend_straight(
                &out.mesh,
                &out.mesh.triangles[range.triangles.clone()],
                line,
                &other_constrained_vertices,
                &other_constrained_edges,
            );
            let full_edges: BTreeSet<[usize; 2]> = chain
                .windows(2)
                .map(|w| [w[0].min(w[1]), w[0].max(w[1])])
                .collect();
            for edge in &own_edges {
                if !hinge_edges.contains(edge) {
                    continue;
                }
                if let Some(&(prev_line, prev_angle, prev_strength)) = own_folds.get(edge) {
                    if prev_angle != fold.angle || prev_strength != fold.strength {
                        let (first, second) = if prev_line <= fold.line.as_str() {
                            (prev_line, fold.line.as_str())
                        } else {
                            (fold.line.as_str(), prev_line)
                        };
                        return Err(format!(
                            "Conflicting line folds on panel {}: {} and {} target the same mesh hinge",
                            fold.panel, first, second
                        ));
                    }
                } else {
                    own_folds.insert(*edge, (fold.line.as_str(), fold.angle, fold.strength));
                }
            }
            for edge in full_edges {
                if own_edges.contains(&edge) || !hinge_edges.contains(&edge) {
                    continue;
                }
                ext_folds
                    .entry(edge)
                    .or_default()
                    .insert(fold.line.as_str(), (fold.angle, fold.strength));
            }
        }
        // Apply each folded hinge once: own-line folds first, otherwise extension-only folds
        // (equal folds give that fold once; differing folds average angle on 0..360 and strength
        // in sorted line-ID order).
        for h in &mut out.mesh.hinges {
            let [a, b, ..] = h.vertices;
            let edge = [a.min(b), a.max(b)];
            let resolved = if let Some(&(_, angle, strength)) = own_folds.get(&edge) {
                Some((angle, strength))
            } else if let Some(entries) = ext_folds.get(&edge) {
                let mut iter = entries.values();
                if let Some(&(first_angle, first_strength)) = iter.next() {
                    let mut same_angle = true;
                    let mut same_strength = true;
                    let mut sum_angle = first_angle;
                    let mut sum_strength = first_strength;
                    for &(ang, strg) in iter {
                        if ang != first_angle {
                            same_angle = false;
                        }
                        if strg != first_strength {
                            same_strength = false;
                        }
                        sum_angle += ang;
                        sum_strength += strg;
                    }
                    let count = entries.len() as f64;
                    let angle = if same_angle {
                        first_angle
                    } else {
                        sum_angle / count
                    };
                    let strength = if same_strength {
                        first_strength
                    } else {
                        sum_strength / count
                    };
                    Some((angle, strength))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some((angle, strength)) = resolved {
                // Below 180° the halves turn toward the side the faces' winding normal points to.
                // With consistently wound faces the signed dihedral angle does not depend on which
                // way the hinge's edge runs, so one rest angle fits the crease.
                h.rest_angle = (angle - 180.).to_radians();
                h.weight *= strength;
            }
        }
        for spring in &self.line_springs {
            let range = out
                .panels
                .iter()
                .find(|r| r.id == spring.panel)
                .ok_or("Elastic on a missing panel")?;
            let chain = match range.boundaries.get(&spring.line) {
                Some(chain) => chain.clone(),
                None => {
                    let panel = self
                        .panels
                        .iter()
                        .find(|p| p.id == spring.panel)
                        .ok_or("Elastic on a missing panel")?;
                    let side = match spring.line.as_str() {
                        "top" => Side::Top,
                        "right" => Side::Right,
                        "bottom" => Side::Bottom,
                        "left" => Side::Left,
                        other => {
                            return Err(format!(
                                "Panel {} has no segment or internal line {other}",
                                spring.panel
                            ));
                        }
                    };
                    if panel.polygon.is_some() {
                        return Err(format!(
                            "Panel {} has no segment or internal line {}",
                            spring.panel, spring.line
                        ));
                    }
                    panel.boundary_vertices(side, range.vertices.start)
                }
            };
            for pair in chain.windows(2) {
                let cut = out.mesh.uv[pair[0]].distance(out.mesh.uv[pair[1]]);
                if cut <= 1e-12 {
                    continue;
                }
                out.lines.push(CompiledLine {
                    vertices: [pair[0], pair[1]],
                    rest: cut * spring.ratio / 100.,
                    stiffness: spring.strength / cut,
                });
            }
        }
        for range in out.panels.clone() {
            if let Some([warp, weft]) = self.panel_shrink.get(&range.id) {
                shrink(&mut out, &range, warp / 100., weft / 100.);
            }
        }
        if !self.steam.is_empty() {
            super::steam::apply(&mut out, &self.steam);
        }
        if self.panel_pressure.values().any(|p| *p != 0.) {
            out.pressure = vec![0.; out.mesh.triangles.len()];
            for range in &out.panels {
                if let Some(p) = self.panel_pressure.get(&range.id) {
                    out.pressure[range.triangles.clone()].fill(*p);
                }
            }
        }
        for range in &out.panels {
            if self.strengthened_panels.contains(&range.id) {
                let m = &mut out.materials[range.material];
                m.warp *= STRENGTHEN_FACTOR;
                m.weft *= STRENGTHEN_FACTOR;
                m.shear *= STRENGTHEN_FACTOR;
                m.bend_warp *= STRENGTHEN_FACTOR;
                m.bend_weft *= STRENGTHEN_FACTOR;
            }
        }
        for hold in &self.solidified_panels {
            let (vertices, reference) =
                super::pins::resolve_frozen(&out, std::slice::from_ref(hold))?
                    .into_iter()
                    .unzip();
            out.solid.push(SolidGroup {
                vertices,
                reference,
            });
        }
        if self.panel_layers.values().any(|l| *l > 0) {
            out.layers = vec![0; out.mesh.uv.len()];
            for range in &out.panels {
                let layer = self.panel_layers.get(&range.id).copied().unwrap_or(0);
                out.layers[range.vertices.clone()].fill(layer);
            }
        }
        out.inert = vec![false; out.mesh.uv.len()];
        let holds: Vec<_> = self.deactivated_panels.iter().map(|d| d.hold()).collect();
        for (i, target) in super::pins::resolve_frozen(&out, &holds)? {
            out.authored_holds[i] = true;
            out.inert[i] = true;
            out.mesh.pins[i] = Some(target);
            out.initial_state.x[i] = target;
        }
        Ok(out)
    }

    /// Deterministic small fixture: 3x4 and 4x7 cells, independent 3D placements.
    pub fn two_panel_demo() -> Self {
        let properties = FabricProperties::default();
        Self {
            format: TEMPLATE_FORMAT.into(),
            version: 1,
            name: "Two panels / nonmatching seam".into(),
            mirror_links: vec![],
            pin_targets: vec![],
            frozen_panels: vec![],
            deactivated_panels: vec![],
            flipped_panels: Default::default(),
            archive: Vec::new(),
            seam_folds: Default::default(),
            seam_zippers: Default::default(),
            inactive_seams: Default::default(),
            seam_tears: Default::default(),
            seam_strengths: Default::default(),
            texture_offsets: Default::default(),
            uv_layout: Default::default(),
            steam: vec![],
            tacks: vec![],
            line_folds: vec![],
            line_springs: vec![],
            panel_shrink: Default::default(),
            panel_pressure: Default::default(),
            strengthened_panels: Default::default(),
            solidified_panels: vec![],
            panel_layers: Default::default(),
            panel_wraps: Default::default(),
            locked_panels: Default::default(),
            internal_lines_locked: false,
            pins_attached: false,
            grading: None,
            fabric_appearance: Default::default(),
            graphics: vec![],
            trims: vec![],
            fabrics: vec![Fabric {
                id: "woven-demo".into(),
                name: "Uncalibrated woven reference".into(),
                properties,
                provenance: None,
            }],
            panels: vec![
                Panel {
                    polygon: None,
                    pin_points: vec![],
                    cutting: Default::default(),
                    layout_2d: None,
                    layout_rotation_degrees: 0.,
                    id: "left".into(),
                    name: "Left panel".into(),
                    pattern: Pattern {
                        width: 0.4,
                        height: 0.6,
                        nx: 3,
                        ny: 4,
                    },
                    fabric: "woven-demo".into(),
                    grain_degrees: 0.0,
                    placement: Placement {
                        translation: DVec3::new(-0.4, 1.0, 0.0),
                        ..Default::default()
                    },
                    pins: vec![Corner::TopLeft, Corner::TopRight],
                },
                Panel {
                    polygon: None,
                    pin_points: vec![],
                    cutting: Default::default(),
                    layout_2d: None,
                    layout_rotation_degrees: 0.,
                    id: "right".into(),
                    name: "Right panel".into(),
                    pattern: Pattern {
                        width: 0.4,
                        height: 0.6,
                        nx: 4,
                        ny: 7,
                    },
                    fabric: "woven-demo".into(),
                    grain_degrees: 45.0,
                    placement: Placement {
                        translation: DVec3::new(0.08, 1.0, 0.03),
                        rotation_degrees: DVec3::new(8.0, 12.0, 0.0),
                    },
                    pins: vec![],
                },
            ],
            seams: vec![SeamSpec {
                a_tail: vec![],
                b_tail: vec![],
                id: "centre-seam".into(),
                a: BoundaryRef {
                    reversed: false,
                    edge: None,
                    panel: "left".into(),
                    side: Side::Right,
                    range: [0.0, 1.0],
                },
                b: BoundaryRef {
                    reversed: false,
                    edge: None,
                    panel: "right".into(),
                    side: Side::Left,
                    range: [0.0, 1.0],
                },
                reverse_b: true,
                notches: vec![[0.5, 0.5]],
                stiffness: 5000.0,
                allow_ease: false,
            }],
        }
    }
}

/// A piece's fabric as a key sets it: pressure (Pa) and shrinkage along the warp and the
/// weft (percent of the cut size).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FabricValues {
    pub pressure: f64,
    pub shrink: [f64; 2],
}

impl CompiledGarment {
    /// This garment, compiled from `template`, with the pieces in `fabric` given those
    /// pressures and shrinkages instead of the template's: the same mesh, its rest shapes and
    /// pressure changed, its masses kept.
    pub fn with_fabric(
        &self,
        template: &GarmentTemplate,
        fabric: &BTreeMap<String, FabricValues>,
    ) -> Result<Self, String> {
        let mut out = self.clone();
        for (id, values) in fabric {
            let range = out
                .panels
                .iter()
                .find(|p| &p.id == id)
                .cloned()
                .ok_or_else(|| format!("Fabric keys name a missing piece: {id}"))?;
            if !values.pressure.is_finite() || values.pressure.abs() > MAX_PRESSURE {
                return Err(format!("Pressure must be within ±{MAX_PRESSURE} Pa"));
            }
            if values.shrink.iter().any(|s| !SHRINK_RANGE.contains(s)) {
                return Err(format!(
                    "Shrinkage must be {}–{} % of the cut size",
                    SHRINK_RANGE.start(),
                    SHRINK_RANGE.end()
                ));
            }
            if values.pressure != 0. && out.pressure.is_empty() {
                out.pressure = vec![0.; out.mesh.triangles.len()];
            }
            if !out.pressure.is_empty() {
                out.pressure[range.triangles.clone()].fill(values.pressure);
            }
            // The compiled shape already holds the template's shrinkage: scale by the change.
            let [warp, weft] = template
                .panel_shrink
                .get(id)
                .copied()
                .unwrap_or([100., 100.]);
            let (a, b) = (values.shrink[0] / warp, values.shrink[1] / weft);
            if a != 1. || b != 1. {
                shrink(&mut out, &range, a, b);
            }
        }
        Ok(out)
    }

    /// All local seam vertex-pair exclusions: direct sewn and torn stitches from
    /// every `CompiledSeam::contact_exclusions()` chained with `extra_seam_exclusions`
    /// (0D arrangement junctions and 1D multi-layer transitive stretches),
    /// deduplicated in deterministic ascending `[u.min(v), u.max(v)]` order.
    pub fn contact_exclusions(&self) -> impl Iterator<Item = [usize; 2]> + '_ {
        let mut pairs: Vec<[usize; 2]> = self
            .seams
            .iter()
            .flat_map(|s| s.contact_exclusions())
            .chain(self.extra_seam_exclusions.iter().copied())
            .filter(|&[a, b]| a != b)
            .map(|[a, b]| [a.min(b), a.max(b)])
            .collect();
        pairs.sort_unstable();
        pairs.dedup();
        pairs.into_iter()
    }

    pub fn max_seam_gap(&self, x: &[DVec3]) -> f64 {
        self.seams.iter().map(|s| s.max_gap(x)).fold(0.0, f64::max)
    }
    pub fn fiber_frames(&self, x: &[DVec3]) -> Vec<energy::FiberFrame> {
        self.mesh
            .triangles
            .iter()
            .map(|t| energy::fiber_frame(x, t, &self.materials[t.material]))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::garment::meshing::{MeshingSettings, RefineZone};

    #[test]
    fn post_meshing_cumulative_budget_rejects_refined_garment_at_small_budget() {
        assert_eq!(MAX_TOTAL_VERTICES, 2_000_000);
        assert_eq!(MAX_TOTAL_TRIANGLES, 4_000_000);

        const TEST_MAX_VERTICES: usize = 50_000;
        const TEST_MAX_TRIANGLES: usize = 100_000;

        let mut t = GarmentTemplate::two_panel_demo();
        let fabric_id = t.fabrics[0].id.clone();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();

        let make_rect = |id: &str, nx: usize, ny: usize, idx: usize| Panel {
            id: id.into(),
            name: id.into(),
            pattern: Pattern {
                width: 0.4,
                height: 0.4,
                nx,
                ny,
            },
            polygon: None,
            fabric: fabric_id.clone(),
            grain_degrees: 0.0,
            placement: Placement {
                translation: DVec3::new((idx % 4) as f64 * 0.5, (idx / 4) as f64 * 0.5, 0.0),
                rotation_degrees: DVec3::ZERO,
            },
            layout_2d: None,
            layout_rotation_degrees: 0.0,
            pins: vec![],
            pin_points: vec![],
            cutting: Default::default(),
        };

        // Pre-mesh total across all panels (including `later_panel`):
        //   rect_0 (6,400) + rect_1 (6,400) + rect_beta (11,130) + rect_alpha (11,236)
        //   + refined_poly (~4 est) + later_panel (12,321) = ~47,491 <= 50,000 verts
        //   and ~93,055 <= 100,000 tris, so `check_garment_budget` passes cleanly.
        t.panels.push(make_rect("rect_0", 79, 79, 0));
        t.panels.push(make_rect("rect_1", 79, 79, 1));
        t.panels.push(make_rect("rect_beta", 105, 104, 2));
        t.panels.push(make_rect("rect_alpha", 105, 105, 3));
        t.panels.push(Panel {
            id: "refined_poly".into(),
            name: "refined_poly".into(),
            pattern: Pattern {
                width: 0.4,
                height: 0.4,
                nx: 1,
                ny: 1,
            },
            polygon: Some(PolygonPattern {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.4, 0.0),
                    DVec2::new(0.4, 0.4),
                    DVec2::new(0.0, 0.4),
                ],
                edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
                subdivisions: 1,
                meshing: Some(MeshingSettings {
                    target_edge_m: 0.4,
                    max_vertices: 40_000,
                    refine: vec![RefineZone {
                        triangles: vec![
                            [
                                DVec2::new(0.0, 0.0),
                                DVec2::new(0.4, 0.0),
                                DVec2::new(0.4, 0.4),
                            ],
                            [
                                DVec2::new(0.0, 0.0),
                                DVec2::new(0.4, 0.4),
                                DVec2::new(0.0, 0.4),
                            ],
                        ],
                        edge_m: 0.005,
                    }],
                    ..Default::default()
                }),
                curves: BTreeMap::new(),
                holes: vec![],
                lines: vec![],
                target_lengths: BTreeMap::new(),
                seam_allowances: BTreeMap::new(),
                notches: BTreeMap::new(),
                corner_treatments: BTreeMap::new(),
            }),
            fabric: fabric_id.clone(),
            grain_degrees: 0.0,
            placement: Placement {
                translation: DVec3::new(0.0, 2.0, 0.0),
                rotation_degrees: DVec3::ZERO,
            },
            layout_2d: None,
            layout_rotation_degrees: 0.0,
            pins: vec![],
            pin_points: vec![],
            cutting: Default::default(),
        });
        // Larger than rect_alpha/rect_beta, placed after refined_poly to verify post-meshing
        // ranking only considers panels meshed up to and including the failing panel.
        t.panels.push(make_rect("later_panel", 110, 110, 5));

        t.check_garment_budget(TEST_MAX_VERTICES, TEST_MAX_TRIANGLES)
            .expect("pre-mesh density lower bound must pass before RefineZone expansion");

        let err = match t.compile_with_mesh_budget(TEST_MAX_VERTICES, TEST_MAX_TRIANGLES) {
            Err(err) => err,
            Ok(g) => panic!(
                "refined panel pushing cumulative mesh over budget must fail (compiled {} verts / {} tris)",
                g.mesh.uv.len(),
                g.mesh.triangles.len()
            ),
        };
        assert!(
            err.contains("Garment exceeds total mesh budget")
                && err.contains(&format!("/{TEST_MAX_VERTICES} vertices"))
                && err.contains(&format!("/{TEST_MAX_TRIANGLES} triangles"))
                && err.contains("target_edge_m"),
            "expected post-meshing cumulative budget error, got: {err}"
        );
        let pos_ref = err
            .find("refined_poly (")
            .unwrap_or_else(|| panic!("expected refined_poly in error: {err}"));
        let pos_alpha = err
            .find("rect_alpha (11236 vertices)")
            .unwrap_or_else(|| panic!("expected rect_alpha (11236 vertices) in error: {err}"));
        let pos_beta = err
            .find("rect_beta (11130 vertices)")
            .unwrap_or_else(|| panic!("expected rect_beta (11130 vertices) in error: {err}"));
        assert!(
            pos_ref < pos_alpha && pos_alpha < pos_beta,
            "expected deterministic top-3 order refined_poly, rect_alpha, rect_beta in: {err}"
        );
        assert!(
            !err.contains("rect_0") && !err.contains("later_panel"),
            "non-dominating or unmeshed panels should not appear in top 3: {err}"
        );
    }
}
