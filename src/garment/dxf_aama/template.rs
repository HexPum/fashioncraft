//! Garment panels to apparel-DXF pieces and back.
//!
//! Material coordinates are (u, v) with v drawn downward; DXF is +Y up, so a piece is
//! written at (u, -v) and read back the same way. The material outline is the sew line;
//! the cut line is the outline grown by the stored seam allowances. Every outline point of
//! a panel is written as a turn point, so reading the file splits the sew line into the same
//! boundaries again; a run of curve points between two turn points comes back as one cubic
//! when a cubic fits it, and as its straight segments otherwise.
use super::{Line, NotchMark, NotchShape, PatternFile, Piece, Quantity, Ring};
use crate::{
    authoring::{self, Edit},
    garment::{
        GarmentTemplate, curvefit, curves,
        domain::{self, Hole, InternalLine, MAX_INTERNAL_LINES_PER_PANEL, MAX_PANEL_SAMPLES},
        grading::rul::RuleTable,
        markings::{self, MAX_ALLOWANCE_M, MAX_NOTCH_LENGTH_M, Notch, NotchKind},
        meshing::MeshingSettings,
        planar_arrangement::{EPS_SNAP_M, EdgeGrid, MIN_JUNCTION_ANGLE_DEG},
        polygon::PolygonPattern,
        template::{CutInfo, Panel, Placement},
        trims::TrimKind,
    },
    model::Pattern,
};
use glam::{DVec2, DVec3};
use std::collections::{BTreeMap, BTreeSet};

/// Per-piece facts chosen when exporting.
#[derive(Clone, Debug, Default)]
pub struct PieceOptions {
    pub size: String,
    /// How many of each piece to cut for this export only, by panel id; the piece's own
    /// cutting data when absent.
    pub quantities: BTreeMap<String, Quantity>,
    /// Only these panels, by id; every panel when `None`.
    pub panels: Option<BTreeSet<String>>,
}

/// Material point to DXF point.
fn out(p: DVec2) -> DVec2 {
    DVec2::new(p.x, -p.y)
}

/// A material ring written as a DXF ring: Y flipped, then reversed so it keeps its turn.
fn out_ring(points: &[DVec2], turns: &[bool]) -> Ring {
    let mut points: Vec<DVec2> = points.iter().map(|p| out(*p)).collect();
    let mut turns = turns.to_vec();
    points.reverse();
    turns.reverse();
    Ring { points, turns }
}

/// A panel's sampled outline: its samples, which of them are outline points, and the
/// allowance of the boundary each sample segment belongs to.
struct Outline {
    points: Vec<DVec2>,
    turns: Vec<bool>,
    widths: Vec<f64>,
}

fn outline(polygon: &PolygonPattern) -> Result<Outline, String> {
    let mut points = vec![];
    let mut turns = vec![];
    let mut widths = vec![];
    for i in 0..polygon.points.len() {
        let samples = polygon.edge_points(i)?;
        let width = polygon.allowance_of(&polygon.edges[i]);
        for (j, p) in samples[..samples.len() - 1].iter().enumerate() {
            points.push(*p);
            turns.push(j == 0);
            widths.push(width);
        }
    }
    Ok(Outline {
        points,
        turns,
        widths,
    })
}

/// Which cut-line points stand for an outline point: the cut line has one point per outline
/// sample (a mitre) or two (a bevel), in order. When the cut line cannot be matched that way,
/// its corners (turning over 30 degrees) are its turn points.
fn cut_turns(sew: &[DVec2], turns: &[bool], widths: &[f64], cut: &[DVec2]) -> Vec<bool> {
    let n = sew.len();
    let offset = |i: usize| {
        let (a, b) = (sew[i], sew[(i + 1) % n]);
        let d = (b - a).normalize_or_zero();
        let normal = DVec2::new(d.y, -d.x) * widths[i];
        (a + normal, b + normal)
    };
    let mut flags = Vec::with_capacity(cut.len());
    let mut k = 0;
    for (i, turn) in turns.iter().enumerate().take(n) {
        let (_, pb) = offset((i + n - 1) % n);
        let (ca, _) = offset(i);
        let bevel = k + 1 < cut.len()
            && cut[k].distance(pb) < 1e-9
            && cut[k + 1].distance(ca) < 1e-9
            && pb.distance(ca) > 1e-9;
        let count = if bevel { 2 } else { 1 };
        flags.extend(std::iter::repeat_n(*turn, count));
        k += count;
    }
    if k == cut.len() {
        return flags;
    }
    let m = cut.len();
    (0..m)
        .map(|i| {
            let u = (cut[i] - cut[(i + m - 1) % m]).normalize_or_zero();
            let v = (cut[(i + 1) % m] - cut[i]).normalize_or_zero();
            u.dot(v) < 30f64.to_radians().cos()
        })
        .collect()
}

/// The point at `fraction` of a polyline's length and the unit direction there.
fn along(points: &[DVec2], fraction: f64) -> Option<(DVec2, DVec2)> {
    let total = markings::polyline_length(points);
    let mut left = total * fraction;
    for pair in points.windows(2) {
        let length = pair[0].distance(pair[1]);
        if length <= 1e-12 {
            continue;
        }
        if left <= length {
            let d = (pair[1] - pair[0]) / length;
            return Some((pair[0] + d * left, d));
        }
        left -= length;
    }
    None
}

/// One panel as a piece, metres, DXF orientation.
pub fn piece(
    template: &GarmentTemplate,
    panel: &Panel,
    options: &PieceOptions,
) -> Result<Piece, String> {
    let fail = |e: String| format!("Piece {}: {e}", panel.name);
    let fabric = template
        .fabrics
        .iter()
        .find(|f| f.id == panel.fabric)
        .map(|f| f.name.clone())
        .unwrap_or_default();
    let cutting = &panel.cutting;
    let mut piece = Piece {
        name: panel.name.clone(),
        size: options.size.clone(),
        quantity: options
            .quantities
            .get(&panel.id)
            .copied()
            .unwrap_or(Quantity {
                right: cutting.right,
                left: cutting.left,
            }),
        material: fabric,
        category: cutting.category.clone(),
        mirror: panel.fold_line().map(|[a, b]| [out(a), out(b)]),
        annotations: cutting.notes.clone(),
        ..Default::default()
    };
    let Some(polygon) = &panel.polygon else {
        let (w, h) = (panel.pattern.width, panel.pattern.height);
        let points = [
            DVec2::ZERO,
            DVec2::new(w, 0.),
            DVec2::new(w, h),
            DVec2::new(0., h),
        ];
        piece.cut = out_ring(&points, &[true; 4]);
        piece.grain = Some(grain_line(&points, panel.grain_degrees));
        trim_marks(template, panel, &mut piece);
        return Ok(piece);
    };
    let Outline {
        points: sew,
        turns,
        widths,
    } = outline(polygon).map_err(fail)?;
    let contour = polygon.cutting_contour().map_err(fail)?;
    let dart_holes: Vec<bool> = polygon
        .holes
        .iter()
        .map(|hole| markings::is_dart_hole(template, &panel.id, hole))
        .collect();
    let mut cutouts = vec![];
    let mut cutout_sews = vec![];
    match &contour {
        Some(contour) => {
            let flags = cut_turns(&sew, &turns, &widths, &contour.outer);
            piece.cut = out_ring(&contour.outer, &flags);
            piece.sew = Some(out_ring(&sew, &turns));
            for ((hole, cut), &is_dart) in polygon.holes.iter().zip(&contour.holes).zip(&dart_holes)
            {
                if is_dart {
                    // Self-sewn dart holes (e.g. diamond darts) are marked as closed
                    // internal stitching lines on layer 8, never cut out on layer 11.
                    piece.internal.push(Line {
                        points: hole.points.iter().map(|p| out(*p)).collect(),
                        turns: vec![true; hole.points.len()],
                        closed: true,
                    });
                    continue;
                }
                let all = vec![true; hole.points.len()];
                if cut == &hole.points {
                    cutouts.push(out_ring(&hole.points, &all));
                } else {
                    let widths: Vec<f64> =
                        hole.edges.iter().map(|e| polygon.allowance_of(e)).collect();
                    let flags = cut_turns(&hole.points, &all, &widths, cut);
                    cutouts.push(out_ring(cut, &flags));
                    cutout_sews.push(out_ring(&hole.points, &all));
                }
            }
        }
        None => {
            piece.cut = out_ring(&sew, &turns);
            for (hole, &is_dart) in polygon.holes.iter().zip(&dart_holes) {
                if is_dart {
                    piece.internal.push(Line {
                        points: hole.points.iter().map(|p| out(*p)).collect(),
                        turns: vec![true; hole.points.len()],
                        closed: true,
                    });
                    continue;
                }
                cutouts.push(out_ring(&hole.points, &vec![true; hole.points.len()]));
            }
        }
    }
    piece.cutouts = cutouts;
    piece.cutout_sews = cutout_sews;
    for drill in markings::panel_dart_drill_points(template, panel) {
        piece.drill_holes.push(out(drill));
    }
    for line in &polygon.lines {
        let mut samples = line.samples().map_err(fail)?;
        if line.closed {
            samples.pop();
        }
        let turns = samples
            .iter()
            .map(|p| line.points.iter().any(|a| a.distance(*p) < 1e-12))
            .collect();
        piece.internal.push(Line {
            points: samples.into_iter().map(out).collect(),
            turns,
            closed: line.closed,
        });
    }
    for (edge, list) in &polygon.notches {
        let Some(boundary) = polygon.closed_boundary(edge) else {
            continue;
        };
        let width = polygon.allowance_of(edge);
        for notch in list {
            let (at, direction) = along(&boundary, notch.at)
                .ok_or_else(|| fail(format!("a notch on {edge} cannot be placed")))?;
            let outward = DVec2::new(direction.y, -direction.x);
            let base = at + outward * width;
            // A V notch opens as wide as it is deep, like FashionCraft draws it.
            let (shape, width) = match notch.kind {
                NotchKind::Slit => (NotchShape::Slit, 0.),
                NotchKind::V => (NotchShape::V, notch.length_m),
            };
            piece.notches.push(NotchMark {
                base: out(base),
                tip: out(base - outward * notch.length_m),
                width,
                shape,
            });
        }
    }
    let material = polygon.outer_points().map_err(fail)?;
    piece.grain = Some(grain_line(&material, panel.grain_degrees));
    trim_marks(template, panel, &mut piece);
    Ok(piece)
}

/// The panel's buttons and buttonholes as workshop marks: a button is a drill hole at its
/// centre (layer 13), a buttonhole an internal line along its slit (layer 8), so the cutting
/// room marks where each goes. Other trims (zippers, topstitching, piping, objects) are not
/// cutting marks and stay out of the file.
fn trim_marks(template: &GarmentTemplate, panel: &Panel, piece: &mut Piece) {
    for trim in template.trims.iter().filter(|t| t.panel_id == panel.id) {
        match &trim.kind {
            TrimKind::Button { center_m, .. } => piece.drill_holes.push(out(*center_m)),
            TrimKind::Buttonhole { start_m, end_m, .. } => piece.internal.push(Line {
                points: vec![out(*start_m), out(*end_m)],
                turns: vec![true, true],
                closed: false,
            }),
            _ => {}
        }
    }
}

/// The grain line through the middle of the outline, 60 % of its extent along the grain, as
/// the board draws it, in DXF orientation.
fn grain_line(outline: &[DVec2], degrees: f64) -> [DVec2; 2] {
    markings::grain_line(outline, degrees).map(out)
}

/// Every panel (or the chosen ones) as pieces.
pub fn pieces(template: &GarmentTemplate, options: &PieceOptions) -> Result<Vec<Piece>, String> {
    template.compile()?;
    let mut list: Vec<Piece> = template
        .panels
        .iter()
        .filter(|p| {
            options
                .panels
                .as_ref()
                .is_none_or(|ids| ids.contains(&p.id))
        })
        .map(|panel| piece(template, panel, options))
        .collect::<Result<_, _>>()?;
    if list.is_empty() {
        return Err("There are no pieces to export".into());
    }
    // A piece name is the piece's unique name in the file.
    let mut taken = BTreeSet::new();
    for piece in &mut list {
        let base = if piece.name.trim().is_empty() {
            "Piece".to_string()
        } else {
            piece.name.trim().to_string()
        };
        let mut name = base.clone();
        let mut serial = 2;
        while !taken.insert(super::write::ascii(&name).to_uppercase()) {
            name = format!("{base} {serial}");
            serial += 1;
        }
        piece.name = name;
    }
    Ok(list)
}

/// A file name stem from a style name: ASCII letters and digits joined by hyphens.
pub fn file_stem(name: &str) -> String {
    let words: Vec<String> = super::write::ascii(name)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        "patterns".into()
    } else {
        words.join("-").chars().take(60).collect()
    }
}

/// `Author:` for files FashionCraft writes: vendor, application and release.
pub fn author() -> String {
    format!("FashionCraft;FashionCraft;{}", env!("CARGO_PKG_VERSION"))
}

/// The date and time now, UTC, as the Style System Text writes them: `dd-mm-yyyy`, `hh:mm`.
pub fn now_utc() -> (String, String) {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Civil date from a day count (Howard Hinnant's days_from_civil, inverted).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        format!("{day:02}-{month:02}-{year:04}"),
        format!("{:02}:{:02}", rest / 3600, rest % 3600 / 60),
    )
}

/// A piece as panel geometry, with what did not come across.
#[derive(Clone, Debug)]
pub struct Converted {
    pub polygon: PolygonPattern,
    pub grain_degrees: f64,
    /// The straight boundary the file's mirror (fold) line lies on: the piece is a half, cut
    /// on the fold along it. The piece itself comes in as drawn.
    pub fold_edge: Option<String>,
    pub size: DVec2,
    pub notes: Vec<String>,
}

