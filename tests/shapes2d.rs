//! Spiral strips, closed internal shapes with replication, and holes cut from or filled back
//! into internal shapes.
use fashioncraft::{
    authoring::{self, Command},
    garment::{
        GarmentTemplate,
        domain::{self, InternalLine},
        meshing::MeshingSettings,
        presets::{self, GarmentKind},
        shapes::Primitive,
        shapes2d::{self, InternalShapeKind, Spiral},
    },
};
use glam::DVec2;
use std::f64::consts::TAU;

fn square(size: f64) -> GarmentTemplate {
    authoring::apply(
        &presets::basic(GarmentKind::Tshirt, 0),
        Command::Primitive {
            kind: Primitive::Rectangle,
            size: DVec2::splat(size),
            sweep_degrees: 180.,
            origin: DVec2::ZERO,
            meshing: MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
            fabric: "woven-reference".into(),
            replace: true,
        },
    )
    .unwrap()
    .template
}

/// Arclength of r(θ) = r0 + bθ + side·w(θ)/2 between 0 and `end`, by dense sampling.
fn analytic_edge(s: &Spiral, end: f64, side: f64) -> f64 {
    let b = s.offset_m / TAU;
    let r = |t: f64| {
        let w = s.inner_width_m + (s.outer_width_m - s.inner_width_m) * t / end;
        s.radius_m + b * t + side * w * 0.5
    };
    let n = 200_000;
    let p = |t: f64| DVec2::new(r(t) * t.cos(), r(t) * t.sin());
    (0..n)
        .map(|i| p(end * i as f64 / n as f64).distance(p(end * (i + 1) as f64 / n as f64)))
        .sum()
}

fn perimeter(poly: &fashioncraft::garment::polygon::PolygonPattern) -> f64 {
    poly.edges
        .iter()
        .map(|e| authoring::edge_length(poly, e).unwrap())
        .sum()
}

#[test]
fn spiral_follows_the_archimedean_strip() {
    for spiral in [
        Spiral::default(),
        Spiral {
            outer_width_m: 0.14,
            clockwise: false,
            ..Spiral::default()
        },
    ] {
        let end = spiral.end_angle().unwrap();
        let inner = analytic_edge(&spiral, end, -1.);
        let outer = analytic_edge(&spiral, end, 1.);
        assert!((inner - spiral.inner_length_m).abs() < 1e-4, "{inner}");
        assert!((spiral.outer_length().unwrap() - outer).abs() < 1e-4);
        let poly = spiral.polygon(MeshingSettings::default()).unwrap();
        // Two spiral edges plus the two straight end caps (the strip's end widths).
        let expected = inner + outer + spiral.inner_width_m + spiral.outer_width_m;
        let got = perimeter(&poly);
        assert!((got - expected).abs() < 2e-3, "{got} vs {expected}");
        assert!(domain::area(&poly.points) > 0., "counterclockwise outline");
        let lo = poly
            .points
            .iter()
            .fold(DVec2::splat(f64::INFINITY), |m, p| m.min(*p));
        assert!(lo.min_element() > -1e-12, "bounds start at the origin");
    }
}

#[test]
fn spiral_direction_mirrors_the_strip_and_bad_sizes_are_refused() {
    let cw = Spiral::default()
        .polygon(MeshingSettings::default())
        .unwrap();
    let ccw = Spiral {
        clockwise: false,
        ..Spiral::default()
    }
    .polygon(MeshingSettings::default())
    .unwrap();
    assert!((perimeter(&cw) - perimeter(&ccw)).abs() < 1e-9);
    assert_ne!(cw.points, ccw.points);
    for bad in [
        Spiral {
            offset_m: 0.05,
            ..Spiral::default()
        },
        Spiral {
            radius_m: 0.03,
            ..Spiral::default()
        },
        Spiral {
            inner_length_m: f64::NAN,
            ..Spiral::default()
        },
    ] {
        assert!(bad.polygon(MeshingSettings::default()).is_err(), "{bad:?}");
    }
}

#[test]
fn spiral_command_creates_a_panel_that_compiles() {
    let t = square(0.6);
    let edit = authoring::apply(
        &t,
        Command::Spiral {
            spiral: Spiral::default(),
            origin: DVec2::new(1.0, 0.),
            meshing: MeshingSettings {
                target_edge_m: 0.04,
                ..Default::default()
            },
            fabric: "woven-reference".into(),
        },
    )
    .unwrap();
    assert_eq!(edit.template.panels.len(), t.panels.len() + 1);
    assert!(edit.garment.mesh.triangles.len() > t.compile().unwrap().mesh.triangles.len());
}

