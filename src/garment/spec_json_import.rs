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
    template::{
        Fabric, FabricProperties, MAX_PANELS, MAX_SEAMS, Panel, Placement, TEMPLATE_FORMAT,
    },
};
use crate::model::Pattern;
use glam::{DQuat, DVec2, DVec3, EulerRot};
use serde::Deserialize;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::{FRAC_PI_2, TAU},
    io::Read,
    path::Path,
};

/// Largest specification JSON accepted by the importer (8 MiB).
pub const MAX_SPEC_BYTES: usize = 8 * 1024 * 1024;
const BOARD_GAP_M: f64 = 0.06;
/// Default normal separation (metres) applied between positive-area coplanar
/// overlapping panels in multi-layer seam stacks (strictly above 3 mm default OGC radius).
const DEFAULT_COPLANAR_STACK_SEPARATION_M: f64 = 0.004;
const COPLANAR_PARALLEL_DOT: f64 = 1.0 - 1e-4;
const COPLANAR_OVERLAP_AREA_MIN_M2: f64 = 1e-6;
const COPLANAR_OUTWARD_EPS_M: f64 = 1e-9;
const SEAM_OVERLAP_EPS: f64 = 1e-12;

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
    /// Minimum normal separation (metres) applied in `Panel.placement.translation`
    /// between positive-area coplanar overlapping panels that belong to a
    /// multi-layer seam stack. Defaults to `0.004` m (4 mm). Set to `0.0` to
    /// disable automatic coplanar stack separation.
    pub separate_coplanar_stacks_m: f64,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            default_fabric_id: "woven-reference".into(),
            shift_above_floor: true,
            min_floor_clearance_m: 0.05,
            separate_coplanar_stacks_m: DEFAULT_COPLANAR_STACK_SEPARATION_M,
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
    separate_coplanar_stacks(
        &mut built_panels,
        &seams,
        options.separate_coplanar_stacks_m,
    );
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
    if !options.separate_coplanar_stacks_m.is_finite() || options.separate_coplanar_stacks_m < 0.0 {
        return Err("separate_coplanar_stacks_m must be finite and non-negative".into());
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

struct PanelPlaneGeom {
    normal: DVec3,
    world_pts: Vec<DVec3>,
    centroid: DVec3,
}

/// Separate positive-area coplanar overlapping panels belonging to a multi-layer
/// seam stack along their shared plane normal by multiples of `step_m`, persisted
/// directly in `Panel.placement.translation`.
///
/// Runs strictly after `build_seams` so `reverse_b` inference sees raw placements,
/// never mutates 2D rest geometry (`Mesh.uv` / `PolygonPattern`), and makes zero
/// mutations when `step_m <= 0.0` or when no boundary interval is shared by `>= 2`
/// distinct seams.
fn separate_coplanar_stacks(built_panels: &mut [BuiltPanel], seams: &[SeamSpec], step_m: f64) {
    if step_m <= 0.0 || seams.len() < 2 || built_panels.len() < 2 {
        return;
    }

    let panel_id_to_idx: BTreeMap<&str, usize> = built_panels
        .iter()
        .enumerate()
        .map(|(idx, bp)| (bp.panel.id.as_str(), idx))
        .collect();

    // Step 1: Identify seams touching any boundary interval shared by >= 2 distinct seams.
    type BoundarySpanKey<'a> = (&'a str, Option<&'a str>, u8);
    let mut by_boundary: BTreeMap<BoundarySpanKey<'_>, Vec<(f64, f64, usize)>> = BTreeMap::new();
    for (seam_idx, seam) in seams.iter().enumerate() {
        for r in seam.references() {
            let lo = r.range[0].min(r.range[1]);
            let hi = r.range[0].max(r.range[1]);
            if lo.is_finite() && hi.is_finite() && hi > lo {
                let side_id = match r.side {
                    Side::Top => 0,
                    Side::Right => 1,
                    Side::Bottom => 2,
                    Side::Left => 3,
                };
                by_boundary
                    .entry((r.panel.as_str(), r.edge.as_deref(), side_id))
                    .or_default()
                    .push((lo, hi, seam_idx));
            }
        }
    }

    let mut multi_layer_seams = BTreeSet::<usize>::new();
    for mut spans in by_boundary.into_values() {
        if spans.len() < 2 {
            continue;
        }
        spans.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.total_cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut furthest_1: Option<(f64, usize)> = None;
        let mut furthest_2: Option<(f64, usize)> = None;
        for (lo, hi, seam_idx) in spans {
            if let Some((end1, owner1)) = furthest_1 {
                if owner1 != seam_idx {
                    if lo < end1.min(hi) - SEAM_OVERLAP_EPS {
                        multi_layer_seams.insert(seam_idx);
                        multi_layer_seams.insert(owner1);
                    }
                } else if let Some((end2, owner2)) = furthest_2
                    && lo < end2.min(hi) - SEAM_OVERLAP_EPS
                {
                    multi_layer_seams.insert(seam_idx);
                    multi_layer_seams.insert(owner2);
                }
            }
            match furthest_1 {
                None => furthest_1 = Some((hi, seam_idx)),
                Some((end1, owner1)) if owner1 == seam_idx => {
                    if hi > end1 {
                        furthest_1 = Some((hi, seam_idx));
                    }
                }
                Some((end1, owner1)) => {
                    if hi > end1 {
                        furthest_2 = Some((end1, owner1));
                        furthest_1 = Some((hi, seam_idx));
                    } else if furthest_2.is_none_or(|(end2, _)| hi > end2) {
                        furthest_2 = Some((hi, seam_idx));
                    }
                }
            }
        }
    }

    let mut multi_layer_panels = BTreeSet::<usize>::new();
    for &seam_idx in &multi_layer_seams {
        for r in seams[seam_idx].references() {
            if let Some(&p_idx) = panel_id_to_idx.get(r.panel.as_str()) {
                multi_layer_panels.insert(p_idx);
            }
        }
    }
    if multi_layer_panels.len() < 2 {
        return;
    }

    // Compute garment 3D bounding-box centroid across all panels (world-space sampled contours).
    let mut bbox_min = DVec3::splat(f64::INFINITY);
    let mut bbox_max = DVec3::splat(f64::NEG_INFINITY);
    for bp in built_panels.iter() {
        for &uv in &bp.sampled_uv {
            let w = bp.panel.placement.transform(DVec3::new(uv.x, -uv.y, 0.0));
            bbox_min = bbox_min.min(w);
            bbox_max = bbox_max.max(w);
        }
    }
    let c_garment_bbox = 0.5 * (bbox_min + bbox_max);

    // Step 2: Build plane geometry strictly for candidate panels in `multi_layer_panels`.
    let candidates: Vec<usize> = multi_layer_panels.into_iter().collect();
    let mut geoms: BTreeMap<usize, PanelPlaneGeom> = BTreeMap::new();
    for &p_idx in &candidates {
        let bp = &built_panels[p_idx];
        let normal = (bp.panel.placement.rotation() * DVec3::Z).normalize_or_zero();
        let world_pts: Vec<DVec3> = bp
            .sampled_uv
            .iter()
            .map(|&uv| bp.panel.placement.transform(DVec3::new(uv.x, -uv.y, 0.0)))
            .collect();
        let c_uv = polygon_centroid_2d(&bp.sampled_uv);
        let centroid = bp
            .panel
            .placement
            .transform(DVec3::new(c_uv.x, -c_uv.y, 0.0));
        geoms.insert(
            p_idx,
            PanelPlaneGeom {
                normal,
                world_pts,
                centroid,
            },
        );
    }

    // Build undirected positive-area coplanar overlap graph G_ov over `candidates`.
    let mut adj: BTreeMap<usize, BTreeSet<usize>> =
        candidates.iter().map(|&p| (p, BTreeSet::new())).collect();
    for i in 0..candidates.len() {
        let p = candidates[i];
        let gp = &geoms[&p];
        if gp.normal.length_squared() < 0.5 {
            continue;
        }
        for &q in &candidates[(i + 1)..] {
            let gq = &geoms[&q];
            if gq.normal.length_squared() < 0.5 {
                continue;
            }
            if gp.normal.dot(gq.normal).abs() < COPLANAR_PARALLEL_DOT {
                continue;
            }
            let plane_sep = 0.5
                * (gp.normal.dot(gq.centroid - gp.centroid).abs()
                    + gq.normal.dot(gp.centroid - gq.centroid).abs());
            if plane_sep >= step_m {
                continue;
            }
            if coplanar_overlap_exceeds_min_area(
                &gp.world_pts,
                &gq.world_pts,
                gp.normal,
                gp.centroid,
                COPLANAR_OVERLAP_AREA_MIN_M2,
            ) {
                adj.entry(p).or_default().insert(q);
                adj.entry(q).or_default().insert(p);
            }
        }
    }

    // Count sewn degree per panel (number of distinct seams referencing that panel).
    let mut sewn_degree = vec![0usize; built_panels.len()];
    for seam in seams {
        let mut touched = BTreeSet::<usize>::new();
        for r in seam.references() {
            if let Some(&p_idx) = panel_id_to_idx.get(r.panel.as_str()) {
                touched.insert(p_idx);
            }
        }
        for p_idx in touched {
            sewn_degree[p_idx] += 1;
        }
    }

    // Step 3: Connected components of G_ov -> deterministic ordering, outward n_ref with
    // `n_first` fallback, and greedy graph coloring persisted into `Panel.placement.translation`.
    let mut visited = BTreeSet::<usize>::new();
    for &start in &candidates {
        if !visited.insert(start) {
            continue;
        }
        let mut comp = Vec::new();
        let mut queue = VecDeque::new();
        queue.push_back(start);
        while let Some(u) = queue.pop_front() {
            comp.push(u);
            if let Some(neighbors) = adj.get(&u) {
                for &v in neighbors {
                    if visited.insert(v) {
                        queue.push_back(v);
                    }
                }
            }
        }
        if comp.len() < 2 {
            continue;
        }
        comp.sort_by_key(|&p| (Reverse(sewn_degree[p]), p));

        let n_first = geoms[&comp[0]].normal;
        let c_cluster = comp
            .iter()
            .map(|&p| geoms[&p].centroid)
            .fold(DVec3::ZERO, |acc, c| acc + c)
            / (comp.len() as f64);
        let signed_dist = n_first.dot(c_cluster - c_garment_bbox);
        let n_ref = if signed_dist < -COPLANAR_OUTWARD_EPS_M {
            -n_first
        } else {
            n_first
        };

        let mut color = BTreeMap::<usize, usize>::new();
        for &p in &comp {
            let used: BTreeSet<usize> = adj[&p]
                .iter()
                .filter_map(|q| color.get(q).copied())
                .collect();
            let mut c = 0usize;
            while used.contains(&c) {
                c += 1;
            }
            color.insert(p, c);
        }

        for &p in &comp {
            let c = color[&p];
            if c > 0 {
                built_panels[p].panel.placement.translation += n_ref * (c as f64 * step_m);
            }
        }
    }
}

fn plane_basis(n: DVec3) -> (DVec3, DVec3) {
    let ref_axis = if n.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
    let e1 = n.cross(ref_axis).normalize();
    let e2 = n.cross(e1).normalize();
    (e1, e2)
}

fn signed_area_2d(pts: &[DVec2]) -> f64 {
    let m = pts.len();
    if m < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        sum += a.perp_dot(b);
    }
    0.5 * sum
}

