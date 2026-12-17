//! A garment in another size: the base panels moved by their grade rules.
//!
//! Grade points move by their growth. A proportional point moves between the grade points
//! before and after it in proportion to the base contour's length, as the rule-table formats
//! describe for points without a rule. A curve's control points follow its ends (at a third
//! and two thirds) and add the curve rule's growth, scaled so the curve's middle moves by
//! exactly that growth. Notches follow their boundary as their rule says. Everything inside
//! the outline (holes, internal lines, graphics, trims, pins, steam) follows the outline's
//! movement by mean value coordinates (Hormann and Floater, "Mean value coordinates for
//! arbitrary planar polygons", ACM TOG 2006), which reproduce the outline's movement on the
//! outline and blend it smoothly inside.
use super::{Grading, NotchMode, PanelRules, SizeGroup};
use crate::garment::{
    GarmentTemplate, curves, domain,
    markings::polyline_length,
    meshing::MeshingSettings,
    planar_arrangement::{EPS_SNAP_M, MIN_JUNCTION_ANGLE_DEG, MIN_METRIC_JUNCTION_ANGLE_DEG},
    polygon::PolygonPattern,
    seam::BoundaryRef,
};
use glam::{DMat2, DVec2};
use std::collections::BTreeMap;

/// Samples taken along a curved boundary to carry its movement inward.
const CURVE_SAMPLES: usize = 12;

/// How the inside of a panel follows its outline in one size: the base outline sampled, and
/// where each sample goes.
#[derive(Clone, Debug, Default)]
pub struct Field {
    base: Vec<DVec2>,
    moved: Vec<DVec2>,
}

impl Field {
    /// A field from outline samples and where each goes, in order round the outline.
    pub fn from_samples(base: Vec<DVec2>, moved: Vec<DVec2>) -> Self {
        assert_eq!(base.len(), moved.len());
        Self { base, moved }
    }
    /// The movement of material point `x`.
    pub fn displacement(&self, x: DVec2) -> DVec2 {
        let n = self.base.len();
        if n == 0 {
            return DVec2::ZERO;
        }
        let d: Vec<DVec2> = self
            .base
            .iter()
            .zip(&self.moved)
            .map(|(a, b)| *b - *a)
            .collect();
        if d.iter().all(|v| *v == d[0]) {
            return d[0];
        }
        let s: Vec<DVec2> = self.base.iter().map(|v| *v - x).collect();
        let r: Vec<f64> = s.iter().map(|v| v.length()).collect();
        if let Some(i) = r.iter().position(|r| *r < 1e-12) {
            return d[i];
        }
        let mut tan = vec![0.; n];
        for i in 0..n {
            let j = (i + 1) % n;
            let area = s[i].perp_dot(s[j]);
            let dot = s[i].dot(s[j]);
            if area.abs() <= 1e-13 * r[i] * r[j] {
                if dot < 0. {
                    // On the outline: between its two samples.
                    let t = r[i] / (r[i] + r[j]);
                    return d[i] * (1. - t) + d[j] * t;
                }
                continue;
            }
            tan[i] = (r[i] * r[j] - dot) / area;
        }
        let mut weights = 0.;
        let mut sum = DVec2::ZERO;
        for i in 0..n {
            let w = (tan[(i + n - 1) % n] + tan[i]) / r[i];
            weights += w;
            sum += d[i] * w;
        }
        if weights.abs() < 1e-12 || !sum.is_finite() {
            let nearest = (0..n).min_by(|a, b| r[*a].total_cmp(&r[*b])).unwrap_or(0);
            return d[nearest];
        }
        sum / weights
    }
    pub fn map(&self, x: DVec2) -> DVec2 {
        x + self.displacement(x)
    }
    /// The same movement followed by a shift of the whole panel.
    fn shifted(mut self, by: DVec2) -> Self {
        if self.base.is_empty() {
            // An empty field moves nothing; a lone sample carries the shift everywhere.
            self.base.push(DVec2::ZERO);
            self.moved.push(DVec2::ZERO);
        }
        for p in &mut self.moved {
            *p += by;
        }
        self
    }
    fn between(base: &PolygonPattern, graded: &PolygonPattern) -> Self {
        let n = base.points.len();
        let mut field = Self::default();
        for i in 0..n {
            let j = (i + 1) % n;
            let curve = |p: &PolygonPattern| p.curves.get(&p.edges[i]).copied();
            match (curve(base), curve(graded)) {
                (Some([a, b]), Some([c, d])) => {
                    let from = [base.points[i], a, b, base.points[j]];
                    let to = [graded.points[i], c, d, graded.points[j]];
                    for k in 0..CURVE_SAMPLES {
                        let t = k as f64 / CURVE_SAMPLES as f64;
                        field.base.push(curves::cubic(from, t));
                        field.moved.push(curves::cubic(to, t));
                    }
                }
                _ => {
                    field.base.push(base.points[i]);
                    field.moved.push(graded.points[i]);
                }
            }
        }
        field
    }
}

/// One panel in one size.
#[derive(Clone, Debug)]
pub struct GradedPanel {
    pub polygon: PolygonPattern,
    pub field: Field,
    /// Why the size's outline is not usable (a crossing, a notch off its boundary), when so.
    pub problem: Option<String>,
}

/// Length of each outline boundary of the base polygon, as flattened.
fn edge_lengths(poly: &PolygonPattern) -> Result<Vec<f64>, String> {
    (0..poly.points.len())
        .map(|i| poly.edge_points(i).map(|p| polyline_length(&p)))
        .collect()
}

/// The growth of every contour point of `poly` in `size`.
pub fn point_deltas(
    poly: &PolygonPattern,
    rules: Option<&PanelRules>,
    group: &SizeGroup,
    size: &str,
) -> Result<Vec<DVec2>, String> {
    let n = poly.points.len();
    if group.is_base(size) {
        return Ok(vec![DVec2::ZERO; n]);
    }
    let grade: Vec<bool> = poly
        .edges
        .iter()
        .map(|e| rules.is_none_or(|r| !r.proportional.contains(e)))
        .collect();
    let own: Vec<DVec2> = poly
        .edges
        .iter()
        .map(|e| {
            rules
                .and_then(|r| r.points.get(e))
                .map_or(DVec2::ZERO, |rule| rule.delta(group, size))
        })
        .collect();
    if !grade.iter().any(|g| *g) {
        return Ok(vec![DVec2::ZERO; n]);
    }
    let lengths = edge_lengths(poly)?;
    Ok((0..n)
        .map(|i| {
            if grade[i] {
                return own[i];
            }
            let (mut p, mut back) = (i, 0.);
            loop {
                p = (p + n - 1) % n;
                back += lengths[p];
                if grade[p] {
                    break;
                }
            }
            let (mut q, mut ahead) = (i, 0.);
            loop {
                ahead += lengths[q];
                q = (q + 1) % n;
                if grade[q] {
                    break;
                }
            }
            let t = if back + ahead > 0. {
                back / (back + ahead)
            } else {
                0.5
            };
            own[p] * (1. - t) + own[q] * t
        })
        .collect())
}

/// Where a notch at share `at` of a boundary `base_len` long goes on the same boundary
/// `len` long in another size.
pub fn notch_at(at: f64, base_len: f64, len: f64, mode: NotchMode, extra: f64) -> Option<f64> {
    if len <= 0. || !len.is_finite() {
        return None;
    }
    let value = match mode {
        NotchMode::Proportional => at + extra / len,
        NotchMode::FromStart => (at * base_len + extra) / len,
        NotchMode::FromEnd => 1. - ((1. - at) * base_len + extra) / len,
    };
    (value.is_finite() && value > 0. && value < 1.).then_some(value)
}

