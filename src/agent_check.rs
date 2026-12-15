//! What an agent reads after simulating, to check its own work: each seam's gap and whether it
//! closed, where the cloth is strained or presses on the body, where it went inside the body,
//! and whether the drape has settled. [`check`] sums these up as a short list of problems, each
//! with where it is (the piece, the part of it and the nearest segment, and the height above
//! the floor), worked out from the document and the drape alone so it can be tested without a
//! window.
use crate::agent_ops::{self, Live, cm};
use crate::avatar::MeshCollider;
use crate::body_comfort::{self, ComfortReport};
use crate::garment::template::Fabric;
use crate::garment::{CompiledGarment, GarmentTemplate};
use crate::ogc::OgcSettings;
use glam::{DVec2, DVec3};
use serde_json::{Value, json};

/// Default strain threshold as a fraction of rest length, used for wovens and legacy fabrics.
pub const STRAIN_LIMIT: f64 = 0.08;

/// Diagnostic strain threshold from the fabric's extension under 5 N on a 5 cm strip.
pub fn strain_limit_for_fabric(fabric: &Fabric) -> f64 {
    if fabric.id == "woven-reference" {
        return STRAIN_LIMIT;
    }
    let p = &fabric.properties;
    let ext_warp = crate::fabrics::extension_percent(p.warp, p);
    let ext_weft = crate::fabrics::extension_percent(p.weft, p);
    if ext_warp.min(ext_weft) < 12.0 {
        return STRAIN_LIMIT;
    }
    ((0.45 * ext_warp.max(ext_weft)).round() / 100.0).clamp(STRAIN_LIMIT, 0.25)
}

/// Pressure on the body beyond which a garment feels tight, Pa (compression wear sits at 2–4
/// kPa; everyday clothes under 1 kPa).
pub const PRESSURE_LIMIT_PA: f64 = 2000.;
/// A strained or tight spot is a problem when it covers at least this share of its piece, %
/// (or passes twice its limit); smaller ones are listed apart as small spots.
pub const SPOT_SHARE_PERCENT: f64 = 1.;
/// Cloth further inside the body than this, metres, is a problem rather than contact.
pub const INSIDE_LIMIT_M: f64 = 0.003;
/// The drape has settled when its fastest point moves slower than this, m/s…
pub const SETTLED_MAX_SPEED: f64 = 0.05;
/// …and its points move this fast on average (root mean square), m/s.
pub const SETTLED_RMS_SPEED: f64 = 0.01;
/// How far over the bust points a bodice's cloth usually reaches, metres on a 1.68 m body (a
/// strapless top's edge sits about 7 cm over them).
pub const BUST_COVER_M: f64 = 0.05;
/// A bodice's side seam standing this much further off the body than the cloth beside it,
/// metres on a 1.68 m body, is a fin: the bodice is too wide there.
pub const FIN_M: f64 = 0.02;

/// The drape and what it lies on.
pub struct Input<'a> {
    pub template: &'a GarmentTemplate,
    pub live: Live<'a>,
    /// The cloth's velocities, m/s.
    pub v: &'a [DVec3],
    pub body: Option<&'a MeshCollider>,
    /// Legacy per-triangle pressure fallback, Pa, used only when no OGC [`ComfortReport`] is
    /// provided. None leaves pressure out unless evaluated via [`check_with_ogc`] /
    /// [`check_with_comfort`].
    pub pressure: Option<Vec<f64>>,
    /// The avatar's height, bust, waist, hip, arm and inseam, cm, for the pattern's sanity
    /// checks.
    pub body_cm: Option<[f64; 6]>,
}

impl<'a> Input<'a> {
    /// Evaluate the pure-CPU 9-zone OGC [`ComfortReport`] for this input using `contact`.
    pub fn evaluate_comfort(&self, contact: &OgcSettings) -> Result<ComfortReport, String> {
        let body = self
            .body
            .filter(|b| !b.surface.vertices.is_empty())
            .ok_or_else(|| "No avatar mesh for BodyComfort evaluation".to_owned())?;
        let trims = body_comfort::trim_sites(self.template, self.live.garment, self.live.x);
        body_comfort::evaluate_static(
            self.live.garment,
            self.live.x,
            &body.surface,
            contact,
            &trims,
            true,
        )
    }

    /// Run [`check_with_ogc`] using `contact`.
    pub fn check_with_ogc(&self, contact: &OgcSettings) -> Value {
        check_with_ogc(self, contact)
    }

    /// Run [`check_with_comfort`] with an already-computed [`ComfortReport`].
    pub fn check_with_comfort(&self, comfort: Option<&ComfortReport>) -> Value {
        check_with_comfort(self, comfort)
    }
}

/// check_garment's answer unless details are asked for: ok, one list of problems, each with
/// where it is, and the counts. The full report repeats those problems as seams, strain and
/// pressure entries with their numbers, which costs a long job thousands of tokens.
pub fn brief(report: &Value) -> Value {
    let mut out = serde_json::json!({
        "ok": report["ok"],
        "simulated": report["simulated"],
        "problems": report["problems"],
        "seams": {
            "total": report["seams"]["total"],
            "open": report["seams"]["open"].as_array().map_or(0, Vec::len),
        },
        "settled": report["settling"]["settled"],
    });
    if let Some(comfort) = report.get("comfort").filter(|v| v.is_object()) {
        out["comfort"] = json!({
            "peak_p95_kpa": comfort["peak_p95_kpa"],
            "worst_ratio": comfort["worst_ratio"],
            "worst_zone": comfort["worst_zone"],
        });
    }
    if report.get("simulation_paused").is_some() {
        out["simulation_paused"] = report["simulation_paused"].clone();
    }
    if report["ok"] != Value::Bool(true) {
        out["details"] = "check_garment with details true gives every number and location".into();
    }
    out
}