fn polygon_centroid_2d(pts: &[DVec2]) -> DVec2 {
    let m = pts.len();
    if m == 0 {
        return DVec2::ZERO;
    }
    let mut area2 = 0.0;
    let mut cx = 0.0;
    let mut cy = 0.0;
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        let cross = a.perp_dot(b);
        area2 += cross;
        cx += (a.x + b.x) * cross;
        cy += (a.y + b.y) * cross;
    }
    if area2.abs() > 1e-16 {
        DVec2::new(cx / (3.0 * area2), cy / (3.0 * area2))
    } else {
        pts.iter().copied().fold(DVec2::ZERO, |acc, p| acc + p) / (m as f64)
    }
}

fn clean_ccw_polygon_2d(mut pts: Vec<DVec2>) -> Vec<DVec2> {
    // Drop consecutive near-duplicate vertices.
    let mut dedup: Vec<DVec2> = Vec::with_capacity(pts.len());
    for p in pts.drain(..) {
        if dedup
            .last()
            .is_none_or(|&prev| prev.distance_squared(p) > 1e-24)
        {
            dedup.push(p);
        }
    }
    while dedup.len() > 1 && dedup[0].distance_squared(*dedup.last().unwrap_or(&dedup[0])) <= 1e-24
    {
        dedup.pop();
    }
    if dedup.len() < 3 {
        return Vec::new();
    }
    let area = signed_area_2d(&dedup);
    if area.abs() <= 1e-16 {
        return Vec::new();
    }
    if area < 0.0 {
        dedup.reverse();
    }
    // Remove strictly straight-through 180-degree collinear vertices along straight boundaries.
    let mut changed = true;
    while changed && dedup.len() > 3 {
        changed = false;
        let len = dedup.len();
        for i in 0..len {
            let prev = dedup[(i + len - 1) % len];
            let curr = dedup[i];
            let next = dedup[(i + 1) % len];
            let d1 = curr - prev;
            let d2 = next - curr;
            let l1 = d1.length();
            let l2 = d2.length();
            if l1 > 0.0 && l2 > 0.0 && d1.perp_dot(d2).abs() <= 1e-12 * l1 * l2 && d1.dot(d2) > 0.0
            {
                dedup.remove(i);
                changed = true;
                break;
            }
        }
    }
    dedup
}