#[test]
fn internal_shapes_replicate_centre_to_centre() {
    let centres = shapes2d::replicate(DVec2::new(0.2, 0.3), 3, 0.15, 90.);
    assert_eq!(centres.len(), 3);
    assert!(
        (centres[1] - DVec2::new(0.35, 0.3)).length() < 1e-12,
        "90° is to the right"
    );
    let up = shapes2d::replicate(DVec2::new(0.2, 0.3), 2, 0.1, 0.);
    assert!(
        (up[1] - DVec2::new(0.2, 0.2)).length() < 1e-12,
        "0° is up the board"
    );

    let t = square(1.0);
    let id = t.panels[0].id.clone();
    let edit = authoring::apply(
        &t,
        Command::InternalShape {
            panel: id.clone(),
            kind: InternalShapeKind::Rectangle,
            center: DVec2::new(0.237, 0.182),
            size: DVec2::splat(0.1),
            count: 3,
            interval_m: 0.15,
            angle_degrees: 90.,
        },
    )
    .unwrap();
    let lines = &edit.template.panels[0].polygon.as_ref().unwrap().lines;
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|l| l.closed));
    let left = |l: &InternalLine| l.points.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    assert!((left(&lines[1]) - left(&lines[0]) - 0.15).abs() < 1e-9);
    // Overlapping copies cross each other and now compile cleanly on the arrangement path.
    let overlap_edit = authoring::apply(
        &t,
        Command::InternalShape {
            panel: id,
            kind: InternalShapeKind::Rectangle,
            center: DVec2::new(0.3, 0.3),
            size: DVec2::splat(0.1),
            count: 2,
            interval_m: 0.05,
            angle_degrees: 90.,
        },
    )
    .expect("overlapping closed internal shapes should compile");
    let overlap_lines = &overlap_edit.template.panels[0]
        .polygon
        .as_ref()
        .unwrap()
        .lines;
    assert_eq!(overlap_lines.len(), 2);
    assert!(overlap_lines.iter().all(|l| l.closed));
}

#[test]
fn internal_ellipse_has_the_ellipse_perimeter() {
    let line = shapes2d::internal_shape(
        "e".into(),
        InternalShapeKind::Ellipse,
        DVec2::new(0.5, 0.5),
        DVec2::new(0.3, 0.2),
    )
    .unwrap();
    let samples = line.samples().unwrap();
    assert_eq!(samples.first(), samples.last(), "a closed loop");
    let length: f64 = samples.windows(2).map(|p| p[0].distance(p[1])).sum();
    let (a, b) = (0.15_f64, 0.1_f64);
    let h = ((a - b) / (a + b)).powi(2);
    let ramanujan = std::f64::consts::PI * (a + b) * (1. + 3. * h / (10. + (4. - 3. * h).sqrt()));
    assert!(
        (length - ramanujan).abs() / ramanujan < 2e-3,
        "{length} vs {ramanujan}"
    );
}

#[test]
fn shapes_become_holes_and_holes_become_shapes() {
    let t = square(1.0);
    let id = t.panels[0].id.clone();
    let with_shape = authoring::apply(
        &t,
        Command::InternalShape {
            panel: id.clone(),
            kind: InternalShapeKind::Ellipse,
            center: DVec2::splat(0.5),
            size: DVec2::new(0.3, 0.2),
            count: 1,
            interval_m: 0.,
            angle_degrees: 0.,
        },
    )
    .unwrap();
    let line = with_shape.template.panels[0]
        .polygon
        .as_ref()
        .unwrap()
        .lines[0]
        .id
        .clone();
    let holed = authoring::apply(
        &with_shape.template,
        Command::ConvertToHole {
            panel: id.clone(),
            line,
        },
    )
    .unwrap();
    let poly = holed.template.panels[0].polygon.as_ref().unwrap();
    assert!(poly.lines.is_empty());
    assert_eq!(poly.holes.len(), 1);
    assert!(
        domain::area(&poly.holes[0].points) < 0.,
        "holes run clockwise"
    );
    // The hole removes material: less cloth area than the solid square.
    let area = |g: &fashioncraft::garment::CompiledGarment| g.mesh.rest_area.iter().sum::<f64>();
    assert!(area(&holed.garment) < area(&with_shape.garment) - 0.04);
    let filled = authoring::apply(
        &holed.template,
        Command::ConvertToInternalShape {
            panel: id.clone(),
            hole: 0,
        },
    )
    .unwrap();
    let poly = filled.template.panels[0].polygon.as_ref().unwrap();
    assert!(poly.holes.is_empty() && poly.lines.len() == 1 && poly.lines[0].closed);
    // The refilled rim is a smooth copy of the ellipse: same cloth area within 0.5 %.
    let (a, b) = (area(&filled.garment), area(&with_shape.garment));
    assert!((a - b).abs() / b < 5e-3, "{a} vs {b}");
    // An open line cannot become a hole.
    let open = authoring::apply(
        &t,
        Command::InternalLine {
            panel: id.clone(),
            points: vec![DVec2::splat(0.2), DVec2::splat(0.4)],
            tangents: vec![DVec2::ZERO; 2],
        },
    )
    .unwrap();
    let open_id = open.template.panels[0].polygon.as_ref().unwrap().lines[0]
        .id
        .clone();
    assert!(
        authoring::apply(
            &open.template,
            Command::ConvertToHole {
                panel: id,
                line: open_id,
            },
        )
        .is_err()
    );
}