/// Pattern choices that rarely make sense, found by the segments' names (drafted pieces and
/// pieces named like them): a bodice side seam so short the armhole runs to the waist, an
/// armhole far deeper or shallower than the body, a neckline that drops very low. Sizes scale
/// with the avatar's height (168 cm when unknown).
pub fn pattern_checks(template: &GarmentTemplate, body_cm: Option<[f64; 6]>) -> Vec<String> {
    let scale = body_cm.map_or(1., |b| (b[0] / 168.).clamp(0.5, 1.5));
    let mut out = Vec::new();
    for panel in &template.panels {
        let Some(polygon) = panel.polygon.as_ref() else {
            continue;
        };
        let n = polygon.points.len();
        let ends = |e: &str| {
            let i = polygon.edges.iter().position(|x| x == e)?;
            Some((polygon.points[i], polygon.points[(i + 1) % n]))
        };
        let has_armhole = polygon.edges.iter().any(|e| e.contains("armhole"));
        // A side seam split by a dart ("side-right" and "side-right-2") counts whole.
        let mut sides: Vec<(&str, f64)> = Vec::new();
        for e in &polygon.edges {
            let Some((a, b)) = ends(e) else { continue };
            let length = crate::authoring::edge_length(polygon, e).unwrap_or(a.distance(b));
            if e.contains("side") {
                let key = e.strip_suffix("-2").unwrap_or(e);
                match sides.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, total)) => *total += length,
                    None => sides.push((key, length)),
                }
            }
            if e.contains("armhole") {
                let depth = (a.y - b.y).abs();
                let (low, high) = (0.12 * scale, 0.30 * scale);
                if depth > high || depth < low {
                    out.push(format!(
                        "Pattern: the armhole {}.{e} is {:.1} cm deep; for this body it is usually \
                         {:.0}–{:.0} cm",
                        panel.id,
                        depth * 100.,
                        17. * scale,
                        24. * scale
                    ));
                }
            }
        }
        for (e, length) in sides {
            if has_armhole && length < 0.08 * scale {
                out.push(format!(
                    "Pattern: the side seam {}.{e} is only {:.1} cm, so the armhole runs almost to \
                     the waist; a bodice's side seam is usually {:.0}–{:.0} cm",
                    panel.id,
                    length * 100.,
                    15. * scale,
                    22. * scale
                ));
            }
        }
        // The neckline's drop: from its highest end (the neck point at the shoulder, or where a
        // strap leaves it) to its lowest point.
        let neck: Vec<f64> = polygon
            .edges
            .iter()
            .filter(|e| e.contains("neck"))
            .filter_map(|e| ends(e))
            .flat_map(|(a, b)| [a.y, b.y])
            .collect();
        let top = neck.iter().copied().fold(f64::INFINITY, f64::min);
        let neck_low = neck.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if neck_low.is_finite() && neck_low - top > 0.22 * scale {
            out.push(format!(
                "Pattern: the neckline of {} drops {:.0} cm from the shoulder; a deep V is about \
                 {:.0}–{:.0} cm. Check that it is meant",
                panel.id,
                (neck_low - top) * 100.,
                12. * scale,
                18. * scale
            ));
        }
    }
    out
}

/// Where a point of the cloth is: its piece, the part of the piece, the nearest segment and
/// its height above the lowest point of the body (or of the cloth).
fn place(input: &Input, vertex: usize, floor: f64) -> Value {
    let garment = input.live.garment;
    let Some(range) = garment.panels.iter().find(|p| p.vertices.contains(&vertex)) else {
        return json!({});
    };
    let uv = garment.mesh.uv[vertex];
    let panel = input.template.panels.iter().find(|p| p.id == range.id);
    let mut area = String::new();
    let mut nearest = None;
    if let Some(polygon) = panel.and_then(|p| p.polygon.as_ref())
        && !polygon.points.is_empty()
    {
        let (lo, hi) = polygon.points.iter().fold(
            (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        let share = (uv - lo) / (hi - lo).max(DVec2::splat(1e-9));
        // The board draws y downward: a small y is the top of the piece.
        let row = ["top", "middle", "bottom"][((share.y * 3.).floor() as usize).min(2)];
        let column = ["left", "centre", "right"][((share.x * 3.).floor() as usize).min(2)];
        area = if row == "middle" && column == "centre" {
            "centre".into()
        } else {
            format!("{row} {column}")
        };
        let n = polygon.points.len();
        nearest = (0..n)
            .map(|i| {
                let (a, b) = (polygon.points[i], polygon.points[(i + 1) % n]);
                let t = ((uv - a).dot(b - a) / (b - a).length_squared().max(1e-12)).clamp(0., 1.);
                (uv.distance(a + (b - a) * t), &polygon.edges[i])
            })
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(d, e)| json!({"segment": e, "cm_away": cm(d)}));
    }
    let x = input.live.x[vertex];
    json!({
        "piece": range.id,
        "area": area,
        "near": nearest,
        "at_cm": [cm(uv.x), cm(uv.y)],
        "height_cm": cm(x.y - floor),
    })
}

fn where_text(place: &Value) -> String {
    let piece = place["piece"].as_str().unwrap_or("?");
    let area = place["area"].as_str().unwrap_or("");
    let near = place["near"]["segment"]
        .as_str()
        .map(|s| format!(" near {s}"))
        .unwrap_or_default();
    let height = place["height_cm"]
        .as_f64()
        .map(|h| format!(", {h:.0} cm up"))
        .unwrap_or_default();
    format!("{piece} {area}{near}{height}")
}

/// The worst triangle of each piece by `value`, where it passes the piece's `limit`.
/// Each spot carries its threshold in the same reporting units as its worst value.
fn hot_spots(
    input: &Input,
    values: &[f64],
    limit: impl Fn(&str) -> f64,
    floor: f64,
    unit: impl Fn(f64) -> f64,
) -> Vec<(Value, f64)> {
    let garment = input.live.garment;
    let mut spots = Vec::new();
    for range in &garment.panels {
        let limit = limit(&range.id);
        let triangles = range.triangles.clone();
        let (mut worst, mut over_area, mut area) = (None::<(usize, f64)>, 0., 0.);
        for t in triangles {
            let Some(&value) = values.get(t) else {
                continue;
            };
            let tri = &garment.mesh.triangles[t];
            area += tri.area;
            if value > limit {
                over_area += tri.area;
            }
            if worst.is_none_or(|(_, w)| value > w) {
                worst = Some((t, value));
            }
        }
        if let Some((t, value)) = worst
            && value > limit
        {
            let tri = &garment.mesh.triangles[t];
            let at = place(input, tri.vertices[0], floor);
            spots.push((
                json!({
                    "piece": range.id,
                    "worst": unit(value),
                    "share_of_piece_over_limit_percent": (over_area / area.max(1e-12) * 1000.).round() / 10.,
                    "where": at,
                }),
                unit(limit),
            ));
        }
    }
    spots.sort_by(|(a, _), (b, _)| {
        b["worst"]
            .as_f64()
            .unwrap_or(0.)
            .total_cmp(&a["worst"].as_f64().unwrap_or(0.))
    });
    spots
}

/// The body's height and its scale (1 for 1.68 m).
fn body_scale(body: &MeshCollider) -> Option<(f64, f64, f64)> {
    let (lo, hi) = body
        .surface
        .vertices
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| {
            (l.min(p.y), h.max(p.y))
        });
    let height = hi - lo;
    (height > 0.5).then(|| (lo, height, (height / 1.68).clamp(0.5, 1.5)))
}

/// The triangles of `tris` whose x-span holds `cx`.
fn spanning(x: &[DVec3], tris: &[[usize; 3]], cx: f64) -> Vec<[usize; 3]> {
    tris.iter()
        .copied()
        .filter(|t| {
            let (lo, hi) = t
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &i| {
                    (l.min(x[i].x), h.max(x[i].x))
                });
            lo <= cx && cx <= hi
        })
        .collect()
}

