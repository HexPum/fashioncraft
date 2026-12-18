//! Superimpose Over and Under bring a piece to its seam before laying it on the pieces it is
//! sewn to (issue #42). The bring is one rigid translation, no rotation, so nothing can flip;
//! a piece already on its seam is not moved by it; a piece with no sewn points is laid as
//! before and says so. Hostile constructions reuse those that broke earlier attempts: curved
//! and moved targets, near-straight bowed seams, seams to internal lines, a tubular cuff, an
//! already placed band collar and repeated presses. CPU only.
use fashioncraft::{
    garment::{
        CompiledGarment, GarmentTemplate,
        domain::InternalLine,
        polygon::PolygonPattern,
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
        template::{Panel, Placement},
        transfer::{self, SeamApproach},
    },
    model::Pattern,
    vbd::VbdSolver,
};
use glam::{DVec2, DVec3};
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

/// The app's clearance: two contact radii (3 mm) plus 2 mm.
const OFFSET: f64 = 0.008;

fn closest_on_tri(q: DVec3, [a, b, c]: [DVec3; 3]) -> DVec3 {
    let (e1, e2) = (b - a, c - a);
    let d = q - a;
    let (g11, g12, g22) = (e1.dot(e1), e1.dot(e2), e2.dot(e2));
    let det = g11 * g22 - g12 * g12;
    if det > 1e-30 {
        let (r1, r2) = (d.dot(e1), d.dot(e2));
        let s = (r1 * g22 - r2 * g12) / det;
        let u = (g11 * r2 - g12 * r1) / det;
        if s >= 0. && u >= 0. && s + u <= 1. {
            return a + e1 * s + e2 * u;
        }
    }
    let seg = |p: DVec3, r: DVec3| {
        let along = r - p;
        let k = ((q - p).dot(along) / along.length_squared().max(1e-30)).clamp(0., 1.);
        p + along * k
    };
    [seg(a, b), seg(b, c), seg(c, a)]
        .into_iter()
        .min_by(|u, v| u.distance_squared(q).total_cmp(&v.distance_squared(q)))
        .unwrap()
}

/// Distance from `q` to the surface `tris` and its signed distance along the nearest face's
/// normal turned away from the vertical axis through `axis` (outside positive).
fn signed_to_surface(q: DVec3, x: &[DVec3], tris: &[[usize; 3]], axis: DVec3) -> (f64, f64) {
    let mut best = (f64::INFINITY, q, DVec3::ZERO);
    for t in tris {
        let [a, b, c] = t.map(|i| x[i]);
        let p = closest_on_tri(q, [a, b, c]);
        let d = p.distance_squared(q);
        if d < best.0 {
            best = (d, p, (b - a).cross(c - a).normalize_or_zero());
        }
    }
    let (d, p, mut n) = best;
    let mut away = p - axis;
    away.y = 0.;
    if n.dot(away) < 0. {
        n = -n;
    }
    (d.sqrt(), (q - p).dot(n))
}

fn rect_polygon(w: f64, h: f64, lines: Vec<InternalLine>) -> PolygonPattern {
    PolygonPattern {
        points: vec![
            DVec2::new(0., 0.),
            DVec2::new(w, 0.),
            DVec2::new(w, h),
            DVec2::new(0., h),
        ],
        edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
        subdivisions: 2,
        meshing: None,
        curves: Default::default(),
        holes: vec![],
        lines,
        target_lengths: Default::default(),
        seam_allowances: Default::default(),
        notches: Default::default(),
        corner_treatments: Default::default(),
    }
}

fn panel(id: &str, w: f64, h: f64, translation: DVec3, lines: Vec<InternalLine>) -> Panel {
    let mut base = GarmentTemplate::two_panel_demo().panels.remove(0);
    base.id = id.into();
    base.name = id.into();
    base.pattern = Pattern {
        width: w,
        height: h,
        nx: 4,
        ny: 4,
    };
    base.polygon = Some(rect_polygon(w, h, lines));
    base.placement = Placement {
        translation,
        rotation_degrees: DVec3::ZERO,
    };
    base.pins.clear();
    base
}

fn boundary(panel: &str, edge: &str, range: [f64; 2]) -> BoundaryRef {
    BoundaryRef {
        reversed: false,
        panel: panel.into(),
        side: Side::Top,
        edge: Some(edge.into()),
        range,
    }
}

fn seam(id: &str, a: BoundaryRef, b: BoundaryRef, reverse_b: bool) -> SeamSpec {
    SeamSpec {
        id: id.into(),
        a,
        b,
        a_tail: vec![],
        b_tail: vec![],
        reverse_b,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    }
}

fn template(panels: Vec<Panel>, seams: Vec<SeamSpec>) -> GarmentTemplate {
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels = panels;
    t.seams = seams;
    t
}

/// Bend `vertices` round a vertical cylinder of radius `r` about `centre`, the material's
/// middle at angle `theta0` from +z, its top (v = 0) at height `y_top`.
#[allow(clippy::too_many_arguments)]
fn wrap(
    x: &mut [DVec3],
    uv: &[DVec2],
    vertices: Range<usize>,
    width: f64,
    r: f64,
    centre: DVec3,
    theta0: f64,
    y_top: f64,
) {
    for v in vertices {
        let theta = theta0 + (uv[v].x - width * 0.5) / r;
        x[v] = DVec3::new(
            centre.x + r * theta.sin(),
            y_top - uv[v].y,
            centre.z + r * theta.cos(),
        );
    }
}

fn range_of<'a>(g: &'a CompiledGarment, id: &str) -> &'a Range<usize> {
    &g.panels.iter().find(|p| p.id == id).unwrap().vertices
}

fn triangles_of(g: &CompiledGarment, ids: &[&str]) -> Vec<[usize; 3]> {
    g.panels
        .iter()
        .filter(|p| ids.contains(&p.id.as_str()))
        .flat_map(|p| g.mesh.triangles[p.triangles.clone()].iter())
        .map(|t| t.vertices)
        .collect()
}