#[test]
fn rectangular_holes_keep_their_corners_when_filled() {
    let hole = fashioncraft::garment::domain::Hole {
        points: vec![
            DVec2::new(0.2, 0.2),
            DVec2::new(0.2, 0.4),
            DVec2::new(0.5, 0.4),
            DVec2::new(0.5, 0.2),
        ],
        edges: (1..=4).map(|k| format!("h{k}")).collect(),
    };
    let line = shapes2d::hole_to_shape("s".into(), &hole).unwrap();
    assert_eq!(line.points, hole.points);
    assert!(
        line.tangents.iter().all(|t| *t == DVec2::ZERO),
        "sharp corners stay sharp"
    );
    // A dense round rim is thinned to 64 corners and smoothed.
    let round = fashioncraft::garment::domain::Hole {
        points: (0..200)
            .map(|k| {
                let a = -(k as f64) / 200. * std::f64::consts::TAU;
                DVec2::new(0.5 + 0.1 * a.cos(), 0.5 + 0.1 * a.sin())
            })
            .collect(),
        edges: (1..=200).map(|k| format!("r{k}")).collect(),
    };
    let line = shapes2d::hole_to_shape("r".into(), &round).unwrap();
    assert_eq!(line.points.len(), 64);
    assert!(line.tangents.iter().all(|t| *t != DVec2::ZERO));
    let samples = line.samples().unwrap();
    let worst = samples
        .iter()
        .map(|p| (p.distance(DVec2::splat(0.5)) - 0.1).abs())
        .fold(0., f64::max);
    assert!(worst < 5e-4, "stays within 0.5 mm of the circle: {worst}");
}

#[test]
fn closed_flag_is_omitted_for_open_lines() {
    let open = InternalLine {
        id: "l".into(),
        points: vec![DVec2::ZERO, DVec2::X],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    };
    let text = serde_json::to_string(&open).unwrap();
    assert!(!text.contains("closed"));
    let back: InternalLine = serde_json::from_str(&text).unwrap();
    assert!(!back.closed);
}

