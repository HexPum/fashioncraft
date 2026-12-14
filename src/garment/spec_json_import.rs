//! Pure-CPU importer for parametric pattern `*_specification.json` files
//! (such as those emitted by GarmentCode and Garment-Pattern-Generator) into
//! [`GarmentTemplate`] v2.
//!
//! Coordinates in specification files use a 2D `+x` right, `+y` up frame in
//! pattern units (defaulting to centimetres, `units_in_meter = 100`, or the
//! explicit `properties.units_in_meter` scale). FashionCraft material
//! coordinates `(u, v)` use metres with `+v` downward so local 3D `(u, -v, 0)`
//! matches the specification's `(x, y, 0)` metric coordinates.
use super::{
    GarmentTemplate, curves,
    meshing::MeshingSettings,
    polygon::PolygonPattern,
    seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
    template::{Fabric, FabricProperties, Panel, Placement, TEMPLATE_FORMAT},
};
use crate::model::Pattern;
use glam::{DQuat, DVec2, DVec3, EulerRot};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::{FRAC_PI_2, TAU},
    io::Read,
    path::Path,
};

/// Largest specification JSON accepted by the importer (8 MiB).
pub const MAX_SPEC_BYTES: usize = 8 * 1024 * 1024;
const MAX_PANELS: usize = 128;
const MAX_SEAMS: usize = 512;
const BOARD_GAP_M: f64 = 0.06;

/// Options controlling how a parametric pattern specification is converted into
/// a [`GarmentTemplate`] v2.
#[derive(Clone, Debug)]
pub struct ImportOptions {
    /// Fabric identifier created and assigned to all imported panels.
    pub default_fabric_id: String,
    /// Shift all panels uniformly upward in +Y when any initial 3D vertex lies
    /// below `min_floor_clearance_m` (common for pelvis-centered templates).
    pub shift_above_floor: bool,
    /// Minimum initial world-space Y coordinate (metres) enforced when
    /// `shift_above_floor` is enabled.
    pub min_floor_clearance_m: f64,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            default_fabric_id: "woven-reference".into(),
            shift_above_floor: true,
            min_floor_clearance_m: 0.05,
        }
    }
}

/// Import a parametric pattern specification from UTF-8 JSON bytes using
/// default [`ImportOptions`].
pub fn from_slice(bytes: &[u8]) -> Result<GarmentTemplate, String> {
    from_slice_with_options(bytes, &ImportOptions::default())
}

/// Import a parametric pattern specification from a JSON string using default
/// [`ImportOptions`].
pub fn from_str(json: &str) -> Result<GarmentTemplate, String> {
    from_slice(json.as_bytes())
}

/// Import a parametric pattern specification from a file on disk using default
/// [`ImportOptions`].
pub fn from_path(path: &Path) -> Result<GarmentTemplate, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .take(MAX_SPEC_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > MAX_SPEC_BYTES {
        return Err(format!(
            "{} exceeds the {} MiB specification limit",
            path.display(),
            MAX_SPEC_BYTES / (1024 * 1024)
        ));
    }
    let mut template = from_slice(&bytes)?;
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        let name = stem.strip_suffix("_specification").unwrap_or(stem).trim();
        if !name.is_empty() {
            template.name = name.into();
        }
    }
    Ok(template)
}

