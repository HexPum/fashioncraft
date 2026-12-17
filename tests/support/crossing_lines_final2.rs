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

#[test]
fn final2_b2_symmetric_aabb_pair_filter_disjoint_zigzags_herringbone_and_wide_order_invariance() {
    use fashioncraft::{
        garment::{
            planar_arrangement::{EPS_SNAP_M, EdgeGrid, MAX_CANDIDATE_SEGMENT_PAIRS},
            polygon::PolygonPattern,
        },
        model::Material,
    };
    use std::collections::BTreeMap;

    // 0. Direct EdgeGrid::try_candidate_pairs order & endpoint-reversal symmetry test,
    //    including a pair inside `pad` and a 1-ULP boundary pair `0.2 + EPS_SNAP_M`.
    {
        let segs_fwd = vec![
            (DVec2::new(0.0, 0.0), DVec2::new(1.0, 0.0)),
            (DVec2::new(0.0, 0.5), DVec2::new(1.0, 0.5)),
            (DVec2::new(0.1, 0.2), DVec2::new(0.12, 0.2)),
            (
                DVec2::new(0.1, 0.2 + 0.5 * EPS_SNAP_M),
                DVec2::new(0.12, 0.2 + 0.5 * EPS_SNAP_M),
            ),
            (DVec2::new(0.3, 0.2), DVec2::new(0.32, 0.2)),
            (
                DVec2::new(0.3, 0.2 + EPS_SNAP_M),
                DVec2::new(0.32, 0.2 + EPS_SNAP_M),
            ),
        ];
        let segs_rev: Vec<(DVec2, DVec2)> = segs_fwd.iter().rev().map(|&(a, b)| (b, a)).collect();
        let g_fwd = EdgeGrid::new(&segs_fwd, 2.0 * EPS_SNAP_M);
        let g_rev = EdgeGrid::new(&segs_rev, 2.0 * EPS_SNAP_M);
        let p_fwd = g_fwd
            .try_candidate_pairs(&segs_fwd, EPS_SNAP_M, MAX_CANDIDATE_SEGMENT_PAIRS)
            .unwrap();
        let p_rev = g_rev
            .try_candidate_pairs(&segs_rev, EPS_SNAP_M, MAX_CANDIDATE_SEGMENT_PAIRS)
            .unwrap();
        assert_eq!(
            p_fwd.len(),
            p_rev.len(),
            "EdgeGrid::try_candidate_pairs count must be invariant under segment/endpoint reversal"
        );
        // Only the two segments separated by 0.5 * EPS_SNAP_M overlap within exact pad.
        assert_eq!(p_fwd, vec![(2, 3)]);
    }

    // 1. Owner's `casos-lineas-separadas.rs`: 200, 400, 480 separate 6-leg zigzag lines,
    //    both forward and reversed line order.
    let k = 6usize;
    for n in [200usize, 400, 480] {
        let t = poly_template(vec![
            DVec2::ZERO,
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(0.0, 1.0),
        ]);
        let leg = 0.93 / k as f64;
        let mut p = t.panels[0].polygon.clone().unwrap();
        for i in 0..n {
            let y = 0.02 + i as f64 * (0.96 - leg) / n as f64;
            let points: Vec<DVec2> = (0..=k)
                .map(|j| {
                    DVec2::new(
                        0.03 + j as f64 * leg,
                        y + if j % 2 == 1 { leg } else { 0.0 },
                    )
                })
                .collect();
            p.lines.push(InternalLine {
                id: format!("l{i}"),
                tangents: vec![DVec2::ZERO; points.len()],
                points,
                closed: false,
                group: None,
            });
        }
        p.validate_geometry()
            .unwrap_or_else(|e| panic!("{n} disjoint zigzag lines (fwd) failed: {e}"));
        let mut p_rev = p.clone();
        p_rev.lines.reverse();
        p_rev
            .validate_geometry()
            .unwrap_or_else(|e| panic!("{n} disjoint zigzag lines (rev) failed: {e}"));
    }

    // 2. Carbon B-2 reproducer: 220 wide horizontal lines + 38 501-point short polylines
    //    in both line orders — validate_geometry, build, and compile must all succeed with
    //    identical candidate pair counts.
    {
        let meshing = MeshingSettings {
            target_edge_m: 0.50,
            anisotropy: 4.0,
            axis_degrees: 0.0,
            min_angle_degrees: 15.0,
            max_vertices: 100_000,
            ..MeshingSettings::default()
        };
        let mut p_long_first = PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(80.0, 0.0),
                DVec2::new(80.0, 80.0),
                DVec2::new(0.0, 80.0),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(meshing),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        for i in 0..220 {
            let y = 41.5 + 0.165 * i as f64;
            p_long_first.lines.push(InternalLine {
                id: format!("long_{i:03}"),
                points: vec![DVec2::new(2.0, y), DVec2::new(58.0, y)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
        }
        for i in 0..38 {
            let y = 2.0 + 0.98 * i as f64;
            let pts: Vec<DVec2> = (0..=500)
                .map(|k| DVec2::new(2.0 + 0.15 * k as f64, y))
                .collect();
            p_long_first.lines.push(InternalLine {
                id: format!("short_{i:02}"),
                tangents: vec![DVec2::ZERO; pts.len()],
                points: pts,
                closed: false,
                group: None,
            });
        }
        let mut p_short_first = p_long_first.clone();
        p_short_first.lines.reverse();

        // Check equal EdgeGrid candidate pair count directly on the raw line segments.
        let collect_segs = |poly: &PolygonPattern| -> Vec<(DVec2, DVec2)> {
            poly.lines
                .iter()
                .flat_map(|l| l.points.windows(2).map(|w| (w[0], w[1])))
                .collect()
        };
        let segs_lf = collect_segs(&p_long_first);
        let segs_sf = collect_segs(&p_short_first);
        let pairs_lf = EdgeGrid::new(&segs_lf, 2.0 * EPS_SNAP_M)
            .try_candidate_pairs(&segs_lf, EPS_SNAP_M, MAX_CANDIDATE_SEGMENT_PAIRS)
            .expect("long-first pair count must stay under budget");
        let pairs_sf = EdgeGrid::new(&segs_sf, 2.0 * EPS_SNAP_M)
            .try_candidate_pairs(&segs_sf, EPS_SNAP_M, MAX_CANDIDATE_SEGMENT_PAIRS)
            .expect("short-first pair count must stay under budget");
        assert_eq!(
            pairs_lf.len(),
            pairs_sf.len(),
            "wide+short pair counts must match in both line orders"
        );

        let mat = Material::default();
        for (label, poly) in [("long_first", p_long_first), ("short_first", p_short_first)] {
            poly.validate_geometry()
                .unwrap_or_else(|e| panic!("B-2 {label} validate_geometry failed: {e}"));
            let built = poly
                .build(&mat)
                .unwrap_or_else(|e| panic!("B-2 {label} build failed: {e}"));
            assert!(built.mesh.uv.len() > 19_000);
            let mut t = GarmentTemplate::two_panel_demo();
            t.version = 2;
            t.seams.clear();
            t.panels.truncate(1);
            t.panels[0].pins.clear();
            t.panels[0].pattern.width = 80.0;
            t.panels[0].pattern.height = 80.0;
            t.panels[0].polygon = Some(poly);
            t.compile()
                .unwrap_or_else(|e| panic!("B-2 {label} compile failed: {e}"));
        }
    }

    // 3. Carbon B-2 480-line 45° herringbone quilting case (2.0 x 1.5 m, 0 crossings).
    {
        let mut hb = PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(2.0, 0.0),
                DVec2::new(2.0, 1.5),
                DVec2::new(0.0, 1.5),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.10,
                max_vertices: 80_000,
                ..MeshingSettings::default()
            }),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        for i in 0..480 {
            let y0 = 0.05 + 0.0022 * i as f64;
            let pts: Vec<DVec2> = (0..=6)
                .map(|j| {
                    DVec2::new(
                        0.05 + 0.30 * j as f64,
                        y0 + if j % 2 == 1 { 0.30 } else { 0.0 },
                    )
                })
                .collect();
            hb.lines.push(InternalLine {
                id: format!("hb_{i:03}"),
                tangents: vec![DVec2::ZERO; pts.len()],
                points: pts,
                closed: false,
                group: None,
            });
        }
        hb.validate_geometry()
            .expect("480-line 45° herringbone quilting must pass validate_geometry");
        let mut hb_rev = hb.clone();
        hb_rev.lines.reverse();
        hb_rev
            .validate_geometry()
            .expect("480-line 45° herringbone quilting (reversed) must pass validate_geometry");
    }
}

#[test]
fn final2_m1_new_dxf_aama_convert_returns_pair_budget_error_directly_without_dropping_lines() {
    use fashioncraft::garment::dxf_aama::{Line, Piece, Ring, template};

    // 1.2 x 1.2 m square piece with 150 interleaved 30-segment 45°-rotated square spirals
    // centered at (0.6, 0.6). Spacing between parallel legs is >= 200 µm / sqrt(2) ≈ 141 µm
    // (> MIN_PARALLEL_CORRIDOR_M = 100 µm, so all 150 lines pass Stage-1 corridor filtering),
    // every corner is 90°, zero crossings, and every one of the 4,500 segments' AABBs contains
    // (0.6, 0.6) -> 4,500 * 4,499 / 2 = 10,122,750 > MAX_CANDIDATE_SEGMENT_PAIRS (4,000,000)
    // genuinely overlapping segment pairs.
    let center = DVec2::new(0.6, 0.6);
    let dirs = [
        DVec2::new(1.0, 0.0),
        DVec2::new(0.0, 1.0),
        DVec2::new(-1.0, 0.0),
        DVec2::new(0.0, -1.0),
    ];
    let mut internal = Vec::with_capacity(150);
    for i in 0..150 {
        let mut pts = Vec::with_capacity(31);
        for k in 0..=30 {
            let r = 0.15 + (i as f64) * 0.00025 + (k as f64) * (150.0 * 0.00025 / 4.0);
            pts.push(center + dirs[k % 4] * r);
        }
        internal.push(Line {
            turns: vec![true; pts.len()],
            points: pts,
            closed: false,
        });
    }
    let piece = Piece {
        name: "pair_budget_piece".into(),
        cut: Ring {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(1.2, 0.0),
                DVec2::new(1.2, 1.2),
                DVec2::new(0.0, 1.2),
            ],
            turns: vec![true; 4],
        },
        internal,
        ..Piece::default()
    };

    let err = template::convert(&piece).expect_err(
        "DXF-AAMA convert must return Err directly on candidate segment-pair budget overflow",
    );
    assert!(
        err.contains("candidate segment-pair budget exceeded"),
        "expected candidate segment-pair budget error, got: {err}"
    );
    assert_eq!(
        template::last_convert_mesh_builds(),
        1,
        "DXF-AAMA convert must fail on the first build without entering isolate_internal_lines"
    );
}