#[test]
fn internal_polygon_creates_closed_shape_validates_and_undoes() {
    let t = square(1.0);
    let id = t.panels[0].id.clone();
    let before = serde_json::to_vec(&t).unwrap();

    // Closed triangle with empty tangents normalized to sharp corners.
    let tri_edit = authoring::apply(
        &t,
        Command::InternalPolygon {
            panel: id.clone(),
            points: vec![
                DVec2::new(0.2, 0.2),
                DVec2::new(0.5, 0.2),
                DVec2::new(0.35, 0.45),
            ],
            tangents: vec![],
        },
    )
    .unwrap();
    let tri_poly = tri_edit.template.panels[0].polygon.as_ref().unwrap();
    assert_eq!(tri_poly.lines.len(), 1);
    let tri = &tri_poly.lines[0];
    assert!(tri.closed, "InternalPolygon must create a closed loop");
    assert!(tri.id.starts_with("shape"), "unexpected id: {}", tri.id);
    assert_eq!(tri.tangents, vec![DVec2::ZERO; 3]);
    assert!(
        tri_poly
            .paths()
            .unwrap()
            .iter()
            .any(|(name, pts)| name == &tri.id && pts.first() == pts.last()),
        "closed internal polygon must appear as a closed selectable path"
    );
    assert!(
        tri_edit.garment.panels[0].boundaries.contains_key(&tri.id),
        "closed internal polygon must compile into a named boundary"
    );

    // Closed quad added beside the triangle gets a unique shape ID and can be sewn.
    let quad_edit = authoring::apply(
        &tri_edit.template,
        Command::InternalPolygon {
            panel: id.clone(),
            points: vec![
                DVec2::new(0.6, 0.6),
                DVec2::new(0.8, 0.6),
                DVec2::new(0.8, 0.8),
                DVec2::new(0.6, 0.8),
            ],
            tangents: vec![DVec2::ZERO; 4],
        },
    )
    .unwrap();
    let quad_poly = quad_edit.template.panels[0].polygon.as_ref().unwrap();
    assert_eq!(quad_poly.lines.len(), 2);
    let quad_id = quad_poly.lines[1].id.clone();
    assert!(quad_poly.lines[1].closed);
    assert_ne!(quad_id, tri.id);

    // Sewing onto the closed internal shape's boundary path compiles cleanly.
    let with_second = authoring::apply(
        &quad_edit.template,
        Command::Primitive {
            kind: Primitive::Rectangle,
            size: DVec2::new(0.2, 0.2),
            sweep_degrees: 180.,
            origin: DVec2::new(1.2, 0.),
            meshing: MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
            fabric: "woven-reference".into(),
            replace: false,
        },
    )
    .unwrap();
    let second_id = with_second.template.panels[1].id.clone();
    let sewn = authoring::apply(
        &with_second.template,
        Command::Sew {
            a: fashioncraft::garment::seam::BoundaryRef {
                reversed: false,
                panel: id.clone(),
                edge: Some(quad_id.clone()),
                side: fashioncraft::garment::seam::Side::Top,
                range: [0., 1.],
            },
            b: fashioncraft::garment::seam::BoundaryRef {
                reversed: false,
                panel: second_id,
                edge: Some("edge_1".into()),
                side: fashioncraft::garment::seam::Side::Top,
                range: [0., 1.],
            },
            reverse: false,
            ease: true,
        },
    )
    .unwrap();
    assert_eq!(sewn.garment.seams.len(), 1);

    // Rejects < 3 points, mismatched tangents, self-intersection, and outside/touching outline.
    for bad in [
        Command::InternalPolygon {
            panel: id.clone(),
            points: vec![DVec2::new(0.2, 0.2), DVec2::new(0.4, 0.2)],
            tangents: vec![],
        },
        Command::InternalPolygon {
            panel: id.clone(),
            points: vec![
                DVec2::new(0.2, 0.2),
                DVec2::new(0.5, 0.2),
                DVec2::new(0.35, 0.45),
            ],
            tangents: vec![DVec2::ZERO; 2],
        },
        // Bowtie self-intersection.
        Command::InternalPolygon {
            panel: id.clone(),
            points: vec![
                DVec2::new(0.2, 0.2),
                DVec2::new(0.5, 0.5),
                DVec2::new(0.5, 0.2),
                DVec2::new(0.2, 0.5),
            ],
            tangents: vec![],
        },
        // Extends outside the 1x1 outline.
        Command::InternalPolygon {
            panel: id.clone(),
            points: vec![
                DVec2::new(0.8, 0.2),
                DVec2::new(1.2, 0.2),
                DVec2::new(0.9, 0.5),
            ],
            tangents: vec![],
        },
    ] {
        assert!(authoring::apply(&t, bad).is_err());
    }
    assert_eq!(serde_json::to_vec(&t).unwrap(), before);

    // Touching the outer outline at x = 0 now compiles cleanly as a closed internal shape.
    let touching = authoring::apply(
        &t,
        Command::InternalPolygon {
            panel: id,
            points: vec![
                DVec2::new(0.0, 0.2),
                DVec2::new(0.3, 0.2),
                DVec2::new(0.2, 0.5),
            ],
            tangents: vec![],
        },
    )
    .expect("closed internal polygon touching the outer outline should compile");
    assert_eq!(
        touching.template.panels[0]
            .polygon
            .as_ref()
            .unwrap()
            .lines
            .len(),
        1
    );

    // 1-step undo/redo restores exact document state.
    let mut history = authoring::History::default();
    history.record(t.clone());
    let undone = history.restore(&tri_edit.template, false).unwrap();
    assert_eq!(serde_json::to_vec(&undone.template).unwrap(), before);
    let redone = history.restore(&undone.template, true).unwrap();
    assert_eq!(
        serde_json::to_vec(&redone.template).unwrap(),
        serde_json::to_vec(&tri_edit.template).unwrap()
    );
}