/// Import a parametric pattern specification from JSON bytes with explicit
/// [`ImportOptions`].
pub fn from_slice_with_options(
    bytes: &[u8],
    options: &ImportOptions,
) -> Result<GarmentTemplate, String> {
    if bytes.len() > MAX_SPEC_BYTES {
        return Err(format!(
            "Pattern specification exceeds the {} MiB limit",
            MAX_SPEC_BYTES / (1024 * 1024)
        ));
    }
    validate_options(options)?;

    let raw: RawSpecRoot = serde_json::from_slice(bytes)
        .map_err(|e| format!("Invalid pattern specification JSON: {e}"))?;

    let (pattern, properties) = match raw {
        RawSpecRoot::Wrapped {
            pattern,
            properties,
        } => (pattern, properties),
        RawSpecRoot::Direct(pattern) => (pattern, None),
    };

    let units_in_meter = properties
        .as_ref()
        .and_then(|p| p.units_in_meter)
        .unwrap_or(100.0);
    if !units_in_meter.is_finite() || units_in_meter <= 0.0 {
        return Err(
            "Pattern specification properties.units_in_meter must be finite and positive".into(),
        );
    }
    let scale = 1.0 / units_in_meter;
    let default_abs_curvature = properties
        .as_ref()
        .and_then(|p| p.curvature_coords.as_deref())
        .is_some_and(is_absolute_mode);

    if pattern.panels.is_empty() {
        return Err("Pattern specification contains no panels".into());
    }
    if pattern.panels.len() > MAX_PANELS {
        return Err(format!(
            "Pattern specification has {} panels, exceeding the limit of {MAX_PANELS}",
            pattern.panels.len()
        ));
    }

    let mut used_ids = BTreeSet::new();
    let mut built_panels = Vec::with_capacity(pattern.panels.len());
    let mut panel_index = BTreeMap::<String, usize>::new();

    for (raw_name, raw_panel) in &pattern.panels {
        let panel_id = unique_sanitized_id(raw_name, &mut used_ids);
        let built = build_panel(
            raw_name,
            &panel_id,
            raw_panel,
            scale,
            default_abs_curvature,
            &options.default_fabric_id,
        )?;
        panel_index.insert(raw_name.clone(), built_panels.len());
        built_panels.push(built);
    }

    if options.shift_above_floor {
        let mut min_y = f64::INFINITY;
        for built in &built_panels {
            for &uv in &built.sampled_uv {
                let world = built
                    .panel
                    .placement
                    .transform(DVec3::new(uv.x, -uv.y, 0.0));
                if !world.is_finite() {
                    return Err(format!(
                        "Panel {} produced non-finite 3D world coordinates",
                        built.panel.id
                    ));
                }
                min_y = min_y.min(world.y);
            }
        }
        if min_y.is_finite() && min_y < options.min_floor_clearance_m {
            let dy = options.min_floor_clearance_m - min_y;
            for built in &mut built_panels {
                built.panel.placement.translation.y += dy;
            }
        }
    }

    // Arrange non-overlapping 2D board positions in a multi-column grid.
    let cols = (built_panels.len() as f64).sqrt().ceil().clamp(1.0, 4.0) as usize;
    let mut cursor_y = 0.0;
    for row in built_panels.chunks_mut(cols) {
        let mut cursor_x = 0.0;
        let mut row_height = 0.0_f64;
        for built in row {
            built.panel.layout_2d = Some(DVec2::new(cursor_x, cursor_y));
            cursor_x += built.panel.pattern.width + BOARD_GAP_M;
            row_height = row_height.max(built.panel.pattern.height);
        }
        cursor_y += row_height + BOARD_GAP_M;
    }

    let seams = build_seams(&pattern.stitches, &built_panels, &panel_index)?;
    let panels = built_panels.into_iter().map(|b| b.panel).collect();

    let template = GarmentTemplate {
        format: TEMPLATE_FORMAT.into(),
        version: 2,
        name: "Parametric pattern specification".into(),
        fabrics: vec![Fabric {
            id: options.default_fabric_id.clone(),
            name: "Uncalibrated woven reference".into(),
            properties: FabricProperties::default(),
            provenance: None,
        }],
        fabric_appearance: BTreeMap::new(),
        graphics: vec![],
        trims: vec![],
        panels,
        seams,
        mirror_links: vec![],
        pin_targets: vec![],
        frozen_panels: vec![],
        deactivated_panels: vec![],
        flipped_panels: BTreeSet::new(),
        archive: vec![],
        seam_folds: BTreeMap::new(),
        seam_zippers: BTreeMap::new(),
        texture_offsets: BTreeMap::new(),
        uv_layout: BTreeMap::new(),
        steam: vec![],
        seam_tears: BTreeMap::new(),
        seam_strengths: BTreeMap::new(),
        inactive_seams: BTreeSet::new(),
        tacks: vec![],
        line_folds: vec![],
        line_springs: vec![],
        panel_shrink: BTreeMap::new(),
        panel_pressure: BTreeMap::new(),
        strengthened_panels: BTreeSet::new(),
        solidified_panels: vec![],
        panel_layers: BTreeMap::new(),
        panel_wraps: BTreeMap::new(),
        locked_panels: BTreeSet::new(),
        internal_lines_locked: false,
        pins_attached: false,
        grading: None,
    };

    template
        .compile()
        .map_err(|e| format!("Imported pattern failed validation/meshing: {e}"))?;
    Ok(template)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawSpecRoot {
    Wrapped {
        pattern: RawPattern,
        #[serde(default)]
        properties: Option<RawProperties>,
    },
    Direct(RawPattern),
}

#[derive(Deserialize)]
struct RawProperties {
    #[serde(default)]
    units_in_meter: Option<f64>,
    #[serde(default)]
    curvature_coords: Option<String>,
}

#[derive(Deserialize)]
struct RawPattern {
    panels: BTreeMap<String, RawPanel>,
    #[serde(default)]
    stitches: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct RawPanel {
    vertices: Vec<[f64; 2]>,
    edges: Vec<RawEdge>,
    #[serde(default)]
    translation: [f64; 3],
    #[serde(default)]
    rotation: [f64; 3],
}

#[derive(Deserialize)]
struct RawEdge {
    endpoints: [usize; 2],
    #[serde(default)]
    curvature: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct RawStitchSide {
    panel: String,
    edge: usize,
}

struct OrigEdgeMeta {
    /// Sub-edge names in original edge traversal order (from original start to original end).
    sub_edges: Vec<String>,
    /// Original edge endpoints in normalized panel material coordinates `(u, v)`.
    start_uv: DVec2,
    end_uv: DVec2,
    /// Rest arclength (metres) of this original edge along its flattened curve(s).
    length_m: f64,
}

struct BuiltPanel {
    panel: Panel,
    flipped: bool,
    /// Indexed by original JSON edge index.
    orig_edges: Vec<OrigEdgeMeta>,
    /// Sampled boundary points in normalized panel material coordinates `(u, v)`.
    sampled_uv: Vec<DVec2>,
}

fn validate_options(options: &ImportOptions) -> Result<(), String> {
    if !is_valid_id(&options.default_fabric_id) {
        return Err(format!(
            "Invalid default_fabric_id '{}': expected 1..=80 ASCII alphanumeric, '_' or '-'",
            options.default_fabric_id
        ));
    }
    if options.shift_above_floor
        && (!options.min_floor_clearance_m.is_finite() || options.min_floor_clearance_m < 0.0)
    {
        return Err("min_floor_clearance_m must be finite and non-negative".into());
    }
    Ok(())
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn unique_sanitized_id(raw: &str, used: &mut BTreeSet<String>) -> String {
    let mut base: String = raw
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                b as char
            } else {
                '_'
            }
        })
        .collect();
    if base.is_empty() {
        base = "panel".into();
    }
    if base.len() > 74 {
        base.truncate(74);
    }
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn is_absolute_mode(mode: &str) -> bool {
    mode.eq_ignore_ascii_case("abs") || mode.eq_ignore_ascii_case("absolute")
}

/// Chain `raw_edges` into closed loop order following `endpoints: [start, end]`,
/// returning the sequence of original JSON edge indices.
fn chain_edge_loop(
    panel_name: &str,
    vertex_count: usize,
    raw_edges: &[RawEdge],
) -> Result<Vec<usize>, String> {
    let m = raw_edges.len();
    if m < 2 {
        return Err(format!(
            "Panel '{panel_name}' has {m} edges; a closed outline requires at least 2 edges"
        ));
    }
    for (idx, edge) in raw_edges.iter().enumerate() {
        let [u, v] = edge.endpoints;
        if u >= vertex_count || v >= vertex_count {
            return Err(format!(
                "Panel '{panel_name}' edge {idx} references out-of-range vertex ({u}, {v}) for {vertex_count} vertices"
            ));
        }
        if u == v {
            return Err(format!(
                "Panel '{panel_name}' edge {idx} has identical start and end vertex {u}"
            ));
        }
    }

    // Fast path: edges already listed in closed chained order.
    let already_chained =
        (0..m).all(|i| raw_edges[i].endpoints[1] == raw_edges[(i + 1) % m].endpoints[0]);
    if already_chained {
        let starts: BTreeSet<usize> = raw_edges.iter().map(|e| e.endpoints[0]).collect();
        if starts.len() == m {
            return Ok((0..m).collect());
        }
    }

    // General path: reconstruct single simple cycle via outgoing adjacency.
    let mut by_start = BTreeMap::<usize, usize>::new();
    for (idx, edge) in raw_edges.iter().enumerate() {
        if by_start.insert(edge.endpoints[0], idx).is_some() {
            return Err(format!(
                "Panel '{panel_name}' has branching or duplicate outgoing edges at vertex {}",
                edge.endpoints[0]
            ));
        }
    }

    let mut order = Vec::with_capacity(m);
    let mut visited = vec![false; m];
    let mut current_edge = 0usize;
    let first_vertex = raw_edges[0].endpoints[0];
    for _ in 0..m {
        if visited[current_edge] {
            return Err(format!(
                "Panel '{panel_name}' edges do not form a single closed loop"
            ));
        }
        visited[current_edge] = true;
        order.push(current_edge);
        let next_vertex = raw_edges[current_edge].endpoints[1];
        if order.len() == m {
            if next_vertex != first_vertex {
                return Err(format!(
                    "Panel '{panel_name}' edge loop is open (ended at vertex {next_vertex}, expected {first_vertex})"
                ));
            }
        } else {
            let Some(&next_edge) = by_start.get(&next_vertex) else {
                return Err(format!(
                    "Panel '{panel_name}' has an open edge chain at vertex {next_vertex}"
                ));
            };
            current_edge = next_edge;
        }
    }
    Ok(order)
}

fn parse_bool_flag(value: &serde_json::Value, context: &str) -> Result<bool, String> {
    if let Some(b) = value.as_bool() {
        return Ok(b);
    }
    if let Some(i) = value.as_i64() {
        return match i {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(format!("{context}: expected boolean or 0/1 flag, got {i}")),
        };
    }
    if let Some(f) = value.as_f64() {
        if !f.is_finite() {
            return Err(format!("{context}: non-finite arc flag"));
        }
        if (f - 0.0).abs() < 1e-12 {
            return Ok(false);
        }
        if (f - 1.0).abs() < 1e-12 {
            return Ok(true);
        }
    }
    Err(format!("{context}: expected boolean or 0/1 flag"))
}

fn parse_vec2(value: &serde_json::Value, context: &str) -> Result<DVec2, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| format!("{context}: expected a 2-element coordinate array"))?;
    if arr.len() != 2 {
        return Err(format!(
            "{context}: expected 2 coordinates, got {}",
            arr.len()
        ));
    }
    let x = arr[0]
        .as_f64()
        .ok_or_else(|| format!("{context}: x coordinate must be a finite number"))?;
    let y = arr[1]
        .as_f64()
        .ok_or_else(|| format!("{context}: y coordinate must be a finite number"))?;
    if !x.is_finite() || !y.is_finite() {
        return Err(format!("{context}: coordinates must be finite"));
    }
    Ok(DVec2::new(x, y))
}