/// Sewn point pairs (moved piece, partner) of every compiled seam between `moved` and the
/// pieces `partners`, at positions `x`, with the material points of the moved side.
fn sewn(
    g: &CompiledGarment,
    x: &[DVec3],
    moved: &str,
    partners: &[&str],
) -> Vec<(DVec3, DVec3, DVec2, DVec2)> {
    let range = |id: &str| range_of(g, id).clone();
    let inside = |side: &[(usize, f64); 2], r: &Range<usize>| {
        r.contains(&side[0].0) && side.iter().all(|&(v, w)| w == 0. || r.contains(&v))
    };
    let at = |side: &[(usize, f64); 2]| side.iter().map(|&(v, w)| x[v] * w).sum::<DVec3>();
    let uv = |side: &[(usize, f64); 2]| side.iter().map(|&(v, w)| g.mesh.uv[v] * w).sum::<DVec2>();
    let mine = range(moved);
    let theirs: Vec<Range<usize>> = partners.iter().map(|p| range(p)).collect();
    let mut out = vec![];
    for s in &g.seams {
        for [a, b] in &s.pairs {
            for (m, p) in [(a, b), (b, a)] {
                if inside(m, &mine) && theirs.iter().any(|r| inside(p, r)) {
                    out.push((at(m), at(p), uv(m), uv(p)));
                }
            }
        }
    }
    out
}

fn gaps(pairs: &[(DVec3, DVec3, DVec2, DVec2)]) -> (f64, f64) {
    let mut d: Vec<f64> = pairs.iter().map(|(m, p, _, _)| m.distance(*p)).collect();
    d.sort_by(f64::total_cmp);
    (d[d.len() / 2], *d.last().unwrap())
}

fn with(x: &[DVec3], range: &Range<usize>, laid: &[DVec3]) -> Vec<DVec3> {
    let mut out = x.to_vec();
    for (v, p) in range.clone().zip(laid) {
        out[v] = *p;
    }
    out
}

/// Area-weighted normal of the piece's own triangles as they wind, unit length.
fn mean_normal(g: &CompiledGarment, x: &[DVec3], id: &str) -> DVec3 {
    let p = g.panels.iter().find(|p| p.id == id).unwrap();
    g.mesh.triangles[p.triangles.clone()]
        .iter()
        .map(|t| {
            let [a, b, c] = t.vertices.map(|i| x[i]);
            (b - a).cross(c - a)
        })
        .sum::<DVec3>()
        .normalize()
}

fn mean_y(x: &[DVec3], range: &Range<usize>) -> f64 {
    x[range.clone()].iter().map(|p| p.y).sum::<f64>() / range.len() as f64
}

fn max_move(a: &[DVec3], b: &[DVec3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(p, q)| p.distance(*q))
        .fold(0., f64::max)
}

fn bits_equal(a: &[DVec3], b: &[DVec3]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(p, q)| p.to_array().map(f64::to_bits) == q.to_array().map(f64::to_bits))
}

