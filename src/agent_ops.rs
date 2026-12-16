//! What the agent tools read from a garment and what they change in it, worked out from the
//! document alone so it can be tested without a window. The window adds what only it knows
//! (the selection, the avatar, the running simulation) and applies every [`Plan`] through its
//! undo history, as a menu command would.
//!
//! Lengths an agent reads or gives are centimetres; the document keeps metres. Pattern
//! coordinates are the board's: x to the right, y downward, from the piece's own origin.
use crate::authoring::{self, Command, arrange2d::SegmentEnd};
use crate::garment::{
    CompiledGarment, GarmentTemplate,
    pleats::PleatKind,
    polygon::PolygonPattern,
    seam::{BoundaryRef, Side},
    shapes::MirrorAxis,
    template::Panel,
};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};

/// A seam counts as closed after a simulation when its widest gap is below this, metres. A
/// seam is a spring, so a strained corner stays a few millimetres open (see
/// `DEFAULT_SEAM_STIFFNESS`).
pub const CLOSED_GAP_M: f64 = 0.006;
/// Two sides of a seam whose lengths differ by more than this, metres, without ease allowed,
/// are reported: the longer one gathers or the seam pulls.
pub const LENGTH_MISMATCH_M: f64 = 0.005;

/// Metres as centimetres, to the millimetre.
pub fn cm(m: f64) -> f64 {
    (m * 1000.).round() / 10.
}

/// The simulated garment, when the window has one: its compiled seams and where the cloth is.
pub struct Live<'a> {
    pub garment: &'a CompiledGarment,
    pub x: &'a [DVec3],
    /// The cloth has moved since it was laid out, so seam gaps mean something.
    pub simulated: bool,
}

/// A change an agent asked for: the command that makes it, and what to tell the agent once it
/// is done.
pub struct Plan {
    pub command: Command,
    pub done: String,
    /// The history's name for it, when the command's own name would mislead (a whole-document
    /// replacement used for a small change).
    pub history_name: Option<&'static str>,
}

impl Plan {
    fn new(command: Command, done: impl Into<String>) -> Self {
        Self {
            command,
            done: done.into(),
            history_name: None,
        }
    }
}

// ----- Reading arguments -------------------------------------------------------------------

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("'{key}' is missing"))
}
fn number(args: &Value, key: &str) -> Result<f64, String> {
    let v = args
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("'{key}' is missing or not a number"))?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("'{key}' is not finite"))
    }
}
fn optional(args: &Value, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => number(args, key).map(Some),
    }
}

/// The piece an agent named, by id or by name (any case).
pub fn find_piece<'a>(template: &'a GarmentTemplate, key: &str) -> Result<&'a Panel, String> {
    let key = key.trim();
    template
        .panels
        .iter()
        .find(|p| p.id == key)
        .or_else(|| {
            template
                .panels
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(key))
        })
        .ok_or_else(|| {
            let ids: Vec<&str> = template.panels.iter().map(|p| p.id.as_str()).collect();
            format!("No piece '{key}'. The pieces are: {}", ids.join(", "))
        })
}

fn polygon_of(panel: &Panel) -> Result<&PolygonPattern, String> {
    panel.polygon.as_ref().ok_or_else(|| {
        format!(
            "Piece '{}' is a legacy rectangle without an editable outline",
            panel.id
        )
    })
}

fn segment_index(panel: &Panel, segment: &str) -> Result<usize, String> {
    let polygon = polygon_of(panel)?;
    polygon
        .edges
        .iter()
        .position(|e| e == segment)
        .ok_or_else(|| {
            format!(
                "Piece '{}' has no segment '{segment}'. Its segments are: {}",
                panel.id,
                polygon.edges.join(", ")
            )
        })
}

// ----- Measuring -----------------------------------------------------------------------------

/// Length of a whole segment, metres: an outline segment, hole edge, or internal line of a
/// drafted piece, or a side of a legacy rectangle.
pub fn segment_length(panel: &Panel, segment: Option<&str>, side: Side) -> Option<f64> {
    match (&panel.polygon, segment) {
        (Some(polygon), Some(edge)) => authoring::edge_length(polygon, edge)
            .ok()
            .or_else(|| {
                // An internal line (a patch pocket is sewn to one).
                let line = polygon.lines.iter().find(|l| l.id == edge)?;
                Some(line_length(
                    &line.samples().unwrap_or_else(|_| line.points.clone()),
                ))
            })
            .or_else(|| {
                // A straight edge on a cutout / hole rim.
                polygon.holes.iter().find_map(|hole| {
                    let i = hole.edges.iter().position(|e| e == edge)?;
                    let n = hole.points.len();
                    (n >= 2 && i < n).then(|| hole.points[i].distance(hole.points[(i + 1) % n]))
                })
            }),
        _ => Some(match side {
            Side::Top | Side::Bottom => panel.pattern.width,
            Side::Left | Side::Right => panel.pattern.height,
        }),
    }
}

/// Length of the stretch of a boundary a seam uses, metres.
fn reference_length(template: &GarmentTemplate, r: &BoundaryRef) -> Option<f64> {
    let panel = template.panels.iter().find(|p| p.id == r.panel)?;
    Some(segment_length(panel, r.edge.as_deref(), r.side)? * (r.range[1] - r.range[0]).abs())
}

/// Where a segment faces on the board: top, bottom, left or right of its piece.
fn facing(polygon: &PolygonPattern, i: usize) -> &'static str {
    let n = polygon.points.len();
    let (a, b) = (polygon.points[i], polygon.points[(i + 1) % n]);
    let d = b - a;
    // Outlines turn counterclockwise in (u, v), so the outward normal is (dy, -dx); v is drawn
    // downward, so a negative v points to the top of the board.
    let out = DVec2::new(d.y, -d.x);
    if out.y.abs() >= out.x.abs() {
        if out.y < 0. { "top" } else { "bottom" }
    } else if out.x > 0. {
        "right"
    } else {
        "left"
    }
}

fn bounds(points: &[DVec2]) -> (DVec2, DVec2) {
    points.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    )
}

/// Where a new piece can go on the board: to the right of every piece, level with the
/// highest. New pieces start in 3D where they lie on the board, so two placed alike would
/// start on top of each other.
pub fn free_board_spot(template: &GarmentTemplate) -> DVec2 {
    let (mut right, mut top) = (f64::NEG_INFINITY, f64::INFINITY);
    for (i, panel) in template.panels.iter().enumerate() {
        let origin = authoring::layout(template, i);
        right = right.max(origin.x + piece_size(panel).x);
        top = top.min(origin.y);
    }
    if right.is_finite() {
        DVec2::new(right + 0.1, top)
    } else {
        DVec2::ZERO
    }
}

/// Width and height of a piece on the board, metres.
pub fn piece_size(panel: &Panel) -> DVec2 {
    match &panel.polygon {
        Some(polygon) if !polygon.points.is_empty() => {
            let (lo, hi) = bounds(&polygon.points);
            hi - lo
        }
        _ => DVec2::new(panel.pattern.width, panel.pattern.height),
    }
}

fn piece_area(panel: &Panel) -> f64 {
    match &panel.polygon {
        Some(polygon) => {
            let p = &polygon.points;
            (0..p.len())
                .map(|i| p[i].perp_dot(p[(i + 1) % p.len()]))
                .sum::<f64>()
                .abs()
                / 2.
        }
        None => panel.pattern.width * panel.pattern.height,
    }
}

/// Normalized boundary-parameter tolerance for interval overlap checks (matching `seam::ownership`).
const OVERLAP_EPS: f64 = 1e-12;

fn same_boundary(a: &BoundaryRef, b: &BoundaryRef) -> bool {
    a.panel == b.panel && a.edge == b.edge && (a.edge.is_some() || a.side == b.side)
}

fn ranges_overlap(a: [f64; 2], b: [f64; 2]) -> bool {
    let (a0, a1) = (a[0].min(a[1]), a[0].max(a[1]));
    let (b0, b1) = (b[0].min(b[1]), b[0].max(b[1]));
    a0.max(b0) < a1.min(b1) - OVERLAP_EPS
}

/// Seams in document order that overlap `target` on the same boundary over a positive stretch.
fn overlapping_seams_on<'a>(template: &'a GarmentTemplate, target: &BoundaryRef) -> Vec<&'a str> {
    template
        .seams
        .iter()
        .filter(|s| {
            s.references()
                .any(|r| same_boundary(r, target) && ranges_overlap(r.range, target.range))
        })
        .map(|s| s.id.as_str())
        .collect()
}

/// The seams that use a segment of a piece.
fn seams_on<'a>(template: &'a GarmentTemplate, panel: &str, edge: &str) -> Vec<&'a str> {
    template
        .seams
        .iter()
        .filter(|s| {
            s.references()
                .any(|r| r.panel == panel && r.edge.as_deref() == Some(edge))
        })
        .map(|s| s.id.as_str())
        .collect()
}

fn line_length(points: &[DVec2]) -> f64 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

fn label(r: &BoundaryRef) -> String {
    let edge = r.edge.clone().unwrap_or_else(|| format!("{:?}", r.side));
    let whole = (r.range[0] - 0.).abs() < 1e-9 && (r.range[1] - 1.).abs() < 1e-9;
    if whole {
        format!("{}.{edge}", r.panel)
    } else {
        format!(
            "{}.{edge}({:.0}-{:.0}%)",
            r.panel,
            r.range[0] * 100.,
            r.range[1] * 100.
        )
    }
}

// ----- Perception ----------------------------------------------------------------------------

/// Every piece, with its size, its segments (id, length, which way it faces, the seam it is in)
/// and its internal lines.
pub fn describe_pieces(template: &GarmentTemplate) -> Vec<Value> {
    template
        .panels
        .iter()
        .map(|p| {
            let size = piece_size(p);
            let segments: Vec<Value> = match &p.polygon {
                Some(polygon) => polygon
                    .edges
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let seams = seams_on(template, &p.id, e);
                        json!({
                            "id": e,
                            "cm": authoring::edge_length(polygon, e).map(cm).unwrap_or(0.),
                            "faces": facing(polygon, i),
                            "seam": seams.first(),
                            "seams": seams,
                        })
                    })
                    .collect(),
                None => [Side::Top, Side::Right, Side::Bottom, Side::Left]
                    .into_iter()
                    .map(|side| {
                        json!({
                            "id": format!("{side:?}").to_lowercase(),
                            "cm": cm(segment_length(p, None, side).unwrap_or(0.)),
                        })
                    })
                    .collect(),
            };
            let lines: Vec<Value> = p
                .polygon
                .iter()
                .flat_map(|polygon| &polygon.lines)
                .map(|l| {
                    let samples = l.samples().unwrap_or_else(|_| l.points.clone());
                    json!({
                        "id": l.id,
                        "cm": cm(line_length(&samples)),
                        "closed": l.closed,
                        "seams": seams_on(template, &p.id, &l.id),
                    })
                })
                .collect();
            let t = p.placement.translation;
            let mut state = vec![];
            if template.deactivated_panels.iter().any(|d| d.panel == p.id) {
                state.push("deactivated");
            }
            if template.frozen_panels.iter().any(|f| f.panel == p.id) {
                state.push("frozen");
            }
            if template.strengthened_panels.contains(&p.id) {
                state.push("strengthened");
            }
            json!({
                "id": p.id,
                "name": p.name,
                "fabric": p.fabric,
                "size_cm": [cm(size.x), cm(size.y)],
                "area_cm2": (piece_area(p) * 1e4).round(),
                "grain_degrees": p.grain_degrees,
                "segments": segments,
                "internal_lines": lines,
                "placed_at_cm": [cm(t.x), cm(t.y), cm(t.z)],
                "wrapped_around_body": template.panel_wraps.contains_key(&p.id),
                "layer": template.panel_layers.get(&p.id).copied().unwrap_or(0),
                "state": state,
            })
        })
        .collect()
}

/// Every seam: what it joins, the length of each side, and after a simulation how far apart
/// its two sides still are.
pub fn describe_seams(template: &GarmentTemplate, live: Option<&Live>) -> Vec<Value> {
    template
        .seams
        .iter()
        .enumerate()
        .map(|(idx, s)| {
            let side = |b: bool| -> (Vec<String>, f64) {
                let refs: Vec<&BoundaryRef> = s.side(b).collect();
                (
                    refs.iter().map(|r| label(r)).collect(),
                    refs.iter()
                        .filter_map(|r| reference_length(template, r))
                        .sum(),
                )
            };
            let ((a, la), (b, lb)) = (side(false), side(true));
            let mut seam = json!({
                "id": s.id,
                "a": a,
                "b": b,
                "a_cm": cm(la),
                "b_cm": cm(lb),
                "difference_cm": cm(la - lb),
                "ease_allowed": s.allow_ease,
                "reversed": s.reverse_b,
                "active": !template.inactive_seams.contains(&s.id),
            });
            let shared_with: Vec<&str> = template
                .seams
                .iter()
                .enumerate()
                .filter(|(other_idx, other)| {
                    *other_idx != idx
                        && other.id != s.id
                        && s.references().any(|r1| {
                            other.references().any(|r2| {
                                same_boundary(r1, r2) && ranges_overlap(r1.range, r2.range)
                            })
                        })
                })
                .map(|(_, other)| other.id.as_str())
                .collect();
            if !shared_with.is_empty() {
                seam["shared_with"] = json!(shared_with);
            }
            if let Some(live) = live.filter(|l| l.simulated)
                && let Some(compiled) = live.garment.seams.iter().find(|c| c.id == s.id)
                && compiled.validate(live.x.len()).is_ok()
            {
                let gap = compiled.max_gap(live.x);
                seam["gap_mm"] = json!((gap * 1000.).round());
                seam["closed"] = json!(gap < CLOSED_GAP_M);
            }
            seam
        })
        .collect()
}

/// Every fabric with its physical parameters, in the units a fabric sheet uses.
pub fn describe_fabrics(template: &GarmentTemplate) -> Vec<Value> {
    template
        .fabrics
        .iter()
        .map(|f| {
            let p = &f.properties;
            let colour = template.fabric_appearance.get(&f.id).map(|a| a.color_srgb);
            let users: Vec<&str> = template
                .panels
                .iter()
                .filter(|panel| panel.fabric == f.id)
                .map(|panel| panel.id.as_str())
                .collect();
            json!({
                "id": f.id,
                "name": f.name,
                "rgb": colour,
                "weight_gsm": (p.density * 1e4).round() / 10.,
                "thickness_mm": (p.thickness * 1e4).round() / 10.,
                "stretch_percent_at_5N_per_5cm": [
                    (crate::fabrics::extension_percent(p.warp, p) * 10.).round() / 10.,
                    (crate::fabrics::extension_percent(p.weft, p) * 10.).round() / 10.,
                ],
                "shear_n_per_m": p.shear,
                "bending_n_m": [p.bend_warp, p.bend_weft],
                "friction": p.friction,
                "pieces": users,
            })
        })
        .collect()
}

/// Size groups, their sizes, the base size and the size on show.
pub fn describe_grading(template: &GarmentTemplate) -> Value {
    let Some(g) = &template.grading else {
        return json!({"graded": false});
    };
    json!({
        "graded": true,
        "groups": g.groups.iter().map(|group| json!({
            "id": group.id,
            "name": group.name,
            "sizes": group.sizes.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            "base": group.base_name(),
            "shown": group.name_of(group.active()),
        })).collect::<Vec<_>>(),
        "points_of_measure": g.measurements.len(),
    })
}