/// Where the triangles cross the line through (cx, h) along z: a vertex of each and the z.
fn crossings<'a>(
    x: &'a [DVec3],
    tris: &'a [[usize; 3]],
    cx: f64,
    h: f64,
) -> impl Iterator<Item = (usize, f64)> + 'a {
    tris.iter().filter_map(move |&[a, b, c]| {
        let (pa, pb, pc) = (x[a], x[b], x[c]);
        let d = (pb.x - pa.x) * (pc.y - pa.y) - (pc.x - pa.x) * (pb.y - pa.y);
        if d.abs() < 1e-12 {
            return None;
        }
        let u = ((cx - pa.x) * (pc.y - pa.y) - (pc.x - pa.x) * (h - pa.y)) / d;
        let v = ((pb.x - pa.x) * (h - pa.y) - (cx - pa.x) * (pb.y - pa.y)) / d;
        (u >= 0. && v >= 0. && u + v <= 1.)
            .then_some((a, pa.z + u * (pb.z - pa.z) + v * (pc.z - pa.z)))
    })
}

/// The body's bust points and its scale: 9 cm (at 1.68 m) either side of the middle, where the
/// body is furthest forward between 62 and 80 % of its height. On a smooth chest (the 1.75 m
/// mannequin's) the most forward point lies at the middle; at the 161 cm avatar's real bust
/// points, 8.6 cm out, this finds them.
fn bust_points(body: &MeshCollider) -> Option<([DVec3; 2], f64)> {
    let (lo, height, s) = body_scale(body)?;
    let v = &body.surface.vertices;
    let point = |cx: f64| {
        let tris = spanning(v, &body.surface.triangles, cx);
        let mut best: Option<DVec3> = None;
        let mut h = lo + 0.62 * height;
        while h < lo + 0.80 * height {
            if let Some(z) = crossings(v, &tris, cx, h).map(|(_, z)| z).reduce(f64::max)
                && best.is_none_or(|b| z > b.z)
            {
                best = Some(DVec3::new(cx, h, z));
            }
            h += 0.005;
        }
        best
    };
    Some(([point(0.09 * s)?, point(-0.09 * s)?], s))
}

struct BustCover {
    cover: f64,
    toward: &'static str,
    /// A vertex of the cloth at the top of the column that reached least.
    vertex: usize,
    scale: f64,
}

/// How far over the bust points the cloth reaches: the least of four columns 3 cm (at 1.68 m)
/// beside them, toward the middle and toward the side, clear of a strap crossing a point and
/// where a neckline or the edge under the arm leaves the bust bare. Each column climbs in
/// half-centimetre steps from the point's height while a triangle of cloth lies over it, seen
/// from the front, within 15 cm in front of the body (the body's own triangles there), over
/// cracks of up to 1.5 cm: the gap between a top edge and a strap further up ends it. None where no cloth covers the bust (no
/// bodice); a top edge under the points reads 0.
fn bust_cover(x: &[DVec3], triangles: &[[usize; 3]], body: &MeshCollider) -> Option<BustCover> {
    let (points, s) = bust_points(body)?;
    let v = &body.surface.vertices;
    let mut worst: Option<BustCover> = None;
    for p in points {
        for (dx, toward) in [(-0.03, "middle"), (0.03, "side")] {
            let cx = p.x + dx * s * p.x.signum();
            let skin = spanning(v, &body.surface.triangles, cx);
            let near = spanning(x, triangles, cx);
            // A vertex of the cloth over (cx, h) just in front of the body there.
            let cloth = |h: f64| {
                let z = crossings(v, &skin, cx, h)
                    .map(|(_, z)| z)
                    .reduce(f64::max)?;
                crossings(x, &near, cx, h)
                    .find(|&(_, zc)| zc > z - 0.01 && zc < z + 0.15)
                    .map(|(i, _)| i)
            };
            let (cover, top) = match cloth(p.y) {
                Some(mut top) => {
                    // Over gaps of up to 1.5 cm: a seam crossing the column (a bust dart's) leaves
                    // a crack of a few millimetres; a strap starts further above an edge.
                    let mut cover = 0.;
                    let mut h = p.y;
                    while let Some((k, i)) = (1..=3).find_map(|k| {
                        let at = h + 0.005 * f64::from(k);
                        (at < p.y + 0.15 * s)
                            .then(|| cloth(at))
                            .flatten()
                            .map(|i| (k, i))
                    }) {
                        h += 0.005 * f64::from(k);
                        (top, cover) = (i, h - p.y);
                    }
                    (cover, top)
                }
                // A top edge under the bust point: cloth just below it, none over it.
                None => match (1..=16).find_map(|k| cloth(p.y - 0.005 * f64::from(k) * s)) {
                    Some(i) => (0., i),
                    None => continue,
                },
            };
            if worst.as_ref().is_none_or(|w| cover < w.cover) {
                worst = Some(BustCover {
                    cover,
                    toward,
                    vertex: top,
                    scale: s,
                });
            }
        }
    }
    worst
}

/// Side seams of a bodice (an edge named side… on a piece with an armhole or an underarm edge)
/// that stand off the body further than the cloth on both sides of them (see [`worst_fin`])
/// along their top 10 cm (at 1.68 m), where that passes FIN_M.
fn side_fins(input: &Input, body: &MeshCollider, floor: f64) -> Vec<Value> {
    let (template, garment, x) = (input.template, input.live.garment, input.live.x);
    let Some((_, _, s)) = body_scale(body) else {
        return Vec::new();
    };
    let bodice = |panel: &str| {
        template
            .panels
            .iter()
            .find(|p| p.id == panel)
            .and_then(|p| p.polygon.as_ref())
            .is_some_and(|poly| {
                poly.edges
                    .iter()
                    .any(|e| e.contains("armhole") || e.contains("underarm"))
            })
    };
    let mut out = Vec::new();
    for seam in &template.seams {
        if template.inactive_seams.contains(&seam.id) {
            continue;
        }
        let refs: Vec<_> = seam.side(false).chain(seam.side(true)).collect();
        if !refs
            .iter()
            .any(|r| r.edge.as_deref().is_some_and(|e| e.starts_with("side")) && bodice(&r.panel))
        {
            continue;
        }
        let Some(compiled) = garment.seams.iter().find(|c| c.id == seam.id) else {
            continue;
        };
        // Each side's cloth: the pieces of its own references.
        let cloth = |b: bool| -> Vec<usize> {
            garment
                .panels
                .iter()
                .filter(|p| seam.side(b).any(|r| r.panel == p.id))
                .flat_map(|p| p.vertices.clone())
                .collect()
        };
        let (side_a, side_b) = (cloth(false), cloth(true));
        let beside: Vec<usize> = side_a.iter().chain(&side_b).copied().collect();
        let points: Vec<DVec3> = compiled
            .pairs
            .iter()
            .map(|pair| pair[0].iter().map(|(v, w)| x[*v] * *w).sum())
            .collect();
        let Some(top) = points.iter().map(|p| p.y).reduce(f64::max) else {
            continue;
        };
        let top_part: Vec<DVec3> = points
            .iter()
            .copied()
            .filter(|p| p.y > top - 0.10 * s)
            .collect();
        let at = |v: &[usize]| -> Vec<DVec3> { v.iter().map(|&i| x[i]).collect() };
        if let Some((fin, p)) = worst_fin(&top_part, [&at(&side_a), &at(&side_b)], body, s)
            && fin > FIN_M * s
        {
            let at = beside
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    x[a].distance_squared(p)
                        .total_cmp(&x[b].distance_squared(p))
                })
                .map_or(json!({}), |v| place(input, v, floor));
            out.push(json!({"seam": seam.id, "cm": cm(fin), "where": at}));
        }
    }
    out
}

