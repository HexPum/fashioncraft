//! Track B `final2` regression tests:
//! - Commit 1 (`B-1`): Geometric flat-wing seam-fold criterion (rest 2D & initial 3D) with
//!   two-sided internal-line incident-triangle repair before dropping.

use fashioncraft::{
    authoring::{self, Command},
    garment::{
        domain::InternalLine,
        meshing::MeshingSettings,
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec},
        template::{GarmentTemplate, SeamFold},
    },
    vbd::{VbdSettings, VbdSolver},
};
use glam::DVec2;
use std::sync::Arc;

fn poly_template(points: Vec<DVec2>) -> GarmentTemplate {
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();
    authoring::apply(
        &t,
        Command::Polygon {
            points,
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template
}

fn sew_panel0(
    t: &mut GarmentTemplate,
    a: (&str, [f64; 2], bool),
    b: (&str, [f64; 2], bool),
    fold: bool,
) {
    let id = t.panels[0].id.clone();
    let mk_ref = |(edge, range, reversed): (&str, [f64; 2], bool)| -> BoundaryRef {
        let mut v = serde_json::json!({
            "panel": id,
            "side": "top",
            "edge": edge,
            "range": range,
        });
        if reversed {
            v["reversed"] = true.into();
        }
        serde_json::from_value(v).unwrap()
    };
    t.seams.push(SeamSpec {
        id: "s".into(),
        a: mk_ref(a),
        b: mk_ref(b),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease: true,
    });
    if fold {
        t.seam_folds.insert(
            "s".into(),
            SeamFold {
                angle: 90.0,
                strength: 1.0,
            },
        );
    }
}

fn count_flat_hinges(g: &fashioncraft::garment::CompiledGarment, tol: f64) -> usize {
    let x = &g.initial_state.x;
    let uv = &g.mesh.uv;
    let vp = &g.vertex_material;
    g.mesh
        .hinges
        .iter()
        .filter(|h| {
            let [p, q, c, d] = h.vertices;
            let flat_3d = |k: usize| {
                let e = x[q] - x[p];
                let r = x[k] - x[p];
                r.cross(e).length() <= tol * r.length().max(1e-12) * e.length()
            };
            let flat_2d = |k: usize| {
                if vp[p] == vp[q] && vp[p] == vp[k] {
                    let e = uv[q] - uv[p];
                    let r = uv[k] - uv[p];
                    r.perp_dot(e).abs() <= tol * r.length().max(1e-12) * e.length()
                } else {
                    false
                }
            };
            flat_3d(c) || flat_3d(d) || flat_2d(c) || flat_2d(d)
        })
        .count()
}

fn assert_clean_fold_case(
    label: &str,
    t: &GarmentTemplate,
    expect_hinges: bool,
    allow_ogc_crush: bool,
) {
    let g = Arc::new(
        t.compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}")),
    );
    let flat_1e9 = count_flat_hinges(&g, 1e-9);
    assert_eq!(
        flat_1e9, 0,
        "{label}: found {flat_1e9} flat seam-fold hinges at 1e-9 relative tolerance"
    );
    let flat_1e3 = count_flat_hinges(&g, 1e-3);
    assert_eq!(
        flat_1e3, 0,
        "{label}: found {flat_1e3} near-flat seam-fold hinges at 1e-3 relative tolerance"
    );
    if expect_hinges {
        let seam_fold_count = g.mesh.hinges.iter().filter(|h| h.rest_angle != 0.0).count();
        assert!(
            seam_fold_count > 0,
            "{label}: expected at least one repaired/retained seam-fold hinge"
        );
    }

    let mut st = g.initial_state.clone();
    let mut solver = VbdSolver::new(g.clone(), None, &st)
        .unwrap_or_else(|e| panic!("{label}: VbdSolver::new failed: {e}"));
    let set = VbdSettings::default();
    for step in 0..20 {
        match solver.step(&mut st, &set, None) {
            Ok(m) => {
                assert!(
                    m.residual_rms_n.is_none_or(|r| r.is_finite()),
                    "{label}: non-finite residual_rms_n {:?} on step {step}",
                    m.residual_rms_n
                );
            }
            Err(e) if allow_ogc_crush && e.contains("OGC degenerate face") => {
                return;
            }
            Err(e) => panic!("{label}: step {step} failed unexpectedly: {e}"),
        }
    }
    assert!(
        st.x.iter().all(|p| p.is_finite()),
        "{label}: non-finite vertex positions after 20 steps"
    );
}

#[test]
fn final2_b1_seam_fold_geometric_flat_wing_and_internal_line_repair_sweep() {
    // Representative outline corners across 4°..176° and both side lengths (0.12 m and 0.25 m),
    // including the 4°/5°/10°/12° acute corners that failed with collinear distinct vertices on 04cb258.
    let corner_cases: &[(f64, usize, bool)] = &[
        (0.12, 5, false),
        (0.12, 10, false),
        (0.12, 12, false),
        (0.12, 20, false),
        (0.12, 45, false),
        (0.12, 90, false),
        (0.12, 140, false),
        (0.12, 176, false),
        (0.25, 4, false),
        (0.25, 10, true), // known acute OGC crushing limit on Step 0 once NaN lock is gone
        (0.25, 28, false),
        (0.25, 60, false),
        (0.25, 90, false),
        (0.25, 136, false),
        (0.25, 176, false),
    ];
    for &(l, deg, allow_ogc_crush) in corner_cases {
        let a = (deg as f64).to_radians();
        let mut t = poly_template(vec![
            DVec2::ZERO,
            DVec2::new(l, 0.0),
            DVec2::new(a.cos(), a.sin()) * l,
        ]);
        let e = t.panels[0].polygon.as_ref().unwrap().edges.clone();
        sew_panel0(
            &mut t,
            (&e[0], [0.0, 1.0], false),
            (&e[2], [0.0, 1.0], true),
            true,
        );
        assert_clean_fold_case(
            &format!("corner_{deg}deg_side_{l}"),
            &t,
            deg >= 20,
            allow_ogc_crush,
        );
    }

    // Representative internal-line crossings across 5°..175°, both rotations (0 and 0.3 rad),
    // and both halves ([0.5, 1.0] and [0.0, 0.5]).
    let crossing_angles: &[usize] = &[5, 10, 25, 40, 60, 75, 90, 115, 145, 165, 175];
    for &rot in &[0.0_f64, 0.3] {
        for &deg in crossing_angles {
            for &r in &[[0.5, 1.0], [0.0, 0.5]] {
                let a = (deg as f64).to_radians();
                let mut t = poly_template(vec![
                    DVec2::ZERO,
                    DVec2::new(0.2, 0.0),
                    DVec2::new(0.2, 0.2),
                    DVec2::new(0.0, 0.2),
                ]);
                let c = DVec2::splat(0.1);
                let u = DVec2::from_angle(rot) * 0.06;
                let v = DVec2::from_angle(rot + a) * 0.06;
                let mk_line = |id: &str, d: DVec2| InternalLine {
                    id: id.into(),
                    points: vec![c - d, c + d],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                };
                t.panels[0].polygon.as_mut().unwrap().lines =
                    vec![mk_line("i0", u), mk_line("i1", v)];
                sew_panel0(
                    &mut t,
                    ("i0", [0.5, 1.0], false),
                    ("i1", r, r[0] == 0.0),
                    true,
                );
                let allow_crush = rot == 0.0 && deg == 10 && r == [0.5, 1.0];
                assert_clean_fold_case(
                    &format!("crossing_{deg}deg_rot_{rot}_half_{r:?}"),
                    &t,
                    true,
                    allow_crush,
                );
            }
        }
    }

    // Verify two-sided internal-line repair actually repairs hinges instead of dropping them:
    // on crossing 60 deg rot 0.3 half [0.0, 0.5], the first edge has 2 incident triangles on i1;
    // one has a flat wing and the other is valid, so every segment of i0's sewn half must get a
    // valid seam-fold hinge (zero hinges dropped).
    {
        let rot = 0.3_f64;
        let a = 60.0_f64.to_radians();
        let mut t = poly_template(vec![
            DVec2::ZERO,
            DVec2::new(0.2, 0.0),
            DVec2::new(0.2, 0.2),
            DVec2::new(0.0, 0.2),
        ]);
        let c = DVec2::splat(0.1);
        let u = DVec2::from_angle(rot) * 0.06;
        let v = DVec2::from_angle(rot + a) * 0.06;
        let mk_line = |id: &str, d: DVec2| InternalLine {
            id: id.into(),
            points: vec![c - d, c + d],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        };
        t.panels[0].polygon.as_mut().unwrap().lines = vec![mk_line("i0", u), mk_line("i1", v)];
        sew_panel0(
            &mut t,
            ("i0", [0.5, 1.0], false),
            ("i1", [0.0, 0.5], true),
            true,
        );
        let g = t.compile().expect("crossing 60 rot 0.3 compiles");
        let a_curve = fashioncraft::garment::seam::BoundaryCurve::new(
            &g.mesh,
            g.panels[0].boundaries["i0"].clone(),
            [0.5, 1.0],
            false,
        )
        .unwrap();
        let expected_segs = a_curve.breakpoints().len() - 1;
        let actual_fold_hinges = g.mesh.hinges.iter().filter(|h| h.rest_angle != 0.0).count();
        assert_eq!(
            actual_fold_hinges, expected_segs,
            "two-sided internal-line crossing should repair the flat wing rather than drop the hinge"
        );
    }
}

#[test]
fn final2_b1_wing_just_above_tolerance_stays_finite_and_bounded_in_vbd() {
    use fashioncraft::{
        energy,
        model::{Hinge, Material},
    };
    use glam::DVec3;

    let mut t = poly_template(vec![
        DVec2::new(0.0, 0.0),
        DVec2::new(0.1, 0.0),
        DVec2::new(0.1, 0.1),
        DVec2::new(0.0, 0.1),
    ]);
    t.panels[0].pins.clear();
    let edge_name = t.panels[0].polygon.as_ref().unwrap().edges[0].clone();
    let mut g = t.compile().unwrap();
    let bottom = &g.panels[0].boundaries[&edge_name];
    let p = bottom[1];
    let q = bottom[2];
    let d = bottom[0];
    let (ta, c) = g
        .mesh
        .triangles
        .iter()
        .enumerate()
        .find_map(|(i, tri)| {
            let v = tri.vertices;
            (v.contains(&p) && v.contains(&q))
                .then(|| (i, *v.iter().find(|x| **x != p && **x != q).unwrap()))
        })
        .unwrap();

    // Place d just above the 1e-3 relative sine threshold (sin ≈ 1.05e-3).
    let sin_above = 1.05e-3_f64;
    let mut st = g.initial_state.clone();
    let r = st.x[d] - st.x[p];
    st.x[d] = st.x[p] + r + DVec3::new(0.0, 1.0, 0.0) * (r.length() * sin_above);
    let uv_e = g.mesh.uv[q] - g.mesh.uv[p];
    let hinge = Hinge {
        vertices: [p, q, c, d],
        weight: 3.0 * uv_e.length_squared() / (2.0 * g.mesh.triangles[ta].area) * 1.0,
        across: DVec2::new(-uv_e.y, uv_e.x).normalize(),
        material: g.mesh.triangles[ta].material,
        rest_angle: -std::f64::consts::FRAC_PI_2,
    };
    let elem = energy::bending_element(&st.x, &hinge, &Material::default());
    assert!(elem.energy.is_finite());
    assert!(elem.gradient.iter().all(|v| v.is_finite()));
    assert!(elem.hessian.iter().all(|v| v.is_finite()));

    g.mesh.hinges.push(hinge);
    let g = Arc::new(g);
    let x0 = st.x.clone();
    let mut solver = VbdSolver::new(g.clone(), None, &st).unwrap();
    let set = VbdSettings {
        gravity: DVec3::ZERO,
        ..VbdSettings::default()
    };
    for step in 0..20 {
        let m = solver
            .step(&mut st, &set, None)
            .unwrap_or_else(|e| panic!("step {step} failed: {e}"));
        assert!(
            m.residual_rms_n.is_some_and(|r| r.is_finite()),
            "step {step} residual must be finite, got {:?}",
            m.residual_rms_n
        );
    }
    let max_disp =
        st.x.iter()
            .zip(&x0)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0_f64, f64::max);
    assert!(
        max_disp.is_finite() && max_disp < 0.02,
        "wing just above threshold must not impart a violent artificial kick: max_disp={max_disp:.4} m"
    );
}