#[test]
fn internal_polygon_on_wrapped_draped_panel_keeps_drape_and_seams() {
    use fashioncraft::garment::{
        seam::{BoundaryRef, Side},
        template::PanelWrap,
        transfer::transfer_positions,
    };
    use glam::DVec3;

    // Build a two-panel garment where `front` uses a tight cylindrical `PanelWrap` so 3D
    // arrangement triangles have noticeable chord sagitta relative to the wrapped cylinder.
    let mut t = authoring::apply(
        &presets::basic(GarmentKind::Tshirt, 0),
        Command::Primitive {
            kind: Primitive::Rectangle,
            size: DVec2::new(0.50, 0.60),
            sweep_degrees: 180.,
            origin: DVec2::ZERO,
            meshing: MeshingSettings {
                target_edge_m: 0.06,
                ..Default::default()
            },
            fabric: "woven-reference".into(),
            replace: true,
        },
    )
    .unwrap()
    .template;
    let front_id = t.panels[0].id.clone();
    t = authoring::apply(
        &t,
        Command::Primitive {
            kind: Primitive::Rectangle,
            size: DVec2::new(0.25, 0.60),
            sweep_degrees: 180.,
            origin: DVec2::new(0.70, 0.0),
            meshing: MeshingSettings {
                target_edge_m: 0.06,
                ..Default::default()
            },
            fabric: "woven-reference".into(),
            replace: false,
        },
    )
    .unwrap()
    .template;
    let side_id = t.panels[1].id.clone();
    for p in &mut t.panels {
        p.pins.clear();
        p.pin_points.clear();
    }
    t.panel_wraps.insert(
        front_id.clone(),
        PanelWrap {
            axis_x_m: 0.25,
            radius_m: 0.14,
            max_angle_degrees: 120.0,
            half_width_m: None,
            taper_per_m: None,
        },
    );
    t = authoring::apply(
        &t,
        Command::Sew {
            a: BoundaryRef {
                panel: front_id.clone(),
                edge: Some("edge_2".into()),
                side: Side::Right,
                range: [0.0, 1.0],
                reversed: false,
            },
            b: BoundaryRef {
                panel: side_id.clone(),
                edge: Some("edge_4".into()),
                side: Side::Left,
                range: [0.0, 1.0],
                reversed: false,
            },
            reverse: true,
            ease: false,
        },
    )
    .unwrap()
    .template;

    let before = t.compile().unwrap();
    let front_before = before
        .panels
        .iter()
        .find(|p| p.id == front_id)
        .unwrap()
        .clone();
    let side_before = before
        .panels
        .iter()
        .find(|p| p.id == side_id)
        .unwrap()
        .clone();

    // Smooth curved drape for `front` (shifted downward and outward with gentle vertical ripple),
    // with `side` meeting `front`'s right seam edge cleanly.
    let drape_front = |uv: DVec2| -> DVec3 {
        let r = 0.17 + 0.012 * (std::f64::consts::PI * uv.y / 0.60).sin();
        let theta = (uv.x - 0.25) / 0.17;
        DVec3::new(
            0.25 + r * theta.sin(),
            -uv.y - 0.03,
            -r * (1.0 - theta.cos()),
        )
    };
    let mut draped = before.initial_state.clone();
    for i in front_before.vertices.clone() {
        draped.x[i] = drape_front(before.mesh.uv[i]);
    }
    for i in side_before.vertices.clone() {
        let uv = before.mesh.uv[i];
        let anchor = drape_front(DVec2::new(0.50, uv.y));
        draped.x[i] = anchor + DVec3::new(0.0, 0.0, -uv.x);
    }
    let seam_gap_before = before.seams[0].max_gap(&draped.x);
    assert!(
        seam_gap_before < 5e-4,
        "initial draped seam should be closed (within chord sagitta): {seam_gap_before}"
    );

    // Add a closed internal polygon cutting across multiple wrapped triangles.
    let edit = authoring::apply(
        &t,
        Command::InternalPolygon {
            panel: front_id.clone(),
            points: vec![
                DVec2::new(0.14, 0.18),
                DVec2::new(0.36, 0.18),
                DVec2::new(0.32, 0.42),
                DVec2::new(0.18, 0.42),
            ],
            tangents: vec![],
        },
    )
    .unwrap();
    let kept = edit.state_keeping_drape(&before, &draped);
    let front_after = edit
        .garment
        .panels
        .iter()
        .find(|p| p.id == front_id)
        .unwrap();
    assert!(
        front_after.vertices.len() > front_before.vertices.len(),
        "InternalPolygon must insert interior mesh vertices"
    );

    // Compare planar 2D UV transfer against the legacy curved-3D chord transfer.
    let old_tris: Vec<[usize; 3]> = before.mesh.triangles[front_before.triangles.clone()]
        .iter()
        .map(|tri| tri.vertices.map(|v| v - front_before.vertices.start))
        .collect();
    let naive_3d = transfer_positions(
        &before.arrangement_positions[front_before.vertices.clone()],
        &old_tris,
        &draped.x[front_before.vertices.clone()],
        &edit.garment.arrangement_positions[front_after.vertices.clone()],
    );
    let exact_on_drape = |uv: DVec2| -> DVec3 {
        before
            .material_point(&front_id, uv)
            .unwrap()
            .into_iter()
            .map(|(old_v, w)| draped.x[old_v] * w)
            .sum()
    };
    let worst_surface_error = front_after
        .vertices
        .clone()
        .map(|v| kept.x[v].distance(exact_on_drape(edit.garment.mesh.uv[v])))
        .fold(0.0_f64, f64::max);
    let worst_naive_surface_error = front_after
        .vertices
        .clone()
        .zip(&naive_3d)
        .map(|(v, p)| p.distance(exact_on_drape(edit.garment.mesh.uv[v])))
        .fold(0.0_f64, f64::max);
    assert!(
        worst_surface_error < 1e-9,
        "planar 2D UV transfer must lie exactly on the draped mesh: {worst_surface_error:.6} m"
    );
    assert!(
        worst_naive_surface_error > 1e-4,
        "curved 3D chord transfer should exhibit measurable chord error on wrapped panel: {worst_naive_surface_error:.6} m"
    );
    let worst_analytic = front_after
        .vertices
        .clone()
        .map(|v| kept.x[v].distance(drape_front(edit.garment.mesh.uv[v])))
        .fold(0.0_f64, f64::max);
    assert!(
        worst_analytic < 8e-3,
        "planar 2D UV transfer must stay close to draped surface: worst_analytic={worst_analytic:.4} m"
    );
    let seam_gap_after = edit.garment.seams[0].max_gap(&kept.x);
    assert!(
        seam_gap_after < 5e-4,
        "remeshing wrapped panel with InternalPolygon must keep seam closed: {seam_gap_after}"
    );
    let flat = edit.state_after(&before, &draped);
    assert!(
        edit.garment.seams[0].max_gap(&flat.x) > 1e-2,
        "flat fallback would open the seam significantly"
    );
}