fn rel_to_abs_xy(start: DVec2, end: DVec2, rel: DVec2) -> DVec2 {
    let edge = end - start;
    let perp = DVec2::new(-edge.y, edge.x);
    start + edge * rel.x + perp * rel.y
}

fn xy_to_uv(p: DVec2, scale: f64) -> DVec2 {
    DVec2::new(p.x * scale, -p.y * scale)
}

/// Resolve an SVG circular arc in `(u, v)` coordinates (`+v` downward), where
/// `sweep = !right` matches the Y-flip from `+y` up pattern space.
/// Returns `(center, effective_radius, start_angle, sweep_delta)`.
fn resolve_circle_arc_uv(
    from_uv: DVec2,
    to_uv: DVec2,
    radius_m: f64,
    large_arc: bool,
    right: bool,
) -> Result<(DVec2, f64, f64, f64), String> {
    if !radius_m.is_finite() || radius_m <= 0.0 {
        return Err("Circular arc radius must be finite and positive".into());
    }
    let p = (from_uv - to_uv) * 0.5;
    let half_chord_sq = p.length_squared();
    if half_chord_sq <= 1e-24 {
        return Err("Circular arc endpoints coincide".into());
    }
    let mut r = radius_m.abs();
    if r * r < half_chord_sq {
        r = half_chord_sq.sqrt();
    }
    let sweep = !right;
    let q = p / r;
    let denom = q.length_squared();
    if !denom.is_finite() || denom <= 0.0 {
        return Err("Ill-conditioned circular arc".into());
    }
    let factor =
        ((1.0 - denom).max(0.0) / denom).sqrt() * if large_arc == sweep { -1.0 } else { 1.0 };
    let cp = DVec2::new(r * q.y, -r * q.x) * factor;
    let center = cp + (from_uv + to_uv) * 0.5;
    let a = (p - cp) / r;
    let b = (-p - cp) / r;
    let start_angle = a.y.atan2(a.x);
    let mut delta = a.perp_dot(b).atan2(a.dot(b));
    if sweep && delta < 0.0 {
        delta += TAU;
    }
    if !sweep && delta > 0.0 {
        delta -= TAU;
    }
    if !center.is_finite() || !start_angle.is_finite() || !delta.is_finite() {
        return Err("Circular arc produced non-finite parameters".into());
    }
    Ok((center, r, start_angle, delta))
}