/// `poly` in `size`: its rules applied, the inside carried along, and the outline checked.
pub fn grade_polygon(
    poly: &PolygonPattern,
    rules: Option<&PanelRules>,
    group: &SizeGroup,
    size: &str,
) -> Result<GradedPanel, String> {
    poly.validate_outer_structure()?;
    let n = poly.points.len();
    let deltas = point_deltas(poly, rules, group, size)?;
    let mut out = poly.clone();
    for (p, d) in out.points.iter_mut().zip(&deltas) {
        *p += *d;
    }
    for i in 0..n {
        let edge = &poly.edges[i];
        let Some([c, d]) = poly.curves.get(edge) else {
            continue;
        };
        let j = (i + 1) % n;
        let bump = rules
            .and_then(|r| r.curves.get(edge))
            .map_or(DVec2::ZERO, |r| r.delta(group, size))
            * (4. / 3.);
        out.curves.insert(
            edge.clone(),
            [
                *c + deltas[i] * (2. / 3.) + deltas[j] * (1. / 3.) + bump,
                *d + deltas[i] * (1. / 3.) + deltas[j] * (2. / 3.) + bump,
            ],
        );
    }
    let field = Field::between(poly, &out);
    for hole in &mut out.holes {
        for p in &mut hole.points {
            *p = field.map(*p);
        }
        for edge in &hole.edges {
            if let Some(controls) = out.curves.get_mut(edge) {
                for c in controls {
                    *c = field.map(*c);
                }
            }
        }
    }
    if !group.is_base(size) && !out.lines.is_empty() {
        grade_internal_lines(poly, &mut out, &field)?;
    }
    // A required length is a base-size specification.
    out.target_lengths.clear();
    let mut problem = None;
    let shape = out_shape(&out);
    for (edge, list) in &mut out.notches {
        let (Some(from), Some(to)) = (poly.closed_boundary(edge), shape.closed_boundary(edge))
        else {
            continue;
        };
        let (base_len, len) = (polyline_length(&from), polyline_length(&to));
        for notch in list.iter_mut() {
            let rule = rules.and_then(|r| r.notch(edge, notch.at));
            let mode = rule.map_or(NotchMode::Proportional, |r| r.mode);
            let extra = rule
                .and_then(|r| r.deltas.get(size))
                .copied()
                .filter(|_| !group.is_base(size))
                .unwrap_or(0.);
            match notch_at(notch.at, base_len, len, mode, extra) {
                Some(at) => notch.at = at,
                None => {
                    problem
                        .get_or_insert_with(|| format!("a notch on {edge} falls off its boundary"));
                }
            }
        }
    }
    if problem.is_none() {
        problem = check(&out).err();
    }
    Ok(GradedPanel {
        polygon: out,
        field,
        problem,
    })
}

/// The polygon without its notches, to measure boundaries while the notches are rewritten.
fn out_shape(p: &PolygonPattern) -> PolygonPattern {
    PolygonPattern {
        notches: BTreeMap::new(),
        ..p.clone()
    }
}

#[derive(Clone, Copy, Debug)]
enum AnchorPin {
    OuterCorner(usize),
    OuterEdge { edge: usize, u: f64 },
    HoleSegment { hole: usize, seg: usize },
    Interior,
}