fn point_in_ccw_triangle(p: DVec2, a: DVec2, b: DVec2, c: DVec2, tol: f64) -> bool {
    let c0 = (b - a).perp_dot(p - a);
    let c1 = (c - b).perp_dot(p - b);
    let c2 = (a - c).perp_dot(p - c);
    c0 >= -tol && c1 >= -tol && c2 >= -tol
}

/// Exact ear-clipping triangulation of a cleaned simple CCW 2D polygon (including
/// non-convex contours).
fn triangulate_simple_ccw_2d(poly: &[DVec2]) -> Vec<[DVec2; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[poly[0], poly[1], poly[2]]];
    }
    let mut idx: Vec<usize> = (0..n).collect();
    let mut tris = Vec::with_capacity(n - 2);
    let mut scale_sq = 0.0_f64;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        scale_sq = scale_sq.max(a.distance_squared(b));
    }
    let area_tol = 1e-14 * scale_sq.max(1e-12);

    while idx.len() > 3 {
        let m = idx.len();
        let mut ear_pos = None;

        // Pass 1: strict convex ear with zero other vertices inside or on its boundary.
        for i in 0..m {
            let ip = idx[(i + m - 1) % m];
            let ic = idx[i];
            let inx = idx[(i + 1) % m];
            let (a, b, c) = (poly[ip], poly[ic], poly[inx]);
            let cross = (b - a).perp_dot(c - a);
            if cross <= area_tol {
                continue;
            }
            let mut blocked = false;
            for (j, &ij) in idx.iter().enumerate() {
                if j == (i + m - 1) % m || j == i || j == (i + 1) % m {
                    continue;
                }
                let q = poly[ij];
                if q.distance_squared(a) <= 1e-24
                    || q.distance_squared(b) <= 1e-24
                    || q.distance_squared(c) <= 1e-24
                {
                    continue;
                }
                if point_in_ccw_triangle(q, a, b, c, area_tol) {
                    blocked = true;
                    break;
                }
            }
            if !blocked {
                ear_pos = Some(i);
                break;
            }
        }

        // Pass 2: relaxed fallback (strictly interior check) if numerical degeneracy prevents Pass 1.
        if ear_pos.is_none() {
            let mut best: Option<(usize, f64)> = None;
            for i in 0..m {
                let ip = idx[(i + m - 1) % m];
                let ic = idx[i];
                let inx = idx[(i + 1) % m];
                let (a, b, c) = (poly[ip], poly[ic], poly[inx]);
                let cross = (b - a).perp_dot(c - a);
                if cross <= 0.0 {
                    continue;
                }
                let mut blocked = false;
                for (j, &ij) in idx.iter().enumerate() {
                    if j == (i + m - 1) % m || j == i || j == (i + 1) % m {
                        continue;
                    }
                    if point_in_ccw_triangle(poly[ij], a, b, c, -area_tol) {
                        blocked = true;
                        break;
                    }
                }
                if !blocked && best.is_none_or(|(_, bc)| cross > bc) {
                    best = Some((i, cross));
                }
            }
            ear_pos = best.map(|(i, _)| i);
        }

        // Pass 3: guaranteed termination fallback (largest positive cross).
        let chosen = ear_pos.unwrap_or_else(|| {
            (0..m)
                .max_by(|&i, &j| {
                    let ci = (poly[idx[i]] - poly[idx[(i + m - 1) % m]])
                        .perp_dot(poly[idx[(i + 1) % m]] - poly[idx[(i + m - 1) % m]]);
                    let cj = (poly[idx[j]] - poly[idx[(j + m - 1) % m]])
                        .perp_dot(poly[idx[(j + 1) % m]] - poly[idx[(j + m - 1) % m]]);
                    ci.total_cmp(&cj)
                })
                .unwrap_or(0)
        });

        let ip = idx[(chosen + m - 1) % m];
        let ic = idx[chosen];
        let inx = idx[(chosen + 1) % m];
        let (a, b, c) = (poly[ip], poly[ic], poly[inx]);
        if (b - a).perp_dot(c - a) > 1e-18 {
            tris.push([a, b, c]);
        }
        idx.remove(chosen);
    }

    let (a, b, c) = (poly[idx[0]], poly[idx[1]], poly[idx[2]]);
    if (b - a).perp_dot(c - a) > 1e-18 {
        tris.push([a, b, c]);
    }
    tris
}