struct ExpandedSegment {
    start_uv: DVec2,
    name: String,
    curve: Option<[DVec2; 2]>,
}

struct SampledLoop {
    points: Vec<DVec2>,
    area: f64,
    edge_lengths: BTreeMap<String, f64>,
}

/// Convert one specification edge into 1..=4 segments in material coordinates `(u, v)`.
fn expand_edge_segments(
    panel_name: &str,
    orig_idx: usize,
    start_xy: DVec2,
    end_xy: DVec2,
    curvature: Option<&serde_json::Value>,
    scale: f64,
    default_abs_curvature: bool,
) -> Result<Vec<ExpandedSegment>, String> {
    let start_uv = xy_to_uv(start_xy, scale);
    let end_uv = xy_to_uv(end_xy, scale);
    let base_name = format!("edge_{orig_idx}");

    let Some(curv) = curvature.filter(|v| !v.is_null()) else {
        return Ok(vec![ExpandedSegment {
            start_uv,
            name: base_name,
            curve: None,
        }]);
    };

    // 1. Legacy list format `[cx, cy]` -> quadratic Bézier.
    if curv.is_array() {
        let param = parse_vec2(
            curv,
            &format!("Panel '{panel_name}' edge {orig_idx} curvature"),
        )?;
        let q_xy = if default_abs_curvature {
            param
        } else {
            rel_to_abs_xy(start_xy, end_xy, param)
        };
        let q_uv = xy_to_uv(q_xy, scale);
        let c1 = start_uv + (2.0 / 3.0) * (q_uv - start_uv);
        let c2 = end_uv + (2.0 / 3.0) * (q_uv - end_uv);
        return Ok(vec![ExpandedSegment {
            start_uv,
            name: base_name,
            curve: Some([c1, c2]),
        }]);
    }

    let obj = curv.as_object().ok_or_else(|| {
        format!("Panel '{panel_name}' edge {orig_idx}: curvature must be null, array, or object")
    })?;
    let kind = obj
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("Panel '{panel_name}' edge {orig_idx}: missing curvature.type"))?;
    let params = obj
        .get("params")
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("Panel '{panel_name}' edge {orig_idx}: missing curvature.params"))?;
    let absolute = obj
        .get("mode")
        .and_then(|v| v.as_str())
        .map(is_absolute_mode)
        .unwrap_or(default_abs_curvature);

    match kind {
        "quadratic" => {
            if params.len() != 1 {
                return Err(format!(
                    "Panel '{panel_name}' edge {orig_idx}: quadratic curvature requires 1 control point, got {}",
                    params.len()
                ));
            }
            let p = parse_vec2(
                &params[0],
                &format!("Panel '{panel_name}' edge {orig_idx} quadratic control"),
            )?;
            let q_xy = if absolute {
                p
            } else {
                rel_to_abs_xy(start_xy, end_xy, p)
            };
            let q_uv = xy_to_uv(q_xy, scale);
            let c1 = start_uv + (2.0 / 3.0) * (q_uv - start_uv);
            let c2 = end_uv + (2.0 / 3.0) * (q_uv - end_uv);
            Ok(vec![ExpandedSegment {
                start_uv,
                name: base_name,
                curve: Some([c1, c2]),
            }])
        }
        "cubic" => {
            if params.len() != 2 {
                return Err(format!(
                    "Panel '{panel_name}' edge {orig_idx}: cubic curvature requires 2 control points, got {}",
                    params.len()
                ));
            }
            let p1 = parse_vec2(
                &params[0],
                &format!("Panel '{panel_name}' edge {orig_idx} cubic control 1"),
            )?;
            let p2 = parse_vec2(
                &params[1],
                &format!("Panel '{panel_name}' edge {orig_idx} cubic control 2"),
            )?;
            let c1_xy = if absolute {
                p1
            } else {
                rel_to_abs_xy(start_xy, end_xy, p1)
            };
            let c2_xy = if absolute {
                p2
            } else {
                rel_to_abs_xy(start_xy, end_xy, p2)
            };
            Ok(vec![ExpandedSegment {
                start_uv,
                name: base_name,
                curve: Some([xy_to_uv(c1_xy, scale), xy_to_uv(c2_xy, scale)]),
            }])
        }
        "circle" => {
            if params.len() != 3 {
                return Err(format!(
                    "Panel '{panel_name}' edge {orig_idx}: circle curvature requires [radius, large_arc, right], got {} params",
                    params.len()
                ));
            }
            let radius = params[0].as_f64().ok_or_else(|| {
                format!("Panel '{panel_name}' edge {orig_idx}: circle radius must be a number")
            })?;
            let large_arc = parse_bool_flag(
                &params[1],
                &format!("Panel '{panel_name}' edge {orig_idx} large_arc"),
            )?;
            let right = parse_bool_flag(
                &params[2],
                &format!("Panel '{panel_name}' edge {orig_idx} right"),
            )?;
            let (center, r_eff, start_angle, delta) =
                resolve_circle_arc_uv(start_uv, end_uv, radius * scale, large_arc, right)
                    .map_err(|e| format!("Panel '{panel_name}' edge {orig_idx}: {e}"))?;
            if delta.abs() < 1e-9 {
                return Ok(vec![ExpandedSegment {
                    start_uv,
                    name: base_name,
                    curve: None,
                }]);
            }
            let n_seg = (((delta.abs() - 1e-9).max(0.0) / FRAC_PI_2).ceil() as usize).clamp(1, 4);
            let sub_sweep = delta / n_seg as f64;
            let k = (4.0 / 3.0) * (sub_sweep / 4.0).tan();
            let mut segs = Vec::with_capacity(n_seg);
            for sub in 0..n_seg {
                let a0 = start_angle + sub_sweep * sub as f64;
                let a1 = start_angle + sub_sweep * (sub + 1) as f64;
                let p0 = if sub == 0 {
                    start_uv
                } else {
                    center + r_eff * DVec2::new(a0.cos(), a0.sin())
                };
                let p3 = if sub + 1 == n_seg {
                    end_uv
                } else {
                    center + r_eff * DVec2::new(a1.cos(), a1.sin())
                };
                let t0 = DVec2::new(-a0.sin(), a0.cos()) * r_eff;
                let t1 = DVec2::new(-a1.sin(), a1.cos()) * r_eff;
                let c1 = p0 + k * t0;
                let c2 = p3 - k * t1;
                let name = if n_seg == 1 {
                    base_name.clone()
                } else {
                    format!("{base_name}_p{sub}")
                };
                segs.push(ExpandedSegment {
                    start_uv: p0,
                    name,
                    curve: Some([c1, c2]),
                });
            }
            Ok(segs)
        }
        other => Err(format!(
            "Panel '{panel_name}' edge {orig_idx}: unsupported curvature type '{other}'"
        )),
    }
}