#[test]
fn trench_bodice_front_right_internal_polygon_retains_drape() {
    use fashioncraft::{
        avatar::SurfaceMesh,
        garment::arrangement::load_sidecar,
        garment_spec::{self, Body, GarmentSpec},
    };
    use glam::DVec3;
    use serde_json::json;
    use std::{collections::BTreeMap, path::PathBuf};

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
    let surface = SurfaceMesh::load_obj(&path).unwrap();
    let joints: BTreeMap<String, DVec3> = load_sidecar(&path)
        .unwrap()
        .unwrap()
        .landmarks
        .into_iter()
        .map(|l| (l.id, l.position_m))
        .collect();
    let body = Body::measure(&surface, &joints).unwrap();
    let spec: GarmentSpec = serde_json::from_value(json!({"kind": "trench"})).unwrap();
    let trench = garment_spec::compile(&spec, &body, Some(&surface.vertices)).unwrap();
    assert!(
        trench
            .template
            .panel_wraps
            .contains_key("bodice-front-right"),
        "trench bodice-front-right must use a cylindrical PanelWrap"
    );

    let before = trench.template.compile().unwrap();
    let panel_before = before
        .panels
        .iter()
        .find(|p| p.id == "bodice-front-right")
        .unwrap()
        .clone();

    // Smooth curved drape across the whole trench (radially displaced from initial wrap).
    let mut draped = before.initial_state.clone();
    for (x, rest) in draped.x.iter_mut().zip(&before.arrangement_positions) {
        let radial = DVec3::new(rest.x, 0.0, rest.z).normalize_or_zero();
        *x = *rest + radial * (0.018 + 0.006 * (rest.y * 5.0).sin()) - DVec3::Y * 0.025;
    }

    // Pick the best-conditioned compiled CDT triangle inside `bodice-front-right` and shrink it
    // around its centroid so the polygon stays strictly inside open fabric away from all outlines
    // and existing internal lines.
    let best_tri = before.mesh.triangles[panel_before.triangles.clone()]
        .iter()
        .max_by(|a, b| {
            let inradius = |t: &fashioncraft::model::Triangle| {
                let [p0, p1, p2] = t.vertices.map(|v| before.mesh.uv[v]);
                let perim = p0.distance(p1) + p1.distance(p2) + p2.distance(p0);
                if perim <= 1e-12 {
                    0.0
                } else {
                    2.0 * t.area / perim
                }
            };
            inradius(a).total_cmp(&inradius(b))
        })
        .unwrap();
    let [u0, u1, u2] = best_tri.vertices.map(|v| before.mesh.uv[v]);
    let centroid = (u0 + u1 + u2) / 3.0;
    let poly_pts = vec![
        centroid + (u0 - centroid) * 0.4,
        centroid + (u1 - centroid) * 0.4,
        centroid + (u2 - centroid) * 0.4,
    ];

    let edit = authoring::apply(
        &trench.template,
        Command::InternalPolygon {
            panel: "bodice-front-right".into(),
            points: poly_pts,
            tangents: vec![],
        },
    )
    .unwrap();
    let kept = edit.state_keeping_drape(&before, &draped);
    let panel_after = edit
        .garment
        .panels
        .iter()
        .find(|p| p.id == "bodice-front-right")
        .unwrap();
    assert!(panel_after.vertices.len() > panel_before.vertices.len());

    // Untouched panels must remain bit-identical, and `bodice-front-right` must stay on the
    // draped surface rather than collapsing toward its flat arrangement.
    for old_p in &before.panels {
        if old_p.id == "bodice-front-right" {
            continue;
        }
        let new_p = edit
            .garment
            .panels
            .iter()
            .find(|p| p.id == old_p.id)
            .unwrap();
        assert_eq!(
            kept.x[new_p.vertices.clone()],
            draped.x[old_p.vertices.clone()]
        );
    }
    assert_eq!(before.seams.len(), edit.garment.seams.len());
    let max_seam_drift = before
        .seams
        .iter()
        .zip(&edit.garment.seams)
        .map(|(old_s, new_s)| (new_s.max_gap(&kept.x) - old_s.max_gap(&draped.x)).abs())
        .fold(0.0_f64, f64::max);
    assert!(
        max_seam_drift < 2e-3,
        "trench seams must not open after InternalPolygon on bodice-front-right: drift={max_seam_drift:.4} m"
    );
}