/// How far each seam point stands off the body further than the cloth on both sides of it:
/// its distance from the body less the larger of the mean distances of each side's cloth 3–6 cm
/// beside it at its height (at 1.68 m). A fin is a ridge with cloth lying close on both sides;
/// where only one side bellies out (a loose back under the arm) the seam just edges a fold.
/// The largest over `points`, and that point.
fn worst_fin(
    points: &[DVec3],
    sides: [&[DVec3]; 2],
    body: &MeshCollider,
    s: f64,
) -> Option<(f64, DVec3)> {
    let mut worst: Option<(f64, DVec3)> = None;
    for p in points {
        let mean = |cloth: &[DVec3]| {
            let near: Vec<f64> = cloth
                .iter()
                .filter(|c| {
                    let r = DVec2::new(c.x - p.x, c.z - p.z).length();
                    (c.y - p.y).abs() < 0.015 && r > 0.03 * s && r < 0.06 * s
                })
                .map(|c| body.signed_distance(*c))
                .collect();
            (!near.is_empty()).then(|| near.iter().sum::<f64>() / near.len() as f64)
        };
        let (Some(a), Some(b)) = (mean(sides[0]), mean(sides[1])) else {
            continue;
        };
        let fin = body.signed_distance(*p) - a.max(b);
        if worst.is_none_or(|(w, _)| fin > w) {
            worst = Some((fin, *p));
        }
    }
    worst
}