/// Flatten every edge of a polygon loop identically to [`PolygonPattern::build`],
/// returning the sampled boundary loop, signed shoelace area, and per-edge lengths.
fn sample_polygon_loop(
    points: &[DVec2],
    edges: &[String],
    curves_map: &BTreeMap<String, [DVec2; 2]>,
) -> Result<SampledLoop, String> {
    let n = points.len();
    let mut sampled = Vec::new();
    let mut edge_lengths = BTreeMap::new();
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        let edge_pts = if let Some(&[c1, c2]) = curves_map.get(&edges[i]) {
            curves::flatten([a, c1, c2, b], curves::FLATNESS_M)?
        } else {
            vec![a, b]
        };
        let len: f64 = edge_pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        edge_lengths.insert(edges[i].clone(), len);
        sampled.extend_from_slice(&edge_pts[..edge_pts.len() - 1]);
    }
    let m = sampled.len();
    if m < 3 {
        return Err("Polygon contour has fewer than 3 sampled vertices".into());
    }
    let mut area = 0.0;
    for i in 0..m {
        area += sampled[i].perp_dot(sampled[(i + 1) % m]) * 0.5;
    }
    Ok(SampledLoop {
        points: sampled,
        area,
        edge_lengths,
    })
}

/// Convert GarmentCode / Garment-Pattern-Generator Euler degrees (`R = Rz * Ry * Rx`)
/// to FashionCraft's [`Placement::rotation_degrees`] (`R = Rx * Ry * Rz`).
fn spec_rotation_to_placement_degrees(rot_deg: [f64; 3]) -> Result<DVec3, String> {
    if rot_deg.iter().any(|v| !v.is_finite()) {
        return Err("Panel rotation contains non-finite Euler angles".into());
    }
    let q = DQuat::from_rotation_z(rot_deg[2].to_radians())
        * DQuat::from_rotation_y(rot_deg[1].to_radians())
        * DQuat::from_rotation_x(rot_deg[0].to_radians());
    let (ex, ey, ez) = q.to_euler(EulerRot::XYZ);
    let deg = DVec3::new(ex.to_degrees(), ey.to_degrees(), ez.to_degrees());
    if !deg.is_finite() {
        return Err("Panel rotation conversion produced non-finite Euler angles".into());
    }
    Ok(deg)
}