#[test]
fn rejected_edit_rollback_preserves_exact_pre_edit_draped_state() {
    use fashioncraft::garment::template::PanelWrap;
    use glam::DVec3;

    let mut t = square(0.6);
    let panel_id = t.panels[0].id.clone();
    t.panels[0].pins.clear();
    t.panels[0].pin_points.clear();
    t.panel_wraps.insert(
        panel_id.clone(),
        PanelWrap {
            axis_x_m: 0.30,
            radius_m: 0.16,
            max_angle_degrees: 110.0,
            half_width_m: None,
            taper_per_m: None,
        },
    );
    let before_garment = std::sync::Arc::new(t.compile().unwrap());
    let mut before_state = before_garment.initial_state.clone();
    for (k, x) in before_state.x.iter_mut().enumerate() {
        *x += DVec3::new(0.015, -0.04, 0.025 + 0.005 * (k as f64 * 0.3).sin());
    }
    before_state.time = 1.25;

    // Record pre-edit template and snapshot `(before_garment, before_state)` before attempting an edit.
    let mut history = authoring::History::default();
    let snapshot = (std::sync::Arc::clone(&before_garment), before_state.clone());
    history.record(t.clone());

    let attempted = authoring::apply(
        &t,
        Command::InternalPolygon {
            panel: panel_id.clone(),
            points: vec![
                DVec2::new(0.18, 0.18),
                DVec2::new(0.42, 0.18),
                DVec2::new(0.30, 0.42),
            ],
            tangents: vec![],
        },
    )
    .unwrap();

    // Simulate an OGC-rejected attempt whose transient installed state fell back to `flat`.
    let flattened_after_attempt = attempted.state_after(&before_garment, &before_state);
    let undone = history.restore(&attempted.template, false).unwrap();

    // Naive undo without snapshot restoration re-transfers from the flattened state and leaves
    // the panel permanently flat instead of draped.
    let naive_undone_state =
        undone.state_keeping_drape(&attempted.garment, &flattened_after_attempt);
    assert_ne!(
        naive_undone_state.x, before_state.x,
        "naive undo from a flattened fallback loses the pre-edit drape"
    );

    // Restoring the pre-edit `(garment, state)` snapshot after undoing the template leaves the
    // scene bit-identical to before the rejected attempt, so a subsequent retry keeps the drape.
    let (restored_garment, restored_state) = snapshot;
    assert_eq!(
        serde_json::to_vec(&undone.template).unwrap(),
        serde_json::to_vec(&t).unwrap()
    );
    assert_eq!(restored_state.x, before_state.x);
    assert_eq!(restored_state.v, before_state.v);
    assert_eq!(restored_state.time, before_state.time);

    let retry = authoring::apply(
        &undone.template,
        Command::InternalPolygon {
            panel: panel_id,
            points: vec![
                DVec2::new(0.20, 0.20),
                DVec2::new(0.40, 0.20),
                DVec2::new(0.30, 0.40),
            ],
            tangents: vec![],
        },
    )
    .unwrap();
    let retry_state = retry.state_keeping_drape(&restored_garment, &restored_state);
    assert_ne!(
        retry_state.x, retry.garment.initial_state.x,
        "retrying after snapshot rollback must transfer from the intact pre-edit drape"
    );
}