/// Material point from a DXF point, with the piece's top-left at the origin.
struct Frame {
    lo: DVec2,
    hi: DVec2,
}
impl Frame {
    fn map(&self, p: DVec2) -> DVec2 {
        DVec2::new(p.x - self.lo.x, self.hi.y - p.y)
    }
}

fn area(points: &[DVec2]) -> f64 {
    crate::garment::domain::area(points)
}

/// The ring in material coordinates, turning the way asked (counter-clockwise for an
/// outline, clockwise for a hole), with its turn flags kept in step.
fn material_ring(ring: &Ring, frame: &Frame, ccw: bool) -> (Vec<DVec2>, Vec<bool>) {
    let mut points: Vec<DVec2> = ring.points.iter().map(|p| frame.map(*p)).collect();
    let mut turns = ring.turns.clone();
    if (area(&points) > 0.) != ccw {
        points.reverse();
        turns.reverse();
    }
    // Start on a turn point so no boundary wraps round the start.
    if let Some(first) = turns.iter().position(|t| *t) {
        points.rotate_left(first);
        turns.rotate_left(first);
    }
    (points, turns)
}

/// Turn points to split on: the ring's own, or with fewer than three, four points a quarter
/// of the way round each from the other.
fn split_points(points: &[DVec2], turns: &[bool]) -> Vec<usize> {
    let marked: Vec<usize> = (0..points.len()).filter(|i| turns[*i]).collect();
    if marked.len() >= 3 {
        return marked;
    }
    let n = points.len();
    let mut lengths = vec![0.];
    for i in 0..n {
        lengths.push(lengths[i] + points[i].distance(points[(i + 1) % n]));
    }
    let total = lengths[n];
    let mut out: Vec<usize> = (0..4)
        .map(|k| {
            let target = total * k as f64 / 4.;
            (0..n)
                .min_by(|a, b| {
                    (lengths[*a] - target)
                        .abs()
                        .total_cmp(&(lengths[*b] - target).abs())
                })
                .unwrap()
        })
        .collect();
    out.dedup();
    if out.len() < 3 {
        return (0..n).collect();
    }
    out
}

/// The tangent at the start of a run of samples: from the parabola through its first three.
fn start_tangent(s: &[DVec2]) -> DVec2 {
    if s.len() < 3 {
        return s[1] - s[0];
    }
    let (t1, t2) = (
        s[0].distance(s[1]),
        s[0].distance(s[1]) + s[1].distance(s[2]),
    );
    if t1 <= 1e-12 || t2 - t1 <= 1e-12 {
        return s[1] - s[0];
    }
    s[0] * (-(t1 + t2) / (t1 * t2)) + s[1] * (t2 / (t1 * (t2 - t1)))
        - s[2] * (t1 / (t2 * (t2 - t1)))
}

/// Largest sample deviation and length difference a refitted cubic may have, metres.
const FIT_ERROR_M: f64 = 0.0001;
const FIT_LENGTH_M: f64 = 0.00002;

/// One boundary rebuilt from the file: where it starts, its cubic handles if it is a curve,
/// the file's own points along it, and whether its start is an original turn point.
struct Boundary {
    start: DVec2,
    curve: Option<[DVec2; 2]>,
    run: Vec<DVec2>,
    turn_start: bool,
}

/// A projected notch along the outline where piecewise curve fitting should avoid placing an
/// interior split point so the notch stays at its exact file position.
struct NotchKeepout {
    at: DVec2,
    clearance: f64,
}

/// Smooth central tangent at an interior sample `run[mid]` (pointing forward along `run`).
/// Returns `None` at a sharp kink (> 30 degrees) so each half uses its own one-sided tangent.
fn smooth_tangent(run: &[DVec2], mid: usize) -> Option<DVec2> {
    let (a, b, c) = (run[mid - 1], run[mid], run[mid + 1]);
    let (u, v) = ((b - a).normalize_or_zero(), (c - b).normalize_or_zero());
    if u.dot(v) < 30f64.to_radians().cos() {
        return None;
    }
    let (h0, h1) = (a.distance(b), b.distance(c));
    if h0 <= 1e-12 || h1 <= 1e-12 {
        return None;
    }
    let t = (c - b) * (h0 / (h1 * (h0 + h1))) + (b - a) * (h1 / (h0 * (h0 + h1)));
    (t.length_squared() > 1e-24).then_some(t)
}

/// Recursively fit a run of samples between two turn points into piecewise cubics within
/// `FIT_ERROR_M` and `FIT_LENGTH_M`, splitting at the sample of largest error (shifted away
/// from notch keepout zones when possible). Falls back to straight segments only at 2 samples.
fn fit_span(
    run: &[DVec2],
    start_dir: DVec2,
    end_dir: DVec2,
    turn_start: bool,
    keepouts: &[NotchKeepout],
    out: &mut Vec<Boundary>,
) {
    if run.len() <= 2 {
        out.push(Boundary {
            start: run[0],
            curve: None,
            run: run.to_vec(),
            turn_start,
        });
        return;
    }
    let run_len = markings::polyline_length(run);
    let chord_len = run[0].distance(*run.last().unwrap());
    let straight_dev = run[1..run.len() - 1]
        .iter()
        .map(|p| super::read::segment_distance(*p, run[0], *run.last().unwrap()))
        .fold(0., f64::max);
    if straight_dev <= 1e-6 && (chord_len - run_len).abs() <= FIT_LENGTH_M {
        out.push(Boundary {
            start: run[0],
            curve: None,
            run: run.to_vec(),
            turn_start,
        });
        return;
    }
    let (c, error, worst) = curvefit::fit_cubic_with_worst(run, start_dir, end_dir);
    let fitted = curves::flatten(c, curves::FLATNESS_M)
        .map(|f| markings::polyline_length(&f))
        .unwrap_or(f64::INFINITY);
    if error <= FIT_ERROR_M && (fitted - run_len).abs() <= FIT_LENGTH_M {
        out.push(Boundary {
            start: run[0],
            curve: Some([c[1], c[2]]),
            run: run.to_vec(),
            turn_start,
        });
        return;
    }
    let clear = |idx: usize| {
        keepouts
            .iter()
            .all(|k| run[idx].distance(k.at) >= k.clearance)
    };
    let mid = if clear(worst) {
        worst
    } else {
        (1..run.len() - 1)
            .filter(|&i| clear(i))
            .min_by_key(|&i| i.abs_diff(worst))
            .unwrap_or(worst)
    };
    let (left_end_dir, right_start_dir) = match smooth_tangent(run, mid) {
        Some(t) => (t, t),
        None => {
            let mut left_back = run[..=mid].to_vec();
            left_back.reverse();
            (-start_tangent(&left_back), start_tangent(&run[mid..]))
        }
    };
    fit_span(
        &run[..=mid],
        start_dir,
        left_end_dir,
        turn_start,
        keepouts,
        out,
    );
    fit_span(&run[mid..], right_start_dir, end_dir, false, keepouts, out);
}

/// The outline as boundaries: each run between split points is fitted as one cubic or
/// recursively split into piecewise cubics within `FIT_ERROR_M` and `FIT_LENGTH_M`.
fn boundaries(points: &[DVec2], splits: &[usize], keepouts: &[NotchKeepout]) -> Vec<Boundary> {
    let n = points.len();
    let mut out = vec![];
    for (k, &start) in splits.iter().enumerate() {
        let end = splits[(k + 1) % splits.len()];
        let count = (end + n - start) % n;
        let count = if count == 0 { n } else { count };
        let run: Vec<DVec2> = (0..=count).map(|j| points[(start + j) % n]).collect();
        if run.len() == 2 {
            out.push(Boundary {
                start: run[0],
                curve: None,
                run,
                turn_start: true,
            });
            continue;
        }
        let mut back: Vec<DVec2> = run.clone();
        back.reverse();
        let run_keepouts: Vec<NotchKeepout> = keepouts
            .iter()
            .filter(|k| {
                run.windows(2)
                    .any(|w| super::read::segment_distance(k.at, w[0], w[1]) <= 0.001)
            })
            .map(|k| NotchKeepout {
                at: k.at,
                clearance: k.clearance,
            })
            .collect();
        fit_span(
            &run,
            start_tangent(&run),
            -start_tangent(&back),
            true,
            &run_keepouts,
            &mut out,
        );
    }
    out
}

/// Project the piece's notches onto the raw outer sew ring so piecewise curve fitting avoids
/// placing interior fit-splits inside a notch's end clearance.
fn notch_keepouts(piece: &Piece, frame: &Frame, outline: &[DVec2]) -> Vec<NotchKeepout> {
    let mut keepouts = vec![];
    for notch in &piece.notches {
        let base = frame.map(notch.base);
        let tip = frame.map(notch.tip);
        let length = base.distance(tip);
        if length <= 1e-6 {
            continue;
        }
        let inward = (tip - base) / length;
        let on_sew = if distance_to(base, outline) < 1e-6 {
            Some(base)
        } else {
            ray_hit(base, inward, &[outline]).map(|t| base + inward * t)
        };
        if let Some(at) = on_sew {
            let kind = match notch.shape {
                NotchShape::V => NotchKind::V,
                _ => NotchKind::Slit,
            };
            let mark = Notch::new(0.5, length.min(MAX_NOTCH_LENGTH_M), kind);
            keepouts.push(NotchKeepout {
                at,
                clearance: markings::end_clearance(&mark) + 0.0005,
            });
        }
    }
    keepouts
}

/// First crossing of the ray `from + t·direction` (t ≥ 0) with any ring, its distance.
fn ray_hit(from: DVec2, direction: DVec2, rings: &[&[DVec2]]) -> Option<f64> {
    let mut best: Option<f64> = None;
    for ring in rings {
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let e = b - a;
            let det = direction.perp_dot(e);
            if det.abs() < 1e-15 {
                continue;
            }
            let t = (a - from).perp_dot(e) / det;
            let u = (a - from).perp_dot(direction) / det;
            if t >= -1e-9 && (-1e-9..=1. + 1e-9).contains(&u) {
                best = Some(best.map_or(t.max(0.), |b: f64| b.min(t.max(0.))));
            }
        }
    }
    best
}

/// The allowance of each boundary, read off the cut rings: the median distance from the
/// midpoints of the file's segments along it, along their outward normals. The file's cut
/// line was drawn round those very segments, so a refitted curve does not shift it.
fn allowances(runs: &[&[DVec2]], cut: &[&[DVec2]]) -> Vec<f64> {
    runs.iter()
        .map(|samples| {
            let mut found: Vec<f64> = samples
                .windows(2)
                .filter_map(|w| {
                    let d = (w[1] - w[0]).normalize_or_zero();
                    let outward = DVec2::new(d.y, -d.x);
                    ray_hit((w[0] + w[1]) * 0.5, outward, cut)
                })
                .collect();
            if found.is_empty() {
                return 0.;
            }
            found.sort_by(f64::total_cmp);
            let median = found[found.len() / 2];
            // Whole hundredths of a millimetre: what a pattern specifies.
            (median * 1e5).round() / 1e5
        })
        .collect()
}

fn distance_to(p: DVec2, ring: &[DVec2]) -> f64 {
    super::read::ring_distance(p, ring)
}

/// How close a grade-rule point must sit to the sew outline to count as an outline grade
/// point directly (metres, 0.05 mm).
pub(crate) const GRADE_SPLIT_TOL_M: f64 = 0.05e-3;

/// Extra margin (metres, 2 mm) added to the mitered local seam allowance when projecting
/// cut-line-only grade points onto their nearest sew vertex, so stray or distant points
/// never snap onto an unrelated vertex.
pub(crate) const CUT_PROJECTION_TOL_M: f64 = 0.002;

/// Same miter-ratio cap as `markings::cutting_contour` (8x local allowance).
const MAX_CUT_MITER_RATIO: f64 = 8.0;

/// Maximum distance from sew-ring vertex `vertex` at which a cut-line-only grade point may
/// still be projected onto that sew vertex: the mitered local seam allowance between `ring`
/// (CCW in material coordinates) and `cut`, plus [`CUT_PROJECTION_TOL_M`] (2 mm).
pub(crate) fn cut_projection_limit(ring: &[DVec2], vertex: usize, cut: &[DVec2]) -> f64 {
    let n = ring.len();
    if n < 3 || cut.len() < 3 {
        return CUT_PROJECTION_TOL_M;
    }
    let prev = ring[(vertex + n - 1) % n];
    let cur = ring[vertex];
    let next = ring[(vertex + 1) % n];
    let seg_allowance = |a: DVec2, b: DVec2| -> f64 {
        let d = (b - a).normalize_or_zero();
        let mid = (a + b) * 0.5;
        let outward = DVec2::new(d.y, -d.x);
        let hit = if d.length_squared() > 0.5 {
            ray_hit(mid, outward, &[cut]).filter(|w| *w <= MAX_ALLOWANCE_M)
        } else {
            None
        };
        hit.unwrap_or_else(|| distance_to(mid, cut))
            .min(MAX_ALLOWANCE_M)
    };
    let w_in = seg_allowance(prev, cur);
    let w_out = seg_allowance(cur, next);
    let d_in = (cur - prev).normalize_or_zero();
    let d_out = (next - cur).normalize_or_zero();
    let miter = if d_in.length_squared() > 0.5 && d_out.length_squared() > 0.5 {
        let n_in = DVec2::new(d_in.y, -d_in.x);
        let n_out = DVec2::new(d_out.y, -d_out.x);
        let cos_half = ((1.0 + n_in.dot(n_out)) * 0.5).max(0.0).sqrt();
        (1.0 / cos_half.max(1.0 / MAX_CUT_MITER_RATIO)).min(MAX_CUT_MITER_RATIO)
    } else {
        1.0
    };
    w_in.max(w_out) * miter + CUT_PROJECTION_TOL_M
}