fn choose_meshing_settings(width_m: f64, height_m: f64, area_m2: f64) -> MeshingSettings {
    let min_dim = width_m.min(height_m);
    let mut target = (min_dim * 0.45).clamp(0.012, 0.035);
    // Keep very large panels (e.g. full circle skirts) fast and well inside the
    // Delaunay vertex budget.
    let eq_area = 3.0_f64.sqrt() / 4.0;
    let target_from_area = (area_m2 / (eq_area * 4_500.0)).sqrt();
    if target_from_area > target {
        target = target_from_area.min(0.08);
    }
    MeshingSettings {
        target_edge_m: target,
        min_angle_degrees: 20.0,
        max_vertices: 20_000,
        ..Default::default()
    }
}

fn build_panel(
    raw_name: &str,
    panel_id: &str,
    raw: &RawPanel,
    scale: f64,
    default_abs_curvature: bool,
    fabric_id: &str,
) -> Result<BuiltPanel, String> {
    if raw.vertices.len() < 2 {
        return Err(format!("Panel '{raw_name}' has fewer than 2 vertices"));
    }
    if raw
        .vertices
        .iter()
        .any(|v| !v[0].is_finite() || !v[1].is_finite())
    {
        return Err(format!(
            "Panel '{raw_name}' has non-finite vertex coordinates"
        ));
    }
    if raw.translation.iter().any(|v| !v.is_finite()) {
        return Err(format!("Panel '{raw_name}' has non-finite translation"));
    }

    let edge_order = chain_edge_loop(raw_name, raw.vertices.len(), &raw.edges)?;

    let mut points = Vec::new();
    let mut edges = Vec::new();
    let mut curves_map = BTreeMap::<String, [DVec2; 2]>::new();
    let mut orig_sub_edges: Vec<Vec<String>> = vec![Vec::new(); raw.edges.len()];
    let mut orig_endpoints_uv: Vec<(DVec2, DVec2)> =
        vec![(DVec2::ZERO, DVec2::ZERO); raw.edges.len()];

    for &orig_idx in &edge_order {
        let raw_edge = &raw.edges[orig_idx];
        let s_xy = DVec2::from_array(raw.vertices[raw_edge.endpoints[0]]);
        let e_xy = DVec2::from_array(raw.vertices[raw_edge.endpoints[1]]);
        orig_endpoints_uv[orig_idx] = (xy_to_uv(s_xy, scale), xy_to_uv(e_xy, scale));

        let segs = expand_edge_segments(
            raw_name,
            orig_idx,
            s_xy,
            e_xy,
            raw_edge.curvature.as_ref(),
            scale,
            default_abs_curvature,
        )?;
        for seg in segs {
            points.push(seg.start_uv);
            edges.push(seg.name.clone());
            if let Some(c) = seg.curve {
                curves_map.insert(seg.name.clone(), c);
            }
            orig_sub_edges[orig_idx].push(seg.name);
        }
    }

    if points.len() < 3 {
        return Err(format!(
            "Panel '{raw_name}' outline has fewer than 3 vertices after curve expansion"
        ));
    }

    let SampledLoop {
        points: mut sampled,
        mut area,
        edge_lengths,
    } = sample_polygon_loop(&points, &edges, &curves_map)
        .map_err(|e| format!("Panel '{raw_name}': {e}"))?;

    if !area.is_finite() || area.abs() <= 1e-8 {
        return Err(format!(
            "Panel '{raw_name}' has degenerate area ({area:.3e} m²)"
        ));
    }

    let mut flipped = false;
    if area < 0.0 {
        flipped = true;
        points.reverse();
        edges.reverse();
        edges.rotate_left(1);
        for ctrl in curves_map.values_mut() {
            *ctrl = [ctrl[1], ctrl[0]];
        }
        let resampled = sample_polygon_loop(&points, &edges, &curves_map)
            .map_err(|e| format!("Panel '{raw_name}' after winding reversal: {e}"))?;
        sampled = resampled.points;
        area = resampled.area;
    }

    // Shift material coordinates into [0, width] x [0, height] as required by
    // GarmentTemplate::compile, compensating 3D placement translation exactly.
    let lo = sampled
        .iter()
        .copied()
        .chain(points.iter().copied())
        .fold(DVec2::splat(f64::INFINITY), DVec2::min);
    let hi = sampled
        .iter()
        .copied()
        .chain(points.iter().copied())
        .fold(DVec2::splat(f64::NEG_INFINITY), DVec2::max);
    if !lo.is_finite() || !hi.is_finite() {
        return Err(format!("Panel '{raw_name}' bounds are non-finite"));
    }

    for p in &mut points {
        *p = (*p - lo).max(DVec2::ZERO);
    }
    for ctrl in curves_map.values_mut() {
        ctrl[0] -= lo;
        ctrl[1] -= lo;
    }
    for s in &mut sampled {
        *s -= lo;
    }

    let width = (hi.x - lo.x).max(1e-3);
    let height = (hi.y - lo.y).max(1e-3);

    let rotation_degrees = spec_rotation_to_placement_degrees(raw.rotation)
        .map_err(|e| format!("Panel '{raw_name}': {e}"))?;
    let mut placement = Placement {
        translation: DVec3::from_array(raw.translation) * scale,
        rotation_degrees,
    };
    // Local point shifted by (-lo.x, +lo.y, 0); add R * (lo.x, -lo.y, 0) to
    // keep every world vertex unchanged.
    placement.translation += placement.rotation() * DVec3::new(lo.x, -lo.y, 0.0);

    let mut orig_edges = Vec::with_capacity(raw.edges.len());
    for orig_idx in 0..raw.edges.len() {
        let sub_edges = orig_sub_edges[orig_idx].clone();
        let length_m: f64 = sub_edges
            .iter()
            .map(|name| edge_lengths.get(name).copied().unwrap_or(0.0))
            .sum();
        let (s_uv, e_uv) = orig_endpoints_uv[orig_idx];
        orig_edges.push(OrigEdgeMeta {
            sub_edges,
            start_uv: s_uv - lo,
            end_uv: e_uv - lo,
            length_m,
        });
    }

    let meshing = choose_meshing_settings(width, height, area.abs());
    let polygon = PolygonPattern {
        points,
        edges,
        subdivisions: 1,
        meshing: Some(meshing),
        curves: curves_map,
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: Default::default(),
    };

    let panel = Panel {
        id: panel_id.into(),
        name: raw_name.into(),
        pattern: Pattern {
            width,
            height,
            nx: 1,
            ny: 1,
        },
        polygon: Some(polygon),
        fabric: fabric_id.into(),
        grain_degrees: 90.0,
        placement,
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points: vec![],
        cutting: Default::default(),
    };

    Ok(BuiltPanel {
        panel,
        flipped,
        orig_edges,
        sampled_uv: sampled,
    })
}