fn project_onto_segment(p: DVec2, a: DVec2, b: DVec2) -> (f64, f64) {
    let d = b - a;
    let len_sq = d.length_squared();
    let t = if len_sq > 0.0 {
        ((p - a).dot(d) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let proj = a + d * t;
    (p.distance(proj), t)
}

/// Closest distance and cumulative arclength along flattened polyline `pts`.
fn project_onto_polyline(p: DVec2, pts: &[DVec2]) -> (f64, f64) {
    let mut best_dist = f64::INFINITY;
    let mut best_s = 0.0;
    let mut acc = 0.0;
    for pair in pts.windows(2) {
        let seg_len = pair[0].distance(pair[1]);
        let (dist, t) = project_onto_segment(p, pair[0], pair[1]);
        if dist < best_dist {
            best_dist = dist;
            best_s = acc + t * seg_len;
        }
        acc += seg_len;
    }
    (best_dist, best_s)
}

fn cubic_derivative(c: [DVec2; 4], t: f64) -> DVec2 {
    let omt = 1.0 - t;
    3.0 * omt * omt * (c[1] - c[0]) + 6.0 * omt * t * (c[2] - c[1]) + 3.0 * t * t * (c[3] - c[2])
}

/// Find the cubic parameter `tau in [0, 1]` minimizing `|B(tau) - p|`, pinning endpoints cleanly.
fn closest_cubic_param(c: [DVec2; 4], p: DVec2, hint_u: f64) -> f64 {
    if hint_u <= 1e-12 {
        return 0.0;
    }
    if hint_u >= 1.0 - 1e-12 {
        return 1.0;
    }
    const STEPS: usize = 64;
    let mut best_i = 0usize;
    let mut best_d2 = f64::INFINITY;
    for i in 0..=STEPS {
        let t = i as f64 / STEPS as f64;
        let d2 = curves::cubic(c, t).distance_squared(p);
        if d2 < best_d2 {
            best_d2 = d2;
            best_i = i;
        }
    }
    let mut lo = best_i.saturating_sub(1) as f64 / STEPS as f64;
    let mut hi = (best_i + 1).min(STEPS) as f64 / STEPS as f64;
    let inv_phi = 0.5 * (5.0_f64.sqrt() - 1.0);
    let mut x1 = hi - inv_phi * (hi - lo);
    let mut x2 = lo + inv_phi * (hi - lo);
    let mut f1 = curves::cubic(c, x1).distance_squared(p);
    let mut f2 = curves::cubic(c, x2).distance_squared(p);
    for _ in 0..50 {
        if f1 < f2 {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - inv_phi * (hi - lo);
            f1 = curves::cubic(c, x1).distance_squared(p);
        } else {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + inv_phi * (hi - lo);
            f2 = curves::cubic(c, x2).distance_squared(p);
        }
    }
    0.5 * (lo + hi)
}

/// Unit tangent of the flattened chord containing normalized arclength `u in [0, 1]`.
fn polyline_unit_tangent(pts: &[DVec2], u: f64) -> DVec2 {
    if pts.len() < 2 {
        return DVec2::X;
    }
    let total = polyline_length(pts);
    let target = total * u.clamp(0.0, 1.0);
    let mut acc = 0.0;
    let mut last_dir = DVec2::X;
    for pair in pts.windows(2) {
        let d = pair[1] - pair[0];
        let len = d.length();
        if len > 1e-15 {
            last_dir = d / len;
            if target <= acc + len {
                return last_dir;
            }
        }
        acc += len;
    }
    last_dir
}

/// Local 2x2 Jacobian of `field.map` at `p`, preferring interior finite-difference samples.
fn field_jacobian(field: &Field, p: DVec2, base_outer: &[DVec2]) -> DMat2 {
    let h = 1e-4;
    let col = |axis: DVec2| -> DVec2 {
        let plus = p + axis * h;
        let minus = p - axis * h;
        let in_plus = domain::inside(plus, base_outer);
        let in_minus = domain::inside(minus, base_outer);
        if in_plus && in_minus {
            (field.map(plus) - field.map(minus)) / (2.0 * h)
        } else if in_plus {
            (field.map(plus) - field.map(p)) / h
        } else if in_minus {
            (field.map(p) - field.map(minus)) / h
        } else {
            (field.map(plus) - field.map(minus)) / (2.0 * h)
        }
    };
    DMat2::from_cols(col(DVec2::X), col(DVec2::Y))
}

/// One-sided inward 2x2 Jacobian of `field.map` at an outer corner `p` using two inward directions.
fn corner_inward_jacobian(
    field: &Field,
    p: DVec2,
    prev_edge: &[DVec2],
    next_edge: &[DVec2],
    base_outer: &[DVec2],
) -> DMat2 {
    let h = 1e-4;
    let d_next = polyline_unit_tangent(next_edge, 0.0);
    let d_prev = -polyline_unit_tangent(prev_edge, 1.0);
    let n_next = DVec2::new(-d_next.y, d_next.x);
    let n_prev = DVec2::new(d_prev.y, -d_prev.x);
    let bisector = (n_next + n_prev).normalize_or_zero();

    // Try two well-conditioned inward directions inside the panel.
    let candidates = [
        (d_next + n_next * 0.5).normalize_or_zero(),
        (d_prev + n_prev * 0.5).normalize_or_zero(),
        bisector,
        n_next,
        n_prev,
        (bisector + d_next * 0.5).normalize_or_zero(),
        (bisector + d_prev * 0.5).normalize_or_zero(),
    ];
    let mut picked: Vec<DVec2> = Vec::new();
    for dir in candidates {
        if dir.length_squared() < 0.5 || !domain::inside(p + dir * h, base_outer) {
            continue;
        }
        if picked.is_empty() {
            picked.push(dir);
        } else if picked[0].perp_dot(dir).abs() > 0.25 {
            picked.push(dir);
            break;
        }
    }
    if picked.len() == 2 {
        let v1 = picked[0];
        let v2 = picked[1];
        let fp = field.map(p);
        let jv1 = (field.map(p + v1 * h) - fp) / h;
        let jv2 = (field.map(p + v2 * h) - fp) / h;
        let basis = DMat2::from_cols(v1, v2);
        return DMat2::from_cols(jv1, jv2) * basis.inverse();
    }
    field_jacobian(field, p, base_outer)
}

fn incident_spans(k: usize, m: usize, closed: bool) -> Vec<(usize, usize)> {
    let mut spans = Vec::with_capacity(2);
    if closed || k > 0 {
        spans.push(((k + m - 1) % m, k));
    }
    if closed || k + 1 < m {
        spans.push((k, (k + 1) % m));
    }
    spans
}

fn anchor_u_on_edge(pin: AnchorPin, edge: usize, n: usize) -> Option<f64> {
    match pin {
        AnchorPin::OuterEdge { edge: e, u } if e == edge => Some(u),
        AnchorPin::OuterCorner(c) if c == edge => Some(0.0),
        AnchorPin::OuterCorner(c) if c == (edge + 1) % n => Some(1.0),
        _ => None,
    }
}

/// Map internal lines' anchors (corner-first + arclength-fraction pinning on outer/hole
/// boundaries, `field.map` in the interior) and transform non-zero curve tangents consistently.
fn grade_internal_lines(
    poly: &PolygonPattern,
    out: &mut PolygonPattern,
    field: &Field,
) -> Result<(), String> {
    let n = poly.points.len();
    let base_edges: Vec<Vec<DVec2>> = (0..n)
        .map(|i| poly.edge_points(i))
        .collect::<Result<_, _>>()?;
    let graded_edges: Vec<Vec<DVec2>> = (0..n)
        .map(|i| out.edge_points(i))
        .collect::<Result<_, _>>()?;
    let base_edge_lens: Vec<f64> = base_edges.iter().map(|e| polyline_length(e)).collect();
    let graded_edge_lens: Vec<f64> = graded_edges.iter().map(|e| polyline_length(e)).collect();
    let base_cubics: Vec<Option<[DVec2; 4]>> = (0..n)
        .map(|i| {
            poly.curves
                .get(&poly.edges[i])
                .map(|&[c, d]| [poly.points[i], c, d, poly.points[(i + 1) % n]])
        })
        .collect();
    let graded_cubics: Vec<Option<[DVec2; 4]>> = (0..n)
        .map(|i| {
            out.curves
                .get(&out.edges[i])
                .map(|&[c, d]| [out.points[i], c, d, out.points[(i + 1) % n]])
        })
        .collect();
    let mut base_outer: Vec<DVec2> = Vec::new();
    for edge in &base_edges {
        base_outer.extend_from_slice(&edge[..edge.len().saturating_sub(1)]);
    }

    let dist_to_base_edge = |p: DVec2, edge: usize| -> f64 {
        let poly_d = project_onto_polyline(p, &base_edges[edge]).0;
        if let Some(bc) = base_cubics[edge] {
            let tau = closest_cubic_param(bc, p, 0.5);
            poly_d.min(p.distance(curves::cubic(bc, tau)))
        } else {
            poly_d
        }
    };

    let edge_base_unit_tangent = |edge: usize, p: DVec2, u: f64| -> DVec2 {
        if let Some(c) = base_cubics[edge] {
            let tau = closest_cubic_param(c, p, u);
            let d = cubic_derivative(c, tau);
            if d.length() >= 1e-9 {
                return d.normalize();
            }
        }
        polyline_unit_tangent(&base_edges[edge], u)
    };

    let settings = out.meshing_settings();
    let metric_valid = settings.validate().is_ok();
    let out_points = &out.points;
    let out_holes = &out.holes;

    let transform_line_tangents =
        |l_idx: usize, pins: &[AnchorPin], out_line: &mut domain::InternalLine| {
            let base_line = &poly.lines[l_idx];
            let m = base_line.points.len();
            if base_line.tangents.len() != m || out_line.tangents.len() != m {
                return;
            }
            let transform_on_outer_edge = |edge: usize,
                                           u: f64,
                                           k: usize,
                                           p_k: DVec2,
                                           out_p: DVec2,
                                           t_k: DVec2|
             -> DVec2 {
                let (tau_base_hat, tau_graded_hat, s_t) =
                    match (base_cubics[edge], graded_cubics[edge]) {
                        (Some(bc), Some(gc)) => {
                            let tau_b = closest_cubic_param(bc, p_k, u);
                            let tau_g = closest_cubic_param(gc, out_p, u);
                            let d_b = cubic_derivative(bc, tau_b);
                            let d_g = cubic_derivative(gc, tau_g);
                            if d_b.length() < 1e-9 || d_g.length() < 1e-9 {
                                (
                                    polyline_unit_tangent(&base_edges[edge], u),
                                    polyline_unit_tangent(&graded_edges[edge], u),
                                    graded_edge_lens[edge] / base_edge_lens[edge].max(1e-12),
                                )
                            } else {
                                let tb_hat = d_b.normalize();
                                let tg_hat = d_g.normalize();
                                // Sub-arc scaling when `t_k` aligns with an incident span sharing a
                                // sub-arc `[tau_b0, tau_b1]` of cubic outer edge `edge`.
                                let mut sub_ratios: Vec<f64> = Vec::new();
                                if safe_unit_vec(t_k).is_some_and(|tu| tu.dot(tb_hat).abs() > 0.99)
                                {
                                    for (a, b) in incident_spans(k, m, base_line.closed) {
                                        let (Some(u_a), Some(u_b)) = (
                                            anchor_u_on_edge(pins[a], edge, n),
                                            anchor_u_on_edge(pins[b], edge, n),
                                        ) else {
                                            continue;
                                        };
                                        if (u_b - u_a).abs() <= 1e-12 {
                                            continue;
                                        }
                                        let mid = curves::cubic(
                                            [
                                                base_line.points[a],
                                                base_line.points[a] + base_line.tangents[a],
                                                base_line.points[b] - base_line.tangents[b],
                                                base_line.points[b],
                                            ],
                                            0.5,
                                        );
                                        if dist_to_base_edge(mid, edge) <= EPS_SNAP_M {
                                            let tb0 =
                                                closest_cubic_param(bc, base_line.points[a], u_a);
                                            let tb1 =
                                                closest_cubic_param(bc, base_line.points[b], u_b);
                                            let tg0 =
                                                closest_cubic_param(gc, out_line.points[a], u_a);
                                            let tg1 =
                                                closest_cubic_param(gc, out_line.points[b], u_b);
                                            let r =
                                                (tg1 - tg0).abs() / (tb1 - tb0).abs().max(1e-12);
                                            if r.is_finite() && r > 0.0 {
                                                sub_ratios.push(r);
                                            }
                                        }
                                    }
                                }
                                let sub_arc_ratio = if sub_ratios.is_empty() {
                                    1.0
                                } else {
                                    sub_ratios.iter().sum::<f64>() / sub_ratios.len() as f64
                                };
                                (
                                    tb_hat,
                                    tg_hat,
                                    (d_g.length() / d_b.length()) * sub_arc_ratio,
                                )
                            }
                        }
                        _ => (
                            polyline_unit_tangent(&base_edges[edge], u),
                            polyline_unit_tangent(&graded_edges[edge], u),
                            graded_edge_lens[edge] / base_edge_lens[edge].max(1e-12),
                        ),
                    };
                let n_base = DVec2::new(-tau_base_hat.y, tau_base_hat.x);
                let n_graded = DVec2::new(-tau_graded_hat.y, tau_graded_hat.x);
                let h = 1e-4;
                let s_n = ((field.map(p_k + n_base * h) - field.map(p_k)).dot(n_graded) / h)
                    .max(0.1 * s_t);
                (t_k.dot(tau_base_hat) * s_t) * tau_graded_hat + (t_k.dot(n_base) * s_n) * n_graded
            };

            for (k, &pin) in pins.iter().enumerate() {
                let t_k = base_line.tangents[k];
                if t_k == DVec2::ZERO {
                    out_line.tangents[k] = DVec2::ZERO;
                    continue;
                }
                let p_k = base_line.points[k];
                let out_p = out_line.points[k];
                out_line.tangents[k] = match pin {
                    AnchorPin::OuterCorner(corner) => {
                        let t_unit = safe_unit_vec(t_k).unwrap_or(DVec2::ZERO);
                        let i_prev = (corner + n - 1) % n;
                        let i_next = corner;
                        let spans = incident_spans(k, m, base_line.closed);
                        let shares_edge = |edge: usize| -> bool {
                            spans.iter().any(|&(a, b)| {
                                let mid = curves::cubic(
                                    [
                                        base_line.points[a],
                                        base_line.points[a] + base_line.tangents[a],
                                        base_line.points[b] - base_line.tangents[b],
                                        base_line.points[b],
                                    ],
                                    0.5,
                                );
                                dist_to_base_edge(mid, edge) <= EPS_SNAP_M
                            })
                        };
                        let s_prev = shares_edge(i_prev);
                        let s_next = shares_edge(i_next);
                        let a_prev = t_unit.dot(edge_base_unit_tangent(i_prev, p_k, 1.0)).abs();
                        let a_next = t_unit.dot(edge_base_unit_tangent(i_next, p_k, 0.0)).abs();
                        let chosen = match (s_prev, s_next) {
                            (true, false) => Some((i_prev, 1.0)),
                            (false, true) => Some((i_next, 0.0)),
                            (true, true) => {
                                if a_prev >= a_next {
                                    Some((i_prev, 1.0))
                                } else {
                                    Some((i_next, 0.0))
                                }
                            }
                            (false, false) => {
                                if a_prev >= a_next && a_prev > 0.99 {
                                    Some((i_prev, 1.0))
                                } else if a_next > 0.99 {
                                    Some((i_next, 0.0))
                                } else {
                                    None
                                }
                            }
                        };
                        if let Some((edge, u)) = chosen {
                            transform_on_outer_edge(edge, u, k, p_k, out_p, t_k)
                        } else {
                            corner_inward_jacobian(
                                field,
                                p_k,
                                &base_edges[i_prev],
                                &base_edges[i_next],
                                &base_outer,
                            ) * t_k
                        }
                    }
                    AnchorPin::OuterEdge { edge, u } => {
                        transform_on_outer_edge(edge, u, k, p_k, out_p, t_k)
                    }
                    AnchorPin::HoleSegment { hole, seg } => {
                        let hm = poly.holes[hole].points.len();
                        let base_seg =
                            poly.holes[hole].points[(seg + 1) % hm] - poly.holes[hole].points[seg];
                        let graded_seg =
                            out_holes[hole].points[(seg + 1) % hm] - out_holes[hole].points[seg];
                        let base_len = base_seg.length();
                        let graded_len = graded_seg.length();
                        if base_len < 1e-12 || graded_len < 1e-12 {
                            field_jacobian(field, p_k, &base_outer) * t_k
                        } else {
                            let tau_base = base_seg / base_len;
                            let tau_graded = graded_seg / graded_len;
                            let s_t = graded_len / base_len;
                            let n_base = DVec2::new(-tau_base.y, tau_base.x);
                            let n_graded = DVec2::new(-tau_graded.y, tau_graded.x);
                            let h = 1e-4;
                            let s_n =
                                ((field.map(p_k + n_base * h) - field.map(p_k)).dot(n_graded) / h)
                                    .max(0.1 * s_t);
                            (t_k.dot(tau_base) * s_t) * tau_graded
                                + (t_k.dot(n_base) * s_n) * n_graded
                        }
                    }
                    AnchorPin::Interior => field_jacobian(field, p_k, &base_outer) * t_k,
                };
            }
        };

    let mut all_pins: Vec<Vec<AnchorPin>> = Vec::with_capacity(out.lines.len());
    let mut all_pin_dists: Vec<Vec<f64>> = Vec::with_capacity(out.lines.len());

    // 1–2. Map every line's anchors and tangents before checking joint inter-line pin angles.
    for (l_idx, out_line) in out.lines.iter_mut().enumerate() {
        let base_line = &poly.lines[l_idx];
        let m = base_line.points.len();
        let mut pins = Vec::with_capacity(m);
        let mut pin_dists = Vec::with_capacity(m);

        // 1. Anchor mapping: outer corners first, then outer edges, then hole rims, then interior.
        for (k, &p_k) in base_line.points.iter().enumerate() {
            let mut best_corner: Option<(f64, usize)> = None;
            for (i, &corner) in poly.points.iter().enumerate() {
                let d = p_k.distance(corner);
                if d <= EPS_SNAP_M && best_corner.is_none_or(|(bd, _)| d < bd) {
                    best_corner = Some((d, i));
                }
            }
            if let Some((d, i)) = best_corner {
                out_line.points[k] = out_points[i];
                pins.push(AnchorPin::OuterCorner(i));
                pin_dists.push(d);
                continue;
            }

            let mut best_edge: Option<(f64, usize, f64)> = None;
            for (i, edge_pts) in base_edges.iter().enumerate() {
                let (d, s_at) = project_onto_polyline(p_k, edge_pts);
                if d <= EPS_SNAP_M && best_edge.is_none_or(|(bd, _, _)| d < bd) {
                    best_edge = Some((d, i, s_at));
                }
            }
            if let Some((d, i, s_at)) = best_edge {
                let u = (s_at / base_edge_lens[i].max(1e-30)).clamp(0.0, 1.0);
                out_line.points[k] = curves::arclength_point(&graded_edges[i], u);
                pins.push(AnchorPin::OuterEdge { edge: i, u });
                pin_dists.push(d);
                continue;
            }

            let mut best_hole: Option<(f64, usize, usize, f64)> = None;
            for (h_idx, hole) in poly.holes.iter().enumerate() {
                let hm = hole.points.len();
                for j in 0..hm {
                    let (d, t) =
                        project_onto_segment(p_k, hole.points[j], hole.points[(j + 1) % hm]);
                    if d <= EPS_SNAP_M && best_hole.is_none_or(|(bd, _, _, _)| d < bd) {
                        best_hole = Some((d, h_idx, j, t));
                    }
                }
            }
            if let Some((d, h_idx, j, t)) = best_hole {
                let hm = out_holes[h_idx].points.len();
                out_line.points[k] =
                    out_holes[h_idx].points[j].lerp(out_holes[h_idx].points[(j + 1) % hm], t);
                pins.push(AnchorPin::HoleSegment {
                    hole: h_idx,
                    seg: j,
                });
                pin_dists.push(d);
                continue;
            }

            out_line.points[k] = field.map(p_k);
            pins.push(AnchorPin::Interior);
            pin_dists.push(f64::INFINITY);
        }

        // 2. Consistent tangent transformation (`line.tangents[k]`).
        transform_line_tangents(l_idx, &pins, out_line);
        all_pins.push(pins);
        all_pin_dists.push(pin_dists);
    }

    // 3. Skip boundary pinning for any strictly disjoint base anchor (`1e-12 < d <= 10 µm`) when
    //    pulling it onto the boundary would create a new junction below the 2.0° material / 1.0°
    //    metric floor — either against the boundary rays or against another internal line anchored
    //    at the same boundary point (within `EPS_SNAP_M`), letting those anchors grade via
    //    `field.map` as on `71da698`.
    const EXACT_COINCIDENCE_M: f64 = 1e-12;
    let total_anchors: usize = out.lines.iter().map(|l| l.points.len()).sum();
    for _ in 0..total_anchors.max(1) {
        let mut to_unpin: Vec<(usize, usize)> = Vec::new();
        for l_idx in 0..out.lines.len() {
            let m = out.lines[l_idx].points.len();
            for k in 0..m {
                if matches!(all_pins[l_idx][k], AnchorPin::Interior)
                    || all_pin_dists[l_idx][k] <= EXACT_COINCIDENCE_M
                {
                    continue;
                }
                if pin_creates_acute_junction(
                    l_idx,
                    k,
                    all_pins[l_idx][k],
                    &out.lines,
                    out_holes,
                    &graded_edges,
                    &settings,
                    metric_valid,
                ) {
                    to_unpin.push((l_idx, k));
                }
            }
        }
        if to_unpin.is_empty() {
            break;
        }
        let mut touched_lines: Vec<usize> = Vec::new();
        for (l_idx, k) in to_unpin {
            all_pins[l_idx][k] = AnchorPin::Interior;
            out.lines[l_idx].points[k] = field.map(poly.lines[l_idx].points[k]);
            if !touched_lines.contains(&l_idx) {
                touched_lines.push(l_idx);
            }
        }
        for l_idx in touched_lines {
            transform_line_tangents(l_idx, &all_pins[l_idx], &mut out.lines[l_idx]);
        }
    }
    Ok(())
}

fn unsigned_angle_deg(a: DVec2, b: DVec2) -> f64 {
    a.perp_dot(b).abs().atan2(a.dot(b)).to_degrees()
}

fn boundary_rays_at_pin(
    pin: AnchorPin,
    out_p: DVec2,
    out_holes: &[domain::Hole],
    graded_edges: &[Vec<DVec2>],
) -> [DVec2; 2] {
    let n = graded_edges.len();
    let corner_rays = |c: usize| -> [DVec2; 2] {
        let prev = &graded_edges[(c + n - 1) % n];
        let next = &graded_edges[c];
        let ray_a = prev
            .len()
            .checked_sub(2)
            .map(|i| prev[i] - out_p)
            .unwrap_or(DVec2::ZERO);
        let ray_b = next.get(1).map(|&p| p - out_p).unwrap_or(DVec2::ZERO);
        [ray_a, ray_b]
    };
    match pin {
        AnchorPin::OuterCorner(c) => corner_rays(c),
        AnchorPin::OuterEdge { edge, .. } => {
            let pts = &graded_edges[edge];
            let last = pts.len().saturating_sub(1);
            if last == 0 {
                return [DVec2::ZERO, DVec2::ZERO];
            }
            if out_p.distance(pts[0]) <= 1e-12 {
                return corner_rays(edge);
            }
            if out_p.distance(pts[last]) <= 1e-12 {
                return corner_rays((edge + 1) % n);
            }
            let mut best_j = 0usize;
            let mut best_d = f64::INFINITY;
            for (j, w) in pts.windows(2).enumerate() {
                let (d, _) = project_onto_segment(out_p, w[0], w[1]);
                if d < best_d {
                    best_d = d;
                    best_j = j;
                }
            }
            if best_j > 0 && out_p.distance(pts[best_j]) <= 1e-12 {
                [pts[best_j - 1] - out_p, pts[best_j + 1] - out_p]
            } else if best_j + 1 < last && out_p.distance(pts[best_j + 1]) <= 1e-12 {
                [pts[best_j] - out_p, pts[best_j + 2] - out_p]
            } else {
                [pts[best_j] - out_p, pts[best_j + 1] - out_p]
            }
        }
        AnchorPin::HoleSegment { hole, seg } => {
            let pts = &out_holes[hole].points;
            let hm = pts.len();
            if hm < 2 {
                return [DVec2::ZERO, DVec2::ZERO];
            }
            let a = pts[seg];
            let b = pts[(seg + 1) % hm];
            if out_p.distance(a) <= 1e-12 {
                [pts[(seg + hm - 1) % hm] - out_p, b - out_p]
            } else if out_p.distance(b) <= 1e-12 {
                [a - out_p, pts[(seg + 2) % hm] - out_p]
            } else {
                [a - out_p, b - out_p]
            }
        }
        AnchorPin::Interior => [DVec2::ZERO, DVec2::ZERO],
    }
}

fn line_incident_rays_at_anchor(out_line: &domain::InternalLine, k: usize) -> Vec<DVec2> {
    let m = out_line.points.len();
    let out_p = out_line.points[k];
    let has_tangents = out_line.tangents.len() == m;
    let mut rays = Vec::with_capacity(2);
    for (a, b) in incident_spans(k, m, out_line.closed) {
        let next_pt = if has_tangents
            && (out_line.tangents[a] != DVec2::ZERO || out_line.tangents[b] != DVec2::ZERO)
        {
            match curves::flatten(
                [
                    out_line.points[a],
                    out_line.points[a] + out_line.tangents[a],
                    out_line.points[b] - out_line.tangents[b],
                    out_line.points[b],
                ],
                curves::FLATNESS_M,
            ) {
                Ok(samples) if samples.len() >= 2 => {
                    if a == k {
                        samples[1]
                    } else {
                        samples[samples.len() - 2]
                    }
                }
                _ => {
                    if a == k {
                        out_line.points[b]
                    } else {
                        out_line.points[a]
                    }
                }
            }
        } else if a == k {
            out_line.points[b]
        } else {
            out_line.points[a]
        };
        rays.push(next_pt - out_p);
    }
    rays
}

#[allow(clippy::too_many_arguments)]
fn pin_creates_acute_junction(
    l_idx: usize,
    k: usize,
    pin: AnchorPin,
    out_lines: &[domain::InternalLine],
    out_holes: &[domain::Hole],
    graded_edges: &[Vec<DVec2>],
    settings: &MeshingSettings,
    metric_valid: bool,
) -> bool {
    const EXACT_COINCIDENCE_M: f64 = 1e-12;
    let out_line = &out_lines[l_idx];
    let out_p = out_line.points[k];
    let b_rays = boundary_rays_at_pin(pin, out_p, out_holes, graded_edges);
    let origin_met = if metric_valid {
        settings.to_metric(out_p)
    } else {
        DVec2::ZERO
    };

    let mut target_rays: Vec<DVec2> = Vec::with_capacity(4);
    target_rays.extend(b_rays);
    // Also include incident rays of any other anchor sitting within `EPS_SNAP_M` of `out_p`
    // (such as another near-outline line pinned to the same boundary point).
    for (other_l, other_line) in out_lines.iter().enumerate() {
        for (other_k, &other_p) in other_line.points.iter().enumerate() {
            if other_l == l_idx && other_k == k {
                continue;
            }
            if out_p.distance(other_p) <= EPS_SNAP_M {
                target_rays.extend(line_incident_rays_at_anchor(other_line, other_k));
            }
        }
    }

    for line_ray in line_incident_rays_at_anchor(out_line, k) {
        if line_ray.length() <= EXACT_COINCIDENCE_M {
            continue;
        }
        let line_ray_met = if metric_valid {
            settings.to_metric(out_p + line_ray) - origin_met
        } else {
            DVec2::ZERO
        };
        for &target_ray in &target_rays {
            let t_len = target_ray.length();
            if t_len <= EXACT_COINCIDENCE_M {
                continue;
            }
            // Collinear shared edge lying directly on the target ray is valid, not an acute junction.
            let perp = line_ray.perp_dot(target_ray).abs() / t_len;
            let along = line_ray.dot(target_ray) / t_len;
            if perp <= EXACT_COINCIDENCE_M && along > 0.0 {
                continue;
            }
            let mat_deg = unsigned_angle_deg(line_ray, target_ray);
            let met_deg = if metric_valid {
                let target_ray_met = settings.to_metric(out_p + target_ray) - origin_met;
                unsigned_angle_deg(line_ray_met, target_ray_met)
            } else {
                f64::INFINITY
            };
            if mat_deg < MIN_JUNCTION_ANGLE_DEG || met_deg < MIN_METRIC_JUNCTION_ANGLE_DEG {
                return true;
            }
        }
    }
    false
}

/// Normalize a finite non-zero vector without underflow/overflow on subnormal-squared inputs.
fn safe_unit_vec(v: DVec2) -> Option<DVec2> {
    let scale = v.abs().max_element();
    if !scale.is_finite() || scale == 0.0 {
        return None;
    }
    (v / scale).try_normalize()
}

/// The checks a compiled panel would fail: a crossing or reversed outline, holes and lines
/// leaving the fabric.
pub fn check(poly: &PolygonPattern) -> Result<(), String> {
    if let Ok(outer) = poly.outer_points()
        && crate::garment::domain::area(&outer) <= 0.
    {
        return Err("the outline turns inside out".into());
    }
    poly.validate_for_build().map(|_| ())
}

/// The panel `id` in `size` of its group, or `None` when it has no polygon. The base size
/// gives the panel as it is.
pub fn panel_in_size(
    template: &GarmentTemplate,
    id: &str,
    size: &str,
) -> Result<Option<GradedPanel>, String> {
    let panel = template
        .panels
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("No panel {id}"))?;
    let Some(poly) = &panel.polygon else {
        return Ok(None);
    };
    let grading = template.grading.as_ref();
    let group = grading.and_then(|g| g.group_of(id));
    match group {
        Some(group) if group.rank(size).is_some() && !group.is_base(size) => {
            grade_polygon(poly, grading.and_then(|g| g.panels.get(id)), group, size).map(Some)
        }
        _ => Ok(Some(GradedPanel {
            polygon: poly.clone(),
            field: Field::default(),
            problem: None,
        })),
    }
}

/// Rest length of one seam side reference.
fn reference_length(template: &GarmentTemplate, r: &BoundaryRef) -> Option<f64> {
    let poly = template
        .panels
        .iter()
        .find(|p| p.id == r.panel)?
        .polygon
        .as_ref()?;
    let boundary = poly.named_boundary(r.edge.as_deref()?)?;
    Some(polyline_length(&boundary) * (r.range[1] - r.range[0]).abs())
}

/// Both sides' lengths of every seam, by seam id.
pub fn seam_lengths(template: &GarmentTemplate) -> BTreeMap<String, (f64, f64)> {
    template
        .seams
        .iter()
        .filter_map(|s| {
            let side = |b| {
                s.side(b)
                    .map(|r| reference_length(template, r))
                    .sum::<Option<f64>>()
            };
            Some((s.id.clone(), (side(false)?, side(true)?)))
        })
        .collect()
}

/// The garment with each group in the size given by group id (the base for groups not
/// listed), and its grading removed: the garment as it is cut and simulated in those sizes.
pub fn template_in_sizes(
    template: &GarmentTemplate,
    sizes: &BTreeMap<String, String>,
) -> Result<GarmentTemplate, String> {
    let mut out = template.clone();
    let Some(grading) = out.grading.take() else {
        return Ok(out);
    };
    let mut fields: BTreeMap<String, (Field, Option<String>)> = BTreeMap::new();
    for panel in &mut out.panels {
        let Some(group) = grading.group_of(&panel.id) else {
            continue;
        };
        let size = sizes
            .get(&group.id)
            .map(String::as_str)
            .filter(|s| group.rank(s).is_some())
            .unwrap_or(&group.base);
        if group.is_base(size) {
            continue;
        }
        let Some(poly) = &panel.polygon else {
            continue;
        };
        let mut graded = grade_polygon(poly, grading.panels.get(&panel.id), group, size)?;
        if let Some(problem) = &graded.problem {
            return Err(format!(
                "{} in size {}: {problem}",
                panel.name,
                group.name_of(size)
            ));
        }
        // Material coordinates start at zero: a size that grows past the base's left or top
        // edge moves over, and its placement moves back, so the cloth stays where it was.
        let low = graded
            .polygon
            .points
            .iter()
            .fold(DVec2::splat(f64::INFINITY), |m, p| m.min(*p));
        let shift = DVec2::new((-low.x).max(0.), (-low.y).max(0.));
        if shift != DVec2::ZERO {
            let poly = &mut graded.polygon;
            for p in poly
                .points
                .iter_mut()
                .chain(poly.curves.values_mut().flatten())
            {
                *p += shift;
            }
            for p in poly
                .holes
                .iter_mut()
                .flat_map(|h| h.points.iter_mut())
                .chain(poly.lines.iter_mut().flat_map(|l| l.points.iter_mut()))
            {
                *p += shift;
            }
            graded.field = std::mem::take(&mut graded.field).shifted(shift);
            let origin = panel.placement.transform(glam::DVec3::ZERO);
            let along = panel
                .placement
                .transform(glam::DVec3::new(shift.x, -shift.y, 0.))
                - origin;
            panel.placement.translation -= along;
        }
        let extent = |p: &PolygonPattern| {
            p.outer_points().ok().map(|pts| {
                let (lo, hi) = pts.iter().fold(
                    (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
                    |(lo, hi), p| (lo.min(*p), hi.max(*p)),
                );
                hi - lo
            })
        };
        if let (Some(a), Some(b)) = (extent(poly), extent(&graded.polygon))
            && a.x > 0.
            && a.y > 0.
        {
            panel.pattern.width *= b.x / a.x;
            panel.pattern.height *= b.y / a.y;
        }
        let high = graded
            .polygon
            .points
            .iter()
            .fold(DVec2::ZERO, |m, p| m.max(*p));
        panel.pattern.width = panel.pattern.width.max(high.x);
        panel.pattern.height = panel.pattern.height.max(high.y);
        for p in &mut panel.pin_points {
            *p = graded.field.map(*p);
        }
        let mut polygon = graded.polygon;
        // Subdivided zones are drawn on the base size's piece: they follow it.
        if let Some(meshing) = polygon.meshing.as_mut() {
            for zone in &mut meshing.refine {
                for t in &mut zone.triangles {
                    *t = t.map(|p| graded.field.map(p));
                }
            }
        }
        panel.polygon = Some(polygon);
        fields.insert(panel.id.clone(), (graded.field, Some(size.to_string())));
    }
    if fields.is_empty() {
        return Ok(out);
    }
    let field = |panel: &str| fields.get(panel).map(|(f, _)| f);
    for g in &mut out.graphics {
        let Some((f, Some(size))) = fields.get(&g.panel_id) else {
            continue;
        };
        g.center_m = f.map(g.center_m);
        if let Some(rule) = grading.graphics.get(&g.id) {
            g.center_m += rule.offsets.get(size).copied().unwrap_or(DVec2::ZERO);
            g.size_m *= rule.scales.get(size).copied().unwrap_or(1.);
        }
    }
    for trim in &mut out.trims {
        let Some(f) = field(&trim.panel_id) else {
            continue;
        };
        use crate::garment::trims::TrimKind as K;
        match &mut trim.kind {
            K::Button { center_m, .. } | K::Object { center_m, .. } => *center_m = f.map(*center_m),
            K::Buttonhole { start_m, end_m, .. } => {
                *start_m = f.map(*start_m);
                *end_m = f.map(*end_m);
            }
            K::Zipper { path_m, .. }
            | K::Topstitch { path_m, .. }
            | K::Piping { path_m, .. }
            | K::Fray { path_m, .. } => {
                for p in path_m {
                    *p = f.map(*p);
                }
            }
        }
    }
    for pin in &mut out.pin_targets {
        if let Some(f) = field(&pin.panel) {
            pin.uv = f.map(pin.uv);
        }
    }
    for tack in &mut out.tacks {
        for end in [&mut tack.a, &mut tack.b] {
            if let Some(f) = field(&end.panel) {
                end.uv = f.map(end.uv);
            }
        }
    }
    for stamp in &mut out.steam {
        if let Some(f) = field(&stamp.panel) {
            stamp.center = f.map(stamp.center);
        }
    }
    // Captured 3D shapes belong to the base size's mesh.
    out.frozen_panels.retain(|p| !fields.contains_key(&p.panel));
    out.solidified_panels
        .retain(|p| !fields.contains_key(&p.panel));
    out.deactivated_panels
        .retain(|p| !fields.contains_key(&p.panel));
    // Seams sewn at equal length in the base may differ by a little in another size: they
    // ease there instead of failing (the grade table lists the difference).
    let lengths = seam_lengths(&out);
    for seam in &mut out.seams {
        if seam.allow_ease {
            continue;
        }
        let touched = seam.references().any(|r| fields.contains_key(&r.panel));
        if !touched {
            continue;
        }
        let differs = lengths
            .get(&seam.id)
            .is_none_or(|(a, b)| (a - b).abs() > 1e-9 * a.max(*b));
        if differs || !seam.notches.is_empty() {
            seam.allow_ease = true;
        }
    }
    Ok(out)
}

/// The garment with group `group` in `size` and every other group in its base size.
pub fn template_in_size(
    template: &GarmentTemplate,
    group: &str,
    size: &str,
) -> Result<GarmentTemplate, String> {
    template_in_sizes(
        template,
        &BTreeMap::from([(group.to_string(), size.to_string())]),
    )
}

/// The garment in the sizes on show, when some group shows a size other than its base.
pub fn view(template: &GarmentTemplate) -> Result<Option<GarmentTemplate>, String> {
    match &template.grading {
        Some(g) if g.shows_graded_size() => {
            template_in_sizes(template, &g.active_sizes()).map(Some)
        }
        _ => Ok(None),
    }
}

/// What is simulated: the garment in the sizes on show, without its grading. A grading
/// change that leaves this equal is a draft change. When a size cannot be made, the
/// template is returned as it is, so the difference shows and compiling reports it.
pub fn effective(template: &GarmentTemplate) -> GarmentTemplate {
    match view(template) {
        Ok(Some(t)) => t,
        Ok(None) => {
            let mut t = template.clone();
            t.grading = None;
            t
        }
        Err(_) => template.clone(),
    }
}

/// Keep the sizes `current` shows on `target`, a template taken back from history: picking
/// a size is not an edit, so undo does not change it.
pub fn keep_shown_sizes(current: &GarmentTemplate, target: &mut GarmentTemplate) {
    let (Some(from), Some(to)) = (current.grading.as_ref(), target.grading.as_mut()) else {
        return;
    };
    for group in &mut to.groups {
        if let Some(shown) = from.group(&group.id) {
            let active = shown.active.clone();
            if active.as_ref().is_none_or(|a| group.rank(a).is_some()) {
                group.active = active;
            }
        }
    }
}

/// Difference between the two sides of each seam touching group `group`'s panels, in `size`,
/// where it is larger than `tolerance` metres: (seam id, side A, side B).
pub fn seam_differences(
    template: &GarmentTemplate,
    group: &SizeGroup,
    size: &str,
    tolerance: f64,
) -> Result<Vec<(String, f64, f64)>, String> {
    let graded = template_in_size(template, &group.id, size)?;
    let grading: &Grading = template.grading.as_ref().ok_or("No grading")?;
    let lengths = seam_lengths(&graded);
    Ok(template
        .seams
        .iter()
        .filter(|s| {
            s.references()
                .any(|r| grading.group_of(&r.panel).is_some_and(|g| g.id == group.id))
        })
        .filter_map(|s| {
            let (a, b) = lengths.get(&s.id)?;
            ((a - b).abs() > tolerance).then(|| (s.id.clone(), *a, *b))
        })
        .collect())
}

/// The graphic placements as shown: those on panels in a size other than their base follow
/// their panel into that size, with their own offset and scale. Cheaper than [`view`] when
/// only the graphics are needed.
pub fn graphics_shown(
    template: &GarmentTemplate,
) -> Vec<crate::garment::graphics::GraphicPlacement> {
    let mut out = template.graphics.clone();
    let Some(grading) = template.grading.as_ref().filter(|g| g.shows_graded_size()) else {
        return out;
    };
    let mut fields: BTreeMap<String, Option<(Field, String)>> = BTreeMap::new();
    for g in &mut out {
        let entry = fields.entry(g.panel_id.clone()).or_insert_with(|| {
            let size = grading.active_size(&g.panel_id)?.to_string();
            let graded = panel_in_size(template, &g.panel_id, &size).ok()??;
            Some((graded.field, size))
        });
        let Some((field, size)) = entry else {
            continue;
        };
        g.center_m = field.map(g.center_m);
        if let Some(rule) = grading.graphics.get(&g.id) {
            g.center_m += rule
                .offsets
                .get(size.as_str())
                .copied()
                .unwrap_or(DVec2::ZERO);
            g.size_m *= rule.scales.get(size.as_str()).copied().unwrap_or(1.);
        }
    }
    out
}

// ----- Carrying rules through outline topology edits -----
//
// A contour point is named by the boundary that starts at it, so splitting a boundary, joining
// two or cutting a dart into one creates or removes point names. These keep every size's outline
// where it was wherever that can be exact, and say where it cannot.

/// A rule with every growth multiplied by `k`.
fn scaled(rule: &super::Rule, k: f64) -> super::Rule {
    super::Rule {
        deltas: rule
            .deltas
            .iter()
            .map(|(s, d)| (s.clone(), *d * k))
            .collect(),
        step: rule.step.map(|s| s * k),
    }
}

/// The rules and size group of `panel`, when it has rules to carry.
fn rules_of<'a>(grading: &'a mut Grading, panel: &str) -> Option<(&'a mut PanelRules, SizeGroup)> {
    let group = grading.group_of(panel)?.clone();
    let rules = grading.panels.get_mut(panel).filter(|r| !r.is_empty())?;
    Some((rules, group))
}

/// A rule giving each size of `group` the growth `growth(size)`; `None` when all are zero.
fn explicit(
    group: &SizeGroup,
    mut growth: impl FnMut(&str) -> Result<DVec2, String>,
) -> Result<Option<super::Rule>, String> {
    let mut deltas = BTreeMap::new();
    for size in group.sizes.iter().filter(|s| !group.is_base(&s.id)) {
        let d = growth(&size.id)?;
        if d != DVec2::ZERO {
            deltas.insert(size.id.clone(), d);
        }
    }
    Ok((!deltas.is_empty()).then_some(super::Rule { deltas, step: None }))
}

/// Forget rules left on a boundary name that no longer exists, before the name is reused.
fn forget(rules: &mut PanelRules, name: &str) {
    rules.points.remove(name);
    rules.curves.remove(name);
    rules.proportional.remove(name);
    rules.notches.retain(|n| n.edge != name);
}

/// Rules after a point is inserted at cubic parameter `u` (the share of length on a straight
/// boundary) of boundary `edge` of `poly`, the outline before the insertion; the new point
/// starts boundary `name`.
///
/// On a straight boundary the new point is proportional, which puts it exactly where the
/// boundary goes in every size. On a curve between two grade points it becomes a grade point
/// growing to where the graded curve passes at `u`, and the curve rule is shared between the two
/// halves (`u²` and `(1-u)²` of it), so each size's outline is the same curve split in two. On a
/// curve next to a proportional point it is proportional too, so the proportional points keep
/// their growth; then the halves follow the graded curve only approximately.
pub fn rules_after_split(
    grading: &mut Grading,
    panel: &str,
    poly: &PolygonPattern,
    edge: &str,
    name: &str,
    u: f64,
    curved: bool,
) -> Result<(), String> {
    let Some((rules, group)) = rules_of(grading, panel) else {
        return Ok(());
    };
    forget(rules, name);
    let n = poly.points.len();
    let i = poly
        .edges
        .iter()
        .position(|e| e == edge)
        .ok_or("Boundary not found")?;
    let j = (i + 1) % n;
    let proportional_end =
        rules.proportional.contains(edge) || rules.proportional.contains(&poly.edges[j]);
    if curved && !proportional_end {
        let snapshot = rules.clone();
        let rule = explicit(&group, |size| {
            let d = point_deltas(poly, Some(&snapshot), &group, size)?;
            let bump = snapshot
                .curves
                .get(edge)
                .map_or(DVec2::ZERO, |r| r.delta(&group, size));
            Ok(d[i].lerp(d[j], u) + bump * (4. * u * (1. - u)))
        })?;
        if let Some(rule) = rule {
            rules.points.insert(name.to_string(), rule);
        }
    } else {
        rules.proportional.insert(name.to_string());
    }
    if curved && let Some(rule) = rules.curves.get(edge).cloned() {
        rules.curves.insert(edge.to_string(), scaled(&rule, u * u));
        rules
            .curves
            .insert(name.to_string(), scaled(&rule, (1. - u) * (1. - u)));
    }
    Ok(())
}

/// Rules for new points on the straight boundary `edge` of `poly` (the outline before they were
/// added), each named and placed at a share of the boundary's length: grade points growing as
/// the boundary does there in every size, so each size keeps them on its boundary.
pub fn rules_for_points_on_edge(
    grading: &mut Grading,
    panel: &str,
    poly: &PolygonPattern,
    edge: &str,
    points: &[(String, f64)],
) -> Result<(), String> {
    let Some((rules, group)) = rules_of(grading, panel) else {
        return Ok(());
    };
    for (name, _) in points {
        forget(rules, name);
    }
    let i = poly
        .edges
        .iter()
        .position(|e| e == edge)
        .ok_or("Boundary not found")?;
    let j = (i + 1) % poly.points.len();
    let snapshot = rules.clone();
    for (name, t) in points {
        let rule = explicit(&group, |size| {
            let d = point_deltas(poly, Some(&snapshot), &group, size)?;
            Ok(d[i].lerp(d[j], *t))
        })?;
        if let Some(rule) = rule {
            rules.points.insert(name.clone(), rule);
        }
    }
    Ok(())
}

/// Rules after the point starting `outgoing` is removed and `incoming` runs on over it. Its own
/// rule goes with it. When the joined boundary is one cubic through the removed point at
/// parameter `t`, the joined curve gets the curve rule that makes it pass where the removed point
/// grew to in every size; on a straight join a growth off the straight line is lost.
pub fn rules_after_join(
    grading: &mut Grading,
    panel: &str,
    poly: &PolygonPattern,
    incoming: &str,
    outgoing: &str,
    curve_t: Option<f64>,
) -> Result<(), String> {
    let Some((rules, group)) = rules_of(grading, panel) else {
        return Ok(());
    };
    let n = poly.points.len();
    let point = poly
        .edges
        .iter()
        .position(|e| e == outgoing)
        .ok_or("Boundary not found")?;
    let (previous, next) = ((point + n - 1) % n, (point + 1) % n);
    if let Some(t) = curve_t {
        let snapshot = rules.clone();
        let rule = explicit(&group, |size| {
            let d = point_deltas(poly, Some(&snapshot), &group, size)?;
            Ok((d[point] - d[previous].lerp(d[next], t)) / (4. * t * (1. - t)))
        })?;
        match rule {
            Some(rule) => rules.curves.insert(incoming.to_string(), rule),
            None => rules.curves.remove(incoming),
        };
    }
    rules.points.remove(outgoing);
    rules.proportional.remove(outgoing);
    rules.curves.remove(outgoing);
    Ok(())
}

/// Move the notch rules of `panel` with their notches: `to(edge, at)` gives a notch's new
/// boundary and place, or `None` when it stays.
pub fn remap_notch_rules(
    grading: &mut Grading,
    panel: &str,
    to: impl Fn(&str, f64) -> Option<(String, f64)>,
) {
    if let Some(rules) = grading.panels.get_mut(panel) {
        for rule in &mut rules.notches {
            if let Some((edge, at)) = to(&rule.edge, rule.at) {
                rule.edge = edge;
                rule.at = at;
            }
        }
    }
}