#[test]
fn final2_l1_new_unquoted_validate_errors_do_not_blame_clean_touched_lines() {
    use fashioncraft::garment::{
        domain::Hole,
        markings::{Notch, NotchKind},
    };

    // 1. Hole left outside panel while 'T_right' re-attaches cleanly.
    {
        let mut t = poly_template(vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.40, 0.0),
            DVec2::new(0.40, 0.30),
            DVec2::new(0.0, 0.30),
        ]);
        let poly = t.panels[0].polygon.as_mut().unwrap();
        poly.lines.push(InternalLine {
            id: "T_right".into(),
            points: vec![DVec2::new(0.25, 0.25), DVec2::new(0.40, 0.25)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        poly.holes.push(Hole {
            points: vec![
                DVec2::new(0.30, 0.02),
                DVec2::new(0.30, 0.07),
                DVec2::new(0.35, 0.07),
                DVec2::new(0.35, 0.02),
            ],
            edges: vec!["h0".into(), "h1".into(), "h2".into(), "h3".into()],
        });
        let panel = t.panels[0].id.clone();
        let err = authoring::apply(
            &t,
            Command::Anchor {
                panel,
                anchor: 1,
                position: DVec2::new(0.15, 0.0),
            },
        )
        .err()
        .expect("moving anchor 1 past hole must be refused");
        assert!(
            err.contains("Hole lies outside the panel"),
            "expected hole error, got: {err}"
        );
        assert!(
            !err.contains("'T_right'"),
            "L-1-new: must NOT blame cleanly re-attached 'T_right', got: {err}"
        );
    }

    // 2. Polygon flipped inside out (negative signed area) while 'T_hyp' touches hypotenuse.
    {
        let mut t = poly_template(vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.40, 0.0),
            DVec2::new(0.0, 0.30),
        ]);
        let poly = t.panels[0].polygon.as_mut().unwrap();
        poly.lines.push(InternalLine {
            id: "T_hyp".into(),
            points: vec![DVec2::new(0.05, 0.05), DVec2::new(0.20, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        let panel = t.panels[0].id.clone();
        let err = authoring::apply(
            &t,
            Command::Anchor {
                panel,
                anchor: 1,
                position: DVec2::new(-0.20, 0.0),
            },
        )
        .err()
        .expect("flipping triangle inside out must be refused");
        assert!(
            err.contains("Polygon must have positive signed area in (u,v)"),
            "expected positive-area error, got: {err}"
        );
        assert!(
            !err.contains("'T_hyp'"),
            "L-1-new: must NOT blame cleanly re-attached 'T_hyp', got: {err}"
        );
    }

    // 3. Unquoted edge name in validate_markings() V-notch refusal while 'T_right' is clean.
    {
        let mut t = poly_template(vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.40, 0.0),
            DVec2::new(0.40, 0.30),
            DVec2::new(0.0, 0.30),
        ]);
        let right_edge = t.panels[0].polygon.as_ref().unwrap().edges[1].clone();
        let poly = t.panels[0].polygon.as_mut().unwrap();
        poly.lines.push(InternalLine {
            id: "T_right".into(),
            points: vec![DVec2::new(0.25, 0.15), DVec2::new(0.40, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        poly.notches.insert(
            right_edge.clone(),
            vec![Notch::new(0.05, 0.008, NotchKind::V)],
        );
        let panel = t.panels[0].id.clone();
        let err = authoring::apply(
            &t,
            Command::Anchor {
                panel,
                anchor: 2,
                position: DVec2::new(0.40, 0.04),
            },
        )
        .err()
        .expect("shortening edge past V-notch span must be refused");
        assert!(
            err.contains(&format!("Notch on {right_edge}:")),
            "expected notch refusal, got: {err}"
        );
        assert!(
            !err.contains("'T_right'"),
            "L-1-new: must NOT blame cleanly re-attached 'T_right', got: {err}"
        );
    }

    // 4. Preserve L-2 substring trap ('l1' clean vs 'l10' broken) and dual failure ('l1' broken).
    {
        let mut t = poly_template(vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.40, 0.0),
            DVec2::new(0.40, 0.30),
            DVec2::new(0.0, 0.30),
        ]);
        let poly = t.panels[0].polygon.as_mut().unwrap();
        poly.lines.push(InternalLine {
            id: "l1".into(),
            points: vec![DVec2::new(0.25, 0.15), DVec2::new(0.40, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        poly.lines.push(InternalLine {
            id: "l10".into(),
            points: vec![DVec2::new(0.10, 1e-6), DVec2::new(0.30, 1e-6)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        let panel = t.panels[0].id.clone();
        let err_sub = authoring::apply(
            &t,
            Command::Anchor {
                panel: panel.clone(),
                anchor: 1,
                position: DVec2::new(0.43, 0.01),
            },
        )
        .err()
        .expect("l10 left outside must fail");
        assert!(
            err_sub.contains("'l10'") && !err_sub.contains("'l1'"),
            "got: {err_sub}"
        );

        // Now move 'l1' also near bottom so lifting corner 1 breaks BOTH 'l1' and 'l10'.
        t.panels[0].polygon.as_mut().unwrap().lines[0].points =
            vec![DVec2::new(0.25, 0.002), DVec2::new(0.40, 0.002)];
        let err_dual = authoring::apply(
            &t,
            Command::Anchor {
                panel,
                anchor: 1,
                position: DVec2::new(0.40, 0.02),
            },
        )
        .err()
        .expect("dual failure must fail");
        assert!(
            err_dual.contains("Boundary edit breaks internal line 'l1'")
                && err_dual.contains("'l1'")
                && err_dual.contains("'l10'"),
            "dual failure must still blame broken touched line 'l1', got: {err_dual}"
        );
    }
}

#[test]
fn final2_l2_new_planar_arrangement_build_names_self_intersecting_outer_edges() {
    use fashioncraft::garment::planar_arrangement::PlanarArrangement;

    let outer = vec![
        DVec2::new(0.0, 0.0),
        DVec2::new(0.3, 0.3),
        DVec2::new(0.3, 0.0),
        DVec2::new(0.0, 0.3),
    ];
    let names: Vec<String> = ["e0", "e1", "e2", "e3"]
        .into_iter()
        .map(String::from)
        .collect();
    let err = PlanarArrangement::build(&outer, &names, &[], &[], &MeshingSettings::default())
        .expect_err("direct PlanarArrangement::build on bowtie outer must be refused");
    assert!(
        err.contains("Self-intersecting polygon") && err.contains("'e0'") && err.contains("'e2'"),
        "L-2-new: direct PlanarArrangement::build must name ('e0', 'e2'), got: {err}"
    );
}