/// What looks wrong in the garment: compile warnings, seams whose sides differ, open seams
/// after a simulation, missed target lengths and pieces sewn to nothing.
pub fn warnings(template: &GarmentTemplate, live: Option<&Live>) -> Vec<String> {
    let mut out: Vec<String> = live.map_or_else(Vec::new, |l| l.garment.warnings.clone());
    for s in &template.seams {
        let length = |b: bool| -> f64 {
            s.side(b)
                .filter_map(|r| reference_length(template, r))
                .sum()
        };
        let (a, b) = (length(false), length(true));
        if !s.allow_ease && (a - b).abs() > LENGTH_MISMATCH_M {
            out.push(format!(
                "Seam {} joins {:.1} cm to {:.1} cm without ease: match the lengths or allow ease",
                s.id,
                cm(a),
                cm(b)
            ));
        }
    }
    for seam in describe_seams(template, live) {
        if seam["closed"] == json!(false) {
            out.push(format!(
                "Seam {} is still {} mm open after simulating",
                seam["id"].as_str().unwrap_or(""),
                seam["gap_mm"]
            ));
        }
    }
    for p in &template.panels {
        if let Some(polygon) = &p.polygon {
            out.extend(
                polygon
                    .target_diagnostics()
                    .into_iter()
                    .map(|d| format!("{}: {d}", p.id)),
            );
        }
        if template.panels.len() > 1
            && !template
                .seams
                .iter()
                .any(|s| s.references().any(|r| r.panel == p.id))
        {
            out.push(format!("Piece {} is not sewn to anything", p.id));
        }
    }
    out
}

/// One piece in full: its points, its segments with lengths and markings, its internal lines
/// and where it is placed.
pub fn piece_detail(template: &GarmentTemplate, key: &str) -> Result<Value, String> {
    let p = find_piece(template, key)?;
    let size = piece_size(p);
    let mut detail = json!({
        "id": p.id,
        "name": p.name,
        "fabric": p.fabric,
        "grain_degrees": p.grain_degrees,
        "size_cm": [cm(size.x), cm(size.y)],
        "coordinates": "cm on the 2D board, x to the right, y downward, from the piece's origin",
        "placement": {
            "position_cm": [cm(p.placement.translation.x), cm(p.placement.translation.y), cm(p.placement.translation.z)],
            "rotation_degrees": [p.placement.rotation_degrees.x, p.placement.rotation_degrees.y, p.placement.rotation_degrees.z],
            "wrapped_around_body": template.panel_wraps.contains_key(&p.id),
        },
        "mirrored_with": template.mirror_links.iter().find_map(|l| {
            if l.a == p.id { Some(l.b.clone()) } else if l.b == p.id { Some(l.a.clone()) } else { None }
        }),
    });
    let Some(polygon) = &p.polygon else {
        detail["segments"] = json!(["top", "right", "bottom", "left"]);
        detail["note"] = json!("A legacy rectangle: its outline cannot be edited point by point");
        return Ok(detail);
    };
    let n = polygon.points.len();
    detail["points"] = polygon
        .points
        .iter()
        .enumerate()
        .map(|(i, q)| json!({"index": i, "x": cm(q.x), "y": cm(q.y)}))
        .collect();
    detail["segments"] = polygon
        .edges
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let length = authoring::edge_length(polygon, e).unwrap_or(0.);
            let notches: Vec<f64> = polygon
                .notches
                .get(e)
                .map(|v| v.iter().map(|n| cm(n.at * length)).collect())
                .unwrap_or_default();
            json!({
                "id": e,
                "from_point": i,
                "to_point": (i + 1) % n,
                "cm": cm(length),
                "faces": facing(polygon, i),
                "curved": polygon.curves.contains_key(e),
                "target_cm": polygon.target_lengths.get(e).map(|t| cm(*t)),
                "seam_allowance_cm": polygon.seam_allowances.get(e).map(|w| cm(*w)),
                "notches_at_cm": notches,
                "seams": seams_on(template, &p.id, e),
            })
        })
        .collect();
    detail["internal_lines"] = polygon
        .lines
        .iter()
        .map(|l| {
            let samples = l.samples().unwrap_or_else(|_| l.points.clone());
            json!({
                "id": l.id,
                "cm": cm(line_length(&samples)),
                "points": l.points.iter().map(|q| [cm(q.x), cm(q.y)]).collect::<Vec<_>>(),
                "closed": l.closed,
                "group": l.group,
                "seams": seams_on(template, &p.id, &l.id),
            })
        })
        .collect();
    Ok(detail)
}

// ----- Changes -------------------------------------------------------------------------------

/// Turns an editing tool's arguments into the command that makes the change. Nothing is
/// changed here: the window applies the plan through its history.
pub fn plan(template: &GarmentTemplate, tool: &str, args: &Value) -> Result<Plan, String> {
    match tool {
        "move_points" => move_points(template, args),
        "set_segment_length" => set_segment_length(template, args),
        "add_point" => add_point(template, args),
        "add_dart" => add_dart(template, args),
        "add_pleats" => add_pleats(template, args),
        "create_piece" => create_piece(template, args),
        "piece_edit" => piece_edit(template, args),
        "sew" => sew(template, args),
        "seam_edit" => seam_edit(template, args),
        "set_fabric_parameters" => set_fabric_parameters(template, args),
        other => Err(format!("'{other}' is not an editing tool")),
    }
}

fn point_list(panel: &Panel, args: &Value) -> Result<Vec<usize>, String> {
    let n = polygon_of(panel)?.points.len();
    let points: Vec<usize> = args
        .get("points")
        .and_then(Value::as_array)
        .ok_or("'points' needs a list of point indexes (see piece_detail)")?
        .iter()
        .map(|v| {
            v.as_u64()
                .map(|i| i as usize)
                .filter(|i| *i < n)
                .ok_or_else(|| {
                    format!(
                        "Point {v} does not exist: the piece has points 0 to {}",
                        n - 1
                    )
                })
        })
        .collect::<Result<_, _>>()?;
    if points.is_empty() {
        return Err("Name at least one point".into());
    }
    Ok(points)
}

fn move_points(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let delta = DVec2::new(
        optional(args, "dx_cm")?.unwrap_or(0.),
        optional(args, "dy_cm")?.unwrap_or(0.),
    ) / 100.;
    if delta == DVec2::ZERO {
        return Err("Give dx_cm and/or dy_cm (x to the right, y downward)".into());
    }
    if delta.length() > 2. {
        return Err("A move of more than 2 m is surely a mistake".into());
    }
    // Several pieces moved alike in one step (a front and a back, so the seams between them
    // stay equal on the way): their seams along the moved segments may then differ.
    if let Some(list) = args.get("pieces").and_then(Value::as_array) {
        let mut moves = Vec::new();
        for name in list {
            let panel = find_piece(template, name.as_str().unwrap_or(""))?;
            moves.push((panel.id.clone(), point_list(panel, args)?, delta));
        }
        if moves.is_empty() {
            return Err("'pieces' names no piece".into());
        }
        let names: Vec<String> = moves.iter().map(|m| m.0.clone()).collect();
        let points = moves[0].1.clone();
        return Ok(Plan::new(
            Command::StyleLine {
                moves,
                bends: vec![],
                scales: vec![],
            },
            format!(
                "Moved point(s) {points:?} of {} by ({:.1}, {:.1}) cm, in one step",
                names.join(" and "),
                delta.x * 100.,
                delta.y * 100.
            ),
        ));
    }
    let panel = find_piece(template, text(args, "piece")?)?;
    let points = point_list(panel, args)?;
    Ok(Plan::new(
        Command::MovePoints {
            panel: panel.id.clone(),
            points: points.clone(),
            delta,
        },
        format!(
            "Moved point(s) {points:?} of {} by ({:.1}, {:.1}) cm",
            panel.id,
            delta.x * 100.,
            delta.y * 100.
        ),
    ))
}

fn set_segment_length(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let segment = text(args, "segment")?;
    segment_index(panel, segment)?;
    let length = number(args, "length_cm")?;
    let moving = match args.get("keep").and_then(Value::as_str).unwrap_or("start") {
        "start" => SegmentEnd::End,
        "end" => SegmentEnd::Start,
        "middle" | "centre" | "center" => SegmentEnd::Center,
        other => return Err(format!("keep '{other}': start, end or middle")),
    };
    let before = authoring::edge_length(polygon_of(panel)?, segment)?;
    Ok(Plan::new(
        Command::SetLength {
            panel: panel.id.clone(),
            edge: segment.into(),
            length_m: length / 100.,
            moving,
        },
        format!(
            "{}.{segment}: {:.1} cm → {length:.1} cm",
            panel.id,
            cm(before)
        ),
    ))
}

fn add_point(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let segment = text(args, "segment")?;
    segment_index(panel, segment)?;
    let length = authoring::edge_length(polygon_of(panel)?, segment)?;
    let at = optional(args, "at_cm")?.map_or(length / 2., |c| c / 100.);
    if at <= 0. || at >= length {
        return Err(format!(
            "at_cm must lie inside the segment, which is {:.1} cm long",
            cm(length)
        ));
    }
    Ok(Plan::new(
        Command::SplitBoundary {
            panel: panel.id.clone(),
            edge: segment.into(),
            at_m: at,
        },
        format!(
            "Added a point on {}.{segment} at {:.1} cm from its start",
            panel.id,
            cm(at)
        ),
    ))
}

fn add_dart(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let width = number(args, "width_cm")? / 100.;
    let depth = number(args, "depth_cm")? / 100.;
    if !(0.002..=0.3).contains(&width) || !(0.01..=0.6).contains(&depth) {
        return Err("A dart is 0.2 to 30 cm wide and 1 to 60 cm deep".into());
    }
    if args.get("segment").is_none() {
        // A diamond dart inside the piece, as on a dress's waist.
        let centre = args
            .get("centre_cm")
            .and_then(Value::as_array)
            .and_then(|v| Some(DVec2::new(v.first()?.as_f64()?, v.get(1)?.as_f64()?)))
            .ok_or("Give a segment for an edge dart, or centre_cm [x, y] for a diamond dart")?
            / 100.;
        return Ok(Plan::new(
            Command::DiamondDart {
                panel: panel.id.clone(),
                center: centre,
                width,
                height: depth,
            },
            format!(
                "Diamond dart on {}: {:.1} cm wide, {:.1} cm tall",
                panel.id,
                width * 100.,
                depth * 100.
            ),
        ));
    }
    let segment = text(args, "segment")?;
    let i = segment_index(panel, segment)?;
    let polygon = polygon_of(panel)?;
    let (a, b) = (
        polygon.points[i],
        polygon.points[(i + 1) % polygon.points.len()],
    );
    let length = a.distance(b);
    let at = optional(args, "at_cm")?.map_or(length / 2., |c| c / 100.);
    let (left, right) = ((at - width / 2.) / length, (at + width / 2.) / length);
    if left <= 0.02 || right >= 0.98 {
        return Err(format!(
            "The dart does not fit: {}.{segment} is {:.1} cm long; keep it away from the ends",
            panel.id,
            cm(length)
        ));
    }
    let along = (b - a) / length;
    // Outward is (dy, -dx) on a counterclockwise outline; the apex goes the other way.
    let inward = DVec2::new(-along.y, along.x);
    let apex = a + along * at + inward * depth;
    Ok(Plan::new(
        Command::DartCutSew {
            panel: panel.id.clone(),
            edge: segment.into(),
            left_t: left,
            right_t: right,
            apex,
        },
        format!(
            "Dart on {}.{segment}: {:.1} cm wide at {:.1} cm, {:.1} cm deep, cut and sewn",
            panel.id,
            width * 100.,
            at * 100.,
            depth * 100.
        ),
    ))
}

fn add_pleats(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let segment = text(args, "segment")?;
    segment_index(panel, segment)?;
    let count = args.get("count").and_then(Value::as_u64).unwrap_or(1) as usize;
    let depth = number(args, "depth_cm")? / 100.;
    let kind = match args.get("kind").and_then(Value::as_str).unwrap_or("knife") {
        "knife" => PleatKind::Knife,
        "box" => PleatKind::Box,
        "inverted_box" => PleatKind::InvertedBox,
        other => return Err(format!("kind '{other}': knife, box or inverted_box")),
    };
    let tack = args.get("tack").and_then(Value::as_bool).unwrap_or(true);
    Ok(Plan::new(
        Command::AddPleats {
            panel: panel.id.clone(),
            edge: segment.into(),
            count,
            depth_m: depth,
            kind,
            tack,
        },
        format!(
            "{count} {kind:?} pleat(s), {:.1} cm deep, along {}.{segment}{}",
            depth * 100.,
            panel.id,
            if tack { ", tacked at the edge" } else { "" }
        ),
    ))
}

fn create_piece(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let points: Vec<DVec2> = if let Some(size) = args.get("rectangle_cm") {
        let w = size.get(0).and_then(Value::as_f64).unwrap_or(0.) / 100.;
        let h = size.get(1).and_then(Value::as_f64).unwrap_or(0.) / 100.;
        if !(0.01..=5.).contains(&w) || !(0.01..=5.).contains(&h) {
            return Err("rectangle_cm is [width, height], each 1 to 500 cm".into());
        }
        vec![
            DVec2::ZERO,
            DVec2::new(w, 0.),
            DVec2::new(w, h),
            DVec2::new(0., h),
        ]
    } else {
        args.get("points_cm")
            .and_then(Value::as_array)
            .ok_or("Give rectangle_cm [width, height] or points_cm [[x, y], …]")?
            .iter()
            .map(|p| {
                let xy = || Some(DVec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?) / 100.);
                xy().filter(|p| p.is_finite())
                    .ok_or_else(|| "Each point is [x, y] in cm".to_string())
            })
            .collect::<Result<_, _>>()?
    };
    let fabric = match args.get("fabric").and_then(Value::as_str) {
        Some(id) => {
            if !template.fabrics.iter().any(|f| f.id == id) {
                return Err(format!("No fabric '{id}': see scene_summary"));
            }
            id.to_owned()
        }
        None => template
            .panels
            .first()
            .map(|p| p.fabric.clone())
            .or_else(|| template.fabrics.first().map(|f| f.id.clone()))
            .ok_or("The garment has no fabric yet")?,
    };
    let meshing = template
        .panels
        .iter()
        .find_map(|p| p.polygon.as_ref().map(|q| q.meshing_settings()))
        .unwrap_or_default();
    // Beside the other pieces on the board (and so in 3D), never on top of one.
    let lo = points
        .iter()
        .copied()
        .fold(DVec2::splat(f64::INFINITY), DVec2::min);
    let spot = free_board_spot(template);
    let command = Command::Polygon {
        points: points.iter().map(|p| *p - lo + spot).collect(),
        tangents: vec![],
        meshing,
        fabric,
        replace: false,
    };
    // Apply it here to learn the new piece's id and give it its name in the same step.
    let mut edit = authoring::apply(template, command)?;
    let id = edit
        .template
        .panels
        .iter()
        .map(|p| p.id.clone())
        .find(|id| !template.panels.iter().any(|p| &p.id == id))
        .ok_or("The piece was not created")?;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(&id)
        .to_owned();
    if let Some(p) = edit.template.panels.iter_mut().find(|p| p.id == id) {
        p.name = name.clone();
    }
    let segments = edit
        .template
        .panels
        .iter()
        .find(|p| p.id == id)
        .and_then(|p| p.polygon.as_ref())
        .map(|q| q.edges.join(", "))
        .unwrap_or_default();
    Ok(Plan {
        command: Command::RunScript {
            template: Box::new(edit.template),
        },
        done: format!(
            "Created piece {id} ('{name}') with {} points; its segments are {segments}. It lies \
             beside the body: place it with place_piece, then sew it.",
            points.len()
        ),
        history_name: Some("Create piece"),
    })
}