fn kpa(pa: f64) -> f64 {
    (pa / 10.0).round() / 100.0
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn nearest_cloth_vertex(
    garment: &CompiledGarment,
    x: &[DVec3],
    anchor: DVec3,
    panel_hint: Option<&str>,
) -> Option<usize> {
    let best_in = |range: std::ops::Range<usize>| {
        range.filter(|&v| v < x.len()).min_by(|&a, &b| {
            x[a].distance_squared(anchor)
                .total_cmp(&x[b].distance_squared(anchor))
        })
    };
    if let Some(panel_id) = panel_hint
        && let Some(range) = garment.panels.iter().find(|p| p.id == panel_id)
        && let Some(v) = best_in(range.vertices.clone())
    {
        return Some(v);
    }
    best_in(0..x.len())
}

/// Every signal, and the problems they show, most serious first.
pub fn check(input: &Input) -> Value {
    check_with_comfort(input, None)
}

/// [`check`] with pure-CPU 9-zone OGC [`ComfortReport`] evaluation when `input.body` is present
/// and the garment has been simulated.
pub fn check_with_ogc(input: &Input, contact: &OgcSettings) -> Value {
    let evaluated = if input.live.simulated {
        input.evaluate_comfort(contact).ok()
    } else {
        None
    };
    check_with_comfort(input, evaluated.as_ref())
}

/// [`check`] unified with an OGC 9-zone [`ComfortReport`]. When `comfort` is `Some` and the
/// garment has been simulated, hotspots with `ratio >= body_comfort::SHOW_RATIO` are reported
/// in `problems` and `pressure_over_limit`, and structured 9-zone metrics are exposed in
/// `report["comfort"]`.
pub fn check_with_comfort(input: &Input, comfort: Option<&ComfortReport>) -> Value {
    let garment: &CompiledGarment = input.live.garment;
    let x = input.live.x;
    let mut problems: Vec<String> = Vec::new();
    if x.is_empty() || garment.panels.is_empty() {
        return json!({"ok": false, "problems": ["The project has no pieces yet"]});
    }
    let floor = input
        .body
        .map(|b| {
            b.surface
                .vertices
                .iter()
                .map(|v| v.y)
                .fold(f64::INFINITY, f64::min)
        })
        .filter(|f| f.is_finite())
        .unwrap_or_else(|| x.iter().map(|p| p.y).fold(f64::INFINITY, f64::min));
    if !input.live.simulated {
        problems
            .push("Not simulated yet: seams are still apart. Simulate, then check again".into());
    }

    // Seams.
    let seams = agent_ops::describe_seams(input.template, Some(&input.live));
    let mut open = Vec::new();
    for s in &seams {
        if s["active"] == json!(false) {
            continue;
        }
        if s["closed"] == json!(false) {
            let gap = s["gap_mm"].as_f64().unwrap_or(0.);
            open.push(json!({"seam": s["id"], "a": s["a"], "b": s["b"], "gap_mm": gap}));
        }
    }
    open.sort_by(|a, b| {
        b["gap_mm"]
            .as_f64()
            .unwrap_or(0.)
            .total_cmp(&a["gap_mm"].as_f64().unwrap_or(0.))
    });
    for s in &open {
        problems.push(format!(
            "Seam {} is open: {} mm gap between {} and {}",
            s["seam"].as_str().unwrap_or("?"),
            s["gap_mm"],
            s["a"],
            s["b"]
        ));
    }

    // Strain, by triangle: the larger fibre stretch beyond rest.
    let strain: Vec<f64> = garment
        .mesh
        .triangles
        .iter()
        .map(|t| {
            let m = &garment.materials[t.material];
            crate::energy::stretches(x, t, m)
                .iter()
                .map(|s| s - 1.)
                .fold(0., f64::max)
        })
        .collect();
    let strain_limit = |id: &str| {
        input
            .template
            .panels
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| input.template.fabrics.iter().find(|f| f.id == p.fabric))
            .map_or(STRAIN_LIMIT, strain_limit_for_fabric)
    };
    // A single strained triangle at a seam's corner is how a seam pulls on cloth; a strained
    // area, or a very strained spot, is a fit problem.
    let significant = |s: &Value, limit: f64| {
        s["share_of_piece_over_limit_percent"]
            .as_f64()
            .unwrap_or(0.)
            >= SPOT_SHARE_PERCENT
            || s["worst"].as_f64().unwrap_or(0.) >= 2. * limit
    };
    let mut small_spots = Vec::new();
    let strain_spots = if input.live.simulated {
        hot_spots(input, &strain, strain_limit, floor, |v| {
            (v * 1000.).round() / 10.
        })
    } else {
        Vec::new()
    };
    let mut strained = Vec::new();
    for (mut s, limit_percent) in strain_spots {
        s["limit_percent"] = json!(limit_percent);
        if significant(&s, limit_percent) {
            problems.push(format!(
                "Strained {} %: {} ({} % of the piece over {limit_percent:.0} %)",
                s["worst"],
                where_text(&s["where"]),
                s["share_of_piece_over_limit_percent"],
            ));
        } else {
            small_spots.push(format!(
                "strain {} % at {}",
                s["worst"],
                where_text(&s["where"])
            ));
        }
        strained.push(s);
    }

    // Pressure on the body: prefer real 9-zone OGC BodyComfort when available; fall back to
    // legacy per-triangle pressure only when no ComfortReport was supplied.
    let mut pressed = Vec::new();
    let mut comfort_json = Value::Null;
    let mut pressure_measured = input.pressure.is_some();
    if let Some(report) = comfort.filter(|_| input.live.simulated) {
        pressure_measured = true;
        let panel_area = |id: &str| -> Option<f64> {
            garment.panels.iter().find(|p| p.id == id).map(|p| {
                garment.mesh.triangles[p.triangles.clone()]
                    .iter()
                    .map(|t| t.area)
                    .sum::<f64>()
            })
        };
        let total_garment_area: f64 = garment.mesh.triangles.iter().map(|t| t.area).sum();
        let mut hotspot_rows = Vec::with_capacity(report.hotspots.len());
        for h in &report.hotspots {
            let p95_kpa = kpa(h.p95_pa);
            let peak_kpa = kpa(h.peak_pa);
            let limit_kpa = kpa(h.limit_pa);
            let ratio_r = round2(h.ratio);
            let at = nearest_cloth_vertex(garment, x, h.anchor, h.cause.panel())
                .map_or_else(|| json!({}), |v| place(input, v, floor));
            let piece = h
                .cause
                .panel()
                .map(str::to_owned)
                .or_else(|| at["piece"].as_str().map(str::to_owned))
                .unwrap_or_else(|| h.cause.label());
            let piece_area_m2 = panel_area(&piece)
                .or_else(|| at["piece"].as_str().and_then(panel_area))
                .filter(|&a| a > 1e-12)
                .unwrap_or_else(|| total_garment_area.max(1e-12));
            let share_percent = round1((h.area_m2 / piece_area_m2 * 100.0).min(100.0));
            let entry = json!({
                "piece": piece,
                "zone": h.zone.id(),
                "zone_label": h.zone.label(),
                "limit_kpa": limit_kpa,
                "worst": p95_kpa,
                "p95_kpa": p95_kpa,
                "peak_kpa": peak_kpa,
                "ratio": ratio_r,
                "over_limit": h.over_limit,
                "cause": h.cause.label(),
                "cause_kind": h.cause.kind_label(),
                "area_cm2": round1(h.area_m2 * 1e4),
                "share_of_piece_over_limit_percent": share_percent,
                "force_n": round2(h.force_n),
                "height_cm": cm(h.anchor.y - floor),
                "where": at,
            });
            if h.ratio >= body_comfort::SHOW_RATIO && significant(&entry, limit_kpa) {
                problems.push(format!(
                    "Tight ({}): {:.2} kPa ({:.2}× the {:.1} kPa limit, peak {:.2} kPa) — {}: {} at {}",
                    h.zone.label(),
                    p95_kpa,
                    ratio_r,
                    limit_kpa,
                    peak_kpa,
                    h.cause.kind_label(),
                    h.cause.label(),
                    where_text(&entry["where"]),
                ));
                pressed.push(entry.clone());
            } else if h.ratio >= body_comfort::SHOW_RATIO || h.over_limit {
                small_spots.push(format!(
                    "{:.2} kPa ({:.2}×) at {} ({})",
                    p95_kpa,
                    ratio_r,
                    h.zone.label(),
                    h.cause.label(),
                ));
            }
            hotspot_rows.push(entry);
        }
        let peak_vertex_pa = report.pressure_pa.iter().copied().fold(0.0_f64, f64::max);
        let worst = report.worst();
        comfort_json = json!({
            "zone_weighting": report.zone_weighting,
            "show_ratio": body_comfort::SHOW_RATIO,
            "peak_p95_kpa": kpa(report.peak_p95_pa()),
            "peak_kpa": kpa(peak_vertex_pa),
            "worst_ratio": round2(worst.map_or(0.0, |h| h.ratio)),
            "worst_zone": worst.map(|h| h.zone.id()),
            "worst_zone_label": worst.map(|h| h.zone.label()),
            "total_normal_force_n": round2(report.total_normal_force_n),
            "contact_area_cm2": round1(report.contact_area_m2 * 1e4),
            "over_limit_area_cm2": round1(report.over_limit_area_m2 * 1e4),
            "membrane_share": round3(report.membrane_share),
            "line_share": round3(report.line_share),
            "contacts": report.contacts,
            "hotspots": hotspot_rows,
        });
    } else {
        let pressure_spots = match (&input.pressure, input.live.simulated) {
            (Some(p), true) => hot_spots(
                input,
                p,
                |_| PRESSURE_LIMIT_PA,
                floor,
                |v| (v / 10.).round() / 100.,
            ),
            _ => Vec::new(),
        };
        for (s, limit_kpa) in pressure_spots {
            if significant(&s, limit_kpa) {
                problems.push(format!(
                    "Tight: {} kPa on the body at {}",
                    s["worst"],
                    where_text(&s["where"])
                ));
            } else {
                small_spots.push(format!("{} kPa at {}", s["worst"], where_text(&s["where"])));
            }
            pressed.push(s);
        }
    }

    // Cloth inside the body.
    let mut inside = Vec::new();
    if let Some(body) = input.body.filter(|b| !b.surface.vertices.is_empty()) {
        for range in &garment.panels {
            let (mut count, mut deepest) = (0usize, None::<(usize, f64)>);
            for v in range.vertices.clone() {
                let depth = -body.signed_distance(x[v]);
                if depth > INSIDE_LIMIT_M {
                    count += 1;
                    if deepest.is_none_or(|(_, d)| depth > d) {
                        deepest = Some((v, depth));
                    }
                }
            }
            if let Some((v, depth)) = deepest {
                let at = place(input, v, floor);
                problems.push(format!(
                    "Inside the body: {count} point(s) of {}, up to {:.1} cm deep, at {}",
                    range.id,
                    depth * 100.,
                    where_text(&at)
                ));
                inside.push(json!({
                    "piece": range.id,
                    "points": count,
                    "deepest_cm": cm(depth),
                    "where": at,
                }));
            }
        }
    }

    // What a bodice covers and how close its side seams lie, from the drape and the body.
    let (mut cover_report, mut fins) = (None, Vec::new());
    if let Some(body) = input.body.filter(|b| !b.surface.vertices.is_empty())
        && input.live.simulated
    {
        let triangles: Vec<[usize; 3]> =
            garment.mesh.triangles.iter().map(|t| t.vertices).collect();
        if let Some(cover) = bust_cover(x, &triangles, body) {
            let at = place(input, cover.vertex, floor);
            if cover.cover < BUST_COVER_M * cover.scale {
                problems.push(format!(
                    "The bust shows: the cloth reaches only {:.0} cm over the bust point, toward \
                     the {}, at {}; a bodice usually covers 5 cm or more over it. Raise the top \
                     edge or the straps' roots there, unless it is meant",
                    cover.cover * 100.,
                    cover.toward,
                    where_text(&at)
                ));
            }
            cover_report = Some(json!({
                "cm_over_bust_point": cm(cover.cover),
                "toward": cover.toward,
                "where": at,
            }));
        }
        fins = side_fins(input, body, floor);
        for f in &fins {
            problems.push(format!(
                "Fin: the side seam {} stands {} cm further off the body than the cloth beside \
                 it, at {}: the bodice is too wide there, or its side seam starts below the bust",
                f["seam"].as_str().unwrap_or("?"),
                f["cm"],
                where_text(&f["where"])
            ));
        }
    }

    // Settling: how fast the cloth still moves.
    let n = input.v.len().min(x.len());
    let (mut sum, mut max, mut kinetic) = (0., 0f64, 0.);
    for (i, v) in input.v.iter().take(n).enumerate() {
        let s2 = v.length_squared();
        sum += s2;
        max = max.max(s2.sqrt());
        kinetic += 0.5 * garment.mesh.masses.get(i).copied().unwrap_or(0.) * s2;
    }
    let rms = if n > 0 { (sum / n as f64).sqrt() } else { 0. };
    let settled = input.live.simulated && max < SETTLED_MAX_SPEED && rms < SETTLED_RMS_SPEED;
    if input.live.simulated && !settled {
        problems.push(format!(
            "Still moving ({:.1} cm/s on average, up to {:.0} cm/s): simulate longer before \
             judging the drape",
            rms * 100.,
            max * 100.
        ));
    }

    problems.extend(pattern_checks(input.template, input.body_cm));

    // What the document itself says is wrong, beyond what is above. A seam allowed to ease (a
    // sleeve cap) is meant to join unequal lengths: the note that no gathering is modelled is
    // not a problem, and it would keep a shirt with set-in sleeves from ever being ok.
    let eased: Vec<&str> = input
        .template
        .seams
        .iter()
        .filter(|s| s.allow_ease)
        .map(|s| s.id.as_str())
        .collect();
    for w in agent_ops::warnings(input.template, Some(&input.live)) {
        let meant = w.contains("no physical gathering model")
            && eased.iter().any(|id| w.starts_with(&format!("{id}:")));
        if !w.contains("open") && !meant && !problems.contains(&w) {
            problems.push(w);
        }
    }

    json!({
        "ok": problems.is_empty(),
        "problems": problems,
        "simulated": input.live.simulated,
        "seams": {"total": seams.len(), "open": open},
        "strain_over_limit": strained,
        "strain_limit_percent": STRAIN_LIMIT * 100.,
        "small_spots": small_spots,
        "pressure_over_limit": pressed,
        "pressure_limit_kpa": PRESSURE_LIMIT_PA / 1000.,
        "pressure_measured": pressure_measured,
        "comfort": comfort_json,
        "inside_body": inside,
        "bust_cover": cover_report,
        "side_fins": fins,
        "settling": {
            "settled": settled,
            "rms_speed_cm_s": (rms * 1000.).round() / 10.,
            "max_speed_cm_s": (max * 1000.).round() / 10.,
            "kinetic_energy_mj": (kinetic * 1e6).round() / 1e3,
        },
    })
}