fn solver_accepts(g: &CompiledGarment, x: &[DVec3]) -> Result<(), String> {
    let mut state = g.initial_state.clone();
    state.x = x.to_vec();
    state.v.iter_mut().for_each(|v| *v = DVec3::ZERO);
    VbdSolver::new(Arc::new(g.clone()), None, &state)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn press(
    g: &CompiledGarment,
    x: &[DVec3],
    moved: &str,
    partners: &[&str],
    axis: DVec3,
    over: bool,
) -> (Vec<DVec3>, SeamApproach) {
    let set: BTreeSet<&str> = partners.iter().copied().collect();
    transfer::superimpose_along_seams(g, x, moved, &set, axis, over, OFFSET)
        .expect("the piece has a target to lie on")
}

/// A 36 × 30 cm target wrapped round a cylinder (R = 0.2 m) about `centre` at `theta0`, and a
/// 12 × 8 cm piece whose top edge is sewn, in the same direction, to the middle third of the
/// target's top edge, starting flat at `start`, tens of centimetres off to the side.
fn facing_on_curved_target(
    centre: DVec3,
    theta0: f64,
    start: DVec3,
) -> (GarmentTemplate, CompiledGarment, Vec<DVec3>) {
    let t = template(
        vec![
            panel("target", 0.36, 0.30, DVec3::ZERO, vec![]),
            panel("facing", 0.12, 0.08, start, vec![]),
        ],
        vec![seam(
            "facing-top",
            boundary("target", "top", [1. / 3., 2. / 3.]),
            boundary("facing", "top", [0., 1.]),
            false,
        )],
    );
    let g = t.compile().unwrap();
    let mut x = g.initial_state.x.clone();
    wrap(
        &mut x,
        &g.mesh.uv,
        range_of(&g, "target").clone(),
        0.36,
        0.20,
        centre,
        theta0,
        1.30,
    );
    (t, g, x)
}

/// The sewing direction is as intended: along the seam, the moved piece's material runs the
/// same way as the partner's (12 cm of facing on the target's middle 12 cm).
fn assert_same_direction(pairs: &[(DVec3, DVec3, DVec2, DVec2)], shift: f64) {
    for (_, _, m, p) in pairs {
        assert!(
            (p.x - m.x - shift).abs() < 1e-6,
            "fixture: seam runs the wrong way ({m} on {p})"
        );
    }
}

/// (a) and (f): the reported case. A piece starting beside a curved target, also a target
/// that has moved elsewhere or turned round the body, comes to its seam and lies at the
/// clearance outside it (Over) or inside it (Under), where v0.2.7 left it hovering tens of
/// centimetres away.
///
/// Tolerance on the seam: the flat 12 cm seam edge meets a 12 cm arc of R = 0.2 m. The bring
/// matches them up to the arc's sagitta (9 mm, radial), which the projection onto the surface
/// removes; what is left is the clearance itself plus the arc's tangential mismatch,
/// sagitta × sin(half the arc's angle) ≈ 9 mm × 0.3 ≈ 3 mm. The bring does not turn the
/// piece, so where the target is turned by θ from the piece's own facing, the projection
/// foreshortens the piece's half width w/2 to (w/2)·cos θ and the seam's ends land
/// (w/2)(1 − cos θ) short: 0 at θ = 0, 3.6 mm at 20°, 27 mm at 57° (a known limit). So every
/// sewn pair ends within clearance + 3 mm + (w/2)(1 − cos θ).
#[test]
fn a_piece_beside_a_curved_or_moved_target_is_brought_to_its_seam_and_laid_on_it() {
    let cases = [
        (
            "front target, piece 40 cm aside",
            DVec3::new(0., 1., 0.),
            0.,
            DVec3::new(0.60, 1.25, 0.10),
        ),
        (
            "target moved elsewhere, piece far behind it",
            DVec3::new(0.25, 1., -0.10),
            0.,
            DVec3::new(-0.50, 0.90, 0.40),
        ),
        (
            "target turned 20 degrees, piece far behind it",
            DVec3::new(0.10, 1., -0.05),
            0.35,
            DVec3::new(-0.50, 0.90, 0.40),
        ),
        (
            "target turned 57 degrees, piece far behind it",
            DVec3::new(0.10, 1., -0.05),
            1.0,
            DVec3::new(-0.50, 0.90, 0.40),
        ),
    ];
    for (name, centre, theta0, start) in cases {
        let (_, g, x) = facing_on_curved_target(centre, theta0, start);
        let pairs = sewn(&g, &x, "facing", &["target"]);
        assert!(pairs.len() >= 3, "{name}: sewn points");
        assert_same_direction(&pairs, 0.12);
        let tris = triangles_of(&g, &["target"]);
        let range = range_of(&g, "facing");
        for over in [true, false] {
            // v0.2.7 for reference: the piece stays far from its seam.
            let old =
                transfer::superimpose_positions(&x[range.clone()], &x, &tris, centre, over, OFFSET);
            let (_, old_max) = gaps(&sewn(&g, &with(&x, range, &old), "facing", &["target"]));
            let (laid, approach) = press(&g, &x, "facing", &["target"], centre, over);
            let after = with(&x, range, &laid);
            let (median, max) = gaps(&sewn(&g, &after, "facing", &["target"]));
            eprintln!(
                "{name}, over={over}: seam gap v0.2.7 max {:.1} mm; now median {:.1} mm, max {:.1} mm; {approach:?}",
                old_max * 1e3,
                median * 1e3,
                max * 1e3
            );
            assert!(old_max > 0.1, "{name}: the fixture reproduces #42");
            assert!(
                matches!(approach, SeamApproach::Brought(_)),
                "{name}: {approach:?}"
            );
            let tolerance = OFFSET + 0.003 + 0.06 * (1. - f64::cos(theta0));
            assert!(
                max <= tolerance,
                "{name}, over={over}: seam gap {:.1} mm > {:.1} mm",
                max * 1e3,
                tolerance * 1e3
            );
            // Every point at the clearance on the requested side of the surface.
            let sign = if over { 1. } else { -1. };
            for (i, p) in laid.iter().enumerate() {
                let (d, s) = signed_to_surface(*p, &x, &tris, centre);
                assert!(
                    (d - OFFSET).abs() <= 0.001 && (s - sign * OFFSET).abs() <= 0.001,
                    "{name}, over={over}, vertex {i}: distance {:.2} mm, signed {:.2} mm",
                    d * 1e3,
                    s * 1e3
                );
            }
            // Same piece shape side up, same layout: it hangs below its seam as authored.
            assert!(mean_y(&after, range) < 1.30, "{name}: below the seam");
            solver_accepts(&g, &after).unwrap_or_else(|e| panic!("{name}, over={over}: {e}"));
        }
    }
}

/// (b) Near-straight seams with a slight bow (the construction that flipped round 3): long
/// facings sewn to the top of a flat or curved target, their 3D shape bowed by millimetres
/// out of plane or in plane, starting 40 cm aside. The piece keeps its side up and its side
/// of the seam, and is brought there.
#[test]
fn near_straight_bowed_seams_do_not_flip_the_piece() {
    let (target_w, target_h, y_top) = (0.50, 0.36, 1.30);
    let centre = DVec3::new(0., 1., 0.);
    let mut rows = 0;
    for radius in [None, Some(0.20)] {
        for length in [0.30, 0.36, 0.40] {
            let lo = (target_w - length) / 2. / target_w;
            let t = template(
                vec![
                    panel("target", target_w, target_h, DVec3::ZERO, vec![]),
                    panel("facing", length, 0.06, DVec3::new(0.60, 1.25, 0.10), vec![]),
                ],
                vec![seam(
                    "facing-top",
                    boundary("target", "top", [lo, 1. - lo]),
                    boundary("facing", "top", [0., 1.]),
                    false,
                )],
            );
            let g = t.compile().unwrap();
            let range = range_of(&g, "facing").clone();
            let mut flat = g.initial_state.x.clone();
            let tr = range_of(&g, "target").clone();
            match radius {
                Some(r) => wrap(&mut flat, &g.mesh.uv, tr, target_w, r, centre, 0., y_top),
                None => {
                    for v in tr {
                        let uv = g.mesh.uv[v];
                        flat[v] = DVec3::new(uv.x - target_w / 2., y_top - uv.y, 0.2);
                    }
                }
            }
            assert_same_direction(&sewn(&g, &flat, "facing", &["target"]), lo * target_w);
            for (out_of_plane, bow) in [
                (true, -0.005),
                (true, -0.002),
                (true, -0.0005),
                (true, 0.),
                (true, 0.0005),
                (true, 0.002),
                (true, 0.005),
                (false, -0.002),
                (false, 0.002),
            ] {
                let mut x = flat.clone();
                for v in range.clone() {
                    let s = 2. * g.mesh.uv[v].x / length - 1.;
                    let k = bow * (1. - s * s);
                    if out_of_plane {
                        x[v].z += k;
                    } else {
                        x[v].y += k;
                    }
                }
                let before_normal = mean_normal(&g, &x, "facing");
                for over in [true, false] {
                    let (laid, approach) = press(&g, &x, "facing", &["target"], centre, over);
                    let after = with(&x, &range, &laid);
                    let normal = mean_normal(&g, &after, "facing");
                    let (median, max) = gaps(&sewn(&g, &after, "facing", &["target"]));
                    let label = format!(
                        "R {radius:?}, L {length}, bow {} mm {}, over={over}",
                        bow * 1e3,
                        if out_of_plane { "out" } else { "in" }
                    );
                    eprintln!(
                        "{label}: normal·before {:.3}, mean y {:.3}, seam gap median {:.1} max {:.1} mm, {approach:?}",
                        normal.dot(before_normal),
                        mean_y(&after, &range),
                        median * 1e3,
                        max * 1e3
                    );
                    assert!(matches!(approach, SeamApproach::Brought(_)), "{label}");
                    assert!(normal.dot(before_normal) > 0.5, "{label}: flipped");
                    assert!(mean_y(&after, &range) < y_top, "{label}: above its seam");
                    assert!(median <= OFFSET + 0.005, "{label}: not at its seam");
                    rows += 1;
                }
            }
        }
    }
    assert_eq!(rows, 2 * 3 * 9 * 2);
}

/// (c) Pieces sewn to an internal line (round 4 flipped 17 of these and jumped 200 mm on a
/// second press): a pw × 10 cm piece whose top edge is sewn to a horizontal line 15 cm below
/// the top of a target wrapped round cylinders of several radii, the piece's seam bowed out
/// of plane by up to 15 mm either way, starting 60 cm away. It ends below the line, side up,
/// at the line, and a second press brings nothing and does not jump.
#[test]
fn pieces_sewn_to_internal_lines_neither_flip_nor_jump() {
    let (y_top, line_v) = (1.30, 0.15);
    let centre = DVec3::new(0., 1., 0.);
    let mut worst_repeat: f64 = 0.;
    for pw in [0.12, 0.20] {
        let target_w = pw + 0.10;
        let line = InternalLine {
            id: "pl".into(),
            points: vec![DVec2::new(0.05, line_v), DVec2::new(0.05 + pw, line_v)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        };
        let t = template(
            vec![
                panel("target", target_w, 0.36, DVec3::ZERO, vec![line]),
                panel("piece", pw, 0.10, DVec3::new(0.60, 1.20, 0.30), vec![]),
            ],
            vec![seam(
                "piece-line",
                boundary("target", "pl", [0., 1.]),
                boundary("piece", "top", [0., 1.]),
                false,
            )],
        );
        let g = t.compile().unwrap();
        let range = range_of(&g, "piece").clone();
        let tris = triangles_of(&g, &["target"]);
        for r in [0.12, 0.20, 0.25] {
            let mut base = g.initial_state.x.clone();
            let tr = range_of(&g, "target").clone();
            wrap(&mut base, &g.mesh.uv, tr, target_w, r, centre, 0., y_top);
            assert_same_direction(&sewn(&g, &base, "piece", &["target"]), 0.05);
            for dev in [0., 0.004, 0.006, 0.0075, 0.010, 0.015] {
                for sign in [-1., 1.] {
                    let mut x = base.clone();
                    for v in range.clone() {
                        let s = 2. * g.mesh.uv[v].x / pw - 1.;
                        x[v].z += sign * 1.5 * dev * (1. - s * s);
                    }
                    let before_normal = mean_normal(&g, &x, "piece");
                    for over in [true, false] {
                        let label =
                            format!("pw {pw}, R {r}, dev {} mm × {sign}, over={over}", dev * 1e3);
                        let (laid, approach) = press(&g, &x, "piece", &["target"], centre, over);
                        let after = with(&x, &range, &laid);
                        let (median, max) = gaps(&sewn(&g, &after, "piece", &["target"]));
                        let normal = mean_normal(&g, &after, "piece");
                        let (again, approach2) =
                            press(&g, &after, "piece", &["target"], centre, over);
                        let repeat = max_move(&laid, &again);
                        worst_repeat = worst_repeat.max(repeat);
                        eprintln!(
                            "{label}: mean y {:.3} (line {:.3}), normal·before {:.3}, seam gap median {:.1} max {:.1} mm, repeat {:.3} mm, {approach:?} then {approach2:?}",
                            mean_y(&after, &range),
                            y_top - line_v,
                            normal.dot(before_normal),
                            median * 1e3,
                            max * 1e3,
                            repeat * 1e3
                        );
                        assert!(matches!(approach, SeamApproach::Brought(_)), "{label}");
                        assert!(
                            mean_y(&after, &range) < y_top - line_v,
                            "{label}: folded over the line"
                        );
                        assert!(normal.dot(before_normal) > 0.5, "{label}: flipped");
                        assert!(median <= OFFSET + 0.005, "{label}: not at its seam");
                        // A second press brings nothing (the piece is on its seam): it is
                        // exactly v0.2.7's projection of the first result, which on these
                        // coarse curved meshes is itself not quite idempotent (measured below
                        // 1 mm). No jump.
                        assert!(
                            matches!(approach2, SeamApproach::AlreadyOnSeam(_)),
                            "{label}: {approach2:?}"
                        );
                        let projected = transfer::superimpose_positions(
                            &laid, &after, &tris, centre, over, OFFSET,
                        );
                        assert!(bits_equal(&projected, &again), "{label}: second press");
                        assert!(repeat <= 0.002, "{label}: second press moved {repeat}");
                        // Over the surface, at the clearance.
                        let sign_side = if over { 1. } else { -1. };
                        let on_side = laid
                            .iter()
                            .filter(|p| {
                                signed_to_surface(**p, &x, &tris, centre).1 * sign_side > 0.
                            })
                            .count();
                        assert_eq!(on_side, laid.len(), "{label}: wrong side");
                    }
                }
            }
        }
    }
    eprintln!("worst second-press move {:.4} mm", worst_repeat * 1e3);
}

/// (c) A pocket sewn on three sides to a U-shaped internal line on the left of a curved
/// front, starting 40 cm off to the right: it lands over the U, not on the nearest edge.
#[test]
fn a_pocket_sewn_to_a_u_line_lands_over_it() {
    let (r, y_top) = (0.20, 1.30);
    let centre = DVec3::new(0., 1., 0.);
    let u_line = InternalLine {
        id: "pocket_u".into(),
        points: vec![
            DVec2::new(0.05, 0.12),
            DVec2::new(0.05, 0.24),
            DVec2::new(0.15, 0.24),
            DVec2::new(0.15, 0.12),
        ],
        tangents: vec![DVec2::ZERO; 4],
        closed: false,
        group: None,
    };
    let mut pocket_seam = seam(
        "pocket",
        boundary("target", "pocket_u", [0., 1.]),
        BoundaryRef {
            reversed: true,
            ..boundary("pocket", "left", [0., 1.])
        },
        false,
    );
    pocket_seam.b_tail = vec![
        BoundaryRef {
            reversed: true,
            ..boundary("pocket", "bottom", [0., 1.])
        },
        BoundaryRef {
            reversed: true,
            ..boundary("pocket", "right", [0., 1.])
        },
    ];
    let t = template(
        vec![
            panel("target", 0.36, 0.36, DVec3::ZERO, vec![u_line]),
            panel("pocket", 0.10, 0.12, DVec3::new(0.60, 1.25, 0.10), vec![]),
        ],
        vec![pocket_seam],
    );
    let g = t.compile().unwrap();
    let mut x = g.initial_state.x.clone();
    let tr = range_of(&g, "target").clone();
    wrap(&mut x, &g.mesh.uv, tr, 0.36, r, centre, 0., y_top);
    let range = range_of(&g, "pocket").clone();
    let before_normal = mean_normal(&g, &x, "pocket");
    for over in [true, false] {
        let (laid, approach) = press(&g, &x, "pocket", &["target"], centre, over);
        let after = with(&x, &range, &laid);
        let (median, max) = gaps(&sewn(&g, &after, "pocket", &["target"]));
        let normal = mean_normal(&g, &after, "pocket");
        eprintln!(
            "U pocket, over={over}: seam gap median {:.1} max {:.1} mm, normal·before {:.3}, {approach:?}",
            median * 1e3,
            max * 1e3,
            normal.dot(before_normal)
        );
        assert!(matches!(approach, SeamApproach::Brought(_)));
        // As in the reported case: clearance + 3 mm + (w/2)(1 − cos θ), the U's middle
        // (u = 0.10 of 0.36) lying θ = 0.4 rad round from the pocket's own facing.
        let tolerance = OFFSET + 0.003 + 0.05 * (1. - f64::cos(0.4));
        assert!(max <= tolerance, "over={over}: {max} > {tolerance}");
        assert!(normal.dot(before_normal) > 0.5);
        solver_accepts(&g, &after).unwrap();
    }
}

/// (d) A piece already on its seam is not moved by the bring: a pocket lying flat at the
/// clearance over a flat front, its top sewn to an internal line under it.
#[test]
fn a_piece_already_on_its_seam_does_not_move() {
    let line = InternalLine {
        id: "pl".into(),
        points: vec![DVec2::new(0.05, 0.10), DVec2::new(0.17, 0.10)],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    };
    // The front lies in z = 0 from x = 0 (its top at y = 1.3); the pocket's top at the line.
    let t = template(
        vec![
            panel("front", 0.30, 0.30, DVec3::new(0., 1.30, 0.), vec![line]),
            panel("pocket", 0.12, 0.10, DVec3::new(0.05, 1.20, OFFSET), vec![]),
        ],
        vec![seam(
            "pocket-top",
            boundary("front", "pl", [0., 1.]),
            boundary("pocket", "top", [0., 1.]),
            false,
        )],
    );
    let g = t.compile().unwrap();
    let x = g.initial_state.x.clone();
    let range = range_of(&g, "pocket").clone();
    let pairs = sewn(&g, &x, "pocket", &["front"]);
    let (_, start_gap) = gaps(&pairs);
    assert!((start_gap - OFFSET).abs() < 1e-9, "fixture: {start_gap}");
    // Outward is +z: the axis is behind the front.
    let axis = DVec3::new(0.15, 1.0, -0.3);
    let (laid, approach) = press(&g, &x, "pocket", &["front"], axis, true);
    let moved = max_move(&x[range.clone()], &laid);
    eprintln!(
        "pocket already placed: moved {:.6} mm, {approach:?}",
        moved * 1e3
    );
    assert!(matches!(approach, SeamApproach::AlreadyOnSeam(_)));
    assert!(moved < 0.001, "moved {moved}");
}

/// (d) The band collar the app adds to a drafted shirt starts standing on its neckline. The
/// bring leaves it there: the result is v0.2.7's to within 1 mm (round 4 moved it 68 mm off
/// its seam), and its seam is no more open than v0.2.7 leaves it.
#[test]
fn an_already_placed_band_collar_is_not_moved_off_its_seam() {
    use fashioncraft::agent_headless::{HeadlessOptions, HeadlessSession};
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let avatar =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
    let options = HeadlessOptions {
        documents_dir: dir.path().join("documents"),
        work_dir: dir.path().join("work"),
        sim_seconds_cap: 0.,
        ..Default::default()
    };
    let mut session = HeadlessSession::empty(avatar, options).unwrap();
    let drafted = session.call_tool("draft_garment", &json!({"kind": "shirt"}));
    assert!(!drafted.is_error, "{}", drafted.joined_text());
    let front = session.project.template.panels[0].clone();
    let polygon = front.polygon.as_ref().unwrap();
    let neck: Vec<_> = ["neck-right", "neck-bottom", "neck-left"]
        .into_iter()
        .filter(|e| polygon.edges.iter().any(|n| n == e))
        .map(|e| json!({"piece": front.id, "segment": e}))
        .collect();
    assert!(
        !neck.is_empty(),
        "the front has a neckline: {:?}",
        polygon.edges
    );
    let added = session.call_tool(
        "add_detail",
        &json!({"kind": "band_collar", "segments": neck, "height_cm": 4}),
    );
    assert!(!added.is_error, "{}", added.joined_text());
    let template = session.project.template.clone();
    let g = session.scene.garment.clone();
    let x = session.scene.state.x.clone();
    let collar = template.panels.last().unwrap().id.clone();
    let partners: Vec<String> = template
        .seams
        .iter()
        .filter(|s| s.references().any(|r| r.panel == collar))
        .flat_map(|s| s.references().map(|r| r.panel.clone()))
        .filter(|p| *p != collar)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let partners: Vec<&str> = partners.iter().map(String::as_str).collect();
    let surface = &session.scene.collider.surface;
    let axis = surface.vertices.iter().sum::<DVec3>() / surface.vertices.len() as f64;
    let range = range_of(&g, &collar).clone();
    let tris = triangles_of(&g, &partners);
    let (_, start_gap) = gaps(&sewn(&g, &x, &collar, &partners));
    for over in [true, false] {
        let old = transfer::superimpose_positions(&x[range.clone()], &x, &tris, axis, over, OFFSET);
        let (laid, approach) = press(&g, &x, &collar, &partners, axis, over);
        let (_, old_gap) = gaps(&sewn(&g, &with(&x, &range, &old), &collar, &partners));
        let (_, gap) = gaps(&sewn(&g, &with(&x, &range, &laid), &collar, &partners));
        let differs = max_move(&old, &laid);
        eprintln!(
            "band collar on {partners:?}, over={over}: start seam gap {:.1} mm, v0.2.7 {:.1} mm, now {:.1} mm, differs from v0.2.7 by {:.4} mm, {approach:?}",
            start_gap * 1e3,
            old_gap * 1e3,
            gap * 1e3,
            differs * 1e3
        );
        assert!(differs < 0.001, "over={over}: {differs}");
        assert!(gap <= old_gap + 1e-6, "over={over}: {gap} vs {old_gap}");
        assert!(matches!(approach, SeamApproach::AlreadyOnSeam(_)));
    }
}

/// A repeat case: name, garment, positions, moved piece, partner, axis.
type Case<'a> = (
    &'a str,
    &'a CompiledGarment,
    &'a [DVec3],
    &'a str,
    &'a str,
    DVec3,
);

/// (e) Pressing again does not drift from the bring: on the curved facing and the tubular
/// cuff, the second and third presses bring nothing (the piece is on its seam) and are exactly
/// v0.2.7's projection of the previous result. That projection is unchanged and is not quite
/// idempotent where the nearest face switches between facets of a coarse tube; its own motion
/// is measured here, bounded by 0.5 mm on the facing and, on the cuff, by the motion of
/// v0.2.7's own second press from the same start.
#[test]
fn pressing_again_does_not_drift() {
    let centre = DVec3::new(0., 1., 0.);
    let (_, g, x) = facing_on_curved_target(centre, 0., DVec3::new(0.60, 1.25, 0.10));
    let (cg, cx, sleeve_axis) = cuff_below_sleeve(0.02);
    let cases: [Case; 2] = [
        ("curved facing", &g, &x, "facing", "target", centre),
        ("tubular cuff", &cg, &cx, "cuff", "sleeve", sleeve_axis),
    ];
    for (name, g, x, moved, partner, axis) in cases {
        let range = range_of(g, moved).clone();
        let tris = triangles_of(g, &[partner]);
        for over in [true, false] {
            let mut current = x.to_vec();
            let mut moves = vec![];
            for k in 0..3 {
                let (laid, approach) = press(g, &current, moved, &[partner], axis, over);
                if k > 0 {
                    assert!(
                        matches!(approach, SeamApproach::AlreadyOnSeam(_)),
                        "{name}, press {}: {approach:?}",
                        k + 1
                    );
                    let projected = transfer::superimpose_positions(
                        &current[range.clone()],
                        &current,
                        &tris,
                        axis,
                        over,
                        OFFSET,
                    );
                    assert!(bits_equal(&projected, &laid), "{name}, press {}", k + 1);
                }
                moves.push(max_move(&current[range.clone()], &laid));
                current = with(&current, &range, &laid);
            }
            // v0.2.7 alone, pressed twice from the same start, for comparison.
            let first =
                transfer::superimpose_positions(&x[range.clone()], x, &tris, axis, over, OFFSET);
            let placed = with(x, &range, &first);
            let second =
                transfer::superimpose_positions(&first, &placed, &tris, axis, over, OFFSET);
            let old_repeat = max_move(&first, &second);
            eprintln!(
                "{name}, over={over}: presses moved {:.1} mm, {:.4} mm, {:.4} mm; v0.2.7's own second press {:.4} mm",
                moves[0] * 1e3,
                moves[1] * 1e3,
                moves[2] * 1e3,
                old_repeat * 1e3
            );
            if name == "curved facing" {
                assert!(
                    moves[1] <= 0.0005 && moves[2] <= 0.0005,
                    "{name}: {moves:?}"
                );
            } else {
                assert!(
                    moves[1] <= old_repeat && moves[2] <= old_repeat,
                    "{name}, over={over}: {moves:?} against v0.2.7's {old_repeat}"
                );
            }
        }
    }
}

/// A 30 × 25 cm sleeve closed into a tube (R ≈ 4.9 cm) 30 cm to the side of the body, and a
/// 30 × 8 cm cuff sewn to its hem, starting as a tube `below` under the hem. Returns the
/// garment, the positions and the sleeve's axis.
fn cuff_below_sleeve(below: f64) -> (CompiledGarment, Vec<DVec3>, DVec3) {
    let (w, h_sleeve, h_cuff) = (0.30, 0.25, 0.08);
    let span = std::f64::consts::TAU * 0.97;
    let r = w / span;
    let centre = DVec3::new(0.30, 1.0, 0.);
    let y_top = 1.30;
    let t = template(
        vec![
            panel("sleeve", w, h_sleeve, DVec3::ZERO, vec![]),
            panel("cuff", w, h_cuff, DVec3::new(0.6, 0., 0.), vec![]),
        ],
        vec![seam(
            "cuff-attach",
            boundary("sleeve", "bottom", [0., 1.]),
            boundary("cuff", "top", [0., 1.]),
            true,
        )],
    );
    let g = t.compile().unwrap();
    let mut x = g.initial_state.x.clone();
    let tube = |u: DVec2, top: f64| {
        let theta = u.x / w * span;
        DVec3::new(
            centre.x + r * theta.sin(),
            top - u.y,
            centre.z + r * theta.cos(),
        )
    };
    for v in range_of(&g, "sleeve").clone() {
        x[v] = tube(g.mesh.uv[v], y_top);
    }
    for v in range_of(&g, "cuff").clone() {
        x[v] = tube(g.mesh.uv[v], y_top - h_sleeve - below);
    }
    (g, x, centre)
}

/// A cuff that starts as a tube below its sleeve's hem is brought up to the hem and laid
/// round the sleeve's end: its seam closes to the clearance, it is not crushed, and the solver
/// accepts the start. v0.2.7 left the gap open by the starting distance. The bring is rigid
/// and strains nothing; the strain comes from the unchanged projection, which lays the cuff
/// round a coarse tube at the clearance (8 mm on R = 4.9 cm is 16 % on its own); v0.2.7's
/// projection from these starts reached 37.3–70.7 % (Over) and 41.5–63.3 % (Under). Not
/// crushed: worst edge strain at most 50 %, no triangle below half its area (round 1 reached
/// 744 % and 0.005).
#[test]
fn a_tubular_cuff_below_its_sleeve_is_brought_up_to_the_hem() {
    for below in [0.02, 0.03, 0.06, 0.10] {
        let (g, x, axis) = cuff_below_sleeve(below);
        let range = range_of(&g, "cuff").clone();
        let tris = triangles_of(&g, &["sleeve"]);
        let cuff_tris = triangles_of(&g, &["cuff"]);
        for over in [true, false] {
            let old =
                transfer::superimpose_positions(&x[range.clone()], &x, &tris, axis, over, OFFSET);
            let (_, old_gap) = gaps(&sewn(&g, &with(&x, &range, &old), "cuff", &["sleeve"]));
            let (laid, approach) = press(&g, &x, "cuff", &["sleeve"], axis, over);
            let after = with(&x, &range, &laid);
            let (median, gap) = gaps(&sewn(&g, &after, "cuff", &["sleeve"]));
            let shape = |at: &[DVec3]| {
                let mut strain: f64 = 0.;
                let mut min_area = f64::INFINITY;
                for t in &cuff_tris {
                    for k in 0..3 {
                        let (a, b) = (t[k], t[(k + 1) % 3]);
                        let rest = g.mesh.uv[a].distance(g.mesh.uv[b]);
                        strain = strain.max((at[a].distance(at[b]) / rest - 1.).abs());
                    }
                    let [a, b, c] = t.map(|i| g.mesh.uv[i]);
                    let rest = 0.5 * (b - a).perp_dot(c - a).abs();
                    let [p, q, s] = t.map(|i| at[i]);
                    min_area = min_area.min(0.5 * (q - p).cross(s - p).length() / rest);
                }
                (strain, min_area)
            };
            let (strain, min_area) = shape(&after);
            let (old_strain, old_area) = shape(&with(&x, &range, &old));
            let accepted = solver_accepts(&g, &after);
            eprintln!(
                "cuff {:.0} mm below, over={over}: v0.2.7 seam gap {:.1} mm, strain {:.1} %, min area {:.3}; now seam gap median {:.1} max {:.1} mm, worst strain {:.1} %, min area ratio {:.3}, solver {accepted:?}, {approach:?}",
                below * 1e3,
                old_gap * 1e3,
                old_strain * 100.,
                old_area,
                median * 1e3,
                gap * 1e3,
                strain * 100.,
                min_area
            );
            assert!(matches!(approach, SeamApproach::Brought(_)));
            assert!(gap <= OFFSET + 0.003, "{below}, over={over}: {gap}");
            assert!(
                strain <= 0.5 && min_area >= 0.5,
                "{below}, over={over}: crushed"
            );
            accepted.unwrap();
        }
    }
}

/// (g) A piece with no sewn points on the target (its seam to it is not compiled) is laid
/// exactly as v0.2.7 laid it, and the result says it was not brought.
#[test]
fn a_piece_with_no_sewn_points_is_laid_as_before_and_reported() {
    let (_, g, x) =
        facing_on_curved_target(DVec3::new(0., 1., 0.), 0., DVec3::new(0.60, 1.25, 0.10));
    let mut unsewn = g.clone();
    unsewn.seams.clear();
    let range = range_of(&unsewn, "facing").clone();
    let tris = triangles_of(&unsewn, &["target"]);
    let axis = DVec3::new(0., 1., 0.);
    for over in [true, false] {
        let old = transfer::superimpose_positions(&x[range.clone()], &x, &tris, axis, over, OFFSET);
        let (laid, approach) = press(&unsewn, &x, "facing", &["target"], axis, over);
        assert_eq!(approach, SeamApproach::NoSewnPoints);
        assert!(
            old.iter()
                .zip(&laid)
                .all(|(a, b)| a.to_array().map(f64::to_bits) == b.to_array().map(f64::to_bits)),
            "over={over}: not v0.2.7's placement"
        );
    }
    // No target at all: nothing to lie on.
    let none: BTreeSet<&str> = BTreeSet::new();
    assert!(
        transfer::superimpose_along_seams(&g, &x, "facing", &none, axis, true, OFFSET).is_none()
    );
}

/// A piece sewn to two places that need different moves: a 4 × 30 cm strap whose top is sewn
/// to the middle of a front's top edge, already there at the clearance, and whose bottom is
/// sewn to the middle of a back's top edge 20 cm behind. One translation cannot close both:
/// the median of two equal clusters is their middle, which would open the closed front seam
/// by about 18 cm. The bring is skipped: the strap is laid exactly as v0.2.7 laid it, and the
/// result does not report it as brought.
#[test]
fn a_bring_that_would_open_a_closed_seam_on_another_partner_is_skipped() {
    let (lo, hi) = (0.16 / 0.36, 0.20 / 0.36);
    let t = template(
        vec![
            panel("front", 0.36, 0.30, DVec3::new(-0.18, 1.30, 0.10), vec![]),
            panel("back", 0.36, 0.30, DVec3::new(-0.18, 1.30, -0.10), vec![]),
            panel(
                "strap",
                0.04,
                0.30,
                DVec3::new(-0.02, 1.30, 0.10 + OFFSET),
                vec![],
            ),
        ],
        vec![
            seam(
                "strap-front",
                boundary("front", "top", [lo, hi]),
                boundary("strap", "top", [0., 1.]),
                false,
            ),
            seam(
                "strap-back",
                boundary("back", "top", [lo, hi]),
                boundary("strap", "bottom", [0., 1.]),
                true,
            ),
        ],
    );
    let g = t.compile().unwrap();
    let x = g.initial_state.x.clone();
    let range = range_of(&g, "strap").clone();
    let partners = ["front", "back"];
    let tris = triangles_of(&g, &partners);
    let axis = DVec3::new(0., 1., 0.);
    let gap_to = |at: &[DVec3], p: &str| gaps(&sewn(&g, at, "strap", &[p])).1;
    // The fixture: the front end on its seam at the clearance, the back end far.
    assert!((gap_to(&x, "front") - OFFSET).abs() < 1e-9, "fixture");
    assert!(gap_to(&x, "back") > 0.3, "fixture");
    for over in [true, false] {
        let old = transfer::superimpose_positions(&x[range.clone()], &x, &tris, axis, over, OFFSET);
        let (laid, approach) = press(&g, &x, "strap", &partners, axis, over);
        let (old_front, front) = (
            gap_to(&with(&x, &range, &old), "front"),
            gap_to(&with(&x, &range, &laid), "front"),
        );
        eprintln!(
            "strap on front and back, over={over}: {approach:?}; front seam gap v0.2.7 {:.1} mm, now {:.1} mm",
            old_front * 1e3,
            front * 1e3
        );
        assert!(
            matches!(approach, SeamApproach::WouldOpenSeam(_)),
            "over={over}: {approach:?}"
        );
        assert!(
            bits_equal(&old, &laid),
            "over={over}: not v0.2.7's placement"
        );
        assert!(front <= old_front + 1e-9, "over={over}: front seam opened");
    }
}

/// The same with one partner: a 30 × 4 cm band whose left end is sewn to a short vertical
/// internal line of a flat front, already there at the clearance, and whose right end is
/// sewn to another such line 30 cm along, the band standing out from the front like an open
/// door. The bring would swing nothing and open the closed end by about 21 cm; it is skipped.
#[test]
fn a_bring_that_would_open_one_of_two_sewn_regions_on_one_partner_is_skipped() {
    let line = |id: &str, u: f64| InternalLine {
        id: id.into(),
        points: vec![DVec2::new(u, 0.10), DVec2::new(u, 0.14)],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    };
    let t = template(
        vec![
            panel(
                "front",
                0.40,
                0.30,
                DVec3::new(-0.20, 1.30, 0.),
                vec![line("l1", 0.05), line("l2", 0.35)],
            ),
            panel("band", 0.30, 0.04, DVec3::new(1., 1., 1.), vec![]),
        ],
        vec![
            seam(
                "band-left",
                boundary("front", "l1", [0., 1.]),
                boundary("band", "left", [0., 1.]),
                true,
            ),
            seam(
                "band-right",
                boundary("front", "l2", [0., 1.]),
                boundary("band", "right", [0., 1.]),
                false,
            ),
        ],
    );
    let g = t.compile().unwrap();
    let range = range_of(&g, "band").clone();
    let mut x = g.initial_state.x.clone();
    // The door: the band's material u runs out from the front along +z at l1.
    for v in range.clone() {
        let uv = g.mesh.uv[v];
        x[v] = DVec3::new(-0.15, 1.20 - uv.y, OFFSET + uv.x);
    }
    let left: Vec<_> = sewn(&g, &x, "band", &["front"])
        .into_iter()
        .filter(|(_, _, m, _)| m.x < 0.15)
        .collect();
    let (_, left_start) = gaps(&left);
    assert!((left_start - OFFSET).abs() < 1e-9, "fixture: {left_start}");
    let axis = DVec3::new(0., 1., -0.3);
    let tris = triangles_of(&g, &["front"]);
    for over in [true, false] {
        let old = transfer::superimpose_positions(&x[range.clone()], &x, &tris, axis, over, OFFSET);
        let (laid, approach) = press(&g, &x, "band", &["front"], axis, over);
        let left_gap = |at: &[DVec3]| {
            let pairs: Vec<_> = sewn(&g, &with(&x, &range, at), "band", &["front"])
                .into_iter()
                .filter(|(_, _, m, _)| m.x < 0.15)
                .collect();
            gaps(&pairs).1
        };
        eprintln!(
            "door band, over={over}: {approach:?}; closed end's seam gap v0.2.7 {:.1} mm, now {:.1} mm",
            left_gap(&old) * 1e3,
            left_gap(&laid) * 1e3
        );
        assert!(
            matches!(approach, SeamApproach::WouldOpenSeam(_)),
            "over={over}: {approach:?}"
        );
        assert!(
            bits_equal(&old, &laid),
            "over={over}: not v0.2.7's placement"
        );
    }
}

/// A piece facing the other way from its target at the seam (the target turned 120° or 180°
/// round the body from the piece's own facing): its seam runs against the partner's, so a
/// translation would cross the seam's ends and the piece would lie inside out to it. The bring
/// is skipped: the piece is laid exactly as v0.2.7 laid it and is not reported as brought.
#[test]
fn a_piece_turned_away_from_its_seam_is_not_brought() {
    for theta0 in [2. * std::f64::consts::FRAC_PI_3, std::f64::consts::PI] {
        let centre = DVec3::new(0.10, 1., -0.05);
        let (_, g, x) = facing_on_curved_target(centre, theta0, DVec3::new(-0.50, 0.90, 0.40));
        let range = range_of(&g, "facing").clone();
        let tris = triangles_of(&g, &["target"]);
        for over in [true, false] {
            let old =
                transfer::superimpose_positions(&x[range.clone()], &x, &tris, centre, over, OFFSET);
            let (laid, approach) = press(&g, &x, "facing", &["target"], centre, over);
            eprintln!(
                "target turned {:.0} degrees, over={over}: {approach:?}",
                theta0.to_degrees()
            );
            assert!(
                matches!(approach, SeamApproach::TurnedAway(_)),
                "{:.0}°, over={over}: {approach:?}",
                theta0.to_degrees()
            );
            assert!(bits_equal(&old, &laid), "not v0.2.7's placement");
        }
    }
}

/// The bring is the geometric median of the steps, not their mean: one partner point dragged
/// a metre off the seam moves the mean step by centimetres but leaves the bring where the
/// other sewn points put it.
#[test]
fn one_far_off_sewn_pair_does_not_drag_the_bring() {
    let centre = DVec3::new(0., 1., 0.);
    let (_, g, x) = facing_on_curved_target(centre, 0., DVec3::new(0.60, 1.25, 0.10));
    let (_, clean) = press(&g, &x, "facing", &["target"], centre, true);
    let SeamApproach::Brought(clean) = clean else {
        panic!("{clean:?}")
    };
    // The target vertex nearest the middle of the sewn stretch, a metre outwards.
    let pairs = sewn(&g, &x, "facing", &["target"]);
    let middle = pairs[pairs.len() / 2].1;
    let target = range_of(&g, "target").clone();
    let far = target
        .clone()
        .min_by(|a, b| x[*a].distance(middle).total_cmp(&x[*b].distance(middle)))
        .unwrap();
    let mut dragged = x.clone();
    dragged[far].z += 1.;
    let moved_pairs: Vec<_> = sewn(&g, &dragged, "facing", &["target"]);
    let outliers = moved_pairs
        .iter()
        .zip(&pairs)
        .filter(|(a, b)| a.1.distance(b.1) > 0.5)
        .count();
    let mean = moved_pairs
        .iter()
        .map(|(m, p, _, _)| *p - *m)
        .sum::<DVec3>()
        / moved_pairs.len() as f64;
    let (_, approach) = press(&g, &dragged, "facing", &["target"], centre, true);
    let SeamApproach::Brought(step) = approach else {
        panic!("{approach:?}")
    };
    eprintln!(
        "{outliers} of {} pairs dragged 1 m: median step moved {:.3} mm, the mean would move {:.1} mm",
        pairs.len(),
        step.distance(clean) * 1e3,
        mean.distance(clean) * 1e3
    );
    assert_eq!(outliers, 1, "fixture: one far-off pair");
    assert!(mean.distance(clean) > 0.02, "fixture: the mean is dragged");
    assert!(step.distance(clean) < 0.002, "the bring is dragged");
}