fn piece_edit(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let id = panel.id.clone();
    let operation = text(args, "operation")?;
    Ok(match operation {
        "rename" => {
            let name = text(args, "name")?.trim().to_owned();
            Plan::new(
                Command::RenamePanel {
                    panel: id.clone(),
                    name: name.clone(),
                },
                format!("Renamed {id} to '{name}'"),
            )
        }
        "duplicate" => Plan::new(
            Command::Duplicate { panel: id.clone() },
            format!("Duplicated {id}"),
        ),
        "mirror_copy" => Plan::new(
            Command::LinkedMirror {
                panel: id.clone(),
                axis: MirrorAxis::X,
            },
            format!("Made a mirrored copy of {id}, linked to it: edits of one show on the other"),
        ),
        "delete" => Plan::new(
            Command::RemovePanels {
                panels: vec![id.clone()],
            },
            format!("Deleted {id} and its seams"),
        ),
        "set_grain" => {
            let degrees = number(args, "degrees")?;
            Plan::new(
                Command::SetPanelGrain {
                    panel: id.clone(),
                    degrees,
                },
                format!("Grain of {id} set to {degrees}°"),
            )
        }
        "set_seam_allowance" => {
            let segment = text(args, "segment")?;
            segment_index(panel, segment)?;
            let width = number(args, "width_cm")?;
            Plan::new(
                Command::SeamAllowance {
                    panel: id.clone(),
                    edge: segment.into(),
                    width_m: width / 100.,
                },
                format!("Seam allowance of {id}.{segment}: {width} cm"),
            )
        }
        other => {
            return Err(format!(
                "operation '{other}': rename, duplicate, mirror_copy, delete, set_grain or \
                 set_seam_allowance"
            ));
        }
    })
}

/// One side of a seam as an agent gives it: segments in order, each whole or a stretch of it.
fn seam_side(
    template: &GarmentTemplate,
    side: &Value,
    name: &str,
    stack: bool,
) -> Result<Vec<BoundaryRef>, String> {
    let items: Vec<&Value> = match side {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![side],
        _ => return Err(format!("'{name}' is a list of {{piece, segment}}")),
    };
    if items.is_empty() {
        return Err(format!("'{name}' names no segment"));
    }
    items
        .into_iter()
        .map(|item| {
            let panel = find_piece(template, text(item, "piece")?)?;
            let segment = text(item, "segment")?;
            segment_index(panel, segment)?;
            let length = authoring::edge_length(polygon_of(panel)?, segment)?;
            let cm_to_t = |c: f64| {
                let t = (c * 10.0) / (length * 1000.0);
                if t.abs() <= 1e-12 {
                    0.0
                } else if (t - 1.0).abs() <= 1e-12 {
                    1.0
                } else {
                    t
                }
            };
            let from = optional(item, "from_cm")?.map_or(0., cm_to_t);
            let to = optional(item, "to_cm")?.map_or(1., cm_to_t);
            if !(0. ..1.).contains(&from) || !(0. ..=1.).contains(&to) || to - from < 0.01 - 1e-12 {
                return Err(format!(
                    "from_cm/to_cm must lie within {}.{segment}, which is {:.1} cm long",
                    panel.id,
                    cm(length)
                ));
            }
            let bref = BoundaryRef {
                reversed: false,
                panel: panel.id.clone(),
                side: Side::Top,
                edge: Some(segment.into()),
                range: [from, to],
            };
            if !stack && let Some(seam) = overlapping_seams_on(template, &bref).first() {
                return Err(format!(
                    "{}.{segment} is already sewn in seam {seam}: pass stack: true to add \
                     another layer, remove_seam it first, or sew a free stretch with from_cm/to_cm",
                    panel.id
                ));
            }
            Ok(bref)
        })
        .collect()
}

/// Where a boundary's start and end are in the world, as the pieces are placed now.
fn ends_in_world(template: &GarmentTemplate, refs: &[BoundaryRef]) -> Option<[DVec3; 2]> {
    let point = |r: &BoundaryRef, t: f64| -> Option<DVec3> {
        let panel = template.panels.iter().find(|p| p.id == r.panel)?;
        let polygon = panel.polygon.as_ref()?;
        let i = polygon
            .edges
            .iter()
            .position(|e| Some(e) == r.edge.as_ref())?;
        let (a, b) = (
            polygon.points[i],
            polygon.points[(i + 1) % polygon.points.len()],
        );
        let q = a.lerp(b, t);
        let mut local = DVec3::new(q.x, -q.y, 0.);
        if let Some(wrap) = template.panel_wraps.get(&panel.id) {
            local = wrap.bend(local);
        }
        Some(panel.placement.transform(local))
    };
    let (first, last) = (refs.first()?, refs.last()?);
    Some([point(first, first.range[0])?, point(last, last.range[1])?])
}

fn sew(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let stack = args.get("stack").and_then(Value::as_bool).unwrap_or(false);
    let a = seam_side(template, args.get("a").ok_or("'a' is missing")?, "a", stack)?;
    let b = seam_side(template, args.get("b").ok_or("'b' is missing")?, "b", stack)?;
    let ease = args.get("ease").and_then(Value::as_bool).unwrap_or(false);
    // Unless told, sew so that the nearer ends meet, as the pieces are placed now: a seam
    // sewn the wrong way round twists the cloth.
    let (reverse, how) = match args.get("reverse").and_then(Value::as_bool) {
        Some(r) => (r, "as asked"),
        None => match (ends_in_world(template, &a), ends_in_world(template, &b)) {
            (Some([a0, a1]), Some([b0, b1])) => (
                a0.distance(b0) + a1.distance(b1) > a0.distance(b1) + a1.distance(b0),
                "chosen from where the pieces are",
            ),
            _ => (false, "start to start"),
        },
    };
    let length = |refs: &[BoundaryRef]| -> f64 {
        refs.iter()
            .filter_map(|r| reference_length(template, r))
            .sum()
    };
    let (la, lb) = (length(&a), length(&b));
    let names = |refs: &[BoundaryRef]| refs.iter().map(label).collect::<Vec<_>>().join(" + ");
    let mut done = format!(
        "Sewed {} ({:.1} cm) to {} ({:.1} cm), {}{}",
        names(&a),
        cm(la),
        names(&b),
        cm(lb),
        if reverse { "reversed" } else { "not reversed" },
        format_args!(" ({how})"),
    );
    if !ease && (la - lb).abs() > LENGTH_MISMATCH_M {
        done.push_str(&format!(
            ". Warning: the sides differ by {:.1} cm without ease; the seam will pull",
            cm((la - lb).abs())
        ));
    }
    let shared_notes: Vec<String> = a
        .iter()
        .chain(&b)
        .filter_map(|r| {
            let existing = overlapping_seams_on(template, r);
            if existing.is_empty() {
                None
            } else {
                let edge = r.edge.clone().unwrap_or_else(|| format!("{:?}", r.side));
                Some(format!(
                    "{}.{edge} (already sewn in {})",
                    r.panel,
                    existing.join(", ")
                ))
            }
        })
        .collect();
    if shared_notes.len() == 1 {
        done.push_str(&format!(". Stacked on shared edge {}", shared_notes[0]));
    } else if shared_notes.len() > 1 {
        done.push_str(&format!(
            ". Stacked on shared edges {}",
            shared_notes.join("; ")
        ));
    }
    let command = if a.len() == 1 && b.len() == 1 {
        Command::Sew {
            a: a.into_iter().next().unwrap_or_else(|| unreachable!()),
            b: b.into_iter().next().unwrap_or_else(|| unreachable!()),
            reverse,
            ease,
        }
    } else {
        Command::SewChain {
            seam: None,
            a,
            b,
            reverse,
            ease,
        }
    };
    Ok(Plan::new(command, done))
}

fn seam_edit(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let id = text(args, "seam")?;
    let seam = template
        .seams
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("No seam '{id}': see scene_summary"))?;
    let ease = match text(args, "operation")? {
        "remove" => {
            return Ok(Plan::new(
                Command::RemoveSeam { seam: id.into() },
                format!("Removed seam {id}"),
            ));
        }
        "allow_ease" => true,
        "forbid_ease" => false,
        other => {
            return Err(format!(
                "operation '{other}': remove, allow_ease or forbid_ease"
            ));
        }
    };
    // Sewing the same sides again under the same id keeps the seam's stiffness and notches.
    Ok(Plan::new(
        Command::SewChain {
            seam: Some(id.into()),
            a: seam.side(false).cloned().collect(),
            b: seam.side(true).cloned().collect(),
            reverse: seam.reverse_b,
            ease,
        },
        if ease {
            format!("Seam {id} may now join unequal lengths: the longer side is eased in")
        } else {
            format!("Seam {id} now needs equal lengths")
        },
    ))
}