#[test]
fn draped_trench_round2_internal_polygons_preserve_drape_without_3d_spikes() {
    use fashioncraft::{
        avatar::{SurfaceMesh, diagnostics::check_vbd_initialization},
        garment::{arrangement::load_sidecar, sdf_arrange},
        garment_spec::{self, Body, GarmentSpec},
        vbd::{VbdSettings, VbdSolver},
    };
    use glam::DVec3;
    use serde_json::json;
    use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
    let surface = SurfaceMesh::load_obj(&path).unwrap();
    let joints: BTreeMap<String, DVec3> = load_sidecar(&path)
        .unwrap()
        .unwrap()
        .landmarks
        .into_iter()
        .map(|l| (l.id, l.position_m))
        .collect();
    let body = Body::measure(&surface, &joints).unwrap();
    let spec: GarmentSpec = serde_json::from_value(json!({"kind": "trench"})).unwrap();
    let built = garment_spec::compile(&spec, &body, Some(&surface.vertices)).unwrap();
    let mut template = built.template;
    let mut garment = Arc::new(template.compile().unwrap());
    let mut state = garment.initial_state.clone();
    let mut solver = VbdSolver::new(Arc::clone(&garment), Some(&surface), &state).unwrap();
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 16,
        ..Default::default()
    };
    while state.time < 0.35 {
        solver.step(&mut state, &settings, None).unwrap();
    }
    let pre_panel = garment
        .panels
        .iter()
        .find(|p| p.id == "bodice-front-right")
        .unwrap()
        .clone();
    let pre_tris: Vec<[DVec3; 3]> = garment.mesh.triangles[pre_panel.triangles.clone()]
        .iter()
        .map(|t| t.vertices.map(|v| state.x[v]))
        .collect();

    let collider = fashioncraft::avatar::MeshCollider::new(Arc::new(surface.clone()), 1.0).unwrap();
    let polygons = [
        vec![
            DVec2::new(0.12, 0.75),
            DVec2::new(0.26, 0.75),
            DVec2::new(0.26, 0.89),
            DVec2::new(0.12, 0.89),
        ],
        vec![
            DVec2::new(0.27, 0.82),
            DVec2::new(0.37, 0.82),
            DVec2::new(0.37, 0.94),
            DVec2::new(0.27, 0.94),
        ],
    ];
    for pts in polygons {
        let edit = authoring::apply(
            &template,
            Command::InternalPolygon {
                panel: "bodice-front-right".into(),
                points: pts,
                tangents: vec![],
            },
        )
        .unwrap();
        let next_garment = Arc::new(edit.garment.clone());
        let mut kept = edit.state_keeping_drape(&garment, &state);
        if check_vbd_initialization(Arc::clone(&next_garment), &surface, &kept).is_err() {
            let report = sdf_arrange::separate_for_ogc(
                &edit.template,
                &next_garment,
                &mut kept,
                Some(&collider),
                &["bodice-front-right".to_owned()],
                sdf_arrange::ArrangeOptions::for_draped_edit(0.003),
            )
            .unwrap();
            assert!(report.cleared);
        }
        template = edit.template;
        garment = next_garment;
        state = kept;
    }

    check_vbd_initialization(Arc::clone(&garment), &surface, &state).unwrap();
    let post_panel = garment
        .panels
        .iter()
        .find(|p| p.id == "bodice-front-right")
        .unwrap();
    let closest_on_triangle = |q: DVec3, [a, b, c]: [DVec3; 3]| -> DVec3 {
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
        let segment = |p: DVec3, r: DVec3| {
            let along = r - p;
            let k = ((q - p).dot(along) / along.length_squared().max(1e-30)).clamp(0., 1.);
            p + along * k
        };
        [segment(a, b), segment(b, c), segment(c, a)]
            .into_iter()
            .min_by(|x, y| x.distance_squared(q).total_cmp(&y.distance_squared(q)))
            .unwrap()
    };
    for shape_id in ["shape_1", "shape_2"] {
        let verts = &post_panel.boundaries[shape_id];
        assert!(!verts.is_empty());
        let max_deviation = verts
            .iter()
            .map(|&v| {
                let p = state.x[v];
                pre_tris
                    .iter()
                    .map(|tri| p.distance(closest_on_triangle(p, *tri)))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0_f64, f64::max);
        assert!(
            max_deviation < 0.0035,
            "{shape_id} deviated {max_deviation:.4} m from draped bodice-front-right surface"
        );
    }
    let mut after_solver = VbdSolver::new(garment, Some(&surface), &state).unwrap();
    for _ in 0..5 {
        after_solver.step(&mut state, &settings, None).unwrap();
    }
}