fn rules_differ(a: i64, b: i64, rules: Option<&RuleTable>) -> bool {
    if a == b {
        return false;
    }
    let Some(table) = rules else {
        return true;
    };
    match (table.rules.get(&a), table.rules.get(&b)) {
        (Some(ga), Some(gb)) => {
            ga.len() != gb.len() || ga.iter().zip(gb).any(|(da, db)| da.distance(*db) > 1e-6)
        }
        _ => true,
    }
}

fn outline_grade_layer_priority(layer: u32) -> u8 {
    match layer {
        super::layer::SEW => 0,
        super::layer::BOUNDARY => 2,
        _ => 1,
    }
}

/// One piece as panel geometry: the sew line as outline, allowances from the cut line,
/// notches placed back on their boundaries, the grain from its line. Without a rule table,
/// outline grade-rule points do not split curves.
pub fn convert(piece: &Piece) -> Result<Converted, String> {
    convert_with_rules(piece, None)
}

/// One piece as panel geometry, splitting outline curves only at turn points and at outline
/// grade-rule points whose rule actually moves in some size of `rules`.
pub fn convert_with_rules(piece: &Piece, rules: Option<&RuleTable>) -> Result<Converted, String> {
    LAST_CONVERT_MESH_BUILDS.with(|c| c.set(0));
    let mut notes = vec![];
    let sew = piece.sew_line();
    let (lo, hi) = sew.points.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let frame = Frame { lo, hi };
    let (mut outline, mut turns) = material_ring(sew, &frame, true);
    if outline.len() < 3 {
        return Err("The outline has fewer than three points".into());
    }
    // Split at outline grade-rule points ONLY when a rule table is provided and the point's
    // rule moves in at least one size. Accept every non-notch, non-internal, non-cutout
    // outline grade layer (matching `grading::dxf::attach`: sew layer 14, legacy layer 5,
    // point layers 2/3/13, and layer 1 whenever it sits on the sew line within
    // `GRADE_SPLIT_TOL_M`). If both layer 14 and layer 1 place a rule at the same sew
    // vertex, layer 14 wins (emitting a note if the two rules differ). Only layer-1 points
    // that lie off the sew line (`> GRADE_SPLIT_TOL_M`) enter `cut_only_candidates`; when
    // no non-layer-1 outline grade rules exist, those candidates project onto the nearest
    // sew vertex only within `cut_projection_limit` (mitered local allowance + 2 mm).
    // Without a `.rul` table, or when a rule has zero growth in all sizes, keep the piecewise
    // cubic fit between turn points and record how many were ignored.
    let cut_outer: Vec<DVec2> = piece.cut.points.iter().map(|p| frame.map(*p)).collect();
    let orig_turns = turns.clone();
    let mut moving_grade_vertices = BTreeSet::new();
    let mut stationary_grade_vertices = BTreeSet::new();
    let mut sew_layer_rules: BTreeMap<usize, i64> = BTreeMap::new();
    let mut outline_rules: BTreeMap<usize, i64> = BTreeMap::new();
    let mut layer1_sew_conflicts = BTreeSet::new();
    let mut has_non_layer1_outline_grade = false;
    let mut cut_only_candidates: Vec<(DVec2, i64)> = vec![];
    let mut grade_order: Vec<usize> = (0..piece.grade_points.len()).collect();
    grade_order.sort_by_key(|&k| outline_grade_layer_priority(piece.grade_points[k].layer));
    for k in grade_order {
        let gp = &piece.grade_points[k];
        if gp.is_notch() || matches!(gp.layer, super::layer::INTERNAL | super::layer::CUTOUTS) {
            continue;
        }
        let at = frame.map(gp.at);
        let nearest = outline
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.distance(at)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let on_sew_ring = nearest.is_some_and(|(_, d)| d <= GRADE_SPLIT_TOL_M)
            || distance_to(at, &outline) <= GRADE_SPLIT_TOL_M;
        if let Some((i, d)) = nearest
            && d <= GRADE_SPLIT_TOL_M
        {
            if gp.layer == super::layer::SEW {
                has_non_layer1_outline_grade = true;
                sew_layer_rules.entry(i).or_insert(gp.rule);
                outline_rules.entry(i).or_insert(gp.rule);
            } else if gp.layer == super::layer::BOUNDARY {
                if let Some(&sew_rule) = sew_layer_rules.get(&i) {
                    if rules_differ(sew_rule, gp.rule, rules) {
                        layer1_sew_conflicts.insert(i);
                    }
                } else {
                    outline_rules.entry(i).or_insert(gp.rule);
                }
            } else {
                has_non_layer1_outline_grade = true;
                outline_rules.entry(i).or_insert(gp.rule);
            }
        } else if on_sew_ring {
            if gp.layer != super::layer::BOUNDARY {
                has_non_layer1_outline_grade = true;
            }
        } else if piece.sew.is_some()
            && (gp.layer == super::layer::BOUNDARY
                || super::read::ring_distance(gp.at, &piece.cut.points) <= GRADE_SPLIT_TOL_M)
        {
            cut_only_candidates.push((at, gp.rule));
        }
    }
    if !has_non_layer1_outline_grade && !cut_only_candidates.is_empty() {
        for (at, rule) in cut_only_candidates {
            if let Some((i, d)) = outline
                .iter()
                .enumerate()
                .map(|(i, p)| (i, p.distance(at)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                && d <= cut_projection_limit(&outline, i, &cut_outer)
            {
                outline_rules.entry(i).or_insert(rule);
            }
        }
    }
    for (&i, &rule) in &outline_rules {
        if orig_turns[i] {
            continue;
        }
        if rules.is_some_and(|table| table.rule_moves(rule)) {
            turns[i] = true;
            moving_grade_vertices.insert(i);
        } else {
            stationary_grade_vertices.insert(i);
        }
    }
    if !layer1_sew_conflicts.is_empty() {
        notes.push(format!(
            "{} outline grade point(s) had different rules on layers 1 and 14; used layer 14",
            layer1_sew_conflicts.len()
        ));
    }
    let ignored_grade_points = stationary_grade_vertices
        .difference(&moving_grade_vertices)
        .count();
    if ignored_grade_points > 0 {
        if rules.is_some() {
            notes.push(format!(
                "{ignored_grade_points} outline grade-rule point(s) did not move in any size; ignored for curve splitting"
            ));
        } else {
            notes.push(format!(
                "{ignored_grade_points} outline grade-rule point(s) ignored for curve splitting (no grade rule table)"
            ));
        }
    }
    if !turns[0]
        && let Some(first) = turns.iter().position(|t| *t)
    {
        outline.rotate_left(first);
        turns.rotate_left(first);
    }
    let splits = split_points(&outline, &turns);
    let keepouts = notch_keepouts(piece, &frame, &outline);
    let rebuilt = boundaries(&outline, &splits, &keepouts);
    let points: Vec<DVec2> = rebuilt.iter().map(|b| b.start).collect();
    if points.len() > 4096 {
        return Err(format!(
            "The outline has {} points; a piece holds at most 4096",
            points.len()
        ));
    }
    let edges: Vec<String> = (0..points.len())
        .map(|i| format!("edge_{}", i + 1))
        .collect();
    let mut polygon = PolygonPattern {
        edges: edges.clone(),
        points: points.clone(),
        subdivisions: 0,
        meshing: None,
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: Default::default(),
    };
    for (name, boundary) in edges.iter().zip(&rebuilt) {
        if let Some(c) = boundary.curve {
            polygon.curves.insert(name.clone(), c);
        }
    }
    // Validate the outer contour immediately using compile's own checks: a self-intersecting
    // or degenerate outline leaves the review as unimportable with the exact reason.
    let outer = polygon.validate_geometry()?;

    // Holes: a cutout's sew line when it has one, else its cut line.
    let cutouts: Vec<Vec<DVec2>> = piece
        .cutouts
        .iter()
        .map(|r| r.points.iter().map(|p| frame.map(*p)).collect())
        .collect();
    let mut hole_cuts: Vec<Option<usize>> = vec![];
    let mut serial = 0;
    for (i, cutout) in piece.cutouts.iter().enumerate() {
        let sew_hole = piece.cutout_sews.iter().find(|s| {
            super::read::ring_distance(cutout.points[0], &s.points) < 1e-9
                || crate::garment::domain::inside(cutout.points[0], &s.points)
        });
        let ring = sew_hole.unwrap_or(cutout);
        let (hole_points, _) = material_ring(ring, &frame, false);
        let hole_edges = (0..hole_points.len())
            .map(|_| {
                serial += 1;
                format!("hole_edge_{serial}")
            })
            .collect();
        polygon.holes.push(Hole {
            points: hole_points,
            edges: hole_edges,
        });
        if let Err(reason) = crate::garment::domain::validate(&polygon, &outer) {
            polygon.holes.pop();
            notes.push(format!("Cutout {} left out: {reason}", i + 1));
            continue;
        }
        hole_cuts.push(sew_hole.map(|_| i));
    }

    // Seam allowances, when there is a sew line apart from the cut line.
    if piece.sew.is_some() {
        let runs: Vec<&[DVec2]> = rebuilt.iter().map(|b| &b.run[..]).collect();
        let widths = allowances(&runs, &[&cut_outer]);
        for (name, width) in edges.iter().zip(widths) {
            if width > MAX_ALLOWANCE_M {
                notes.push(format!(
                    "Seam allowance of {:.1} mm on {name} is over the {:.0} mm limit; left out",
                    width * 1000.,
                    MAX_ALLOWANCE_M * 1000.
                ));
            } else if width >= 0.00001 {
                polygon.seam_allowances.insert(name.clone(), width);
            }
        }
    }
    for (hole, cut) in polygon.holes.clone().iter().zip(&hole_cuts) {
        let Some(i) = cut else { continue };
        let m = hole.points.len();
        let segments: Vec<[DVec2; 2]> = (0..m)
            .map(|k| [hole.points[k], hole.points[(k + 1) % m]])
            .collect();
        let runs: Vec<&[DVec2]> = segments.iter().map(|s| &s[..]).collect();
        let widths = allowances(&runs, &[&cutouts[*i]]);
        for (name, width) in hole.edges.iter().zip(widths) {
            if (0.00001..=MAX_ALLOWANCE_M).contains(&width) {
                polygon.seam_allowances.insert(name.clone(), width);
            }
        }
    }
    if !polygon.seam_allowances.is_empty() {
        match polygon.cutting_contour() {
            Ok(Some(rebuilt)) => {
                let worst = rebuilt
                    .outer
                    .iter()
                    .map(|p| distance_to(*p, &cut_outer))
                    .chain(cut_outer.iter().map(|p| distance_to(*p, &rebuilt.outer)))
                    .fold(0., f64::max);
                if worst > 0.0005 {
                    notes.push(format!(
                        "The cut line is not an even allowance round the sew line: the rebuilt one is up to {:.1} mm from it",
                        worst * 1000.
                    ));
                }
            }
            Ok(None) => {}
            Err(e) => {
                notes.push(format!("Seam allowance left out: {e}"));
                polygon.seam_allowances.clear();
            }
        }
    }

    // Notches: back along the notch line onto the sew line, then onto its boundary.
    let rings: Vec<(String, Vec<DVec2>)> = polygon
        .paths()?
        .into_iter()
        .filter(|(name, _)| polygon.closed_boundary(name).is_some())
        .collect();
    let outer_count = edges.len();
    let project_on = |at: DVec2, samples: &[DVec2]| -> Option<(f64, f64, f64)> {
        let mut walked = 0.;
        let mut best: Option<(f64, f64)> = None;
        for w in samples.windows(2) {
            let d = w[1] - w[0];
            let len = d.length();
            let t = ((at - w[0]).dot(d) / (len * len).max(1e-300)).clamp(0., 1.);
            let gap = at.distance(w[0] + d * t);
            if best.is_none_or(|(g, _)| gap < g) {
                best = Some((gap, walked + len * t));
            }
            walked += len;
        }
        best.map(|(gap, s)| (gap, s / walked.max(1e-300), walked))
    };
    let material_rings: Vec<&[DVec2]> = std::iter::once(&outline[..])
        .chain(polygon.holes.iter().map(|h| &h.points[..]))
        .collect();
    let mut dropped = BTreeMap::<String, usize>::new();
    for notch in &piece.notches {
        let base = frame.map(notch.base);
        let tip = frame.map(notch.tip);
        let length = base.distance(tip);
        if length <= 1e-6 {
            *dropped.entry("zero length".into()).or_default() += 1;
            continue;
        }
        let inward = (tip - base) / length;
        let on_sew = if material_rings.iter().any(|r| distance_to(base, r) < 1e-6) {
            Some(base)
        } else {
            ray_hit(base, inward, &material_rings).map(|t| base + inward * t)
        };
        let Some(at) = on_sew else {
            *dropped
                .entry("does not reach the sew line".into())
                .or_default() += 1;
            continue;
        };
        // The boundary it lies on and how far along.
        let best = rings
            .iter()
            .enumerate()
            .filter_map(|(idx, (name, samples))| {
                project_on(at, samples)
                    .map(|(gap, fraction, total)| (gap, idx, name, fraction, total))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((gap, idx, name, fraction, total)) = best else {
            continue;
        };
        if gap > 0.0005 {
            *dropped
                .entry("does not reach the sew line".into())
                .or_default() += 1;
            continue;
        }
        let kind = match notch.shape {
            NotchShape::V => NotchKind::V,
            NotchShape::Slit => NotchKind::Slit,
            other => {
                notes.push(format!("A {} notch came in as a slit", other.label()));
                NotchKind::Slit
            }
        };
        let depth = length.min(MAX_NOTCH_LENGTH_M);
        let mut placed_edge = name.clone();
        let mut mark = Notch::new(fraction, depth, kind);
        if length > MAX_NOTCH_LENGTH_M {
            notes.push(format!(
                "A notch {:.1} mm deep was shortened to {:.0} mm",
                length * 1000.,
                MAX_NOTCH_LENGTH_M * 1000.
            ));
        }
        if let Err(reason) = markings::validate_notch(&mark, total) {
            // If the notch fell inside end clearance of an interior fit-split (not a file
            // turn point), try placing it on the neighbouring boundary across that split.
            let mut rescued = false;
            if idx < outer_count {
                let clearance = markings::end_clearance(&mark);
                let dist_start = fraction * total;
                let dist_end = (1. - fraction) * total;
                let near_start_split = dist_start < clearance && !rebuilt[idx].turn_start;
                let near_end_split =
                    dist_end < clearance && !rebuilt[(idx + 1) % outer_count].turn_start;
                let neighbor = if near_start_split {
                    Some(((idx + outer_count - 1) % outer_count, false))
                } else if near_end_split {
                    Some(((idx + 1) % outer_count, true))
                } else {
                    None
                };
                if let Some((n_idx, from_start)) = neighbor {
                    let (n_name, n_samples) = &rings[n_idx];
                    if let Some((n_gap, n_frac, n_total)) = project_on(at, n_samples) {
                        let direct = Notch::new(n_frac, depth, kind);
                        if n_gap <= 0.0005 && markings::validate_notch(&direct, n_total).is_ok() {
                            placed_edge = n_name.clone();
                            mark = direct;
                            rescued = true;
                        } else if n_total >= 2. * clearance + 2e-5 {
                            let shifted_at = if from_start {
                                (clearance + 1e-5) / n_total
                            } else {
                                1. - (clearance + 1e-5) / n_total
                            };
                            let shifted = Notch::new(shifted_at, depth, kind);
                            if markings::validate_notch(&shifted, n_total).is_ok() {
                                let placed = curves::arclength_point(n_samples, shifted_at);
                                let moved_mm = placed.distance(at) * 1000.;
                                notes.push(format!(
                                    "A notch near a curve-fit split was moved {moved_mm:.2} mm onto {n_name}"
                                ));
                                placed_edge = n_name.clone();
                                mark = shifted;
                                rescued = true;
                            }
                        }
                    }
                }
            }
            if !rescued {
                *dropped.entry(reason).or_default() += 1;
                continue;
            }
        }
        polygon.notches.entry(placed_edge).or_default().push(mark);
    }
    for (why, count) in dropped {
        notes.push(format!("{count} notch(es) left out: {why}"));
    }
    for list in polygon.notches.values_mut() {
        list.sort_by(|a, b| a.at.total_cmp(&b.at));
    }

    // Internal lines inside the outline; at most 64 points each. Trailing exterior samples
    // within `FIT_BAND_M` (0.30 mm) are clipped at the exact outer/hole boundary hit, and
    // near-touching interior ends (within `INTERNAL_END_TOUCH_M` = 0.15 mm) are forward-extended
    // or orthogonally projected onto the outline/hole rim instead of pulled inward. Cheap
    // per-line validation (`samples()`, `domain::simple`, coarse out-of-bounds check) and an
    // `EdgeGrid`-indexed parallel-corridor pre-filter (`10..100 µm`) run before a single
    // `PolygonPattern::build` pass (falling back to error attribution / divide-and-conquer
    // isolation only when meshing or arrangement validation rejects a line).
    let (outer_lo, outer_hi) = ring_aabb(&outer);
    let mut pre_lines: Vec<(usize, InternalLine, Vec<DVec2>, f64)> = Vec::new();
    for (k, line) in piece.internal.iter().enumerate() {
        let mut points: Vec<DVec2> = line.points.iter().map(|p| frame.map(*p)).collect();
        dedup_consecutive(&mut points, line.closed);
        if !line.closed && points.len() >= 2 {
            clip_or_project_open_line(&mut points, &outer, &outline, &polygon.holes);
            dedup_consecutive(&mut points, false);
        } else if line.closed && points.len() >= 3 {
            clip_closed_shape(&mut points, &outer, &outline, &polygon.holes);
            dedup_consecutive(&mut points, true);
        }
        if points.len() < 2 || (line.closed && points.len() < 3) {
            notes.push(format!(
                "Internal line {} has too few points; left out",
                k + 1
            ));
            continue;
        }
        // An internal line holds at most 64 anchor points.
        let deviation = simplify(&mut points, 64);
        let candidate = InternalLine {
            id: format!("line_{}", k + 1),
            tangents: vec![DVec2::ZERO; points.len()],
            points,
            closed: line.closed,
            group: None,
        };
        let candidate_samples = match candidate.samples() {
            Ok(s) => s,
            Err(reason) => {
                notes.push(format!("Internal line {} left out: {reason}", k + 1));
                continue;
            }
        };
        let simple_slice = if candidate.closed {
            &candidate_samples[..candidate_samples.len().saturating_sub(1)]
        } else {
            &candidate_samples[..]
        };
        if let Err(reason) = domain::simple(simple_slice, candidate.closed) {
            notes.push(format!("Internal line {} left out: {reason}", k + 1));
            continue;
        }
        if sample_strictly_outside_material(
            &candidate_samples,
            &outer,
            outer_lo,
            outer_hi,
            &polygon.holes,
        ) {
            notes.push(format!(
                "Internal line {} left out: The internal line must stay inside the fabric",
                k + 1
            ));
            continue;
        }
        pre_lines.push((k, candidate, candidate_samples, deviation));
    }

    // Build a single sorted-bucket `EdgeGrid` over outer contour, holes, and candidate line
    // segments, then accept candidates in order while rejecting `10..100 µm` parallel corridors
    // and enforcing per-panel line/sample budgets.
    #[derive(Clone, Copy)]
    enum PolySource {
        Outer,
        Hole(usize),
        Line(usize),
    }
    let mut all_segs: Vec<(DVec2, DVec2)> = Vec::new();
    let mut seg_source: Vec<PolySource> = Vec::new();
    let mut seg_local_idx: Vec<usize> = Vec::new();
    for i in 0..outer.len() {
        all_segs.push((outer[i], outer[(i + 1) % outer.len()]));
        seg_source.push(PolySource::Outer);
        seg_local_idx.push(i);
    }
    for (h_idx, hole) in polygon.holes.iter().enumerate() {
        let hm = hole.points.len();
        for i in 0..hm {
            all_segs.push((hole.points[i], hole.points[(i + 1) % hm]));
            seg_source.push(PolySource::Hole(h_idx));
            seg_local_idx.push(i);
        }
    }
    let mut line_seg_ranges: Vec<std::ops::Range<usize>> = Vec::with_capacity(pre_lines.len());
    for (idx, (_, _, samples, _)) in pre_lines.iter().enumerate() {
        let start = all_segs.len();
        for (local_i, w) in samples.windows(2).enumerate() {
            all_segs.push((w[0], w[1]));
            seg_source.push(PolySource::Line(idx));
            seg_local_idx.push(local_i);
        }
        line_seg_ranges.push(start..all_segs.len());
    }
    let grid = EdgeGrid::new(&all_segs, 2.0 * MIN_PARALLEL_CORRIDOR_M);
    let mut accepted = vec![false; pre_lines.len()];
    let mut query_buf: Vec<usize> = Vec::new();
    let pad = DVec2::splat(MIN_PARALLEL_CORRIDOR_M + 1e-9);
    let mut sample_budget =
        outer.len() + polygon.holes.iter().map(|h| h.points.len()).sum::<usize>();
    for idx in 0..pre_lines.len() {
        let (k, ref candidate, ref samples, deviation) = pre_lines[idx];
        if polygon.lines.len() >= MAX_INTERNAL_LINES_PER_PANEL {
            notes.push(format!(
                "Internal line {} left out: At most {} holes and {MAX_INTERNAL_LINES_PER_PANEL} internal lines are supported per panel",
                k + 1,
                domain::MAX_HOLES_PER_PANEL
            ));
            continue;
        }
        if sample_budget.saturating_add(samples.len()) > MAX_PANEL_SAMPLES {
            notes.push(format!(
                "Internal line {} left out: Outline and internal-line sampling budget exceeded",
                k + 1
            ));
            continue;
        }
        let poly_a = PolyRef::line_samples(samples, candidate.closed);
        let mut worst_corridor: Option<f64> = None;
        for (local_idx, s_idx) in line_seg_ranges[idx].clone().enumerate() {
            let (a, b) = all_segs[s_idx];
            let lo = a.min(b) - pad;
            let hi = a.max(b) + pad;
            grid.query_aabb(lo, hi, &mut query_buf);
            for &j in &query_buf {
                let poly_b = match seg_source[j] {
                    PolySource::Outer => PolyRef::ring(&outer),
                    PolySource::Hole(h_idx) => PolyRef::ring(&polygon.holes[h_idx].points),
                    PolySource::Line(other) => {
                        if other == idx || !accepted[other] {
                            continue;
                        }
                        PolyRef::line_samples(&pre_lines[other].2, pre_lines[other].1.closed)
                    }
                };
                let (c, d) = all_segs[j];
                if let Some(gap) = parallel_corridor_gap(a, b, c, d) {
                    if is_diverging_chord_pair(poly_a, local_idx, poly_b, seg_local_idx[j]) {
                        continue;
                    }
                    worst_corridor = Some(worst_corridor.map_or(gap, |g| g.min(gap)));
                }
            }
        }
        if let Some(gap) = worst_corridor {
            notes.push(format!(
                "Internal line {} left out: An internal line is too close ({:.4} mm) to an outline or another line (minimum {:.1} mm)",
                k + 1,
                gap * 1000.,
                MIN_PARALLEL_CORRIDOR_M * 1000.
            ));
            continue;
        }
        accepted[idx] = true;
        sample_budget += samples.len();
        let kept_len = candidate.points.len();
        polygon.lines.push(candidate.clone());
        if deviation > 0. {
            notes.push(format!(
                "Internal line {} simplified to {} points (within {:.2} mm)",
                k + 1,
                kept_len,
                deviation * 1000.
            ));
        }
    }

    let grain_degrees = match piece.grain {
        // A grain line is an axis: the files give it no sense, so it comes back in [0°, 180°).
        Some([a, b]) => {
            let d = b - a;
            let degrees = (-d.y).atan2(d.x).to_degrees().rem_euclid(180.);
            // To a hundredth of a degree: about what rounded coordinates carry.
            let degrees = (degrees * 100.).round() / 100.;
            if degrees >= 180. || degrees == 0. {
                0.
            } else {
                degrees
            }
        }
        None => {
            notes.push("No grain line; the grain is set to 90°".into());
            90.
        }
    };
    let fold_edge = piece.mirror.and_then(|[a, b]| {
        let found = fold_boundary(&polygon, frame.map(a), frame.map(b));
        if found.is_none() {
            notes.push(
                "The mirror (fold) line lies on no straight boundary of the outline; left out"
                    .into(),
            );
        }
        found
    });
    if !piece.drill_holes.is_empty() {
        notes.push(format!(
            "{} drill hole(s) not imported",
            piece.drill_holes.len()
        ));
    }
    if !piece.annotations.is_empty() {
        notes.push(format!(
            "Texts kept as the piece's cutting notes: {}",
            piece.annotations.join(" · ")
        ));
    }
    // Invariant: any piece accepted by `convert` passes both compile's geometry validation
    // and default meshing (25 mm target spacing), so review approval cannot fail on add.
    // `mesh_check.build` already runs `validate_for_build()` and caches the arrangement once
    // on the happy path; arrangement-level rejections of internal lines enter the isolation
    // fallback instead of aborting the whole piece.
    let mut mesh_builds = 0usize;
    let mut mesh_check = polygon.clone();
    mesh_check.meshing = Some(MeshingSettings::default());
    let material = crate::model::Material::default();
    mesh_builds += 1;
    if let Err(mesh_err) = mesh_check.build(&material) {
        if !polygon.lines.is_empty() && !is_candidate_pair_budget_error(&mesh_err) {
            if let Err(err) = isolate_internal_lines(
                &mut polygon,
                &material,
                mesh_err,
                &mut notes,
                &mut mesh_builds,
            ) {
                LAST_CONVERT_MESH_BUILDS.with(|c| c.set(mesh_builds));
                return Err(err);
            }
        } else {
            LAST_CONVERT_MESH_BUILDS.with(|c| c.set(mesh_builds));
            return Err(mesh_err);
        }
    }
    LAST_CONVERT_MESH_BUILDS.with(|c| c.set(mesh_builds));
    Ok(Converted {
        polygon,
        grain_degrees,
        fold_edge,
        size: hi - lo,
        notes,
    })
}

std::thread_local! {
    static LAST_CONVERT_MESH_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Number of `PolygonPattern::build` calls executed by the most recent `convert` /
/// `convert_with_rules` call on the current thread (diagnostic test hook).
#[doc(hidden)]
pub fn last_convert_mesh_builds() -> usize {
    LAST_CONVERT_MESH_BUILDS.with(|c| c.get())
}

/// Near-touching end threshold (0.15 mm) for extending/projecting interior ends onto the
/// outline or a hole rim.
const INTERNAL_END_TOUCH_M: f64 = 0.00015;
/// Exterior tail clipping / curved-outline refit band (0.30 mm, covering `0.1 mm` cubic refit,
/// `0.25 mm` flattening shift, and `25.4 µm` imperial rounding).
const FIT_BAND_M: f64 = 0.0003;
/// Parallel-corridor pre-filter upper bound (0.1 mm = 100 µm) enforced by the DXF importer for
/// non-intersecting corridors above `EPS_SNAP_M` (10 µm).
const MIN_PARALLEL_CORRIDOR_M: f64 = 0.0001;
const ON_BOUNDARY_M: f64 = 1e-12;
const CORRIDOR_ANGLE_DEG: f64 = 15.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MaterialPoint {
    OnBoundary,
    StrictlyInside,
    OutsideOuter,
    InsideHole(usize),
}

fn classify_material_point(p: DVec2, outer: &[DVec2], holes: &[Hole]) -> MaterialPoint {
    if distance_to(p, outer) <= ON_BOUNDARY_M
        || holes
            .iter()
            .any(|h| distance_to(p, &h.points) <= ON_BOUNDARY_M)
    {
        return MaterialPoint::OnBoundary;
    }
    if !domain::inside(p, outer) {
        return MaterialPoint::OutsideOuter;
    }
    if let Some(idx) = holes.iter().position(|h| domain::inside(p, &h.points)) {
        return MaterialPoint::InsideHole(idx);
    }
    MaterialPoint::StrictlyInside
}

fn ring_aabb(ring: &[DVec2]) -> (DVec2, DVec2) {
    let mut lo = DVec2::splat(f64::INFINITY);
    let mut hi = DVec2::splat(f64::NEG_INFINITY);
    for &p in ring {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (lo, hi)
}

fn closest_point_on_ring(p: DVec2, ring: &[DVec2]) -> (f64, DVec2) {
    let m = ring.len();
    let mut best_d = f64::INFINITY;
    let mut best_q = p;
    for i in 0..m {
        let a = ring[i];
        let b = ring[(i + 1) % m];
        let d = b - a;
        let len_sq = d.length_squared();
        let t = if len_sq > 0.0 {
            ((p - a).dot(d) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = a + d * t;
        let dist = p.distance(q);
        if dist < best_d {
            best_d = dist;
            best_q = q;
        }
    }
    (best_d, best_q)
}

/// Exact intersections of segment `a -> b` with edges of `ring`, sorted by parameter `t in [0, 1]`
/// and deduplicated within `1e-9 m` along `a -> b`.
fn segment_ring_crossings(a: DVec2, b: DVec2, ring: &[DVec2]) -> Vec<(f64, DVec2)> {
    let ab = b - a;
    let ab_len_sq = ab.length_squared();
    if ab_len_sq <= 1e-30 {
        return Vec::new();
    }
    let ab_len = ab_len_sq.sqrt();
    let m = ring.len();
    let mut hits: Vec<(f64, DVec2)> = Vec::new();
    for i in 0..m {
        let c = ring[i];
        let d = ring[(i + 1) % m];
        let cd = d - c;
        let det = ab.perp_dot(cd);
        if det.abs() >= 1e-15 {
            let ac = c - a;
            let t = ac.perp_dot(cd) / det;
            let u = ac.perp_dot(ab) / det;
            if (-1e-11..=1.0 + 1e-11).contains(&t) && (-1e-11..=1.0 + 1e-11).contains(&u) {
                let tc = t.clamp(0.0, 1.0);
                let uc = u.clamp(0.0, 1.0);
                hits.push((tc, c + cd * uc));
            }
        } else {
            // Nearly collinear segment: check endpoint projections onto `a -> b`.
            let cd_len = cd.length();
            if cd_len > 1e-12 && ab.perp_dot(c - a).abs() / ab_len <= 1e-11 {
                for &pt in &[c, d] {
                    let t = (pt - a).dot(ab) / ab_len_sq;
                    if (-1e-11..=1.0 + 1e-11).contains(&t) {
                        hits.push((t.clamp(0.0, 1.0), pt));
                    }
                }
            }
        }
    }
    hits.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut dedup: Vec<(f64, DVec2)> = Vec::with_capacity(hits.len());
    for (t, q) in hits {
        if dedup
            .last()
            .is_some_and(|&(pt, pq)| (t - pt) * ab_len <= 1e-9 || q.distance(pq) <= 1e-9)
        {
            continue;
        }
        dedup.push((t, q));
    }
    dedup
}

/// Deduplicated sorted crossings of segment `a -> b` with `outer` and all `holes`.
fn segment_all_ring_crossings(
    a: DVec2,
    b: DVec2,
    outer: &[DVec2],
    holes: &[Hole],
) -> Vec<(f64, DVec2)> {
    let ab_len = a.distance(b);
    if ab_len <= 1e-15 {
        return Vec::new();
    }
    let mut hits = segment_ring_crossings(a, b, outer);
    for hole in holes {
        hits.extend(segment_ring_crossings(a, b, &hole.points));
    }
    hits.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut dedup: Vec<(f64, DVec2)> = Vec::with_capacity(hits.len());
    for (t, q) in hits {
        if dedup
            .last()
            .is_some_and(|&(pt, pq)| (t - pt) * ab_len <= 1e-9 || q.distance(pq) <= 1e-9)
        {
            continue;
        }
        dedup.push((t, q));
    }
    dedup
}

fn is_in_fabric(state: MaterialPoint) -> bool {
    matches!(
        state,
        MaterialPoint::OnBoundary | MaterialPoint::StrictlyInside
    )
}

/// Returns `true` if any open sub-interval of `a -> b` (partitioned by all boundary crossings)
/// lies inside or on the boundary of the material domain.
fn segment_enters_fabric(a: DVec2, b: DVec2, outer: &[DVec2], holes: &[Hole]) -> bool {
    let ab_len = a.distance(b);
    if ab_len <= 1e-15 {
        return false;
    }
    let hits = segment_all_ring_crossings(a, b, outer, holes);
    let mut ts: Vec<f64> = Vec::with_capacity(hits.len() + 2);
    ts.push(0.0);
    let mut last_t = 0.0;
    for (t, _) in hits {
        if (t - last_t) * ab_len > 1e-9 {
            ts.push(t);
            last_t = t;
        }
    }
    if (1.0 - last_t) * ab_len > 1e-9 {
        ts.push(1.0);
    }
    for w in ts.windows(2) {
        let mid = a.lerp(b, 0.5 * (w[0] + w[1]));
        if is_in_fabric(classify_material_point(mid, outer, holes)) {
            return true;
        }
    }
    false
}

/// Find the unique entry crossing nearest `a` where segment `a -> b` enters the fabric from
/// exterior region `state_a` (`OutsideOuter` or `InsideHole`).
///
/// Rejects (`None`) any segment that exits fabric and re-enters within `a -> b` (e.g., across a
/// concave bay, curved valley, or concave hole) so such lines are never silently truncated into
/// fragments. When `allow_far_exit` is `true` (`b` is also outside fabric, as on a 2-point line
/// protruding within `FIT_BAND_M` at both ends), permits a single trailing exterior sub-interval
/// ending at `b`.
fn single_entry_crossing(
    a: DVec2,
    b: DVec2,
    state_a: MaterialPoint,
    outer: &[DVec2],
    holes: &[Hole],
    allow_far_exit: bool,
    has_following_vertices: bool,
) -> Option<DVec2> {
    let target_ring: &[DVec2] = match state_a {
        MaterialPoint::OutsideOuter => outer,
        MaterialPoint::InsideHole(h_idx) => &holes[h_idx].points,
        _ => return None,
    };
    let ab_len = a.distance(b);
    if ab_len <= 1e-15 {
        return None;
    }
    let hits = segment_all_ring_crossings(a, b, outer, holes);
    let &(t0, q0) = hits.first()?;
    if distance_to(q0, target_ring) > 1e-9 {
        return None;
    }

    let mut ts: Vec<f64> = Vec::with_capacity(hits.len() + 1);
    let mut last_t = t0;
    for &(t, _) in &hits {
        ts.push(t);
        last_t = t;
    }
    if (1.0 - last_t) * ab_len > 1e-9 {
        ts.push(1.0);
    }

    if ts.len() == 1 {
        // Segment stays outside until touching `target_ring` right at `b`. Only clip when more
        // vertices follow `b` (never turning a pure exterior 2-point stub into a clipped hit).
        if !allow_far_exit && has_following_vertices && hits.len() == 1 && q0.distance(b) <= 1e-9 {
            return Some(q0);
        }
        return None;
    }

    let num_intervals = ts.len() - 1;
    let mut interval_in = Vec::with_capacity(num_intervals);
    for w in ts.windows(2) {
        let mid = a.lerp(b, 0.5 * (w[0] + w[1]));
        interval_in.push(is_in_fabric(classify_material_point(mid, outer, holes)));
    }
    // Must actually enter fabric at `t0` (not merely graze the boundary while staying outside).
    if !interval_in[0] {
        return None;
    }
    if allow_far_exit {
        // Every interval before the final one must stay in fabric; the final interval may be
        // outside (the far protruding tail) or in fabric (when `b` sits within 1e-9 m of a rim).
        if interval_in[..num_intervals - 1]
            .iter()
            .any(|&inside| !inside)
        {
            return None;
        }
    } else if interval_in.iter().any(|&inside| !inside) {
        return None;
    }
    Some(q0)
}

fn is_double_back(a: DVec2, b: DVec2, c: DVec2) -> bool {
    domain::is_double_back(a, b, c)
}

fn segment_is_corridor_with_rings(a: DVec2, b: DVec2, outer: &[DVec2], holes: &[Hole]) -> bool {
    let check_ring = |ring: &[DVec2]| -> bool {
        let m = ring.len();
        for i in 0..m {
            if parallel_corridor_gap(a, b, ring[i], ring[(i + 1) % m]).is_some() {
                return true;
            }
        }
        false
    };
    check_ring(outer) || holes.iter().any(|h| check_ring(&h.points))
}

/// Check whether a ray starting at `q` along `seg_dir` meets any incident edge of `ring` at `q`
/// at a non-collinear angle below `MIN_JUNCTION_ANGLE_DEG`.
fn ray_violates_ring_angle(q: DVec2, seg_end: DVec2, ring: &[DVec2]) -> bool {
    let seg_vec = seg_end - q;
    let seg_len = seg_vec.length();
    if seg_len <= 1e-12 {
        return true;
    }
    let m = ring.len();
    for i in 0..m {
        let a = ring[i];
        let b = ring[(i + 1) % m];
        if super::read::segment_distance(q, a, b) > 1e-9 {
            continue;
        }
        for target in [a, b] {
            let edge_vec = target - q;
            let edge_len = edge_vec.length();
            if edge_len <= 1e-12 {
                continue;
            }
            let perp = seg_vec.perp_dot(edge_vec).abs() / edge_len;
            let along = seg_vec.dot(edge_vec) / edge_len;
            if perp <= 1e-12 && along > 0.0 {
                continue;
            }
            let deg = seg_vec
                .perp_dot(edge_vec)
                .abs()
                .atan2(seg_vec.dot(edge_vec))
                .to_degrees();
            if deg < MIN_JUNCTION_ANGLE_DEG {
                return true;
            }
        }
    }
    false
}

/// Returns `true` when segment `(p0, p1)` runs nearly parallel (`< MIN_JUNCTION_ANGLE_DEG`) to the
/// closest edge of `ring` at `q`.
fn segment_nearly_parallel_at_ring(p0: DVec2, p1: DVec2, q: DVec2, ring: &[DVec2]) -> bool {
    let u = p1 - p0;
    let lu = u.length();
    if lu <= 1e-12 {
        return true;
    }
    let u_hat = u / lu;
    let sin_floor = MIN_JUNCTION_ANGLE_DEG.to_radians().sin();
    let m = ring.len();
    for i in 0..m {
        let a = ring[i];
        let b = ring[(i + 1) % m];
        if super::read::segment_distance(q, a, b) > 1e-9 {
            continue;
        }
        let e = b - a;
        let le = e.length();
        if le > 1e-12 && u_hat.perp_dot(e / le).abs() < sin_floor {
            return true;
        }
    }
    false
}

fn dedup_consecutive(points: &mut Vec<DVec2>, closed: bool) {
    if points.len() < 2 {
        return;
    }
    let mut clean = vec![points[0]];
    for &p in &points[1..] {
        if let Some(&last) = clean.last()
            && p.distance(last) >= 1e-6
        {
            clean.push(p);
        }
    }
    if closed && clean.len() > 2 && clean.last().is_some_and(|&l| clean[0].distance(l) < 1e-6) {
        clean.pop();
    }
    *points = clean;
}

fn clip_or_project_open_start(
    points: &mut Vec<DVec2>,
    outer: &[DVec2],
    outline: &[DVec2],
    holes: &[Hole],
) {
    if points.len() < 2 {
        return;
    }
    let in_band_for = |p: DVec2, state: MaterialPoint| -> bool {
        match state {
            MaterialPoint::OutsideOuter => {
                distance_to(p, outer) <= FIT_BAND_M
                    || distance_to(p, outline) <= INTERNAL_END_TOUCH_M
            }
            MaterialPoint::InsideHole(h_idx) => distance_to(p, &holes[h_idx].points) <= FIT_BAND_M,
            _ => false,
        }
    };
    let state0 = classify_material_point(points[0], outer, holes);
    match state0 {
        MaterialPoint::OnBoundary => {}
        MaterialPoint::OutsideOuter | MaterialPoint::InsideHole(_) => {
            let any_in = points
                .iter()
                .any(|&p| is_in_fabric(classify_material_point(p, outer, holes)));
            if any_in {
                let mut i = 0usize;
                while i < points.len()
                    && classify_material_point(points[i], outer, holes) == state0
                    && in_band_for(points[i], state0)
                {
                    if i > 0 {
                        let mid = points[i - 1].lerp(points[i], 0.5);
                        if !in_band_for(mid, state0)
                            || segment_enters_fabric(points[i - 1], points[i], outer, holes)
                        {
                            return;
                        }
                    }
                    i += 1;
                }
                if i == 0 || i >= points.len() {
                    return;
                }
                if !is_in_fabric(classify_material_point(points[i], outer, holes)) {
                    return;
                }
                let p_out = points[i - 1];
                let p_in = points[i];
                if let Some(p_hit) = single_entry_crossing(
                    p_out,
                    p_in,
                    state0,
                    outer,
                    holes,
                    false,
                    i + 1 < points.len(),
                ) {
                    replace_clipped_start(points, i, p_hit);
                }
            } else {
                // No vertex sits inside/on-boundary (e.g., 2-point line with both ends outside
                // `outer`, or outer-to-hole span). Find the unique spanning segment entering
                // fabric, clip its start to `p_hit` (`OnBoundary`), and let the reverse pass clip
                // the far end cleanly.
                let mut k = 0usize;
                while k + 1 < points.len() {
                    if classify_material_point(points[k], outer, holes) != state0
                        || !in_band_for(points[k], state0)
                    {
                        return;
                    }
                    if !segment_enters_fabric(points[k], points[k + 1], outer, holes) {
                        let mid = points[k].lerp(points[k + 1], 0.5);
                        if !in_band_for(mid, state0) {
                            return;
                        }
                        k += 1;
                        continue;
                    }
                    let state_end = classify_material_point(points[k + 1], outer, holes);
                    if !matches!(
                        state_end,
                        MaterialPoint::OutsideOuter | MaterialPoint::InsideHole(_)
                    ) {
                        return;
                    }
                    if !points[k + 1..].iter().all(|&p| {
                        classify_material_point(p, outer, holes) == state_end
                            && in_band_for(p, state_end)
                    }) {
                        return;
                    }
                    if points[k + 1..].windows(2).any(|w| {
                        !in_band_for(w[0].lerp(w[1], 0.5), state_end)
                            || segment_enters_fabric(w[0], w[1], outer, holes)
                    }) {
                        return;
                    }
                    if let Some(p_hit) = single_entry_crossing(
                        points[k],
                        points[k + 1],
                        state0,
                        outer,
                        holes,
                        true,
                        false,
                    ) {
                        replace_clipped_start(points, k + 1, p_hit);
                    }
                    return;
                }
            }
        }
        MaterialPoint::StrictlyInside => {
            let p = points[0];
            let d_outer = distance_to(p, outer);
            let d_raw = distance_to(p, outline);
            let mut target_ring: Option<(f64, &[DVec2])> = None;
            if d_outer <= INTERNAL_END_TOUCH_M
                || (d_raw <= INTERNAL_END_TOUCH_M && d_outer <= FIT_BAND_M)
            {
                target_ring = Some((d_outer, outer));
            }
            for hole in holes {
                let d_hole = distance_to(p, &hole.points);
                if d_hole <= INTERNAL_END_TOUCH_M
                    && target_ring.is_none_or(|(best_d, _)| d_hole < best_d)
                {
                    target_ring = Some((d_hole, hole.points.as_slice()));
                }
            }
            let Some((_, ring)) = target_ring else {
                return;
            };
            // Never project an endpoint of a segment that already forms a 10..100 µm parallel
            // corridor against `outer` or a hole rim: let the corridor pre-filter drop it with
            // its `"too close"` note instead of collapsing it onto the contour or creating a
            // sub-2° wedge.
            if segment_is_corridor_with_rings(points[0], points[1], outer, holes) {
                return;
            }
            // Try forward ray extension first within `FIT_BAND_M` (never reversing direction).
            let dir = (points[0] - points[1]).normalize_or_zero();
            if dir != DVec2::ZERO {
                let all_rings: Vec<&[DVec2]> = std::iter::once(outer)
                    .chain(holes.iter().map(|h| h.points.as_slice()))
                    .collect();
                if let Some(t) = ray_hit(points[0], dir, &all_rings)
                    && t <= FIT_BAND_M
                {
                    let extended = points[0] + dir * t;
                    let hit_ring = all_rings
                        .iter()
                        .copied()
                        .min_by(|r1, r2| {
                            distance_to(extended, r1).total_cmp(&distance_to(extended, r2))
                        })
                        .unwrap_or(ring);
                    if snapped_start_is_simple(points, extended)
                        && !ray_violates_ring_angle(extended, points[1], hit_ring)
                        && !segment_is_corridor_with_rings(extended, points[1], outer, holes)
                    {
                        points[0] = extended;
                        return;
                    }
                }
            }
            // Fall back to orthogonal projection onto the closest point on the qualifying ring
            // only when `q` advances forward past `points[0]` (never pulling backwards past
            // `points[1]`), does not create a self-crossing or double-back, approaches the ring
            // (not parallel to it), and does not create a sub-2° wedge or a parallel corridor.
            let (_, q) = closest_point_on_ring(points[0], ring);
            if (points[0] - points[1]).dot(q - points[0]) <= 0.0
                || !snapped_start_is_simple(points, q)
                || segment_nearly_parallel_at_ring(points[0], points[1], q, ring)
                || ray_violates_ring_angle(q, points[1], ring)
                || segment_is_corridor_with_rings(q, points[1], outer, holes)
            {
                return;
            }
            project_start_to_point(points, q);
        }
    }
}

fn snapped_start_is_simple(points: &[DVec2], new_start: DVec2) -> bool {
    if points.len() < 2 || new_start.distance(points[1]) < 1e-6 {
        return false;
    }
    if points.len() >= 3 && is_double_back(new_start, points[1], points[2]) {
        return false;
    }
    for j in 2..points.len().saturating_sub(1) {
        if segments_intersect_eps(new_start, points[1], points[j], points[j + 1]) {
            return false;
        }
    }
    true
}

fn replace_clipped_start(points: &mut Vec<DVec2>, first_in_idx: usize, p_hit: DVec2) {
    let mut tail: Vec<DVec2> = Vec::with_capacity(points.len() - first_in_idx + 1);
    tail.push(p_hit);
    for &pt in &points[first_in_idx..] {
        if let Some(&last) = tail.last()
            && pt.distance(last) >= 1e-6
        {
            tail.push(pt);
        }
    }
    while tail.len() >= 3 && is_double_back(tail[0], tail[1], tail[2]) {
        tail.remove(1);
    }
    *points = tail;
}

fn project_start_to_point(points: &mut Vec<DVec2>, q: DVec2) {
    if points.len() < 2 {
        return;
    }
    let mut tail: Vec<DVec2> = Vec::with_capacity(points.len());
    tail.push(q);
    for &pt in &points[1..] {
        if let Some(&last) = tail.last()
            && pt.distance(last) >= 1e-6
        {
            tail.push(pt);
        }
    }
    while tail.len() >= 3 && is_double_back(tail[0], tail[1], tail[2]) {
        tail.remove(1);
    }
    *points = tail;
}

fn clip_or_project_open_line(
    points: &mut Vec<DVec2>,
    outer: &[DVec2],
    outline: &[DVec2],
    holes: &[Hole],
) {
    clip_or_project_open_start(points, outer, outline, holes);
    if points.len() < 2 {
        return;
    }
    points.reverse();
    clip_or_project_open_start(points, outer, outline, holes);
    points.reverse();
}

fn clip_closed_shape(points: &mut Vec<DVec2>, outer: &[DVec2], outline: &[DVec2], holes: &[Hole]) {
    let m = points.len();
    if m < 3 {
        return;
    }
    let states: Vec<MaterialPoint> = points
        .iter()
        .map(|&p| classify_material_point(p, outer, holes))
        .collect();
    let is_in =
        |s: MaterialPoint| matches!(s, MaterialPoint::OnBoundary | MaterialPoint::StrictlyInside);
    if states.iter().all(|&s| is_in(s)) {
        return;
    }
    let Some(first_in) = states.iter().position(|&s| is_in(s)) else {
        return;
    };
    // Require every outside vertex to stay within `FIT_BAND_M` of its boundary (or
    // `INTERNAL_END_TOUCH_M` of raw `outline` for `OutsideOuter`); otherwise leave unclipped
    // so genuinely out-of-bounds shapes are rejected.
    for (&p, &s) in points.iter().zip(&states) {
        match s {
            MaterialPoint::OnBoundary | MaterialPoint::StrictlyInside => {}
            MaterialPoint::OutsideOuter => {
                if distance_to(p, outer) > FIT_BAND_M
                    && distance_to(p, outline) > INTERNAL_END_TOUCH_M
                {
                    return;
                }
            }
            MaterialPoint::InsideHole(h_idx) => {
                if distance_to(p, &holes[h_idx].points) > FIT_BAND_M {
                    return;
                }
            }
        }
    }

    let mut rot_pts = Vec::with_capacity(m);
    let mut rot_states = Vec::with_capacity(m);
    for k in 0..m {
        let idx = (first_in + k) % m;
        rot_pts.push(points[idx]);
        rot_states.push(states[idx]);
    }

    let mut out: Vec<DVec2> = Vec::with_capacity(m + 4);
    let mut i = 0usize;
    while i < m {
        if is_in(rot_states[i]) {
            out.push(rot_pts[i]);
            i += 1;
            continue;
        }
        let kind = rot_states[i];
        let start = i;
        while i < m && rot_states[i] == kind {
            i += 1;
        }
        let end = i;
        let next_idx = end % m;
        if !is_in(rot_states[next_idx]) {
            return;
        }
        let ring: &[DVec2] = match kind {
            MaterialPoint::OutsideOuter => outer,
            MaterialPoint::InsideHole(h_idx) => &holes[h_idx].points,
            _ => continue,
        };
        let prev_in = rot_pts[start - 1];
        let next_in = rot_pts[next_idx];
        let Some(p_exit) =
            single_entry_crossing(rot_pts[start], prev_in, kind, outer, holes, false, true)
        else {
            return;
        };
        let Some(p_enter) =
            single_entry_crossing(rot_pts[end - 1], next_in, kind, outer, holes, false, true)
        else {
            return;
        };
        out.push(p_exit);
        if end - start > 1 {
            for &p_out in &rot_pts[start..end] {
                let (_, q) = closest_point_on_ring(p_out, ring);
                out.push(q);
            }
        }
        out.push(p_enter);
    }

    dedup_consecutive(&mut out, true);
    // Collapse any 180° fold-back vertex in cyclic order.
    let mut changed = true;
    while changed && out.len() >= 3 {
        changed = false;
        let len = out.len();
        for idx in 0..len {
            let a = out[(idx + len - 1) % len];
            let b = out[idx];
            let c = out[(idx + 1) % len];
            if is_double_back(a, b, c) {
                out.remove(idx);
                changed = true;
                break;
            }
        }
    }
    *points = out;
}

/// Returns `true` when segment `(q0, q1)` is nearly collinear (`< MIN_JUNCTION_ANGLE_DEG`) with
/// some `outer` or `hole` ring edge with positive overlap (`> 1e-9 m`) and perpendicular distance
/// `<= EPS_SNAP_M` across the overlap — matching `PlanarArrangement::build` Step 3 Case A.
fn segment_collinear_with_boundary(q0: DVec2, q1: DVec2, outer: &[DVec2], holes: &[Hole]) -> bool {
    let s = q1 - q0;
    let len_s = s.length();
    if len_s <= 1e-15 {
        return false;
    }
    let sin_limit = MIN_JUNCTION_ANGLE_DEG.to_radians().sin();
    const MIN_COLLINEAR_OVERLAP_M: f64 = 1e-9;

    let ring_matches = |ring: &[DVec2]| -> bool {
        let n = ring.len();
        for i in 0..n {
            let p0 = ring[i];
            let p1 = ring[(i + 1) % n];
            let r = p1 - p0;
            let len_r = r.length();
            if len_r <= 1e-15 {
                continue;
            }
            let sin_theta = r.perp_dot(s).abs() / (len_r * len_s);
            if sin_theta >= sin_limit {
                continue;
            }
            let dir_hi = r / len_r;
            let u0 = (q0 - p0).dot(dir_hi);
            let u1 = (q1 - p0).dot(dir_hi);
            let s0 = u0.min(u1).max(0.0);
            let s1 = u0.max(u1).min(len_r);
            let du = u1 - u0;
            if s1 - s0 <= MIN_COLLINEAR_OVERLAP_M || du.abs() <= MIN_COLLINEAR_OVERLAP_M {
                continue;
            }
            let alpha0 = ((s0 - u0) / du).clamp(0.0, 1.0);
            let alpha1 = ((s1 - u0) / du).clamp(0.0, 1.0);
            let dist0 = q0.lerp(q1, alpha0).distance(p0 + dir_hi * s0);
            let dist1 = q0.lerp(q1, alpha1).distance(p0 + dir_hi * s1);
            if dist0.max(dist1) <= EPS_SNAP_M {
                return true;
            }
        }
        false
    };

    ring_matches(outer) || holes.iter().any(|h| ring_matches(&h.points))
}

fn sample_strictly_outside_material(
    samples: &[DVec2],
    outer: &[DVec2],
    outer_lo: DVec2,
    outer_hi: DVec2,
    holes: &[Hole],
) -> bool {
    let pad = EPS_SNAP_M;
    for &p in samples {
        if !p.is_finite()
            || p.x < outer_lo.x - pad
            || p.x > outer_hi.x + pad
            || p.y < outer_lo.y - pad
            || p.y > outer_hi.y + pad
        {
            return true;
        }
        if !domain::inside(p, outer) && distance_to(p, outer) > EPS_SNAP_M {
            return true;
        }
        if holes
            .iter()
            .any(|h| domain::inside(p, &h.points) && distance_to(p, &h.points) > EPS_SNAP_M)
        {
            return true;
        }
    }
    // Reject pure exterior `<= 10 µm` stubs before Stage 3:
    // - when no vertex or segment midpoint sits strictly inside fabric while at least one vertex is
    //   strictly outside and another touches the boundary (`any_on_boundary`), drop immediately;
    // - when detached (`!any_on_boundary`), drop unless every segment is nearly collinear
    //   (`< MIN_JUNCTION_ANGLE_DEG`) with an `outer`/`hole` edge within `EPS_SNAP_M` (which
    //   `PlanarArrangement::build` Step 3 intentionally projects onto the boundary).
    let mut any_strictly_inside = false;
    let mut any_on_boundary = false;
    let mut any_outside = false;
    for &p in samples {
        match classify_material_point(p, outer, holes) {
            MaterialPoint::StrictlyInside => any_strictly_inside = true,
            MaterialPoint::OnBoundary => any_on_boundary = true,
            MaterialPoint::OutsideOuter | MaterialPoint::InsideHole(_) => any_outside = true,
        }
    }
    if !any_strictly_inside && any_outside {
        let any_mid_inside = samples.windows(2).any(|w| {
            matches!(
                classify_material_point(w[0].lerp(w[1], 0.5), outer, holes),
                MaterialPoint::StrictlyInside
            )
        });
        if !any_mid_inside {
            if any_on_boundary {
                return true;
            }
            if !samples
                .windows(2)
                .all(|w| segment_collinear_with_boundary(w[0], w[1], outer, holes))
            {
                return true;
            }
        }
    }
    false
}

/// Small tolerance (`0.01 nm`) isolating the `10 µm` / `100 µm` corridor thresholds from 1-ULP
/// floating-point rounding across arbitrary absolute coordinates while keeping `0.01 µm` (`10 nm`)
/// steps distinct.
const CORRIDOR_BAND_TOL_M: f64 = 1e-11;

fn segments_intersect_eps(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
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

fn segment_segment_distance(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> f64 {
    super::read::segment_distance(a, c, d)
        .min(super::read::segment_distance(b, c, d))
        .min(super::read::segment_distance(c, a, b))
        .min(super::read::segment_distance(d, a, b))
}

/// Returns `Some(gap)` when non-intersecting segments `(a, b)` and `(c, d)` form an elongated
/// parallel corridor with clearance strictly inside `(EPS_SNAP_M, MIN_PARALLEL_CORRIDOR_M)`
/// (`10..100 µm`). Crossings, T-junctions, and `<= 10 µm` near-misses return `None`.
/// Evaluated in local coordinates relative to `a` with `CORRIDOR_BAND_TOL_M` so boundary outcomes
/// at `10 µm` and `100 µm` do not depend on absolute panel offsets.
fn parallel_corridor_gap(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Option<f64> {
    if a.min(b).x > c.max(d).x + MIN_PARALLEL_CORRIDOR_M
        || c.min(d).x > a.max(b).x + MIN_PARALLEL_CORRIDOR_M
        || a.min(b).y > c.max(d).y + MIN_PARALLEL_CORRIDOR_M
        || c.min(d).y > a.max(b).y + MIN_PARALLEL_CORRIDOR_M
    {
        return None;
    }
    let a0 = DVec2::ZERO;
    let b0 = b - a;
    let c0 = c - a;
    let d0 = d - a;
    if segments_intersect_eps(a0, b0, c0, d0) {
        return None;
    }
    let gap = segment_segment_distance(a0, b0, c0, d0);
    if gap <= EPS_SNAP_M - CORRIDOR_BAND_TOL_M
        || gap >= MIN_PARALLEL_CORRIDOR_M - CORRIDOR_BAND_TOL_M
    {
        return None;
    }
    let u = b0;
    let v = d0 - c0;
    let lu = u.length();
    let lv = v.length();
    if lu < 1e-12 || lv < 1e-12 {
        return None;
    }
    let u_hat = u / lu;
    let v_hat = v / lv;
    let sin_limit = CORRIDOR_ANGLE_DEG.to_radians().sin();
    if u_hat.perp_dot(v_hat).abs() >= sin_limit {
        return None;
    }
    let tc = c0.dot(u_hat);
    let td = d0.dot(u_hat);
    let lo_u = tc.min(td).max(0.0);
    let hi_u = tc.max(td).min(lu);
    let overlap_u = (hi_u - lo_u).max(0.0);

    let ta = (-c0).dot(v_hat);
    let tb = (b0 - c0).dot(v_hat);
    let lo_v = ta.min(tb).max(0.0);
    let hi_v = ta.max(tb).min(lv);
    let overlap_v = (hi_v - lo_v).max(0.0);

    let in_band = |dist: f64| {
        dist > EPS_SNAP_M - CORRIDOR_BAND_TOL_M
            && dist < MIN_PARALLEL_CORRIDOR_M - CORRIDOR_BAND_TOL_M
    };
    if overlap_u > 1e-6 {
        let d_lo = super::read::segment_distance(u_hat * lo_u, c0, d0);
        let d_hi = super::read::segment_distance(u_hat * hi_u, c0, d0);
        if in_band(d_lo) && in_band(d_hi) {
            return Some(gap);
        }
    }
    if overlap_v > 1e-6 {
        let d_lo = super::read::segment_distance(c0 + v_hat * lo_v, a0, b0);
        let d_hi = super::read::segment_distance(c0 + v_hat * hi_v, a0, b0);
        if in_band(d_lo) && in_band(d_hi) {
            return Some(gap);
        }
    }
    None
}

#[derive(Clone, Copy)]
struct PolyRef<'a> {
    pts: &'a [DVec2],
    wrap: bool,
    seg_count: usize,
}

impl<'a> PolyRef<'a> {
    fn ring(pts: &'a [DVec2]) -> Self {
        Self {
            pts,
            wrap: true,
            seg_count: pts.len(),
        }
    }

    fn line_samples(samples: &'a [DVec2], closed: bool) -> Self {
        Self {
            pts: samples,
            wrap: closed,
            seg_count: samples.len().saturating_sub(1),
        }
    }

    fn seg(&self, i: usize) -> (DVec2, DVec2) {
        (self.pts[i], self.pts[(i + 1) % self.pts.len()])
    }
}

/// Projection interval `[min_proj, max_proj]` along `v_hat` (relative to `c`) spanned by the
/// smoothly continuing stretch of `poly` containing chord `seg_idx`.
fn smooth_projection_span(poly: PolyRef<'_>, seg_idx: usize, c: DVec2, v_hat: DVec2) -> (f64, f64) {
    let (s0, s1) = poly.seg(seg_idx);
    let mut min_p = (s0 - c).dot(v_hat).min((s1 - c).dot(v_hat));
    let mut max_p = (s0 - c).dot(v_hat).max((s1 - c).dot(v_hat));
    let sin_floor = MIN_JUNCTION_ANGLE_DEG.to_radians().sin();

    // Forward smooth continuation.
    let mut cur = seg_idx;
    let mut cur_dir = v_hat;
    for _ in 0..poly.seg_count.saturating_sub(1) {
        let next = if cur + 1 < poly.seg_count {
            cur + 1
        } else if poly.wrap {
            0
        } else {
            break;
        };
        if next == seg_idx {
            break;
        }
        let (p0, p1) = poly.seg(next);
        let d = p1 - p0;
        let ld = d.length();
        if ld < 1e-12 {
            break;
        }
        let d_hat = d / ld;
        if cur_dir.dot(d_hat) <= 0.0
            || cur_dir.perp_dot(d_hat).abs() >= sin_floor
            || v_hat.dot(d_hat) <= 0.5
        {
            break;
        }
        let proj = (p1 - c).dot(v_hat);
        min_p = min_p.min(proj);
        max_p = max_p.max(proj);
        cur = next;
        cur_dir = d_hat;
    }

    // Backward smooth continuation.
    cur = seg_idx;
    cur_dir = v_hat;
    for _ in 0..poly.seg_count.saturating_sub(1) {
        let prev = if cur > 0 {
            cur - 1
        } else if poly.wrap {
            poly.seg_count - 1
        } else {
            break;
        };
        if prev == seg_idx {
            break;
        }
        let (p0, p1) = poly.seg(prev);
        let d = p1 - p0;
        let ld = d.length();
        if ld < 1e-12 {
            break;
        }
        let d_hat = d / ld;
        if cur_dir.dot(d_hat) <= 0.0
            || cur_dir.perp_dot(d_hat).abs() >= sin_floor
            || v_hat.dot(d_hat) <= 0.5
        {
            break;
        }
        let proj = (p0 - c).dot(v_hat);
        min_p = min_p.min(proj);
        max_p = max_p.max(proj);
        cur = prev;
        cur_dir = d_hat;
    }

    (min_p, max_p)
}

/// Checks whether chord `seg_a` of `poly_a` belongs to a smoothly continuing stretch that diverges
/// at `>= MIN_JUNCTION_ANGLE_DEG` (`2.0°`) from chord `seg_b` of `poly_b`, reaching perpendicular
/// distance `>= MIN_PARALLEL_CORRIDOR_M` from `(c, d)`'s supporting line **within** `poly_b`'s
/// smooth-continuation projection along `(c, d)`.
fn diverges_from_other_continuation(
    poly_a: PolyRef<'_>,
    seg_a: usize,
    poly_b: PolyRef<'_>,
    seg_b: usize,
) -> bool {
    if seg_a >= poly_a.seg_count || seg_b >= poly_b.seg_count {
        return false;
    }
    let (a, b) = poly_a.seg(seg_a);
    let (c, d) = poly_b.seg(seg_b);
    let u = b - a;
    let v = d - c;
    let lu = u.length();
    let lv = v.length();
    if lu < 1e-12 || lv < 1e-12 {
        return false;
    }
    let u_hat = u / lu;
    let v_hat = v / lv;
    let sin_floor = MIN_JUNCTION_ANGLE_DEG.to_radians().sin();
    if u_hat.perp_dot(v_hat).abs() < sin_floor {
        return false;
    }
    let (b_min_proj, b_max_proj) = smooth_projection_span(poly_b, seg_b, c, v_hat);
    let threshold = MIN_PARALLEL_CORRIDOR_M - CORRIDOR_BAND_TOL_M;

    let seg_clears_band_in_projection = |p0: DVec2, p1: DVec2| -> bool {
        let t0 = (p0 - c).dot(v_hat);
        let t1 = (p1 - c).dot(v_hat);
        let seg_lo = t0.min(t1);
        let seg_hi = t0.max(t1);
        let ov_lo = seg_lo.max(b_min_proj);
        let ov_hi = seg_hi.min(b_max_proj);
        if ov_lo > ov_hi + 1e-12 {
            return false;
        }
        let dt = t1 - t0;
        let (s_lo, s_hi) = if dt.abs() > 1e-15 {
            (
                ((ov_lo - t0) / dt).clamp(0.0, 1.0),
                ((ov_hi - t0) / dt).clamp(0.0, 1.0),
            )
        } else {
            (0.0, 1.0)
        };
        let q_lo = p0 + (p1 - p0) * s_lo;
        let q_hi = p0 + (p1 - p0) * s_hi;
        let perp_lo = (q_lo - c).perp_dot(v_hat).abs();
        let perp_hi = (q_hi - c).perp_dot(v_hat).abs();
        perp_lo >= threshold || perp_hi >= threshold
    };

    if seg_clears_band_in_projection(a, b) {
        return true;
    }

    // Walk forward along smoothly continuing segments (< 2.0° turn) of `poly_a`.
    let mut cur = seg_a;
    let mut cur_dir = u_hat;
    for _ in 0..poly_a.seg_count.saturating_sub(1) {
        let next = if cur + 1 < poly_a.seg_count {
            cur + 1
        } else if poly_a.wrap {
            0
        } else {
            break;
        };
        if next == seg_a {
            break;
        }
        let (p0, p1) = poly_a.seg(next);
        let nxt = p1 - p0;
        let ln = nxt.length();
        if ln < 1e-12 {
            break;
        }
        let n_hat = nxt / ln;
        if cur_dir.dot(n_hat) <= 0.0 || cur_dir.perp_dot(n_hat).abs() >= sin_floor {
            break;
        }
        cur = next;
        cur_dir = n_hat;
        if seg_clears_band_in_projection(p0, p1) {
            return true;
        }
    }

    // Walk backward along smoothly continuing segments (< 2.0° turn) of `poly_a`.
    cur = seg_a;
    cur_dir = u_hat;
    for _ in 0..poly_a.seg_count.saturating_sub(1) {
        let prev = if cur > 0 {
            cur - 1
        } else if poly_a.wrap {
            poly_a.seg_count - 1
        } else {
            break;
        };
        if prev == seg_a {
            break;
        }
        let (p0, p1) = poly_a.seg(prev);
        let prv = p1 - p0;
        let lp = prv.length();
        if lp < 1e-12 {
            break;
        }
        let p_hat = prv / lp;
        if cur_dir.dot(p_hat) <= 0.0 || cur_dir.perp_dot(p_hat).abs() >= sin_floor {
            break;
        }
        cur = prev;
        cur_dir = p_hat;
        if seg_clears_band_in_projection(p0, p1) {
            return true;
        }
    }

    false
}

/// Symmetric, order-independent diverging-chord exemption: returns `true` when either polyline
/// diverges cleanly out of the `100 µm` band relative to the other's supporting line within their
/// overlapping smooth-continuation projection.
fn is_diverging_chord_pair(
    poly_a: PolyRef<'_>,
    seg_a: usize,
    poly_b: PolyRef<'_>,
    seg_b: usize,
) -> bool {
    diverges_from_other_continuation(poly_a, seg_a, poly_b, seg_b)
        || diverges_from_other_continuation(poly_b, seg_b, poly_a, seg_a)
}

fn line_note_label(id: &str) -> String {
    id.strip_prefix("line_")
        .map(|n| format!("Internal line {n}"))
        .unwrap_or_else(|| format!("Internal line {id}"))
}

/// Extract quoted `'line_<digits>'` IDs from an arrangement/validation error message.
fn quoted_line_ids(err: &str) -> Vec<&str> {
    let mut ids = Vec::new();
    let bytes = err.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end] != b'\'' {
                end += 1;
            }
            if end < bytes.len() {
                let token = &err[start..end];
                if let Some(rest) = token.strip_prefix("line_")
                    && !rest.is_empty()
                    && rest.bytes().all(|b| b.is_ascii_digit())
                {
                    ids.push(token);
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    ids
}

fn is_candidate_pair_budget_error(err: &str) -> bool {
    err.contains("candidate segment-pair budget exceeded")
}

/// Drop failing internal lines via verified arrangement error attribution (never permanently
/// dropping an innocent line quoted in a pairwise error) and divide-and-conquer binary isolation
/// (O(log N) builds per unattributed or multi-error bad line).
fn isolate_internal_lines(
    polygon: &mut PolygonPattern,
    material: &crate::model::Material,
    initial_err: String,
    notes: &mut Vec<String>,
    mesh_builds: &mut usize,
) -> Result<(), String> {
    if is_candidate_pair_budget_error(&initial_err) {
        return Err(initial_err);
    }
    let mut pending = std::mem::take(&mut polygon.lines);
    let mut current_err = initial_err;
    let mut base_verified = false;
    let mut base_trial = polygon.clone();
    base_trial.meshing = Some(MeshingSettings::default());
    base_trial.lines.clear();

    while !pending.is_empty() {
        if is_candidate_pair_budget_error(&current_err) {
            return Err(current_err);
        }
        let quoted = quoted_line_ids(&current_err);
        let mut q_positions: Vec<usize> = quoted
            .iter()
            .filter_map(|&id| pending.iter().position(|l| l.id == id))
            .collect();
        q_positions.sort_unstable();
        q_positions.dedup();
        if q_positions.is_empty() {
            break;
        }
        if q_positions.len() == 1 {
            // Only one internal line is named (e.g. against an outline/hole edge): drop it.
            let pos = q_positions[0];
            let dropped = pending.remove(pos);
            notes.push(format!(
                "{} left out: {current_err}",
                line_note_label(&dropped.id)
            ));
            let mut trial = base_trial.clone();
            trial.lines = pending.clone();
            *mesh_builds += 1;
            match trial.build(material) {
                Ok(_) => {
                    polygon.lines = pending;
                    return Ok(());
                }
                Err(next_err) => {
                    if pending.is_empty() {
                        return Err(next_err);
                    }
                    current_err = next_err;
                    continue;
                }
            }
        }

        // Pairwise/multi-line error: tentatively test removing each quoted candidate (latest
        // first so the common single-conflict case finishes in 1 retry build) without committing
        // any drop until proven safe.
        let mut resolved = false;
        for &pos in q_positions.iter().rev() {
            let mut trial = base_trial.clone();
            trial.lines.reserve(pending.len() - 1);
            trial.lines.extend(pending[..pos].iter().cloned());
            trial.lines.extend(pending[pos + 1..].iter().cloned());
            *mesh_builds += 1;
            if trial.build(material).is_ok() {
                let dropped = pending.remove(pos);
                notes.push(format!(
                    "{} left out: {current_err}",
                    line_note_label(&dropped.id)
                ));
                polygon.lines = pending;
                return Ok(());
            }
        }

        // Multiple errors remain in `pending`. Check each quoted line solo against the bare
        // outline + holes so any line that is invalid on its own is dropped without blaming an
        // innocent valid partner.
        if !base_verified {
            *mesh_builds += 1;
            base_trial.build(material)?;
            base_verified = true;
        }
        let mut solo_bad: Vec<(usize, String)> = Vec::new();
        for &pos in &q_positions {
            let mut solo = base_trial.clone();
            solo.lines.push(pending[pos].clone());
            *mesh_builds += 1;
            if let Err(solo_err) = solo.build(material) {
                if is_candidate_pair_budget_error(&solo_err) {
                    return Err(solo_err);
                }
                solo_bad.push((pos, solo_err));
            }
        }
        if !solo_bad.is_empty() {
            for (pos, solo_err) in solo_bad.into_iter().rev() {
                let dropped = pending.remove(pos);
                notes.push(format!(
                    "{} left out: {solo_err}",
                    line_note_label(&dropped.id)
                ));
            }
            let mut trial = base_trial.clone();
            trial.lines = pending.clone();
            *mesh_builds += 1;
            match trial.build(material) {
                Ok(_) => {
                    polygon.lines = pending;
                    return Ok(());
                }
                Err(next_err) => {
                    if pending.is_empty() {
                        return Err(next_err);
                    }
                    current_err = next_err;
                    resolved = true;
                }
            }
        }
        if !resolved {
            // All quoted candidates are valid solo and other errors coexist in `pending`: fall
            // back to ordered divide-and-conquer binary isolation so earlier valid lines win.
            break;
        }
    }

    // Verify bare outline + holes build without internal lines before isolating lines.
    if !base_verified {
        *mesh_builds += 1;
        base_trial.build(material)?;
    }

    if is_candidate_pair_budget_error(&current_err) {
        return Err(current_err);
    }
    let mut kept: Vec<InternalLine> = Vec::with_capacity(pending.len());
    isolate_batch(
        &base_trial,
        material,
        &mut kept,
        &pending,
        notes,
        mesh_builds,
        Some(current_err),
    )?;
    polygon.lines = kept;
    Ok(())
}

fn isolate_batch(
    base_trial: &PolygonPattern,
    material: &crate::model::Material,
    kept: &mut Vec<InternalLine>,
    batch: &[InternalLine],
    notes: &mut Vec<String>,
    mesh_builds: &mut usize,
    known_err: Option<String>,
) -> Result<(), String> {
    if batch.is_empty() {
        return Ok(());
    }
    let batch_err = match known_err {
        Some(err) => err,
        None => {
            let mut trial = base_trial.clone();
            trial.lines.reserve(kept.len() + batch.len());
            trial.lines.extend(kept.iter().cloned());
            trial.lines.extend(batch.iter().cloned());
            *mesh_builds += 1;
            match trial.build(material) {
                Ok(_) => {
                    kept.extend(batch.iter().cloned());
                    return Ok(());
                }
                Err(err) => err,
            }
        }
    };
    if is_candidate_pair_budget_error(&batch_err) {
        return Err(batch_err);
    }
    if batch.len() == 1 {
        notes.push(format!(
            "{} left out: {batch_err}",
            line_note_label(&batch[0].id)
        ));
        return Ok(());
    }
    let quoted = quoted_line_ids(&batch_err);
    let mut quoted_in_batch: Vec<usize> = quoted
        .iter()
        .filter_map(|&id| batch.iter().position(|l| l.id == id))
        .collect();
    quoted_in_batch.sort_unstable();
    quoted_in_batch.dedup();
    if quoted_in_batch.len() == 1 {
        // Exactly one line inside `batch` is named (the partner, if any, is an outline edge or an
        // already-accepted line in `kept`): safe to drop it directly.
        let pos = quoted_in_batch[0];
        notes.push(format!(
            "{} left out: {batch_err}",
            line_note_label(&batch[pos].id)
        ));
        let mut rest = Vec::with_capacity(batch.len() - 1);
        rest.extend_from_slice(&batch[..pos]);
        rest.extend_from_slice(&batch[pos + 1..]);
        return isolate_batch(base_trial, material, kept, &rest, notes, mesh_builds, None);
    }
    let mid = batch.len() / 2;
    isolate_batch(
        base_trial,
        material,
        kept,
        &batch[..mid],
        notes,
        mesh_builds,
        None,
    )?;
    isolate_batch(
        base_trial,
        material,
        kept,
        &batch[mid..],
        notes,
        mesh_builds,
        None,
    )
}

/// How far, metres, a mirror line's ends and a boundary's ends may be apart and still be the
/// same line.
const FOLD_TOLERANCE_M: f64 = 0.0005;

/// The straight outline boundary that runs from `a` to `b` (either way), when one does.
fn fold_boundary(polygon: &PolygonPattern, a: DVec2, b: DVec2) -> Option<String> {
    let n = polygon.points.len();
    (0..n).find_map(|i| {
        let edge = &polygon.edges[i];
        if polygon.curves.contains_key(edge) {
            return None;
        }
        let (p, q) = (polygon.points[i], polygon.points[(i + 1) % n]);
        let near = |x: DVec2, from: DVec2, to: DVec2| {
            super::read::segment_distance(x, from, to) <= FOLD_TOLERANCE_M
        };
        (near(p, a, b) && near(q, a, b) && near(a, p, q) && near(b, p, q)).then(|| edge.clone())
    })
}

/// Keep at most `limit` points of a path, dropping the ones whose loss bends it least
/// (Douglas–Peucker with a growing tolerance); returns the largest deviation allowed.
fn simplify(points: &mut Vec<DVec2>, limit: usize) -> f64 {
    if points.len() <= limit {
        return 0.;
    }
    fn keep(points: &[DVec2], tolerance: f64, out: &mut Vec<bool>, from: usize, to: usize) {
        let (a, b) = (points[from], points[to]);
        let mut worst = (0., from);
        for (i, p) in points.iter().enumerate().take(to).skip(from + 1) {
            let d = super::read::segment_distance(*p, a, b);
            if d > worst.0 {
                worst = (d, i);
            }
        }
        if worst.0 > tolerance {
            out[worst.1] = true;
            keep(points, tolerance, out, from, worst.1);
            keep(points, tolerance, out, worst.1, to);
        }
    }
    let mut tolerance = 0.00005;
    loop {
        let mut flags = vec![false; points.len()];
        flags[0] = true;
        *flags.last_mut().unwrap() = true;
        keep(points, tolerance, &mut flags, 0, points.len() - 1);
        if flags.iter().filter(|f| **f).count() <= limit {
            let kept = points
                .iter()
                .zip(&flags)
                .filter(|(_, f)| **f)
                .map(|(p, _)| *p)
                .collect();
            *points = kept;
            return tolerance;
        }
        tolerance *= 1.5;
    }
}

/// A piece's cutting data as the file gives it: its quantity, the boundary its mirror line
/// lies on, its category and its other texts as notes, cut to what a panel holds.
fn cutting_of(piece: &Piece, fold_edge: Option<String>) -> CutInfo {
    let max = CutInfo::MAX_COUNT;
    let line = |text: &str, limit: usize| -> String {
        text.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(limit)
            .collect()
    };
    CutInfo {
        right: piece.quantity.right.min(max),
        left: piece.quantity.left.min(max),
        fold_edge,
        category: line(&piece.category, CutInfo::MAX_CATEGORY),
        notes: piece
            .annotations
            .iter()
            .take(CutInfo::MAX_NOTES)
            .map(|n| line(n, CutInfo::MAX_NOTE))
            .collect(),
    }
}

/// Add the chosen pieces as new panels, laid out in a row like the other importers do.
pub fn prepare(
    source: &GarmentTemplate,
    file: &PatternFile,
    selected: &[usize],
    fabric: &str,
    meshing: MeshingSettings,
    origin: DVec3,
) -> Result<Edit, String> {
    prepare_with_rules(source, file, selected, fabric, meshing, origin, None)
}

/// Add the chosen pieces as new panels, splitting outline curves only at moving grade-rule
/// points from `rules` (in addition to turn points).
pub fn prepare_with_rules(
    source: &GarmentTemplate,
    file: &PatternFile,
    selected: &[usize],
    fabric: &str,
    meshing: MeshingSettings,
    origin: DVec3,
    rules: Option<&RuleTable>,
) -> Result<Edit, String> {
    meshing.validate()?;
    if !origin.is_finite() {
        return Err("Import placement must be finite".into());
    }
    let max_panels = crate::garment::template::MAX_PANELS;
    if selected.is_empty() || source.panels.len().saturating_add(selected.len()) > max_panels {
        return Err(format!(
            "Choose at least one piece; the garment supports at most {max_panels} panels"
        ));
    }
    if !source.fabrics.iter().any(|f| f.id == fabric) {
        return Err("Choose an existing fabric".into());
    }
    let mut template = source.clone();
    let board_x = source
        .panels
        .iter()
        .enumerate()
        .map(|(i, p)| authoring::layout(source, i).x + p.pattern.width)
        .fold(0., f64::max)
        + 0.15;
    let mut x = 0.;
    let mut seen = BTreeSet::new();
    let mut selected_id = None;
    for &index in selected {
        if !seen.insert(index) {
            return Err("A piece was selected twice".into());
        }
        let piece = file.pieces.get(index).ok_or("Stale piece selection")?;
        let converted =
            convert_with_rules(piece, rules).map_err(|e| format!("{}: {e}", piece.name))?;
        let mut polygon = converted.polygon;
        polygon.meshing = Some(meshing.clone());
        let mut serial = 1;
        let id = loop {
            let id = format!("dxf_{serial}");
            if !template.panel_id_in_use(&id) {
                break id;
            }
            serial += 1;
        };
        let name: String = if piece.name.trim().is_empty() {
            id.clone()
        } else {
            piece.name.chars().take(80).collect()
        };
        template.panels.push(Panel {
            id: id.clone(),
            name,
            pattern: Pattern {
                width: converted.size.x,
                height: converted.size.y,
                nx: 1,
                ny: 1,
            },
            polygon: Some(polygon),
            fabric: fabric.into(),
            grain_degrees: converted.grain_degrees,
            placement: Placement {
                translation: origin + DVec3::new(x, 0., 0.),
                ..Default::default()
            },
            layout_2d: Some(DVec2::new(board_x + x, 0.)),
            layout_rotation_degrees: 0.,
            pins: vec![],
            pin_points: vec![],
            cutting: cutting_of(piece, converted.fold_edge),
        });
        x += converted.size.x + 0.1;
        selected_id = Some(id);
    }
    template.version = 2;
    let garment = match template.compile() {
        Ok(garment) => garment,
        Err(err) => {
            for panel in &template.panels[source.panels.len()..] {
                if let Err(e) = panel.cutting.validate() {
                    return Err(format!("{}: {e}", panel.name));
                }
                if let Some(polygon) = &panel.polygon
                    && let Some(f) = template.fabrics.iter().find(|f| f.id == panel.fabric)
                {
                    let material = f.properties.bind(panel.grain_degrees);
                    if let Err(e) = polygon.build(&material) {
                        return Err(format!("{}: {e}", panel.name));
                    }
                }
            }
            return Err(err);
        }
    };
    Ok(Edit {
        template,
        garment,
        selected: selected_id,
        reset_simulation: true,
        new_point: None,
        dropped_archived_seams: 0,
    })
}