fn set_fabric_parameters(template: &GarmentTemplate, args: &Value) -> Result<Plan, String> {
    let fabric = match (
        args.get("fabric").and_then(Value::as_str),
        args.get("piece").and_then(Value::as_str),
    ) {
        (Some(id), _) => template
            .fabrics
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| format!("No fabric '{id}': see scene_summary"))?,
        (None, Some(piece)) => {
            let panel = find_piece(template, piece)?;
            template
                .fabrics
                .iter()
                .find(|f| f.id == panel.fabric)
                .ok_or("The piece's fabric is missing")?
        }
        (None, None) => return Err("Name the fabric (or a piece cut from it)".into()),
    };
    let mut p = fabric.properties.clone();
    let mut changed = vec![];
    if let Some(gsm) = optional(args, "weight_gsm")? {
        p.density = gsm / 1000.;
        changed.push(format!("weight {gsm} g/m²"));
    }
    if let Some(mm) = optional(args, "thickness_mm")? {
        p.thickness = mm / 1000.;
        changed.push(format!("thickness {mm} mm"));
    }
    // Stretch is set after weight and thickness, which the conversion depends on.
    for (key, warp) in [
        ("stretch_warp_percent", true),
        ("stretch_weft_percent", false),
    ] {
        if let Some(percent) = optional(args, key)? {
            let k = crate::fabrics::stiffness_for_extension(percent, &p)?;
            if warp {
                p.warp = k;
            } else {
                p.weft = k;
            }
            changed.push(format!("{key} {percent}%"));
        }
    }
    if let Some(v) = optional(args, "shear_n_per_m")? {
        p.shear = v;
        changed.push(format!("shear {v} N/m"));
    }
    if let Some(v) = optional(args, "bending_warp_n_m")? {
        p.bend_warp = v;
        changed.push(format!("bending (warp) {v} N·m"));
    }
    if let Some(v) = optional(args, "bending_weft_n_m")? {
        p.bend_weft = v;
        changed.push(format!("bending (weft) {v} N·m"));
    }
    if let Some(v) = optional(args, "friction")? {
        p.friction = Some(v);
        changed.push(format!("friction {v}"));
    }
    if changed.is_empty() {
        return Err("Give at least one parameter to change".into());
    }
    p.bind(0.).validate()?;
    let mut t = template.clone();
    let id = fabric.id.clone();
    if let Some(f) = t.fabrics.iter_mut().find(|f| f.id == id) {
        f.properties = p;
    }
    let users = template.panels.iter().filter(|q| q.fabric == id).count();
    Ok(Plan {
        command: Command::RunScript {
            template: Box::new(t),
        },
        done: format!(
            "Fabric {id} ({users} piece(s)): {}. These are model parameters, not a lab \
             measurement of a real fabric.",
            changed.join(", ")
        ),
        history_name: Some("Fabric parameters"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::garment::presets::{TshirtMeasurements, tshirt};

    fn shirt() -> GarmentTemplate {
        tshirt(&TshirtMeasurements::default(), 1).unwrap()
    }
    fn applied(t: &GarmentTemplate, tool: &str, args: Value) -> GarmentTemplate {
        let plan = plan(t, tool, &args).unwrap_or_else(|e| panic!("{tool}: {e}"));
        authoring::apply(t, plan.command)
            .unwrap_or_else(|e| panic!("{tool} apply: {e}"))
            .template
    }
    fn length(t: &GarmentTemplate, piece: &str, edge: &str) -> f64 {
        let p = t.panels.iter().find(|p| p.id == piece).unwrap();
        authoring::edge_length(p.polygon.as_ref().unwrap(), edge).unwrap()
    }

    #[test]
    fn pieces_report_their_size_and_segment_lengths() {
        let t = shirt();
        let pieces = describe_pieces(&t);
        assert_eq!(pieces.len(), 2);
        let front = &pieces[0];
        let size = front["size_cm"].as_array().unwrap();
        assert!(size[0].as_f64().unwrap() > 40. && size[1].as_f64().unwrap() > 60.);
        let hem = front["segments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "hem")
            .unwrap();
        assert_eq!(hem["faces"], "bottom");
        assert!((hem["cm"].as_f64().unwrap() - cm(length(&t, "front", "hem"))).abs() < 1e-9);
        let neck = front["segments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "neck-bottom")
            .unwrap();
        assert_eq!(neck["faces"], "top");
        assert_eq!(neck["seam"], Value::Null);
    }

    #[test]
    fn seams_report_both_lengths_and_gaps_only_after_simulating() {
        let t = shirt();
        let garment = t.compile().unwrap();
        let x = garment.initial_state.x.clone();
        let seams = describe_seams(&t, None);
        assert!(!seams.is_empty());
        for s in &seams {
            assert!(s["a_cm"].as_f64().unwrap() > 0.);
            assert_eq!(s["a_cm"], s["b_cm"], "front and back share their outline");
            assert!(s.get("gap_mm").is_none());
        }
        let laid_out = Live {
            garment: &garment,
            x: &x,
            simulated: true,
        };
        let seams = describe_seams(&t, Some(&laid_out));
        // Laid out flat, front and back hang apart: every seam is open.
        assert!(seams.iter().all(|s| s["closed"] == json!(false)));
        assert!(
            warnings(&t, Some(&laid_out))
                .iter()
                .any(|w| w.contains("open after simulating"))
        );
    }

    #[test]
    fn segment_length_and_describe_seams_report_hole_edges() {
        use crate::garment::{domain::Hole, seam::SeamSpec};

        let mut t = shirt();
        t.seams.clear();
        t.panels.truncate(1);
        let front = &mut t.panels[0];
        front.pattern.width = 0.40;
        front.pattern.height = 0.40;
        front.polygon = Some(crate::garment::polygon::PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.40),
                DVec2::new(0.0, 0.40),
            ],
            edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
            subdivisions: 1,
            meshing: Some(crate::garment::meshing::MeshingSettings::default()),
            curves: Default::default(),
            holes: vec![Hole {
                points: vec![
                    DVec2::new(0.10, 0.15),
                    DVec2::new(0.10, 0.25),
                    DVec2::new(0.25, 0.25),
                    DVec2::new(0.25, 0.15),
                ],
                edges: vec![
                    "hole_left".into(),
                    "hole_bottom".into(),
                    "hole_right".into(),
                    "hole_top".into(),
                ],
            }],
            lines: vec![],
            target_lengths: Default::default(),
            seam_allowances: Default::default(),
            notches: Default::default(),
            corner_treatments: Default::default(),
        });
        let patch_poly = crate::garment::polygon::PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.15, 0.0),
                DVec2::new(0.15, 0.10),
                DVec2::new(0.0, 0.10),
            ],
            edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
            subdivisions: 1,
            meshing: Some(crate::garment::meshing::MeshingSettings::default()),
            curves: Default::default(),
            holes: vec![],
            lines: vec![],
            target_lengths: Default::default(),
            seam_allowances: Default::default(),
            notches: Default::default(),
            corner_treatments: Default::default(),
        };
        let mut patch = t.panels[0].clone();
        patch.id = "patch".into();
        patch.name = "Patch".into();
        patch.pattern.width = 0.15;
        patch.pattern.height = 0.10;
        patch.polygon = Some(patch_poly);
        t.panels.push(patch);
        t.seams.push(SeamSpec {
            id: "hole_seam".into(),
            a: BoundaryRef {
                panel: "front".into(),
                side: Side::Bottom,
                edge: Some("hole_bottom".into()),
                range: [0.0, 1.0],
                reversed: false,
            },
            a_tail: vec![],
            b: BoundaryRef {
                panel: "patch".into(),
                side: Side::Top,
                edge: Some("top".into()),
                range: [0.0, 1.0],
                reversed: false,
            },
            b_tail: vec![],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
        });
        t.compile()
            .expect("panel with hole and hole-edge seam must compile");

        let len_bottom = segment_length(&t.panels[0], Some("hole_bottom"), Side::Bottom);
        let len_left = segment_length(&t.panels[0], Some("hole_left"), Side::Left);
        assert!(
            len_bottom.is_some_and(|v| (v - 0.15).abs() < 1e-9),
            "expected hole_bottom length 0.15 m, got {len_bottom:?}"
        );
        assert!(
            len_left.is_some_and(|v| (v - 0.10).abs() < 1e-9),
            "expected hole_left length 0.10 m, got {len_left:?}"
        );

        let seams = describe_seams(&t, None);
        assert_eq!(seams.len(), 1);
        assert_eq!(
            seams[0]["a_cm"],
            json!(15.0),
            "describe_seams reported wrong hole-side length: {}",
            seams[0]
        );
        assert_eq!(seams[0]["b_cm"], json!(15.0));
        assert_eq!(seams[0]["difference_cm"], json!(0.0));
        assert!(
            warnings(&t, None).iter().all(|w| !w.contains("hole_seam")),
            "matched hole seam must not emit a length mismatch warning: {:?}",
            warnings(&t, None)
        );
    }

    #[test]
    fn fabrics_report_physical_parameters_in_sheet_units() {
        let mut t = shirt();
        let preset = &crate::fabrics::PRESETS[0];
        t.fabrics[0].properties = preset.properties();
        let f = &describe_fabrics(&t)[0];
        assert!((f["weight_gsm"].as_f64().unwrap() - preset.gsm).abs() < 0.11);
        assert!((f["thickness_mm"].as_f64().unwrap() - preset.thickness_mm).abs() < 0.051);
        let stretch = f["stretch_percent_at_5N_per_5cm"].as_array().unwrap();
        assert!((stretch[0].as_f64().unwrap() - preset.extension[0]).abs() < 0.051);
        assert_eq!(f["pieces"], json!(["front", "back"]));
    }

    #[test]
    fn piece_detail_lists_points_segments_and_seams() {
        let t = shirt();
        let d = piece_detail(&t, "nothing").unwrap_err();
        assert!(d.contains("front, back"), "{d}");
        let name = t.panels[0].name.clone();
        let d = piece_detail(&t, &name).unwrap();
        assert_eq!(d["id"], "front");
        let points = d["points"].as_array().unwrap();
        let segments = d["segments"].as_array().unwrap();
        assert_eq!(points.len(), segments.len());
        let shoulder = segments
            .iter()
            .find(|s| s["id"] == "shoulder-right")
            .unwrap();
        assert!(!shoulder["seams"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_segment_takes_the_length_asked_for() {
        let t = shirt();
        let after = applied(
            &t,
            "set_segment_length",
            json!({"piece": "front", "segment": "neck-bottom", "length_cm": 12.0, "keep": "middle"}),
        );
        assert!((length(&after, "front", "neck-bottom") - 0.12).abs() < 1e-6);
    }

    #[test]
    fn points_move_by_the_offset_asked_for() {
        let t = shirt();
        let points = |t: &GarmentTemplate| t.panels[0].polygon.as_ref().unwrap().points.clone();
        let before = points(&t);
        let after = applied(
            &t,
            "move_points",
            json!({"piece": "front", "points": [1], "dx_cm": 0.5, "dy_cm": 1.0}),
        );
        // The outline may be re-anchored at the origin: compare with a point that stayed.
        let moved = points(&after);
        let shift = (moved[1] - moved[0]) - (before[1] - before[0]);
        assert!((shift - DVec2::new(0.005, 0.01)).length() < 1e-9, "{shift}");
        assert!(
            plan(
                &t,
                "move_points",
                &json!({"piece": "front", "points": [99], "dx_cm": 1})
            )
            .is_err()
        );
    }

    #[test]
    fn a_point_splits_free_and_sewn_segments_alike() {
        let t = shirt();
        let n = t.panels[0].polygon.as_ref().unwrap().points.len();
        let after = applied(
            &t,
            "add_point",
            json!({"piece": "front", "segment": "hem", "at_cm": 10}),
        );
        assert_eq!(
            after.panels[0].polygon.as_ref().unwrap().points.len(),
            n + 1
        );
        // A sewn segment splits too: its seam runs over both halves, as long as before.
        let sewn = plan(
            &t,
            "add_point",
            &json!({"piece": "front", "segment": "side-right"}),
        )
        .unwrap();
        let split = authoring::apply(&t, sewn.command).unwrap().template;
        let lengths = |t: &GarmentTemplate| {
            crate::garment::seam::audit::report(t)
                .unwrap()
                .seams
                .iter()
                .map(|s| s.lengths_m.unwrap())
                .collect::<Vec<_>>()
        };
        for (a, b) in lengths(&t).iter().zip(lengths(&split)) {
            assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
        }
        assert_eq!(t.seams.len(), split.seams.len());
    }

    #[test]
    fn darts_and_pleats_change_the_outline() {
        let t = shirt();
        let n = t.panels[0].polygon.as_ref().unwrap().points.len();
        let dart = applied(
            &t,
            "add_dart",
            json!({"piece": "front", "segment": "hem", "width_cm": 3, "depth_cm": 10}),
        );
        let polygon = dart.panels[0].polygon.as_ref().unwrap();
        assert!(polygon.points.len() > n);
        // The apex points into the piece: above the hem.
        let hem_y = t.panels[0].polygon.as_ref().unwrap().points[8].y;
        assert!(polygon.points.iter().any(|p| p.y < hem_y - 0.09));
        assert!(dart.seams.len() > t.seams.len());
        let diamond = applied(
            &t,
            "add_dart",
            json!({"piece": "back", "centre_cm": [30, 40], "width_cm": 3, "depth_cm": 14}),
        );
        assert!(
            !diamond.panels[1].polygon.as_ref().unwrap().lines.is_empty()
                || diamond.panels[1].polygon.as_ref().unwrap().holes.len() + diamond.seams.len()
                    > t.seams.len()
        );
        let pleats = applied(
            &t,
            "add_pleats",
            json!({"piece": "front", "segment": "hem", "count": 3, "depth_cm": 2, "kind": "box"}),
        );
        assert!(!pleats.panels[0].polygon.as_ref().unwrap().lines.is_empty());
    }

    #[test]
    fn a_new_piece_is_named_and_can_be_sewn_with_m_to_n_segments() {
        let t = shirt();
        let with = applied(
            &t,
            "create_piece",
            json!({"name": "Pocket", "rectangle_cm": [14, 16]}),
        );
        let pocket = with.panels.iter().find(|p| p.name == "Pocket").unwrap();
        let size = piece_size(pocket);
        assert!((size - DVec2::new(0.14, 0.16)).length() < 1e-9);
        assert_eq!(describe_pieces(&with)[2]["segments"][0]["faces"], "top");
        // 1:1, then 2:1 on free segments.
        let one = applied(
            &with,
            "sew",
            json!({"a": {"piece": "Pocket", "segment": "edge_1"}, "b": [{"piece": "front", "segment": "hem", "from_cm": 5, "to_cm": 19}]}),
        );
        assert_eq!(one.seams.len(), t.seams.len() + 1);
        let chain = plan(
            &one,
            "sew",
            &json!({"a": [{"piece": "Pocket", "segment": "edge_2"}, {"piece": "Pocket", "segment": "edge_3"}],
                    "b": {"piece": "back", "segment": "hem"}, "ease": true}),
        )
        .unwrap();
        assert!(matches!(chain.command, Command::SewChain { .. }));
        let two = authoring::apply(&one, chain.command).unwrap().template;
        assert_eq!(two.seams.last().unwrap().a_tail.len(), 1);
        let again = plan(
            &two,
            "sew",
            &json!({"a": {"piece": "Pocket", "segment": "edge_1"}, "b": {"piece": "back", "segment": "neck-bottom"}}),
        );
        assert!(again.err().unwrap().contains("already sewn"));
        let seam = two.seams.last().unwrap().id.clone();
        let removed = applied(
            &two,
            "seam_edit",
            json!({"seam": seam, "operation": "remove"}),
        );
        assert_eq!(removed.seams.len(), two.seams.len() - 1);
    }

    #[test]
    fn sewing_follows_where_the_pieces_are_unless_told() {
        let t = shirt();
        let mut free = t.clone();
        free.seams.retain(|s| s.id != "side-right");
        let plan_auto = plan(
            &free,
            "sew",
            &json!({"a": {"piece": "front", "segment": "side-right"}, "b": {"piece": "back", "segment": "side-right"}}),
        )
        .unwrap();
        // Front and back are cut from one outline and hang face to face: start meets start.
        assert!(matches!(
            plan_auto.command,
            Command::Sew { reverse: false, .. }
        ));
        let forced = plan(
            &free,
            "sew",
            &json!({"a": {"piece": "front", "segment": "side-right"}, "b": {"piece": "back", "segment": "side-right"}, "reverse": true}),
        )
        .unwrap();
        assert!(matches!(forced.command, Command::Sew { reverse: true, .. }));
    }

    #[test]
    fn fabric_parameters_change_in_place_for_every_piece_of_that_fabric() {
        let t = shirt();
        let after = applied(
            &t,
            "set_fabric_parameters",
            json!({"piece": "front", "weight_gsm": 220, "thickness_mm": 0.6, "stretch_weft_percent": 12}),
        );
        assert_eq!(after.fabrics.len(), t.fabrics.len());
        let p = &after.fabrics[0].properties;
        assert!((p.density - 0.22).abs() < 1e-12);
        assert!((crate::fabrics::extension_percent(p.weft, p) - 12.).abs() < 0.05);
        assert!(after.panels.iter().all(|q| q.fabric == after.fabrics[0].id));
        assert!(plan(&t, "set_fabric_parameters", &json!({"piece": "front"})).is_err());
    }

    #[test]
    fn piece_operations_rename_duplicate_mirror_and_delete() {
        let t = shirt();
        let renamed = applied(
            &t,
            "piece_edit",
            json!({"piece": "front", "operation": "rename", "name": "Delantero"}),
        );
        assert_eq!(renamed.panels[0].name, "Delantero");
        let dup = applied(
            &t,
            "piece_edit",
            json!({"piece": "back", "operation": "duplicate"}),
        );
        assert_eq!(dup.panels.len(), 3);
        let gone = applied(
            &t,
            "piece_edit",
            json!({"piece": "back", "operation": "delete"}),
        );
        assert_eq!(gone.panels.len(), 1);
        assert!(gone.seams.is_empty());
        let grain = applied(
            &t,
            "piece_edit",
            json!({"piece": "back", "operation": "set_grain", "degrees": 45}),
        );
        assert_eq!(grain.panels[1].grain_degrees, 45.);
    }

    #[test]
    fn mismatched_seams_are_warned_about_and_ease_can_be_allowed() {
        let t = shirt();
        assert!(warnings(&t, None).is_empty(), "{:?}", warnings(&t, None));
        // The authoring layer refuses a sewn segment that no longer matches without ease…
        let longer = plan(
            &t,
            "set_segment_length",
            &json!({"piece": "front", "segment": "side-right", "length_cm": 60, "keep": "start"}),
        )
        .unwrap();
        assert!(authoring::apply(&t, longer.command).is_err());
        // …so allow ease on the seam first, then lengthen it: the warning names it.
        let eased = applied(
            &t,
            "seam_edit",
            json!({"seam": "side-right", "operation": "allow_ease"}),
        );
        assert!(
            eased
                .seams
                .iter()
                .any(|s| s.id == "side-right" && s.allow_ease)
        );
        let longer = applied(
            &eased,
            "set_segment_length",
            json!({"piece": "front", "segment": "side-right", "length_cm": 40, "keep": "start"}),
        );
        assert!(warnings(&longer, None).is_empty());
        let mut strict = longer.clone();
        for s in &mut strict.seams {
            s.allow_ease = false;
        }
        assert!(
            warnings(&strict, None)
                .iter()
                .any(|w| w.contains("without ease"))
        );
    }

    #[test]
    fn grading_is_summarised() {
        let mut t = shirt();
        assert_eq!(describe_grading(&t)["graded"], false);
        t.grading =
            Some(crate::garment::grading::Grading::new("Sizes", &["S", "M", "L"], 1).unwrap());
        let g = describe_grading(&t);
        assert_eq!(g["groups"][0]["sizes"], json!(["S", "M", "L"]));
        assert_eq!(g["groups"][0]["base"], "M");
    }

    // ----- Step 4 multi-layer seams hostile tests (Constructions 1-9) -----------------------

    fn rect_poly(w: f64, h: f64) -> Vec<DVec2> {
        vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(w, 0.0),
            DVec2::new(w, h),
            DVec2::new(0.0, h),
        ]
    }

    fn make_v2_template(specs: &[(&str, f64, f64, DVec3)]) -> GarmentTemplate {
        use crate::garment::{meshing::MeshingSettings, template::Placement};
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.name = "hostile-a4".into();
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        for (i, &(name, w, h, pos)) in specs.iter().enumerate() {
            let edit = authoring::apply(
                &t,
                Command::Polygon {
                    points: rect_poly(w, h),
                    tangents: vec![],
                    meshing: MeshingSettings::default(),
                    fabric: fabric.clone(),
                    replace: false,
                },
            )
            .unwrap();
            t = edit.template;
            let panel = t.panels.last_mut().unwrap();
            panel.id = name.into();
            panel.name = name.into();
            panel.layout_2d = Some(DVec2::new(i as f64 * 0.6, 0.0));
            panel.placement = Placement {
                translation: pos,
                rotation_degrees: DVec3::ZERO,
            };
        }
        t
    }

    fn apply_agent_step(
        template: &mut GarmentTemplate,
        history: &mut authoring::History,
        tool: &str,
        args: Value,
    ) -> Result<Plan, String> {
        let before = template.clone();
        let p = plan(template, tool, &args)?;
        let label = p.history_name.unwrap_or_else(|| p.command.name());
        let edit = authoring::apply(template, p.command.clone())?;
        history.record_named(before, label);
        *template = edit.template;
        Ok(p)
    }

    fn bref(panel: &str, edge: &str, range: [f64; 2]) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side: Side::Top,
            edge: Some(edge.into()),
            range,
            reversed: false,
        }
    }

    #[test]
    fn hostile_a4_01_sew_without_stack_reports_actual_overlapping_seam_across_sides_and_tails() {
        use crate::garment::seam::SeamSpec;
        let mut t = make_v2_template(&[
            ("host", 0.40, 0.30, DVec3::new(0.0, 1.0, 0.0)),
            ("part_lo", 0.12, 0.20, DVec3::new(0.0, 1.0, 0.01)),
            ("part_hi_a", 0.08, 0.20, DVec3::new(0.16, 1.0, 0.01)),
            ("part_hi_b", 0.16, 0.20, DVec3::new(0.24, 1.0, 0.01)),
            ("probe", 0.40, 0.20, DVec3::new(0.0, 1.0, 0.02)),
        ]);
        t.seams.push(SeamSpec {
            id: "seam_1".into(),
            a: bref("host", "edge_1", [0.0, 0.30]),
            a_tail: vec![],
            b: bref("part_lo", "edge_1", [0.0, 1.0]),
            b_tail: vec![],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
        });
        t.seams.push(SeamSpec {
            id: "seam_2".into(),
            a: bref("probe", "edge_3", [0.0, 0.60]),
            a_tail: vec![],
            b: bref("part_hi_a", "edge_1", [0.0, 1.0]),
            b_tail: vec![bref("host", "edge_1", [0.60, 1.00])],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
        });
        t.compile().unwrap();

        let cases = [
            (
                "1a",
                json!({"a": {"piece": "host", "segment": "edge_1"}, "b": {"piece": "probe", "segment": "edge_1"}}),
                "seam_1",
                None,
            ),
            (
                "1b",
                json!({
                    "a": {"piece": "host", "segment": "edge_1", "from_cm": 28.0, "to_cm": 38.0},
                    "b": {"piece": "probe", "segment": "edge_1", "from_cm": 0.0, "to_cm": 10.0},
                    "stack": false
                }),
                "seam_2",
                Some("seam_1"),
            ),
            (
                "1c",
                json!({
                    "a": {"piece": "probe", "segment": "edge_1", "from_cm": 0.0, "to_cm": 10.0},
                    "b": {"piece": "host", "segment": "edge_1", "from_cm": 10.0, "to_cm": 20.0}
                }),
                "seam_1",
                Some("seam_2"),
            ),
            (
                "1d",
                json!({
                    "a": [
                        {"piece": "probe", "segment": "edge_2"},
                        {"piece": "host", "segment": "edge_1", "from_cm": 26.0, "to_cm": 36.0}
                    ],
                    "b": {"piece": "probe", "segment": "edge_1"},
                    "ease": true
                }),
                "seam_2",
                Some("seam_1"),
            ),
        ];

        for (tag, args, must_name, must_not_name) in cases {
            let msg = plan(&t, "sew", &args)
                .err()
                .unwrap_or_else(|| panic!("{tag}: expected error"));
            assert!(msg.contains("already sewn"), "{tag}: {msg}");
            assert!(msg.contains("host.edge_1"), "{tag}: {msg}");
            assert!(msg.contains("stack: true"), "{tag}: {msg}");
            assert!(msg.contains("remove_seam"), "{tag}: {msg}");
            assert!(msg.contains("from_cm/to_cm"), "{tag}: {msg}");
            assert!(
                msg.contains(must_name),
                "{tag}: expected {must_name} in {msg}"
            );
            if let Some(forbidden) = must_not_name {
                assert!(
                    !msg.contains(forbidden),
                    "{tag}: must not name {forbidden} in {msg}"
                );
            }
        }
    }

    #[test]
    fn hostile_a4_02_disjoint_and_abutting_from_cm_to_cm_allowed_with_default_stack_false() {
        let mut t = make_v2_template(&[
            ("host", 0.40, 0.30, DVec3::new(0.0, 1.0, 0.0)),
            ("p_left", 0.15, 0.20, DVec3::new(0.0, 1.0, 0.01)),
            ("p_mid", 0.10, 0.20, DVec3::new(0.15, 1.0, 0.01)),
            ("p_right", 0.15, 0.20, DVec3::new(0.25, 1.0, 0.01)),
        ]);
        let mut history = authoring::History::default();

        let p1 = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({"a": {"piece": "host", "segment": "edge_1", "from_cm": 0.0, "to_cm": 15.0}, "b": {"piece": "p_left", "segment": "edge_1"}}),
        )
        .unwrap();
        let snap1 = serde_json::to_value(&t).unwrap();

        let p2 = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({"a": {"piece": "host", "segment": "edge_1", "from_cm": 25.0, "to_cm": 40.0}, "b": {"piece": "p_right", "segment": "edge_1"}}),
        )
        .unwrap();
        let snap2 = serde_json::to_value(&t).unwrap();

        let err = plan(
            &t,
            "sew",
            &json!({"a": {"piece": "host", "segment": "edge_1", "from_cm": 14.98, "to_cm": 24.98}, "b": {"piece": "p_mid", "segment": "edge_1"}, "stack": false}),
        )
        .err()
        .expect("0.2 mm overlap without stack must fail");
        assert!(err.contains("already sewn"), "{err}");

        let p3 = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({"a": {"piece": "host", "segment": "edge_1", "from_cm": 15.0, "to_cm": 25.0}, "b": {"piece": "p_mid", "segment": "edge_1"}, "stack": false}),
        )
        .unwrap();
        let snap3 = serde_json::to_value(&t).unwrap();

        assert_eq!(t.seams.len(), 3);
        assert!((t.seams[0].a.range[0] - 0.0).abs() < 1e-12);
        assert!((t.seams[0].a.range[1] - 0.375).abs() < 1e-12);
        assert!((t.seams[1].a.range[0] - 0.625).abs() < 1e-12);
        assert!((t.seams[1].a.range[1] - 1.0).abs() < 1e-12);
        assert!((t.seams[2].a.range[0] - 0.375).abs() < 1e-12);
        assert!((t.seams[2].a.range[1] - 0.625).abs() < 1e-12);
        for done in [&p1.done, &p2.done, &p3.done] {
            assert!(!done.contains("Stacked"), "unexpected stack note: {done}");
        }
        let compiled = t.compile().unwrap();
        assert!(compiled.extra_seam_exclusions.is_empty());
        assert!(compiled.seams.iter().all(|s| s.weld_pairs.is_none()));

        // Undo Step 4 -> snap2, Undo Step 2 -> snap1, Redo -> snap2, Redo -> snap3.
        t = history.restore(&t, false).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap2);
        t = history.restore(&t, false).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap1);
        t = history.restore(&t, true).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap2);
        t = history.restore(&t, true).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap3);
    }

    #[test]
    fn hostile_a4_03_stack_true_layer_creation_and_plan_done_attribution_with_undo_redo() {
        let mut t = make_v2_template(&[
            ("waistband", 0.30, 0.06, DVec3::new(0.0, 1.0, 0.0)),
            ("skirt", 0.30, 0.24, DVec3::new(0.0, 1.0, 0.005)),
            ("pleat_l", 0.15, 0.24, DVec3::new(0.0, 1.0, -0.005)),
            ("pleat_r", 0.15, 0.24, DVec3::new(0.15, 1.0, -0.005)),
            ("lining_l", 0.15, 0.24, DVec3::new(0.0, 1.0, 0.010)),
            ("lining_r", 0.15, 0.24, DVec3::new(0.15, 1.0, 0.010)),
        ]);
        let mut history = authoring::History::default();

        // Step 1: free-edge control with stack: true.
        let p1 = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({"a": {"piece": "waistband", "segment": "edge_3"}, "b": {"piece": "skirt", "segment": "edge_1"}, "stack": true}),
        )
        .unwrap();
        let s1 = t.seams[0].id.clone();
        assert!(!p1.done.contains("Stacked"), "{}", p1.done);
        assert!(!p1.done.contains("already sewn"), "{}", p1.done);

        // Step 2: 3rd layer on left half [0..15 cm].
        let p2 = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({"a": {"piece": "waistband", "segment": "edge_3", "from_cm": 0.0, "to_cm": 15.0}, "b": {"piece": "pleat_l", "segment": "edge_1"}, "reverse": false, "stack": true}),
        )
        .unwrap();
        let s2 = t.seams[1].id.clone();
        assert!(p2.done.contains("Stacked"), "{}", p2.done);
        assert!(p2.done.contains("waistband.edge_3"), "{}", p2.done);
        assert!(p2.done.contains(&s1), "{}", p2.done);

        // Step 3: 3rd layer on right half [15..30 cm] (overlaps s1, touches s2 without overlapping).
        let p3 = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({"a": {"piece": "waistband", "segment": "edge_3", "from_cm": 15.0, "to_cm": 30.0}, "b": {"piece": "pleat_r", "segment": "edge_1"}, "reverse": false, "stack": true}),
        )
        .unwrap();
        let s3 = t.seams[2].id.clone();
        assert!(p3.done.contains("waistband.edge_3"), "{}", p3.done);
        assert!(p3.done.contains(&s1), "{}", p3.done);
        assert!(
            !p3.done.contains(&s2),
            "disjoint touching sibling {s2} must not be named: {}",
            p3.done
        );

        // Step 4: 4th layer 1:2 M:N chain across [0..30 cm] overlapping s1, s2, s3.
        let p4 = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({
                "a": {"piece": "waistband", "segment": "edge_3"},
                "b": [
                    {"piece": "lining_l", "segment": "edge_1"},
                    {"piece": "lining_r", "segment": "edge_1"}
                ],
                "reverse": false,
                "stack": true
            }),
        )
        .unwrap();
        let s4 = t.seams[3].id.clone();
        assert!(matches!(p4.command, Command::SewChain { seam: None, .. }));
        assert!(p4.done.contains("waistband.edge_3"), "{}", p4.done);
        for sid in [&s1, &s2, &s3] {
            assert_eq!(
                p4.done.matches(sid.as_str()).count(),
                1,
                "expected {sid} once in {}",
                p4.done
            );
        }

        // Step 5: dual-shared sides (pleat_l.edge_1 in s2 AND lining_l.edge_1 in s4).
        let p5 = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({"a": {"piece": "pleat_l", "segment": "edge_1"}, "b": {"piece": "lining_l", "segment": "edge_1"}, "reverse": false, "stack": true}),
        )
        .unwrap();
        assert!(p5.done.contains("pleat_l.edge_1"), "{}", p5.done);
        assert!(p5.done.contains(&s2), "{}", p5.done);
        assert!(p5.done.contains("lining_l.edge_1"), "{}", p5.done);
        assert!(p5.done.contains(&s4), "{}", p5.done);
        assert_eq!(t.compile().unwrap().warnings.len(), 1);

        let snap5 = serde_json::to_value(&t).unwrap();

        // Step 6: Undo all 5 steps, then Redo all 5 steps.
        for _ in 0..5 {
            t = history.restore(&t, false).unwrap().template;
        }
        assert!(t.seams.is_empty());
        assert!(!history.can_undo());
        for _ in 0..5 {
            t = history.restore(&t, true).unwrap().template;
        }
        assert_eq!(serde_json::to_value(&t).unwrap(), snap5);
    }

    #[test]
    fn hostile_a4_04_stack_true_ownership_rule_violations_leave_template_and_history_unchanged() {
        let assert_rejected = |t: &mut GarmentTemplate,
                               history: &mut authoring::History,
                               args: Value,
                               expected_substr: Option<&str>,
                               tag: &str| {
            let t_before = serde_json::to_value(&*t).unwrap();
            let h_before: Vec<String> = history.done().map(str::to_owned).collect();
            let err = apply_agent_step(t, history, "sew", args)
                .err()
                .unwrap_or_else(|| panic!("{tag}: expected ownership error"));
            assert!(!err.is_empty(), "{tag}: empty error");
            if let Some(sub) = expected_substr {
                assert!(
                    err.contains(sub),
                    "{tag}: expected substring {sub:?} in {err:?}"
                );
            }
            assert_eq!(serde_json::to_value(&*t).unwrap(), t_before, "{tag}");
            let h_after: Vec<String> = history.done().map(str::to_owned).collect();
            assert_eq!(h_after, h_before, "{tag}");
            assert!(t.compile().is_ok(), "{tag}");
        };

        // 4a: Rule 1 intra-seam self-overlap.
        {
            let mut t = make_v2_template(&[
                ("p0", 0.30, 0.20, DVec3::new(0.0, 1.0, 0.0)),
                ("p1", 0.30, 0.20, DVec3::new(0.0, 1.0, 0.01)),
            ]);
            let mut h = authoring::History::default();
            assert_rejected(
                &mut t,
                &mut h,
                json!({
                    "a": {"piece": "p0", "segment": "edge_1", "from_cm": 0.0, "to_cm": 20.0},
                    "b": {"piece": "p0", "segment": "edge_1", "from_cm": 10.0, "to_cm": 30.0},
                    "stack": true, "ease": true
                }),
                None,
                "4a-i",
            );
            assert_rejected(
                &mut t,
                &mut h,
                json!({
                    "a": [
                        {"piece": "p0", "segment": "edge_1", "from_cm": 0.0, "to_cm": 20.0},
                        {"piece": "p0", "segment": "edge_1", "from_cm": 10.0, "to_cm": 30.0}
                    ],
                    "b": {"piece": "p1", "segment": "edge_1"},
                    "stack": true, "ease": true
                }),
                None,
                "4a-ii",
            );
        }

        // 4b: Rule 2 overlapping pair joining the same two corresponding boundaries.
        {
            let mut t = make_v2_template(&[
                ("p0", 0.30, 0.30, DVec3::new(0.0, 1.0, 0.0)),
                ("p1", 0.30, 0.30, DVec3::new(0.30, 1.0, 0.01)),
            ]);
            let mut h = authoring::History::default();
            apply_agent_step(
                &mut t,
                &mut h,
                "sew",
                json!({
                    "a": {"piece": "p0", "segment": "edge_2", "from_cm": 0.0, "to_cm": 20.0},
                    "b": {"piece": "p1", "segment": "edge_4", "from_cm": 0.0, "to_cm": 20.0},
                    "stack": true
                }),
            )
            .unwrap();
            assert_rejected(
                &mut t,
                &mut h,
                json!({
                    "a": {"piece": "p0", "segment": "edge_2", "from_cm": 0.0, "to_cm": 20.0},
                    "b": {"piece": "p1", "segment": "edge_4", "from_cm": 0.0, "to_cm": 20.0},
                    "stack": true
                }),
                None,
                "4b-i",
            );
            assert_rejected(
                &mut t,
                &mut h,
                json!({
                    "a": {"piece": "p1", "segment": "edge_4", "from_cm": 0.0, "to_cm": 20.0},
                    "b": {"piece": "p0", "segment": "edge_2", "from_cm": 0.0, "to_cm": 20.0},
                    "stack": true
                }),
                None,
                "4b-ii",
            );
            assert_rejected(
                &mut t,
                &mut h,
                json!({
                    "a": {"piece": "p0", "segment": "edge_2", "from_cm": 18.0, "to_cm": 30.0},
                    "b": {"piece": "p1", "segment": "edge_4", "from_cm": 20.0, "to_cm": 30.0},
                    "stack": true, "ease": true
                }),
                None,
                "4b-iii",
            );
        }

        // 4c: Rule 3a — 8-layer star passes, 9th layer rejected.
        {
            let mut specs = vec![("h".to_string(), 0.30, 0.12, DVec3::new(0.0, 1.0, 0.0))];
            for k in 1..=8 {
                specs.push((
                    format!("p{k}"),
                    0.30,
                    0.12,
                    DVec3::new(0.0, 1.0, k as f64 * 0.005),
                ));
            }
            let refs: Vec<(&str, f64, f64, DVec3)> = specs
                .iter()
                .map(|(n, w, h, p)| (n.as_str(), *w, *h, *p))
                .collect();
            let mut t = make_v2_template(&refs);
            let mut h = authoring::History::default();
            for k in 1..=7 {
                apply_agent_step(
                    &mut t,
                    &mut h,
                    "sew",
                    json!({"a": {"piece": "h", "segment": "edge_1"}, "b": {"piece": format!("p{k}"), "segment": "edge_1"}, "stack": true}),
                )
                .unwrap();
            }
            assert_eq!(t.seams.len(), 7);
            assert!(t.compile().is_ok());
            assert!(crate::garment::seam::audit::report(&t).unwrap().valid);
            assert_eq!(h.done().count(), 7);
            assert_rejected(
                &mut t,
                &mut h,
                json!({"a": {"piece": "h", "segment": "edge_1"}, "b": {"piece": "p8", "segment": "edge_1"}, "stack": true}),
                Some("8 layers"),
                "4c-9th-star",
            );
        }

        // 4d: Rule 3b — 8-layer transitive chain passes, 9th rejected (<= 2 seams per boundary).
        {
            let mut specs = Vec::new();
            for k in 1..=9 {
                specs.push((
                    format!("l{k}"),
                    0.30,
                    0.12,
                    DVec3::new(0.0, 1.0, k as f64 * 0.005),
                ));
            }
            let refs: Vec<(&str, f64, f64, DVec3)> = specs
                .iter()
                .map(|(n, w, h, p)| (n.as_str(), *w, *h, *p))
                .collect();
            let mut t = make_v2_template(&refs);
            let mut h = authoring::History::default();
            for k in 1..=7 {
                apply_agent_step(
                    &mut t,
                    &mut h,
                    "sew",
                    json!({
                        "a": {"piece": format!("l{k}"), "segment": "edge_1"},
                        "b": {"piece": format!("l{}", k + 1), "segment": "edge_1"},
                        "stack": true
                    }),
                )
                .unwrap();
            }
            assert_eq!(t.seams.len(), 7);
            assert!(t.compile().is_ok());
            assert!(crate::garment::seam::audit::report(&t).unwrap().valid);
            assert_eq!(h.done().count(), 7);
            assert_rejected(
                &mut t,
                &mut h,
                json!({"a": {"piece": "l8", "segment": "edge_1"}, "b": {"piece": "l9", "segment": "edge_1"}, "stack": true}),
                Some("8 layers"),
                "4d-9th-chain",
            );
        }

        // 4e: Rule 4 — shifted transitive self-cycle (both 4 cm shift on default mesh
        // and 1 cm shift within a single mesh edge hitting the exact Rule 4 message).
        {
            let mut t = make_v2_template(&[
                ("c1", 0.40, 0.15, DVec3::new(0.0, 1.0, 0.0)),
                ("c2", 0.40, 0.15, DVec3::new(0.0, 1.0, 0.005)),
                ("c3", 0.40, 0.15, DVec3::new(0.0, 1.0, 0.010)),
            ]);
            let mut h = authoring::History::default();
            apply_agent_step(
                &mut t,
                &mut h,
                "sew",
                json!({
                    "a": {"piece": "c1", "segment": "edge_1", "from_cm": 0.0, "to_cm": 36.0},
                    "b": {"piece": "c2", "segment": "edge_1", "from_cm": 4.0, "to_cm": 40.0},
                    "stack": true
                }),
            )
            .unwrap();
            apply_agent_step(
                &mut t,
                &mut h,
                "sew",
                json!({
                    "a": {"piece": "c2", "segment": "edge_1", "from_cm": 4.0, "to_cm": 40.0},
                    "b": {"piece": "c3", "segment": "edge_1", "from_cm": 4.0, "to_cm": 40.0},
                    "stack": true
                }),
            )
            .unwrap();
            assert_rejected(
                &mut t,
                &mut h,
                json!({
                    "a": {"piece": "c3", "segment": "edge_1", "from_cm": 4.0, "to_cm": 40.0},
                    "b": {"piece": "c1", "segment": "edge_1", "from_cm": 4.0, "to_cm": 40.0},
                    "stack": true
                }),
                None,
                "4e-shifted-cycle-4cm",
            );

            let mut t_fine = make_v2_template(&[
                ("c1", 0.40, 0.15, DVec3::new(0.0, 1.0, 0.0)),
                ("c2", 0.40, 0.15, DVec3::new(0.0, 1.0, 0.005)),
                ("c3", 0.40, 0.15, DVec3::new(0.0, 1.0, 0.010)),
            ]);
            let mut h_fine = authoring::History::default();
            apply_agent_step(
                &mut t_fine,
                &mut h_fine,
                "sew",
                json!({
                    "a": {"piece": "c1", "segment": "edge_1", "from_cm": 0.0, "to_cm": 39.0},
                    "b": {"piece": "c2", "segment": "edge_1", "from_cm": 1.0, "to_cm": 40.0},
                    "stack": true
                }),
            )
            .unwrap();
            apply_agent_step(
                &mut t_fine,
                &mut h_fine,
                "sew",
                json!({
                    "a": {"piece": "c2", "segment": "edge_1", "from_cm": 1.0, "to_cm": 40.0},
                    "b": {"piece": "c3", "segment": "edge_1", "from_cm": 1.0, "to_cm": 40.0},
                    "stack": true
                }),
            )
            .unwrap();
            assert_rejected(
                &mut t_fine,
                &mut h_fine,
                json!({
                    "a": {"piece": "c3", "segment": "edge_1", "from_cm": 1.0, "to_cm": 40.0},
                    "b": {"piece": "c1", "segment": "edge_1", "from_cm": 1.0, "to_cm": 40.0},
                    "stack": true
                }),
                Some("Transitive seam cycle shifts a boundary onto itself"),
                "4e-shifted-cycle-1cm",
            );
        }
    }

    #[test]
    fn hostile_a4_05_seam_edit_single_layer_isolation_auxiliary_maps_and_undo_redo() {
        use crate::garment::seam::SeamSpec;
        use crate::garment::template::{SeamFold, SeamZipper};
        let mut t = make_v2_template(&[
            ("host", 0.30, 0.20, DVec3::new(0.0, 1.0, 0.0)),
            ("p_a", 0.30, 0.20, DVec3::new(0.0, 1.0, 0.005)),
            ("p_b", 0.34, 0.20, DVec3::new(0.0, 1.0, 0.010)),
            ("p_c", 0.18, 0.20, DVec3::new(0.06, 1.0, 0.015)),
        ]);
        t.seams = vec![
            SeamSpec {
                id: "s_a".into(),
                a: bref("host", "edge_1", [0.0, 1.0]),
                a_tail: vec![],
                b: bref("p_a", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![[0.5, 0.5]],
                stiffness: 42_000.0,
            },
            SeamSpec {
                id: "s_b".into(),
                a: bref("host", "edge_1", [0.0, 1.0]),
                a_tail: vec![],
                b: bref("p_b", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: true,
                notches: vec![[0.25, 0.30]],
                stiffness: 38_000.0,
            },
            SeamSpec {
                id: "s_c".into(),
                a: bref("host", "edge_1", [0.2, 0.8]),
                a_tail: vec![],
                b: bref("p_c", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
        ];
        t.seam_folds.insert(
            "s_a".into(),
            SeamFold {
                angle: 110.0,
                strength: 12.0,
            },
        );
        t.seam_strengths.insert("s_a".into(), 350.0);
        t.seam_zippers.insert(
            "s_b".into(),
            SeamZipper {
                closed: 0.75,
                width_m: 0.012,
            },
        );
        t.seam_tears.insert("s_c".into(), vec![[0.4, 0.6]]);
        t.compile().unwrap();

        let mut history = authoring::History::default();

        // Step 1: toggle allow_ease / forbid_ease on s_a inside 3-seam stack.
        apply_agent_step(
            &mut t,
            &mut history,
            "seam_edit",
            json!({"seam": "s_a", "operation": "allow_ease"}),
        )
        .unwrap();
        assert!(t.seams.iter().find(|s| s.id == "s_a").unwrap().allow_ease);
        apply_agent_step(
            &mut t,
            &mut history,
            "seam_edit",
            json!({"seam": "s_a", "operation": "forbid_ease"}),
        )
        .unwrap();
        let sa = t.seams.iter().find(|s| s.id == "s_a").unwrap();
        assert!(!sa.allow_ease);
        assert_eq!(sa.notches, vec![[0.5, 0.5]]);
        assert_eq!(sa.stiffness, 42_000.0);
        assert_eq!(t.seam_folds["s_a"].angle, 110.0);
        assert_eq!(t.seam_folds["s_a"].strength, 12.0);
        assert_eq!(t.seam_strengths["s_a"], 350.0);
        assert_eq!(t.seam_zippers["s_b"].closed, 0.75);
        assert_eq!(t.seam_tears["s_c"], vec![[0.4, 0.6]]);

        let snap_before_remove = serde_json::to_value(&t).unwrap();

        // Step 2: remove only middle layer s_b.
        apply_agent_step(
            &mut t,
            &mut history,
            "seam_edit",
            json!({"seam": "s_b", "operation": "remove"}),
        )
        .unwrap();
        let ids_after_sb: Vec<&str> = t.seams.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids_after_sb.len(), 2);
        assert!(ids_after_sb.contains(&"s_a") && ids_after_sb.contains(&"s_c"));
        assert!(!ids_after_sb.contains(&"s_b"));
        assert_eq!(t.seam_folds["s_a"].angle, 110.0);
        assert_eq!(t.seam_strengths["s_a"], 350.0);
        assert_eq!(t.seam_tears["s_c"], vec![[0.4, 0.6]]);
        let snap_after_sb = serde_json::to_value(&t).unwrap();

        // Step 3: remove s_c -> 2-layer garment.
        apply_agent_step(
            &mut t,
            &mut history,
            "seam_edit",
            json!({"seam": "s_c", "operation": "remove"}),
        )
        .unwrap();
        assert_eq!(t.seams.len(), 1);
        assert_eq!(t.seams[0].id, "s_a");
        assert!(t.compile().unwrap().seams[0].weld_pairs.is_none());
        assert!(describe_seams(&t, None)[0].get("shared_with").is_none());
        let snap_after_sc = serde_json::to_value(&t).unwrap();

        // Step 4: Undo twice, Redo twice.
        t = history.restore(&t, false).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap_after_sb);
        t = history.restore(&t, false).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap_before_remove);
        let sb = t.seams.iter().find(|s| s.id == "s_b").unwrap();
        assert_eq!(sb.notches, vec![[0.25, 0.30]]);
        assert_eq!(sb.stiffness, 38_000.0);
        assert_eq!(t.seam_zippers["s_b"].closed, 0.75);

        t = history.restore(&t, true).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap_after_sb);
        t = history.restore(&t, true).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap_after_sc);
    }

    #[test]
    fn hostile_a4_06_agent_tool_schemas_and_guide_contract() {
        let tools = crate::agent::tools();
        let sew_tool = tools.iter().find(|t| t.name == "sew").unwrap();
        assert_eq!(
            sew_tool.input_schema["properties"]["stack"],
            json!({"type": "boolean"})
        );
        assert_eq!(sew_tool.input_schema["additionalProperties"], json!(false));
        assert_eq!(sew_tool.input_schema["required"], json!(["a", "b"]));

        let seam_edit_tool = tools.iter().find(|t| t.name == "seam_edit").unwrap();
        let desc = seam_edit_tool.description.to_lowercase();
        assert!(
            desc.contains("only") && desc.contains("layer"),
            "seam_edit description must clarify single-layer removal: {}",
            seam_edit_tool.description
        );

        let guide = crate::agent_guide::guide("sewing");
        assert!(
            guide.contains("stack: true"),
            "sewing guide must document stack: true: {guide}"
        );
    }

    #[test]
    fn hostile_a4_07_describe_pieces_and_piece_detail_seams_arrays_outer_and_internal_lines() {
        use crate::garment::seam::SeamSpec;
        let mut t = make_v2_template(&[
            ("front", 0.40, 0.50, DVec3::new(0.0, 1.0, 0.0)),
            ("yoke_a", 0.20, 0.15, DVec3::new(0.0, 1.0, 0.01)),
            ("yoke_b", 0.20, 0.15, DVec3::new(0.20, 1.0, 0.01)),
            ("pocket", 0.16, 0.16, DVec3::new(0.12, 0.75, 0.01)),
            ("flap", 0.16, 0.06, DVec3::new(0.12, 0.75, 0.02)),
        ]);
        // Add three internal lines to front: line_free, shape_free, line_welt.
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "front".into(),
                points: vec![DVec2::new(0.05, 0.10), DVec2::new(0.20, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        t.panels[0]
            .polygon
            .as_mut()
            .unwrap()
            .lines
            .last_mut()
            .unwrap()
            .id = "line_free".into();

        t = authoring::apply(
            &t,
            Command::InternalPolygon {
                panel: "front".into(),
                points: vec![
                    DVec2::new(0.06, 0.35),
                    DVec2::new(0.14, 0.35),
                    DVec2::new(0.14, 0.43),
                    DVec2::new(0.06, 0.43),
                ],
                tangents: vec![DVec2::ZERO; 4],
            },
        )
        .unwrap()
        .template;
        t.panels[0]
            .polygon
            .as_mut()
            .unwrap()
            .lines
            .last_mut()
            .unwrap()
            .id = "shape_free".into();

        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "front".into(),
                points: vec![DVec2::new(0.12, 0.25), DVec2::new(0.28, 0.25)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        t.panels[0]
            .polygon
            .as_mut()
            .unwrap()
            .lines
            .last_mut()
            .unwrap()
            .id = "line_welt".into();

        t.seams = vec![
            SeamSpec {
                id: "s_top_1".into(),
                a: bref("front", "edge_1", [0.0, 1.0]),
                a_tail: vec![],
                b: bref("yoke_a", "edge_1", [0.0, 1.0]),
                b_tail: vec![bref("yoke_b", "edge_1", [0.0, 1.0])],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_top_chain".into(),
                a: bref("pocket", "edge_1", [0.0, 1.0]),
                a_tail: vec![bref("front", "edge_1", [0.0, 1.0])],
                b: bref("yoke_a", "edge_3", [0.0, 1.0]),
                b_tail: vec![bref("yoke_b", "edge_3", [0.0, 1.0])],
                reverse_b: false,
                allow_ease: true,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_fold".into(),
                a: bref("front", "edge_2", [0.0, 0.5]),
                a_tail: vec![],
                b: bref("front", "edge_2", [0.5, 1.0]),
                b_tail: vec![],
                reverse_b: true,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_trim".into(),
                a: bref("front", "edge_2", [0.0, 0.32]),
                a_tail: vec![],
                b: bref("flap", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_hem".into(),
                a: bref("front", "edge_3", [0.0, 0.4]),
                a_tail: vec![],
                b: bref("pocket", "edge_3", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_welt_bag".into(),
                a: bref("front", "line_welt", [0.0, 1.0]),
                a_tail: vec![],
                b: bref("pocket", "edge_2", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_welt_flap".into(),
                a: bref("flap", "edge_3", [0.0, 1.0]),
                a_tail: vec![],
                b: bref("front", "line_welt", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
        ];
        t.compile().unwrap();

        let pieces = describe_pieces(&t);
        let front = pieces.iter().find(|p| p["id"] == "front").unwrap();
        let seg = |list: &Value, id: &str| {
            list.as_array()
                .unwrap()
                .iter()
                .find(|s| s["id"] == id)
                .unwrap()
                .clone()
        };

        let e1 = seg(&front["segments"], "edge_1");
        assert_eq!(e1["seam"], json!("s_top_1"));
        assert_eq!(e1["seams"], json!(["s_top_1", "s_top_chain"]));

        let e2 = seg(&front["segments"], "edge_2");
        assert_eq!(e2["seam"], json!("s_fold"));
        assert_eq!(e2["seams"], json!(["s_fold", "s_trim"]));

        let e3 = seg(&front["segments"], "edge_3");
        assert_eq!(e3["seam"], json!("s_hem"));
        assert_eq!(e3["seams"], json!(["s_hem"]));

        let e4 = seg(&front["segments"], "edge_4");
        assert_eq!(e4["seam"], Value::Null);
        assert_eq!(e4["seams"], json!([]));

        let lf = seg(&front["internal_lines"], "line_free");
        assert_eq!(lf["seams"], json!([]));
        assert_eq!(lf["closed"], json!(false));

        let sf = seg(&front["internal_lines"], "shape_free");
        assert_eq!(sf["seams"], json!([]));
        assert_eq!(sf["closed"], json!(true));

        let lw = seg(&front["internal_lines"], "line_welt");
        assert_eq!(lw["seams"], json!(["s_welt_bag", "s_welt_flap"]));

        let detail = piece_detail(&t, "front").unwrap();
        assert_eq!(
            seg(&detail["segments"], "edge_1")["seams"],
            json!(["s_top_1", "s_top_chain"])
        );
        assert_eq!(
            seg(&detail["segments"], "edge_2")["seams"],
            json!(["s_fold", "s_trim"])
        );
        assert_eq!(
            seg(&detail["segments"], "edge_3")["seams"],
            json!(["s_hem"])
        );
        assert_eq!(seg(&detail["segments"], "edge_4")["seams"], json!([]));

        let dlf = seg(&detail["internal_lines"], "line_free");
        assert_eq!(dlf["seams"], json!([]));
        assert!(
            dlf.get("points").is_some()
                && dlf.get("cm").is_some()
                && dlf.get("closed").is_some()
                && dlf.get("group").is_some()
        );

        let dsf = seg(&detail["internal_lines"], "shape_free");
        assert_eq!(dsf["seams"], json!([]));
        assert_eq!(dsf["closed"], json!(true));

        let dlw = seg(&detail["internal_lines"], "line_welt");
        assert_eq!(dlw["seams"], json!(["s_welt_bag", "s_welt_flap"]));
        assert!(dlw.get("points").is_some() && dlw.get("cm").is_some());
    }

    #[test]
    fn hostile_a4_08_describe_seams_shared_with_interval_overlap_exactness_and_live_state() {
        use crate::garment::seam::SeamSpec;
        let mut t = make_v2_template(&[
            ("wb", 0.40, 0.10, DVec3::new(0.0, 1.0, 0.0)),
            ("skirt", 0.40, 0.20, DVec3::new(0.0, 1.0, 0.005)),
            ("pleat_l", 0.16, 0.20, DVec3::new(0.04, 1.0, 0.010)),
            ("pleat_m", 0.12, 0.20, DVec3::new(0.16, 1.0, 0.015)),
            ("loop_r", 0.08, 0.20, DVec3::new(0.28, 1.0, 0.020)),
            ("hem_a", 0.20, 0.10, DVec3::new(0.0, 0.8, 0.005)),
            ("hem_b", 0.20, 0.10, DVec3::new(0.20, 0.8, 0.005)),
            ("yoke_l", 0.15, 0.10, DVec3::new(0.0, 1.2, 0.0)),
            ("yoke_r", 0.15, 0.10, DVec3::new(0.15, 1.2, 0.0)),
            ("collar_a", 0.30, 0.06, DVec3::new(0.0, 1.2, 0.005)),
            ("collar_b", 0.30, 0.06, DVec3::new(0.0, 1.2, 0.010)),
        ]);
        let mk =
            |id: &str, a: BoundaryRef, a_tail: Vec<BoundaryRef>, b: BoundaryRef, ease: bool| {
                SeamSpec {
                    id: id.into(),
                    a,
                    a_tail,
                    b,
                    b_tail: vec![],
                    reverse_b: false,
                    allow_ease: ease,
                    notches: vec![],
                    stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
                }
            };
        t.seams = vec![
            mk(
                "s_full",
                bref("wb", "edge_1", [0.0, 1.0]),
                vec![],
                bref("skirt", "edge_1", [0.0, 1.0]),
                false,
            ),
            mk(
                "s_left",
                bref("wb", "edge_1", [0.1, 0.5]),
                vec![],
                bref("pleat_l", "edge_1", [0.0, 1.0]),
                false,
            ),
            mk(
                "s_mid",
                bref("wb", "edge_1", [0.4, 0.7]),
                vec![],
                bref("pleat_m", "edge_1", [0.0, 1.0]),
                false,
            ),
            mk(
                "s_right",
                bref("wb", "edge_1", [0.7, 0.9]),
                vec![],
                bref("loop_r", "edge_1", [0.0, 1.0]),
                false,
            ),
            mk(
                "s_abut_a",
                bref("wb", "edge_3", [0.0, 0.5]),
                vec![],
                bref("hem_a", "edge_1", [0.0, 1.0]),
                false,
            ),
            mk(
                "s_abut_b",
                bref("wb", "edge_3", [0.5 - 5e-13, 1.0]),
                vec![],
                bref("hem_b", "edge_1", [0.0, 1.0]),
                true,
            ),
            mk(
                "s_ch_active",
                bref("yoke_l", "edge_1", [0.0, 1.0]),
                vec![bref("yoke_r", "edge_1", [0.0, 1.0])],
                bref("collar_a", "edge_3", [0.0, 1.0]),
                false,
            ),
            mk(
                "s_ch_inactive",
                bref("yoke_l", "edge_1", [0.0, 1.0]),
                vec![bref("yoke_r", "edge_1", [0.0, 1.0])],
                bref("collar_b", "edge_3", [0.0, 1.0]),
                false,
            ),
        ];
        t.inactive_seams.insert("s_ch_inactive".into());
        let garment = t.compile().unwrap();
        let live = Live {
            garment: &garment,
            x: &garment.initial_state.x,
            simulated: true,
        };

        for (is_live, list) in [
            (false, describe_seams(&t, None)),
            (true, describe_seams(&t, Some(&live))),
        ] {
            let by_id = |id: &str| list.iter().find(|v| v["id"] == id).unwrap().clone();
            assert_eq!(
                by_id("s_full")["shared_with"],
                json!(["s_left", "s_mid", "s_right"])
            );
            assert_eq!(by_id("s_left")["shared_with"], json!(["s_full", "s_mid"]));
            assert_eq!(by_id("s_mid")["shared_with"], json!(["s_full", "s_left"]));
            assert_eq!(by_id("s_right")["shared_with"], json!(["s_full"]));
            assert!(by_id("s_abut_a").get("shared_with").is_none());
            assert!(by_id("s_abut_b").get("shared_with").is_none());
            assert_eq!(
                by_id("s_ch_active")["shared_with"],
                json!(["s_ch_inactive"])
            );
            let ch_in = by_id("s_ch_inactive");
            assert_eq!(ch_in["shared_with"], json!(["s_ch_active"]));
            assert_eq!(ch_in["active"], json!(false));
            for entry in &list {
                let id = entry["id"].as_str().unwrap();
                if let Some(arr) = entry.get("shared_with").and_then(Value::as_array) {
                    assert!(
                        arr.iter().all(|v| v.as_str() != Some(id)),
                        "self in shared_with"
                    );
                }
            }
            if is_live {
                for active_id in [
                    "s_full",
                    "s_left",
                    "s_mid",
                    "s_right",
                    "s_abut_a",
                    "s_abut_b",
                    "s_ch_active",
                ] {
                    let s = by_id(active_id);
                    assert!(s.get("gap_mm").is_some(), "{active_id} missing gap_mm");
                    assert!(s.get("closed").is_some(), "{active_id} missing closed");
                }
                assert!(ch_in.get("gap_mm").is_none());
                assert!(ch_in.get("closed").is_none());
            }
        }
    }

    #[test]
    fn hostile_a4_09_two_layer_describe_seams_scene_summary_byte_identity_and_star_vs_cycle_warnings()
     {
        use crate::agent_headless::{HeadlessOptions, HeadlessSession};
        use crate::fitting::FittingProject;
        use crate::garment::domain::Hole;
        use crate::garment::seam::SeamSpec;

        let expected_keys: Vec<&str> = vec![
            "a",
            "a_cm",
            "active",
            "b",
            "b_cm",
            "difference_cm",
            "ease_allowed",
            "id",
            "reversed",
        ];
        let assert_clean_2layer = |tag: &str, t: &GarmentTemplate| {
            let seams = describe_seams(t, None);
            assert!(!seams.is_empty(), "{tag}: expected seams");
            for s in &seams {
                let obj = s.as_object().unwrap();
                assert!(
                    obj.get("shared_with").is_none(),
                    "{tag}: unexpected shared_with in {s}"
                );
                let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
                keys.sort();
                assert_eq!(keys, expected_keys, "{tag}: unexpected key set");
            }
        };

        // 1. t_shirt
        let t_shirt = shirt();
        assert_clean_2layer("t_shirt", &t_shirt);

        // 2. t_v1 legacy rectangles (edge: None on both Side::Right and Side::Left)
        let mut t_v1 = GarmentTemplate::two_panel_demo();
        let pa = t_v1.panels[0].id.clone();
        let pb = t_v1.panels[1].id.clone();
        t_v1.seams = vec![
            SeamSpec {
                id: "seam_r".into(),
                a: BoundaryRef {
                    panel: pa.clone(),
                    side: Side::Right,
                    edge: None,
                    range: [0.0, 1.0],
                    reversed: false,
                },
                a_tail: vec![],
                b: BoundaryRef {
                    panel: pb.clone(),
                    side: Side::Left,
                    edge: None,
                    range: [0.0, 1.0],
                    reversed: false,
                },
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "seam_l".into(),
                a: BoundaryRef {
                    panel: pa,
                    side: Side::Left,
                    edge: None,
                    range: [0.0, 1.0],
                    reversed: false,
                },
                a_tail: vec![],
                b: BoundaryRef {
                    panel: pb,
                    side: Side::Right,
                    edge: None,
                    range: [0.0, 1.0],
                    reversed: false,
                },
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
        ];
        assert_clean_2layer("t_v1", &t_v1);

        // 3. t_partial (abutting [0, 0.5] + [0.5, 1.0], 2:1 M:N chain, 1-seam internal line)
        let mut t_partial = make_v2_template(&[
            ("h", 0.40, 0.40, DVec3::new(0.0, 1.0, 0.0)),
            ("a1", 0.20, 0.20, DVec3::new(0.0, 1.0, 0.01)),
            ("a2", 0.20, 0.20, DVec3::new(0.20, 1.0, 0.01)),
            ("ch", 0.40, 0.20, DVec3::new(0.0, 0.7, 0.01)),
            ("pk", 0.16, 0.16, DVec3::new(0.12, 0.85, 0.01)),
        ]);
        t_partial = authoring::apply(
            &t_partial,
            Command::InternalLine {
                panel: "h".into(),
                points: vec![DVec2::new(0.12, 0.20), DVec2::new(0.28, 0.20)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        let line_id = t_partial.panels[0].polygon.as_ref().unwrap().lines[0]
            .id
            .clone();
        t_partial.seams = vec![
            SeamSpec {
                id: "s_lo".into(),
                a: bref("h", "edge_1", [0.0, 0.5]),
                a_tail: vec![],
                b: bref("a1", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_hi".into(),
                a: bref("h", "edge_1", [0.5, 1.0]),
                a_tail: vec![],
                b: bref("a2", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_mn".into(),
                a: bref("a1", "edge_3", [0.0, 1.0]),
                a_tail: vec![bref("a2", "edge_3", [0.0, 1.0])],
                b: bref("ch", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_il".into(),
                a: bref("h", &line_id, [0.0, 1.0]),
                a_tail: vec![],
                b: bref("pk", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
        ];
        t_partial.compile().unwrap();
        assert_clean_2layer("t_partial", &t_partial);

        // 4. t_hole
        let mut t_hole = make_v2_template(&[
            ("h", 0.40, 0.40, DVec3::new(0.0, 1.0, 0.0)),
            ("p1", 0.15, 0.10, DVec3::new(0.10, 1.0, 0.01)),
            ("p2", 0.15, 0.10, DVec3::new(0.10, 1.0, 0.02)),
        ]);
        t_hole.panels[0].polygon.as_mut().unwrap().holes.push(Hole {
            points: vec![
                DVec2::new(0.10, 0.15),
                DVec2::new(0.10, 0.25),
                DVec2::new(0.25, 0.25),
                DVec2::new(0.25, 0.15),
            ],
            edges: vec![
                "hole_left".into(),
                "hole_bottom".into(),
                "hole_right".into(),
                "hole_top".into(),
            ],
        });
        t_hole.seams = vec![
            SeamSpec {
                id: "sh_bot".into(),
                a: bref("h", "hole_bottom", [0.0, 1.0]),
                a_tail: vec![],
                b: bref("p1", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "sh_top".into(),
                a: bref("h", "hole_top", [0.0, 1.0]),
                a_tail: vec![],
                b: bref("p2", "edge_1", [0.0, 1.0]),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            },
        ];
        t_hole.compile().unwrap();
        assert_clean_2layer("t_hole", &t_hole);

        // 5. Headless scene_summary byte-identity on 2-layer garment + add/remove & undo round-trip.
        let mut t_base = make_v2_template(&[
            ("host", 0.30, 0.20, DVec3::new(0.0, 1.0, 0.35)),
            ("a", 0.30, 0.20, DVec3::new(0.0, 1.0, 0.355)),
            ("b", 0.30, 0.20, DVec3::new(0.0, 1.0, 0.360)),
        ]);
        t_base.seams.push(SeamSpec {
            id: "seam_1".into(),
            a: bref("host", "edge_1", [0.0, 1.0]),
            a_tail: vec![],
            b: bref("a", "edge_1", [0.0, 1.0]),
            b_tail: vec![],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
        });
        let avatar = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets/makehuman/mannequin.obj");
        let make_session = |tpl: GarmentTemplate| {
            let mut proj = FittingProject::empty(avatar.clone());
            proj.template = tpl;
            HeadlessSession::new(proj, HeadlessOptions::default()).unwrap()
        };
        let sess_2layer = make_session(t_base.clone());
        let summary_2layer = sess_2layer.scene_summary();
        let bytes_2layer = serde_json::to_string(&summary_2layer).unwrap();
        assert!(!bytes_2layer.contains("shared_with"));
        assert_eq!(
            serde_json::to_string(&summary_2layer["seams"]).unwrap(),
            serde_json::to_string(&describe_seams(&t_base, Some(&sess_2layer.live()))).unwrap()
        );

        // Run 1: add 3rd layer with stack: true, then remove via seam_edit.
        let mut sess_rm = make_session(t_base.clone());
        let sew_res = sess_rm.call_tool(
            "sew",
            &json!({"a": {"piece": "host", "segment": "edge_1"}, "b": {"piece": "b", "segment": "edge_1"}, "stack": true}),
        );
        assert!(!sew_res.is_error, "{:?}", sew_res.content);
        let summary_stacked = sess_rm.scene_summary();
        let stacked_seams = summary_stacked["seams"].as_array().unwrap();
        assert_eq!(stacked_seams.len(), 2);
        let added_id = stacked_seams[1]["id"].as_str().unwrap().to_owned();
        assert_eq!(stacked_seams[0]["shared_with"], json!([added_id]));
        assert_eq!(stacked_seams[1]["shared_with"], json!(["seam_1"]));
        let rm_res = sess_rm.call_tool(
            "seam_edit",
            &json!({"seam": added_id, "operation": "remove"}),
        );
        assert!(!rm_res.is_error, "{:?}", rm_res.content);
        let bytes_after_rm =
            serde_json::to_string(&make_session(sess_rm.project.template.clone()).scene_summary())
                .unwrap();
        assert_eq!(bytes_after_rm, bytes_2layer);

        // Run 2: add 3rd layer with stack: true, then undo.
        let mut sess_undo = make_session(t_base.clone());
        let sew_res2 = sess_undo.call_tool(
            "sew",
            &json!({"a": {"piece": "host", "segment": "edge_1"}, "b": {"piece": "b", "segment": "edge_1"}, "stack": true}),
        );
        assert!(!sew_res2.is_error, "{:?}", sew_res2.content);
        sess_undo.undo(false).unwrap();
        let bytes_after_undo = serde_json::to_string(
            &make_session(sess_undo.project.template.clone()).scene_summary(),
        )
        .unwrap();
        assert_eq!(bytes_after_undo, bytes_2layer);

        // 6. warnings() on 3-layer star vs 3-layer cycle.
        let mut t_star = t_base.clone();
        t_star.seams.push(SeamSpec {
            id: "seam_2".into(),
            a: bref("host", "edge_1", [0.0, 1.0]),
            a_tail: vec![],
            b: bref("b", "edge_1", [0.0, 1.0]),
            b_tail: vec![],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
        });
        let g_star = t_star.compile().unwrap();
        let w_star = warnings(
            &t_star,
            Some(&Live {
                garment: &g_star,
                x: &g_star.initial_state.x,
                simulated: false,
            }),
        );
        assert!(
            w_star.is_empty(),
            "3-layer star must emit 0 warnings: {w_star:?}"
        );

        let mut t_cycle = t_star.clone();
        t_cycle.seams.push(SeamSpec {
            id: "seam_3".into(),
            a: bref("a", "edge_1", [0.0, 1.0]),
            a_tail: vec![],
            b: bref("b", "edge_1", [0.0, 1.0]),
            b_tail: vec![],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
        });
        let g_cycle = t_cycle.compile().unwrap();
        let w_cycle = warnings(
            &t_cycle,
            Some(&Live {
                garment: &g_cycle,
                x: &g_cycle.initial_state.x,
                simulated: false,
            }),
        );
        let cycle_warns: Vec<&String> = w_cycle
            .iter()
            .filter(|w| w.contains("Redundant seam cycle"))
            .collect();
        assert_eq!(
            cycle_warns.len(),
            1,
            "expected 1 redundant cycle warning: {w_cycle:?}"
        );
    }

    #[test]
    fn seam_side_single_division_accepts_exact_mm_endpoints_without_ulp_drift() {
        // Reproducer (review L3): 0.144 m edge reports "cm": 14.4; passing from_cm 7.2, to_cm 14.4
        // must succeed with exact [0.5, 1.0] and compile cleanly.
        let mut t = make_v2_template(&[
            ("p_144", 0.144, 0.10, DVec3::new(0.0, 1.0, 0.0)),
            ("q_072", 0.072, 0.10, DVec3::new(0.0, 1.0, 0.01)),
        ]);
        let pieces = describe_pieces(&t);
        let p_144_cm = pieces.iter().find(|p| p["id"] == "p_144").unwrap()["segments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "edge_1")
            .unwrap()["cm"]
            .as_f64()
            .unwrap();
        assert_eq!(p_144_cm, 14.4);

        let mut history = authoring::History::default();
        let p = apply_agent_step(
            &mut t,
            &mut history,
            "sew",
            json!({
                "a": {"piece": "p_144", "segment": "edge_1", "from_cm": 7.2, "to_cm": 14.4},
                "b": {"piece": "q_072", "segment": "edge_1"}
            }),
        )
        .expect("0.144 m edge with from_cm 7.2, to_cm 14.4 must succeed");
        match p.command {
            Command::Sew { a, .. } => assert_eq!(a.range, [0.5, 1.0]),
            other => panic!("expected Command::Sew, got {}", other.name()),
        }
        assert_eq!(t.seams.len(), 1);
        assert_eq!(t.seams[0].a.range, [0.5, 1.0]);

        // Sweep over every exact-mm length in 10..=100 cm with from_cm = 0 and to_cm = length.
        let mut sweep = make_v2_template(&[
            ("a", 0.10, 0.10, DVec3::new(0.0, 1.0, 0.0)),
            ("b", 0.10, 0.10, DVec3::new(0.0, 1.0, 0.01)),
        ]);
        for mm in 100..=1000 {
            let length_m = mm as f64 / 1000.0;
            let length_cm = mm as f64 / 10.0;
            for panel in &mut sweep.panels {
                panel.polygon.as_mut().unwrap().points = rect_poly(length_m, 0.10);
            }
            let full = plan(
                &sweep,
                "sew",
                &json!({
                    "a": {"piece": "a", "segment": "edge_1", "from_cm": 0.0, "to_cm": length_cm},
                    "b": {"piece": "b", "segment": "edge_1"}
                }),
            )
            .unwrap_or_else(|e| panic!("mm={mm} (length={length_cm} cm) rejected: {e}"));
            match full.command {
                Command::Sew { a, .. } => {
                    assert_eq!(a.range, [0.0, 1.0], "mm={mm}: expected exact [0.0, 1.0]");
                }
                other => panic!("mm={mm}: expected Command::Sew, got {}", other.name()),
            }

            let half = plan(
                &sweep,
                "sew",
                &json!({
                    "a": {"piece": "a", "segment": "edge_1", "from_cm": length_cm * 0.5, "to_cm": length_cm},
                    "b": {"piece": "b", "segment": "edge_1"}
                }),
            )
            .unwrap_or_else(|e| panic!("mm={mm} half-to-end rejected: {e}"));
            match half.command {
                Command::Sew { a, .. } => {
                    assert_eq!(a.range[1], 1.0, "mm={mm}: expected exact upper bound 1.0");
                }
                other => panic!("mm={mm}: expected Command::Sew, got {}", other.name()),
            }
        }

        // Endpoint values within 1e-12 clamp to exact 0.0 / 1.0; values outside remain rejected.
        for panel in &mut sweep.panels {
            panel.polygon.as_mut().unwrap().points = rect_poly(0.144, 0.10);
        }
        let clamped = plan(
            &sweep,
            "sew",
            &json!({
                "a": {
                    "piece": "a",
                    "segment": "edge_1",
                    "from_cm": -1e-13,
                    "to_cm": 14.4 * (1.0 + 5e-13)
                },
                "b": {"piece": "b", "segment": "edge_1"}
            }),
        )
        .expect("values within 1e-12 of 0/1 must clamp to [0.0, 1.0]");
        match clamped.command {
            Command::Sew { a, .. } => assert_eq!(a.range, [0.0, 1.0]),
            other => panic!("expected Command::Sew, got {}", other.name()),
        }

        let too_high = plan(
            &sweep,
            "sew",
            &json!({
                "a": {"piece": "a", "segment": "edge_1", "from_cm": 0.0, "to_cm": 14.41},
                "b": {"piece": "b", "segment": "edge_1"}
            }),
        )
        .err()
        .expect("to_cm past edge length must fail");
        assert!(too_high.contains("must lie within"), "{too_high}");

        let too_low = plan(
            &sweep,
            "sew",
            &json!({
                "a": {"piece": "a", "segment": "edge_1", "from_cm": -0.01, "to_cm": 14.4},
                "b": {"piece": "b", "segment": "edge_1"}
            }),
        )
        .err()
        .expect("negative from_cm must fail");
        assert!(too_low.contains("must lie within"), "{too_low}");
    }

    #[test]
    fn seam_side_minimum_span_slack_accepts_exact_one_percent_and_rejects_smaller() {
        // Review L1 reproducers: exact 1% decimal spans (e.g. [20%, 21%] where binary64
        // 0.21 - 0.20 = 0.009999999999999981 < 0.01) must succeed and compile cleanly.
        for (edge_m, from_cm, to_cm) in [(0.40, 8.0, 8.4), (0.10, 2.0, 2.1), (0.10, 5.6, 5.7)] {
            let span_m = (to_cm - from_cm) / 100.0;
            let mut t = make_v2_template(&[
                ("host", edge_m, 0.10, DVec3::new(0.0, 1.0, 0.0)),
                ("tab", span_m, 0.10, DVec3::new(0.0, 1.0, 0.01)),
            ]);
            let mut history = authoring::History::default();
            let p = apply_agent_step(
                &mut t,
                &mut history,
                "sew",
                json!({
                    "a": {"piece": "host", "segment": "edge_1", "from_cm": from_cm, "to_cm": to_cm},
                    "b": {"piece": "tab", "segment": "edge_1"}
                }),
            )
            .unwrap_or_else(|e| {
                panic!("edge={edge_m} m, {from_cm}..{to_cm} cm exact 1% span must succeed: {e}")
            });
            let expected_from = from_cm / (edge_m * 100.0);
            let expected_to = to_cm / (edge_m * 100.0);
            match p.command {
                Command::Sew { a, .. } => {
                    assert!(
                        (a.range[0] - expected_from).abs() <= 1e-12
                            && (a.range[1] - expected_to).abs() <= 1e-12
                            && ((a.range[1] - a.range[0]) - 0.01).abs() <= 1e-12,
                        "edge={edge_m} m, {from_cm}..{to_cm} cm: unexpected range {:?}",
                        a.range
                    );
                }
                other => panic!("expected Command::Sew, got {}", other.name()),
            }
            assert_eq!(t.seams.len(), 1);
        }

        // Sweep 100..=1000 mm in 1 mm steps across all 100 exact-1% intervals [p%, (p+1)%]:
        // every exact-1% span must be accepted, and every span strictly below 1% by more than
        // 1e-12 must still be rejected.
        let mut sweep = make_v2_template(&[
            ("a", 0.10, 0.10, DVec3::new(0.0, 1.0, 0.0)),
            ("b", 0.10, 0.10, DVec3::new(0.0, 1.0, 0.01)),
        ]);
        for mm in 100..=1000 {
            let length_m = mm as f64 / 1000.0;
            let length_cm = mm as f64 / 10.0;
            sweep.panels[0].polygon.as_mut().unwrap().points = rect_poly(length_m, 0.10);
            for p in 0..100usize {
                let t0 = p as f64 / 100.0;
                let t1 = (p + 1) as f64 / 100.0;

                // Exact rational decimal cm for [p%, (p+1)%].
                let dec_from = (mm * p) as f64 / 1000.0;
                let dec_to = (mm * (p + 1)) as f64 / 1000.0;
                let side_dec = json!({
                    "piece": "a", "segment": "edge_1",
                    "from_cm": dec_from, "to_cm": dec_to
                });
                let refs = seam_side(&sweep, &side_dec, "a", false).unwrap_or_else(|e| {
                    panic!("mm={mm}, p={p}% ({dec_from}..{dec_to} cm) rejected: {e}")
                });
                assert_eq!(refs.len(), 1);
                assert!(
                    (refs[0].range[0] - t0).abs() <= 1e-12
                        && (refs[0].range[1] - t1).abs() <= 1e-12,
                    "mm={mm}, p={p}%: range {:?} drifted from [{t0}, {t1}]",
                    refs[0].range
                );

                // Product-form exact 1% cm.
                let side_prod = json!({
                    "piece": "a", "segment": "edge_1",
                    "from_cm": length_cm * t0, "to_cm": length_cm * t1
                });
                seam_side(&sweep, &side_prod, "a", false).unwrap_or_else(|e| {
                    panic!("mm={mm}, p={p}% product-form 1% span rejected: {e}")
                });

                // Truly below 1% by more than 1e-12 (just past the slack threshold).
                let below_to_cm = length_cm * (t0 + (0.01 - 2e-12));
                let side_below = json!({
                    "piece": "a", "segment": "edge_1",
                    "from_cm": dec_from, "to_cm": below_to_cm
                });
                let err = seam_side(&sweep, &side_below, "a", false)
                    .err()
                    .unwrap_or_else(|| {
                        panic!("mm={mm}, p={p}% span (0.01 - 2e-12) must be rejected")
                    });
                assert!(err.contains("must lie within"), "mm={mm}, p={p}%: {err}");
            }

            // Additional sub-1% checks per length: 1.01e-12 below 1%, 0.99%, 0.5%, zero, reversed.
            for (label, from_cm, to_cm) in [
                (
                    "tight_below",
                    length_cm * 0.20,
                    length_cm * (0.21 - 1.01e-12),
                ),
                ("sub_099", length_cm * 0.20, length_cm * 0.2099),
                ("sub_050", length_cm * 0.50, length_cm * 0.505),
                ("zero_width", length_cm * 0.25, length_cm * 0.25),
                ("reversed", length_cm * 0.30, length_cm * 0.20),
            ] {
                let side = json!({
                    "piece": "a", "segment": "edge_1",
                    "from_cm": from_cm, "to_cm": to_cm
                });
                let err = seam_side(&sweep, &side, "a", false)
                    .err()
                    .unwrap_or_else(|| panic!("mm={mm}, {label} must be rejected"));
                assert!(err.contains("must lie within"), "mm={mm}, {label}: {err}");
            }
        }
    }
}