fn boundary_chain(
    panel: &BuiltPanel,
    orig_edge_idx: usize,
) -> Result<(BoundaryRef, Vec<BoundaryRef>), String> {
    let meta = panel.orig_edges.get(orig_edge_idx).ok_or_else(|| {
        format!(
            "Stitch references out-of-range edge {orig_edge_idx} on panel '{}'",
            panel.panel.name
        )
    })?;
    let mut refs = meta.sub_edges.iter().map(|edge_name| BoundaryRef {
        // Keeping sub-edges in original order with `reversed = panel.flipped`
        // normalizes every side chain to run from original start -> original end.
        reversed: panel.flipped,
        panel: panel.panel.id.clone(),
        side: Side::Top,
        edge: Some(edge_name.clone()),
        range: [0.0, 1.0],
    });
    let first = refs.next().ok_or_else(|| {
        format!(
            "Edge {orig_edge_idx} on '{}' has no segments",
            panel.panel.name
        )
    })?;
    Ok((first, refs.collect()))
}

fn build_seams(
    raw_stitches: &[serde_json::Value],
    built_panels: &[BuiltPanel],
    panel_index: &BTreeMap<String, usize>,
) -> Result<Vec<SeamSpec>, String> {
    let mut seams = Vec::new();
    let mut seen_pairs = BTreeSet::<((usize, usize), (usize, usize))>::new();

    for (stitch_idx, raw_stitch) in raw_stitches.iter().enumerate() {
        let items = raw_stitch
            .as_array()
            .ok_or_else(|| format!("Stitch {stitch_idx} must be a JSON array"))?;
        if items.len() < 2 || items.len() > 3 {
            return Err(format!(
                "Stitch {stitch_idx} must have 2 or 3 entries, got {}",
                items.len()
            ));
        }
        let side_a: RawStitchSide = serde_json::from_value(items[0].clone())
            .map_err(|e| format!("Stitch {stitch_idx} side 0: {e}"))?;
        let side_b: RawStitchSide = serde_json::from_value(items[1].clone())
            .map_err(|e| format!("Stitch {stitch_idx} side 1: {e}"))?;
        let is_right_wrong = if items.len() == 3 {
            let tag = items[2].as_str().ok_or_else(|| {
                format!("Stitch {stitch_idx} optional 3rd entry must be a string")
            })?;
            tag == "right_wrong"
        } else {
            false
        };

        let &pa_idx = panel_index.get(&side_a.panel).ok_or_else(|| {
            format!(
                "Stitch {stitch_idx} references unknown panel '{}'",
                side_a.panel
            )
        })?;
        let &pb_idx = panel_index.get(&side_b.panel).ok_or_else(|| {
            format!(
                "Stitch {stitch_idx} references unknown panel '{}'",
                side_b.panel
            )
        })?;

        let key_a = (pa_idx, side_a.edge);
        let key_b = (pb_idx, side_b.edge);
        if key_a == key_b {
            continue;
        }
        let canonical = if key_a < key_b {
            (key_a, key_b)
        } else {
            (key_b, key_a)
        };
        if !seen_pairs.insert(canonical) {
            continue;
        }

        if seams.len() >= MAX_SEAMS {
            return Err(format!(
                "Pattern specification exceeds the limit of {MAX_SEAMS} seams"
            ));
        }

        let panel_a = &built_panels[pa_idx];
        let panel_b = &built_panels[pb_idx];
        let (a_ref, a_tail) = boundary_chain(panel_a, side_a.edge)?;
        let (b_ref, b_tail) = boundary_chain(panel_b, side_b.edge)?;

        let meta_a = &panel_a.orig_edges[side_a.edge];
        let meta_b = &panel_b.orig_edges[side_b.edge];

        // 3D world-space endpoints of the original directed edges.
        let start_a_3d = panel_a.panel.placement.transform(DVec3::new(
            meta_a.start_uv.x,
            -meta_a.start_uv.y,
            0.0,
        ));
        let end_a_3d =
            panel_a
                .panel
                .placement
                .transform(DVec3::new(meta_a.end_uv.x, -meta_a.end_uv.y, 0.0));
        let start_b_3d = panel_b.panel.placement.transform(DVec3::new(
            meta_b.start_uv.x,
            -meta_b.start_uv.y,
            0.0,
        ));
        let end_b_3d =
            panel_b
                .panel
                .placement
                .transform(DVec3::new(meta_b.end_uv.x, -meta_b.end_uv.y, 0.0));

        let d_same = start_a_3d.distance(start_b_3d) + end_a_3d.distance(end_b_3d);
        let d_rev = start_a_3d.distance(end_b_3d) + end_a_3d.distance(start_b_3d);
        let dir_a = (end_a_3d - start_a_3d).normalize_or_zero();
        let dir_b = (end_b_3d - start_b_3d).normalize_or_zero();

        // Standard manifold stitches in GarmentCode / Garment-Pattern-Generator
        // pair opposite edge directions (`reverse_b = true`), whereas explicit
        // `"right_wrong"` stitches pair matching directions (`reverse_b = false`).
        // For hand-authored specs where two facing panels share the same 2D
        // winding without a `"right_wrong"` tag, fall back to same-direction
        // pairing when 3D geometry decisively prefers it.
        let reverse_b = if is_right_wrong {
            false
        } else {
            !(d_rev > 1.25 * d_same + 0.05 && dir_a.dot(dir_b) > 0.7)
        };

        // CompiledSeam rejects unequal lengths above 1e-8 relative unless
        // `allow_ease` is explicitly enabled. Set it for any non-matching pair
        // (including all easing/gathering seams > 0.5%).
        let max_len = meta_a.length_m.max(meta_b.length_m);
        let allow_ease =
            max_len > 0.0 && (meta_a.length_m - meta_b.length_m).abs() > 1e-9 * max_len;

        seams.push(SeamSpec {
            id: format!("stitch_{}", seams.len()),
            a: a_ref,
            b: b_ref,
            a_tail,
            b_tail,
            reverse_b,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease,
        });
    }

    Ok(seams)
}