fn aabb_2d(pts: &[DVec2]) -> (DVec2, DVec2) {
    let mut lo = DVec2::splat(f64::INFINITY);
    let mut hi = DVec2::splat(f64::NEG_INFINITY);
    for &p in pts {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (lo, hi)
}

/// Exact intersection area of two CCW 2D triangles via Sutherland–Hodgman clipping.
fn tri_tri_intersection_area_2d(t1: [DVec2; 3], t2: [DVec2; 3]) -> f64 {
    let (lo1, hi1) = aabb_2d(&t1);
    let (lo2, hi2) = aabb_2d(&t2);
    if hi1.x <= lo2.x || hi2.x <= lo1.x || hi1.y <= lo2.y || hi2.y <= lo1.y {
        return 0.0;
    }
    let mut poly = [DVec2::ZERO; 8];
    let mut next = [DVec2::ZERO; 8];
    poly[0] = t1[0];
    poly[1] = t1[1];
    poly[2] = t1[2];
    let mut len = 3usize;

    for e in 0..3 {
        let e0 = t2[e];
        let e1 = t2[(e + 1) % 3];
        let edge = e1 - e0;
        let mut out_len = 0usize;
        for i in 0..len {
            let a = poly[i];
            let b = poly[(i + 1) % len];
            let da = edge.perp_dot(a - e0);
            let db = edge.perp_dot(b - e0);
            let a_in = da >= 0.0;
            let b_in = db >= 0.0;
            if a_in {
                next[out_len] = a;
                out_len += 1;
            }
            if a_in != b_in {
                let denom = da - db;
                if denom.abs() > 0.0 {
                    let t = (da / denom).clamp(0.0, 1.0);
                    next[out_len] = a + (b - a) * t;
                    out_len += 1;
                }
            }
        }
        if out_len < 3 {
            return 0.0;
        }
        poly[..out_len].copy_from_slice(&next[..out_len]);
        len = out_len;
    }
    signed_area_2d(&poly[..len]).abs()
}

/// Returns `true` iff projecting `w_p` and `w_q` onto the plane `(origin, normal)` yields
/// an exact 2D polygon intersection area strictly greater than `min_area_m2`.
fn coplanar_overlap_exceeds_min_area(
    w_p: &[DVec3],
    w_q: &[DVec3],
    normal: DVec3,
    origin: DVec3,
    min_area_m2: f64,
) -> bool {
    let (e1, e2) = plane_basis(normal);
    let project = |pts: &[DVec3]| -> Vec<DVec2> {
        pts.iter()
            .map(|&p| {
                let d = p - origin;
                DVec2::new(d.dot(e1), d.dot(e2))
            })
            .collect()
    };
    let poly_p = clean_ccw_polygon_2d(project(w_p));
    let poly_q = clean_ccw_polygon_2d(project(w_q));
    if poly_p.len() < 3 || poly_q.len() < 3 {
        return false;
    }
    let (lo_p, hi_p) = aabb_2d(&poly_p);
    let (lo_q, hi_q) = aabb_2d(&poly_q);
    let dx = hi_p.x.min(hi_q.x) - lo_p.x.max(lo_q.x);
    let dy = hi_p.y.min(hi_q.y) - lo_p.y.max(lo_q.y);
    if dx <= 0.0 || dy <= 0.0 || dx * dy <= min_area_m2 {
        return false;
    }
    let tris_p = triangulate_simple_ccw_2d(&poly_p);
    let tris_q = triangulate_simple_ccw_2d(&poly_q);
    let mut area = 0.0;
    for &tp in &tris_p {
        for &tq in &tris_q {
            area += tri_tri_intersection_area_2d(tp, tq);
            if area > min_area_m2 {
                return true;
            }
        }
    }
    area > min_area_m2
}