/// A garment's girth at the height of `at`, as a tape around it reads it: the cuts through
/// every piece there whose middle lies within `reach` (horizontally) of `at`, so sleeves on
/// arms further out stay out, closed with the shortest loop around them all (their convex
/// hull). None when the plane misses the garment.
pub fn garment_girth(x: &[DVec3], triangles: &[[usize; 3]], at: DVec3, reach: f64) -> Option<f64> {
    let flat = |p: DVec3| DVec2::new(p.x - at.x, p.z - at.z);
    let mut points: Vec<DVec2> = Vec::new();
    for cut in crate::measure3d::level_cuts(x, triangles, at.y) {
        if cut.points.is_empty() {
            continue;
        }
        let middle = cut.points.iter().map(|p| flat(*p)).sum::<DVec2>() / cut.points.len() as f64;
        if middle.length() <= reach {
            points.extend(cut.points.iter().map(|p| flat(*p)));
        }
    }
    if points.len() < 3 {
        return None;
    }
    // Monotone chain convex hull.
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let cross = |o: DVec2, a: DVec2, b: DVec2| (a - o).perp_dot(b - o);
    let mut hull: Vec<DVec2> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        let iter: Box<dyn Iterator<Item = &DVec2>> = if pass == 0 {
            Box::new(points.iter())
        } else {
            Box::new(points.iter().rev())
        };
        for &p in iter {
            while hull.len() >= start + 2
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    Some(
        (0..hull.len())
            .map(|i| hull[i].distance(hull[(i + 1) % hull.len()]))
            .sum(),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_brief_answer_lists_each_problem_once_with_its_place() {
        let full = json!({
            "ok": false, "simulated": true,
            "problems": ["Seam seam_7 is open: 75.0 mm gap between …",
                         "Strained 126.0 %: panel_3 bottom right near underarm-right, 122 cm up"],
            "seams": {"total": 14, "open": [{"seam": "seam_7", "gap_mm": 75.0}]},
            "strain_over_limit": [{"piece": "panel_3", "worst": 126.0, "where": {"area": "bottom right"}}],
            "pressure_over_limit": [], "small_spots": [], "inside_body": [],
            "settling": {"settled": false, "rms_speed_cm_s": 4.4},
        });
        let short = brief(&full);
        assert_eq!(short["problems"], full["problems"]);
        assert_eq!(short["seams"], json!({"total": 14, "open": 1}));
        assert_eq!(short["settled"], json!(false));
        assert!(short.get("strain_over_limit").is_none());
        assert!(short["details"].as_str().unwrap().contains("details true"));
        assert!(short.to_string().len() < full.to_string().len());
        // All well: no pointer to details.
        let ok = brief(&json!({"ok": true, "simulated": true, "problems": [],
            "seams": {"total": 4, "open": []}, "settling": {"settled": true}}));
        assert!(ok.get("details").is_none());
    }

    use super::*;

    fn preset_fabric(id: &str) -> Fabric {
        let preset = crate::fabrics::PRESETS.iter().find(|p| p.id == id).unwrap();
        Fabric {
            id: preset.id.into(),
            name: preset.name.into(),
            properties: preset.properties(),
            provenance: None,
        }
    }

    #[test]
    fn strain_limits_follow_fabric_extension_in_both_directions() {
        for id in [
            "cotton", "silk", "wool", "denim", "linen", "nylon", "leather",
        ] {
            assert_eq!(strain_limit_for_fabric(&preset_fabric(id)), 0.08, "{id}");
        }
        assert_eq!(strain_limit_for_fabric(&preset_fabric("jersey")), 0.16);
        let mut stretch = preset_fabric("stretch");
        assert_eq!(strain_limit_for_fabric(&stretch), 0.25);
        stretch.id = "woven-reference".into();
        assert_eq!(strain_limit_for_fabric(&stretch), 0.08);
    }

    #[test]
    fn a_stretch_piece_tolerates_eighteen_percent_but_flags_excessive_strain() {
        let mut template = GarmentTemplate::two_panel_demo();
        template.panels.truncate(1);
        template.seams.clear();
        for (fabric, strain, limit) in [
            ("stretch", 0.18, None),
            ("stretch", 0.35, Some(25)),
            ("stretch", 0.55, Some(25)),
            ("cotton", 0.18, Some(8)),
        ] {
            template.fabrics = vec![preset_fabric(fabric)];
            template.panels[0].fabric = fabric.into();
            let garment = template.compile().unwrap();
            let x: Vec<_> = garment
                .initial_state
                .x
                .iter()
                .map(|p| p * (1. + strain))
                .collect();
            let v = vec![DVec3::ZERO; x.len()];
            let report = check(&Input {
                template: &template,
                live: Live {
                    garment: &garment,
                    x: &x,
                    simulated: true,
                },
                v: &v,
                body: None,
                pressure: None,
                body_cm: None,
            });
            assert_eq!(report["ok"], json!(limit.is_none()), "{report}");
            let problems = report["problems"].as_array().unwrap();
            let spots = report["strain_over_limit"].as_array().unwrap();
            if let Some(limit) = limit {
                assert_eq!(spots.len(), 1, "{report}");
                assert_eq!(spots[0]["limit_percent"].as_f64(), Some(f64::from(limit)));
                assert_eq!(problems.len(), 1, "{report}");
                let problem = problems[0].as_str().unwrap();
                assert!(problem.starts_with("Strained"), "{problem}");
                assert!(
                    problem.ends_with(&format!("of the piece over {limit} %)")),
                    "{problem}"
                );
            } else {
                assert!(problems.is_empty() && spots.is_empty(), "{report}");
            }
        }
    }

    #[test]
    fn a_garment_girth_closes_around_pieces_cut_apart() {
        // Four separate flat pieces, one per side of a 20 cm square tube around the y axis,
        // and a sleeve-like piece far out to the side.
        let mut x = Vec::new();
        let mut triangles = Vec::new();
        let mut quad = |a: DVec3, b: DVec3| {
            let k = x.len();
            x.extend([a, b, b + DVec3::Y, a + DVec3::Y]);
            triangles.push([k, k + 1, k + 2]);
            triangles.push([k, k + 2, k + 3]);
        };
        let c = [(-0.1, -0.1), (0.1, -0.1), (0.1, 0.1), (-0.1, 0.1)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            quad(DVec3::new(a.0, 0., a.1), DVec3::new(b.0, 0., b.1));
        }
        quad(DVec3::new(0.6, 0., -0.05), DVec3::new(0.6, 0., 0.05));
        let girth = garment_girth(&x, &triangles, DVec3::new(0., 0.5, 0.), 0.3).unwrap();
        assert!((girth - 0.8).abs() < 1e-6, "{girth}");
    }

    #[test]
    fn a_laid_out_garment_is_not_judged_and_an_open_seam_is_found() {
        let template = crate::garment::presets::tshirt(
            &crate::garment::presets::TshirtMeasurements::default(),
            1,
        )
        .unwrap();
        let garment = template.compile().unwrap();
        let x = garment.initial_state.x.clone();
        let v = vec![DVec3::ZERO; x.len()];
        let report = check(&Input {
            template: &template,
            live: Live {
                garment: &garment,
                x: &x,
                simulated: false,
            },
            v: &v,
            body: None,
            pressure: None,
            body_cm: None,
        });
        assert_eq!(report["ok"], json!(false));
        assert!(
            report["problems"][0]
                .as_str()
                .unwrap()
                .contains("Not simulated")
        );

        // Pretend it draped: seams apart stay open, a fast point is still moving, a pulled
        // triangle is strained.
        let mut moved = x.clone();
        for p in &mut moved {
            p.y -= 0.01;
        }
        let tri = garment.mesh.triangles[0].vertices;
        let pull = (moved[tri[0]] - moved[tri[1]]) * 0.5;
        moved[tri[0]] += pull;
        let mut v = v;
        v[0] = DVec3::new(0., 0.3, 0.);
        let report = check(&Input {
            template: &template,
            live: Live {
                garment: &garment,
                x: &moved,
                simulated: true,
            },
            v: &v,
            body: None,
            pressure: Some(vec![3000.; garment.mesh.triangles.len()]),
            body_cm: None,
        });
        let problems: Vec<&str> = report["problems"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            problems.iter().any(|p| p.starts_with("Seam ")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.starts_with("Strained")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.starts_with("Tight")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.starts_with("Still moving")),
            "{problems:?}"
        );
        assert_eq!(report["settling"]["settled"], json!(false));
        let spot = &report["strain_over_limit"][0]["where"];
        assert!(spot["piece"].is_string() && spot["near"]["segment"].is_string());
    }

    fn mannequin() -> MeshCollider {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
        let surface = crate::avatar::SurfaceMesh::load_obj(&path).unwrap();
        MeshCollider::new(std::sync::Arc::new(surface), 1e5).unwrap()
    }

    /// The body's front (largest z) at (x, y).
    fn front(body: &MeshCollider, x: f64, y: f64) -> f64 {
        let v = &body.surface.vertices;
        let tris = spanning(v, &body.surface.triangles, x);
        crossings(v, &tris, x, y)
            .map(|(_, z)| z)
            .fold(f64::NEG_INFINITY, f64::max)
    }

    #[test]
    fn the_bust_shows_over_a_low_top_edge() {
        let body = mannequin();
        let ([l, r], s) = bust_points(&body).unwrap();
        // The mannequin's bust points: on either side, at about 70 % of its 1.75 m.
        assert!(
            l.x > 0.05 && r.x < -0.05 && (l.y - r.y).abs() < 0.03,
            "{l} {r}"
        );
        assert!((1.15..1.35).contains(&l.y), "{l}");
        // A sheet of cloth just in front of the bust, from 15 cm under its points up to `top`
        // over them, in 1 cm squares.
        let sheet = |top: f64| {
            let (mut x, mut triangles) = (Vec::new(), Vec::new());
            let (nx, ny) = (41, ((top + 0.15) / 0.01).round() as usize + 1);
            for j in 0..ny {
                for i in 0..nx {
                    x.push(DVec3::new(
                        -0.2 + 0.01 * i as f64,
                        l.y - 0.15 + 0.01 * j as f64,
                        l.z + 0.01,
                    ));
                    if i + 1 < nx && j + 1 < ny {
                        let k = j * nx + i;
                        triangles.push([k, k + 1, k + nx + 1]);
                        triangles.push([k, k + nx + 1, k + nx]);
                    }
                }
            }
            (x, triangles)
        };
        let (x, t) = sheet(0.02);
        let low = bust_cover(&x, &t, &body).unwrap();
        assert!(low.cover < BUST_COVER_M * s, "{}", low.cover);
        let (x, t) = sheet(0.10);
        let high = bust_cover(&x, &t, &body).unwrap();
        assert!(high.cover >= BUST_COVER_M * s, "{}", high.cover);
        // Cloth only at the waist (a skirt) does not cover the bust: no bodice to judge.
        let (mut x, t) = sheet(0.);
        for p in &mut x {
            p.y -= 0.3;
        }
        assert!(bust_cover(&x, &t, &body).is_none());
    }

    #[test]
    fn a_seam_standing_off_the_body_is_a_fin() {
        let body = mannequin();
        let s = body_scale(&body).unwrap().2;
        let y = 1.15;
        // Cloth 4.5 cm either side of a seam at the front's middle, `off` off the body.
        let cloth = |x: f64, off: f64| [DVec3::new(x, y, front(&body, x, y) + off)];
        let seam = |off: f64| [DVec3::new(0., y, front(&body, 0., y) + off)];
        let (left, right) = (cloth(-0.045, 0.005), cloth(0.045, 0.005));
        let (fin, _) = worst_fin(&seam(0.04), [&left, &right], &body, s).unwrap();
        assert!(fin > FIN_M * s, "{fin}");
        let (flat, _) = worst_fin(&seam(0.008), [&left, &right], &body, s).unwrap();
        assert!(flat < FIN_M * s, "{flat}");
        // One side bellying out as far as the seam: the seam edges a fold, no fin.
        let loose = cloth(0.045, 0.035);
        let (fold, _) = worst_fin(&seam(0.04), [&left, &loose], &body, s).unwrap();
        assert!(fold < FIN_M * s, "{fold}");
    }

    #[test]
    fn odd_pattern_choices_are_pointed_out() {
        let shirt = crate::garment::presets::shirt(&Default::default(), 1).unwrap();
        // A drafted shirt passes.
        assert_eq!(
            pattern_checks(&shirt, Some([168., 88., 70., 96., 60., 78.])),
            Vec::<String>::new()
        );
        let dress = crate::garment::presets::dress(&Default::default(), 1).unwrap();
        assert_eq!(pattern_checks(&dress, None), Vec::<String>::new());
        // Its front's side seam cut to 2.5 cm and its neckline scooped 25 cm do not.
        let mut odd = shirt.clone();
        let front = odd.panels.iter_mut().find(|p| p.id == "front").unwrap();
        let q = front.polygon.as_mut().unwrap();
        let side = q.edges.iter().position(|e| e == "side-right").unwrap();
        let n = q.points.len();
        let (a, b) = (q.points[side], q.points[(side + 1) % n]);
        q.points[(side + 1) % n] = a + (b - a).normalize() * 0.025;
        let neck = q.edges.iter().position(|e| e == "neck-bottom").unwrap();
        q.points[neck].y += 0.25;
        q.points[(neck + 1) % n].y += 0.25;
        let found = pattern_checks(&odd, None);
        assert!(found.iter().any(|f| f.contains("side seam")), "{found:?}");
        assert!(found.iter().any(|f| f.contains("neckline")), "{found:?}");
    }

    #[test]
    fn comfort_hotspot_requires_minimum_area_or_double_limit_to_flag_problem() {
        let mut template = GarmentTemplate::two_panel_demo();
        template.panels.truncate(1);
        template.seams.clear();
        template.panels[0].id = "front".into();
        template.panels[0].pattern.width = 0.25;
        template.panels[0].pattern.height = 0.25;
        template.panels[0].polygon = None;
        let garment = template.compile().unwrap();
        let x = garment.initial_state.x.clone();
        let v = vec![DVec3::ZERO; x.len()];
        let anchor = x[0];
        let input = Input {
            template: &template,
            live: Live {
                garment: &garment,
                x: &x,
                simulated: true,
            },
            v: &v,
            body: None,
            pressure: None,
            body_cm: None,
        };
        let make_report = |area_m2: f64, ratio: f64| -> body_comfort::ComfortReport {
            let limit_pa = body_comfort::Zone::NeckClavicle.limit_pa();
            let p95_pa = limit_pa * ratio;
            body_comfort::ComfortReport {
                pressure_pa: vec![p95_pa],
                total_normal_force_n: 0.5,
                contact_area_m2: area_m2,
                over_limit_area_m2: area_m2,
                contacts: 1,
                zone_weighting: true,
                hotspots: vec![body_comfort::Hotspot {
                    p95_pa,
                    peak_pa: p95_pa * 1.05,
                    ratio,
                    zone: body_comfort::Zone::NeckClavicle,
                    limit_pa,
                    anchor,
                    normal: DVec3::Z,
                    centroid: anchor,
                    area_m2,
                    force_n: 0.5,
                    cause: body_comfort::Cause::Membrane {
                        panel: "front".into(),
                    },
                    over_limit: true,
                }],
                ..Default::default()
            }
        };

        // 1. Tiny pinprick (1 cm² = 0.16% < 1.0% of 625 cm² panel) at 1.30x (< 2.0x):
        //    must NOT fail `ok` and must be routed to `small_spots`.
        let tiny_report = make_report(1e-4, 1.30);
        let res_tiny = check_with_comfort(&input, Some(&tiny_report));
        assert_eq!(res_tiny["ok"], json!(true), "{res_tiny:#}");
        assert!(res_tiny["problems"].as_array().unwrap().is_empty());
        assert!(
            !res_tiny["small_spots"].as_array().unwrap().is_empty(),
            "tiny comfort hotspot should be recorded in small_spots: {res_tiny:#}"
        );

        // 2. Significant area (100 cm² = 16% >= 1.0%) at 1.30x: must flag a Tight problem.
        let wide_report = make_report(0.01, 1.30);
        let res_wide = check_with_comfort(&input, Some(&wide_report));
        assert_eq!(res_wide["ok"], json!(false), "{res_wide:#}");
        assert!(
            res_wide["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p.as_str().is_some_and(|s| s.starts_with("Tight ("))),
            "expected Tight problem for significant-area hotspot: {res_wide:#}"
        );

        // 3. Tiny area (1 cm² < 1.0%) at >= 2.0x limit (2.10x): severe peak still flags a problem.
        let severe_report = make_report(1e-4, 2.10);
        let res_severe = check_with_comfort(&input, Some(&severe_report));
        assert_eq!(res_severe["ok"], json!(false), "{res_severe:#}");
        assert!(
            res_severe["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p.as_str().is_some_and(|s| s.starts_with("Tight ("))),
            "expected Tight problem for >= 2x severity hotspot: {res_severe:#}"
        );
    }
}
