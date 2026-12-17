//! Track B final round regression tests:
//! - Item 2: No zero-length-side seam-fold hinges (`c == p || c == q || d == p || d == q`)
//!   at outline corners and internal-line crossings, while preserving non-zero-side `c == d` hinges.

use fashioncraft::{
    authoring::{self, Command},
    garment::{
        domain::InternalLine,
        meshing::MeshingSettings,
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
        template::{GarmentTemplate, SeamFold},
    },
    vbd::{VbdSettings, VbdSolver},
};
use glam::DVec2;
use std::sync::Arc;

fn corner_fold_template(deg: f64) -> GarmentTemplate {
    let a = deg.to_radians();
    let l = 0.25;
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();
    let mut t = authoring::apply(
        &t,
        Command::Polygon {
            points: vec![
                DVec2::ZERO,
                DVec2::new(l, 0.0),
                DVec2::new(a.cos(), a.sin()) * l,
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    let edges = t.panels[0].polygon.as_ref().unwrap().edges.clone();
    let id = t.panels[0].id.clone();
    let bref = |edge: &str, reversed: bool| BoundaryRef {
        reversed,
        panel: id.clone(),
        side: Side::Top,
        edge: Some(edge.into()),
        range: [0.0, 1.0],
    };
    t.seams.push(SeamSpec {
        id: "s".into(),
        a: bref(&edges[0], false),
        b: bref(&edges[2], true),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease: true,
    });
    t.seam_folds.insert(
        "s".into(),
        SeamFold {
            angle: 90.0,
            strength: 1.0,
        },
    );
    t
}

fn crossing_fold_template(deg: f64) -> GarmentTemplate {
    let a = deg.to_radians();
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();
    let mut t = authoring::apply(
        &t,
        Command::Polygon {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.30, 0.0),
                DVec2::new(0.30, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    let center = DVec2::new(0.15, 0.15);
    let len = 0.09;
    let dir_a = DVec2::X;
    let dir_b = DVec2::new(a.cos(), a.sin());
    let poly = t.panels[0].polygon.as_mut().unwrap();
    poly.lines.push(InternalLine {
        id: "l_a".into(),
        points: vec![center - dir_a * len, center + dir_a * len],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    });
    poly.lines.push(InternalLine {
        id: "l_b".into(),
        points: vec![center - dir_b * len, center + dir_b * len],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    });
    let id = t.panels[0].id.clone();
    // Sew the two positive rays departing from the crossing at `deg`.
    t.seams.push(SeamSpec {
        id: "cross_fold".into(),
        a: BoundaryRef {
            reversed: false,
            panel: id.clone(),
            side: Side::Left,
            edge: Some("l_a".into()),
            range: [0.5, 1.0],
        },
        b: BoundaryRef {
            reversed: false,
            panel: id,
            side: Side::Left,
            edge: Some("l_b".into()),
            range: [0.5, 1.0],
        },
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease: true,
    });
    t.seam_folds.insert(
        "cross_fold".into(),
        SeamFold {
            angle: 90.0,
            strength: 1.0,
        },
    );
    t
}

fn assert_seam_fold_drapes_without_zero_length_side_hinges(
    label: &str,
    t: &GarmentTemplate,
    seam_edges: &[&str],
) {
    let g = Arc::new(
        t.compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}")),
    );
    let bad_hinges: Vec<[usize; 4]> = g
        .mesh
        .hinges
        .iter()
        .map(|h| h.vertices)
        .filter(|v| v[0] == v[1] || v[2] == v[0] || v[2] == v[1] || v[3] == v[0] || v[3] == v[1])
        .collect();
    assert!(
        bad_hinges.is_empty(),
        "{label}: found {} zero-length-side seam-fold hinges: {bad_hinges:?}",
        bad_hinges.len()
    );

    let mut state = g.initial_state.clone();
    let mut solver = VbdSolver::new(g.clone(), None, &state)
        .unwrap_or_else(|e| panic!("{label}: VbdSolver::new failed: {e}"));
    let settings = VbdSettings::default();
    let mut last_res = None;
    for step in 0..20 {
        let m = solver
            .step(&mut state, &settings, None)
            .unwrap_or_else(|e| panic!("{label}: step {step} failed: {e}"));
        last_res = m.residual_rms_n;
    }
    assert!(
        matches!(last_res, Some(r) if r.is_finite()),
        "{label}: residual_rms_n must be finite after 20 steps, got {last_res:?}"
    );
    assert!(
        state.x.iter().all(|p| p.is_finite()),
        "{label}: non-finite vertex positions after 20 steps"
    );

    // Check vertices along the sewn edges near the corner/crossing are not stuck in pure free fall.
    let mut seam_verts: Vec<usize> = seam_edges
        .iter()
        .flat_map(|e| g.panels[0].boundaries[*e].iter().copied())
        .collect();
    seam_verts.sort();
    seam_verts.dedup();
    assert!(!seam_verts.is_empty(), "{label}: empty seam vertices");
    // Pure free fall over 20 default steps (dt = 1/240s, gravity = 9.81 m/s^2, default damping):
    // when a NaN hinge locks a vertex out of elastic/seam forces, it moves with zero x/z
    // deflection (exact pure -Y free fall). Verify finite displacements and that the sewn seam
    // actually pulls/deforms vertices in-plane (non-zero horizontal displacement or non-uniform y).
    let max_horiz = seam_verts
        .iter()
        .map(|&v| {
            let d = state.x[v] - g.initial_state.x[v];
            d.x.hypot(d.z)
        })
        .fold(0.0_f64, f64::max);
    let y_drops: Vec<f64> = seam_verts
        .iter()
        .map(|&v| g.initial_state.x[v].y - state.x[v].y)
        .collect();
    let min_drop = y_drops.iter().copied().fold(f64::INFINITY, f64::min);
    let max_drop = y_drops.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        max_horiz > 1e-4 || (max_drop - min_drop) > 1e-4,
        "{label}: seam-fold vertices stuck in uniform free fall (max_horiz={max_horiz:.3e}, y_drop=[{min_drop:.5}, {max_drop:.5}])"
    );
}

#[test]
fn final_item2_seam_fold_omits_zero_length_side_hinges_at_corners_and_crossings() {
    for deg in [60.0, 28.0, 20.0] {
        let t = corner_fold_template(deg);
        let edges = t.panels[0].polygon.as_ref().unwrap().edges.clone();
        assert_seam_fold_drapes_without_zero_length_side_hinges(
            &format!("corner_{deg}deg"),
            &t,
            &[edges[0].as_str(), edges[2].as_str()],
        );
    }

    // Internal-line crossing fold at 25°.
    let t_cross = crossing_fold_template(25.0);
    assert_seam_fold_drapes_without_zero_length_side_hinges(
        "crossing_25deg",
        &t_cross,
        &["l_a", "l_b"],
    );

    // 90° corner keeps non-zero-side `c == d` hinges intact and drapes cleanly.
    let t_90 = corner_fold_template(90.0);
    let g_90 = t_90.compile().expect("90deg corner fold must compile");
    let shared_cd_valid = g_90
        .mesh
        .hinges
        .iter()
        .filter(|h| {
            let [p, q, c, d] = h.vertices;
            c == d && c != p && c != q && d != p && d != q
        })
        .count();
    assert!(
        shared_cd_valid > 0,
        "90deg corner fold must preserve non-zero-side c == d seam-fold hinges"
    );
    let edges_90 = t_90.panels[0].polygon.as_ref().unwrap().edges.clone();
    assert_seam_fold_drapes_without_zero_length_side_hinges(
        "corner_90deg",
        &t_90,
        &[edges_90[0].as_str(), edges_90[2].as_str()],
    );
}

#[test]
fn final_item3_candidate_pair_cap_refuses_dense_bundle_and_keeps_grids_ok() {
    use fashioncraft::{garment::polygon::PolygonPattern, model::Material};
    use std::collections::BTreeMap;

    let make_rect = |w: f64, h: f64, meshing: MeshingSettings| PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(w, 0.0),
            DVec2::new(w, h),
            DVec2::new(0.0, h),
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

    // 0. Direct EdgeGrid::try_candidate_pairs boundary check (exact cap vs cap - 1).
    {
        use fashioncraft::garment::planar_arrangement::{EPS_SNAP_M, EdgeGrid};
        let segs: Vec<(DVec2, DVec2)> = (0..20)
            .map(|i| {
                let y = 0.1 + (i as f64) * 1e-6;
                (DVec2::new(0.0, y), DVec2::new(1.0, y))
            })
            .collect();
        let grid = EdgeGrid::new(&segs, 2.0 * EPS_SNAP_M);
        let unbounded = grid.candidate_pairs(&segs, EPS_SNAP_M);
        // Segments span 0..19 µm while pad = EPS_SNAP_M = 10 µm, so only pairs within pad
        // (strictly fewer than all 190 pairs in the same cell) are emitted after B-2 AABB filtering.
        let expected = (0..segs.len())
            .flat_map(|i| ((i + 1)..segs.len()).map(move |j| (i, j)))
            .filter(|&(i, j)| (segs[j].0.y - segs[i].0.y) <= EPS_SNAP_M)
            .count();
        assert!(expected > 100 && expected < 190, "expected={expected}");
        assert_eq!(unbounded.len(), expected);
        let at_cap = grid
            .try_candidate_pairs(&segs, EPS_SNAP_M, expected)
            .expect("exact cap must succeed");
        assert_eq!(at_cap, unbounded);
        let under_cap = grid
            .try_candidate_pairs(&segs, EPS_SNAP_M, expected - 1)
            .expect_err("cap - 1 must refuse during collection");
        assert!(under_cap.contains(&format!(
            "candidate segment-pair budget exceeded ({})",
            expected - 1
        )));
    }

    // 1. Pathological dense overlapping bundles: 150 simple 30-segment zigzags (4,500 segments,
    //    well under MAX_PANEL_SAMPLES = 32,768) packed into a 6 µm y-band (< EPS_SNAP_M = 10 µm)
    //    so all 4,500 segments genuinely have overlapping padded AABBs (~10.1M real candidate
    //    pairs > MAX_CANDIDATE_SEGMENT_PAIRS = 4,000,000).
    //    Test both strictly interior (caught in domain::validate_and_arrange_raw) and
    //    boundary-touching (caught directly in PlanarArrangement::build Step 3).
    for (label, x_left) in [("interior", 0.10), ("boundary_touching", 0.0)] {
        let mut dense = make_rect(1.0, 1.0, MeshingSettings::default());
        for i in 0..150 {
            let base_y = 0.40 + (i as f64) * 2.0e-8;
            let mut pts = Vec::with_capacity(31);
            for k in 0..=30 {
                let x = if k % 2 == 0 { x_left } else { 0.90 };
                let y = base_y + (k as f64) * 1.0e-7;
                pts.push(DVec2::new(x, y));
            }
            dense.lines.push(InternalLine {
                id: format!("bundle_{i:03}"),
                tangents: vec![DVec2::ZERO; pts.len()],
                points: pts,
                closed: false,
                group: None,
            });
        }
        let err = dense.validate_geometry().err().unwrap_or_else(|| {
            panic!(
                "{label}: dense multi-overlap bundle exceeding candidate pair cap must be refused"
            )
        });
        assert!(
            err.contains("candidate segment-pair budget exceeded"),
            "{label}: expected candidate segment-pair cap refusal, got: {err}"
        );
        let err_build = dense.build(&Material::default()).err().unwrap_or_else(|| {
            panic!("{label}: build on dense bundle must also refuse with pair cap")
        });
        assert_eq!(err_build, err);
    }

    // 2. Realistic 60x60 straight grid stays comfortably below the cap and meshes cleanly.
    let mat = Material::default();
    let grid_settings = MeshingSettings {
        target_edge_m: 0.12,
        max_vertices: 80_000,
        ..MeshingSettings::default()
    };
    let mut g60 = make_rect(1.0, 1.0, grid_settings.clone());
    for i in 1..=60 {
        let c = i as f64 / 61.0;
        g60.lines.push(InternalLine {
            id: format!("h_{i:02}"),
            points: vec![DVec2::new(0.0, c), DVec2::new(1.0, c)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
        g60.lines.push(InternalLine {
            id: format!("v_{i:02}"),
            points: vec![DVec2::new(c, 0.0), DVec2::new(c, 1.0)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
    }
    let built_g60 = g60.build(&mat).expect("60x60 straight grid must build");
    assert_eq!(built_g60.junction_vertices.len(), 3600 + 240);

    // 3. Realistic 60x60 20-segment zigzag grid stays below the cap and builds cleanly.
    let mut gzz = make_rect(1.0, 1.0, grid_settings.clone());
    for i in 0..60 {
        let base = 0.05 + 0.90 * (i as f64 / 59.0);
        let mut h_pts = Vec::with_capacity(21);
        let mut v_pts = Vec::with_capacity(21);
        for k in 0..=20 {
            let t = 0.02 + 0.96 * (k as f64 / 20.0);
            let amp = if k % 2 == 0 { 0.002 } else { -0.002 };
            h_pts.push(DVec2::new(t, base + amp));
            v_pts.push(DVec2::new(base + amp, t));
        }
        gzz.lines.push(InternalLine {
            id: format!("zh_{i:02}"),
            tangents: vec![DVec2::ZERO; h_pts.len()],
            points: h_pts,
            closed: false,
            group: None,
        });
        gzz.lines.push(InternalLine {
            id: format!("zv_{i:02}"),
            tangents: vec![DVec2::ZERO; v_pts.len()],
            points: v_pts,
            closed: false,
            group: None,
        });
    }
    let built_zz = gzz
        .build(&mat)
        .expect("60x60 20-segment zigzag grid must build");
    assert!(built_zz.junction_vertices.len() >= 3600);

    // 4. Realistic 60x60 curved grid (clean crossings) stays below the cap and builds cleanly.
    let base_arch = InternalLine {
        id: "ch_00".into(),
        points: vec![DVec2::new(0.03, 0.04), DVec2::new(0.53, 0.04)],
        tangents: vec![DVec2::new(0.16, 0.020), DVec2::new(0.16, -0.020)],
        closed: false,
        group: None,
    };
    let arch_s = base_arch.samples().unwrap();
    let mut gcurv = make_rect(0.56, 0.56, grid_settings);
    for i in 0..60 {
        let dy = (i as f64) * 0.008;
        gcurv.lines.push(InternalLine {
            id: format!("ch_{i:02}"),
            points: base_arch
                .points
                .iter()
                .map(|&p| DVec2::new(p.x, p.y + dy))
                .collect(),
            tangents: base_arch.tangents.clone(),
            closed: false,
            group: None,
        });
    }
    let mut vj = 0usize;
    for k in 1..=15 {
        let x0 = arch_s[k].x;
        let x1 = arch_s[k + 1].x;
        for frac in [0.15, 0.38, 0.62, 0.85] {
            let xv = x0 + (x1 - x0) * frac;
            gcurv.lines.push(InternalLine {
                id: format!("cv_{vj:02}"),
                points: vec![DVec2::new(xv, 0.02), DVec2::new(xv, 0.54)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            vj += 1;
        }
    }
    let built_curv = gcurv.build(&mat).expect("60x60 curved grid must build");
    assert_eq!(built_curv.junction_vertices.len(), 3600);
}

#[test]
fn final_item4_l2_reattach_error_names_real_offending_line_not_clean_touched_line() {
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();
    let mut t = authoring::apply(
        &t,
        Command::Polygon {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    let poly = t.panels[0].polygon.as_mut().unwrap();
    // T_right touches the right edge cleanly (will be re-attached when corner 1 moves).
    poly.lines.push(InternalLine {
        id: "T_right".into(),
        points: vec![DVec2::new(0.25, 0.15), DVec2::new(0.40, 0.15)],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    });
    // G_2nm_bottom and G_gap_bottom sit just above the bottom edge without touching it;
    // lifting corner 1 from y=0.00 to y=0.01 leaves them outside the fabric.
    poly.lines.push(InternalLine {
        id: "G_2nm_bottom".into(),
        points: vec![DVec2::new(0.10, 2e-9), DVec2::new(0.30, 2e-9)],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    });
    poly.lines.push(InternalLine {
        id: "G_gap_bottom".into(),
        points: vec![DVec2::new(0.10, 1e-6), DVec2::new(0.30, 1e-6)],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    });
    let panel_id = t.panels[0].id.clone();

    let err = authoring::apply(
        &t,
        Command::Anchor {
            panel: panel_id,
            anchor: 1,
            position: DVec2::new(0.43, 0.01),
        },
    )
    .err()
    .expect("moving corner 1 upward must refuse because gapped bottom lines leave the fabric");
    assert!(
        err.contains("'G_2nm_bottom'") && err.contains("'G_gap_bottom'"),
        "L-2 error must name the offending bottom lines, got: {err}"
    );
    assert!(
        !err.contains("'T_right'"),
        "L-2 error must NOT blame cleanly re-attached line 'T_right', got: {err}"
    );
}

#[test]
fn final_item4_l3_self_intersecting_line_and_offset_swallowtail_name_offending_line() {
    use fashioncraft::{garment::polygon::PolygonPattern, model::Material};
    use std::collections::BTreeMap;

    // 1. Direct authored self-intersecting bowtie internal line must name its line ID.
    let mut poly = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.30, 0.0),
            DVec2::new(0.30, 0.30),
            DVec2::new(0.0, 0.30),
        ],
        edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
        subdivisions: 0,
        meshing: Some(MeshingSettings::default()),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![InternalLine {
            id: "bad_bowtie".into(),
            points: vec![
                DVec2::new(0.08, 0.08),
                DVec2::new(0.20, 0.20),
                DVec2::new(0.08, 0.20),
                DVec2::new(0.20, 0.08),
            ],
            tangents: vec![DVec2::ZERO; 4],
            closed: false,
            group: None,
        }],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    let err_val = poly
        .validate_geometry()
        .expect_err("self-intersecting bowtie must be refused");
    assert!(
        err_val.contains("intersects itself") && err_val.contains("'bad_bowtie'"),
        "L-3 validate_geometry must name 'bad_bowtie', got: {err_val}"
    );
    let err_build = poly
        .build(&Material::default())
        .err()
        .expect("build on bowtie must be refused");
    assert!(
        err_build.contains("intersects itself") && err_build.contains("'bad_bowtie'"),
        "L-3 build must name 'bad_bowtie', got: {err_build}"
    );

    // Also test a boundary-touching self-intersecting bowtie (arrangement path).
    poly.lines[0].points[0] = DVec2::new(0.0, 0.08);
    let err_arr = poly
        .validate_geometry()
        .expect_err("boundary-touching bowtie must be refused");
    assert!(
        err_arr.contains("intersects itself") && err_arr.contains("'bad_bowtie'"),
        "L-3 arrangement-path error must name 'bad_bowtie', got: {err_arr}"
    );

    // 2. OffsetAsLines (extend: false) on a tightly curved source line produces a swallowtail
    //    offset line (Seed 6183 class); refusal must name the generated 'offset_*' line.
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();
    let mut t = authoring::apply(
        &t,
        Command::Polygon {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.30, 0.0),
                DVec2::new(0.30, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    // Tightly curved U-bend whose local radius of curvature is < 15 mm so an inward 20 mm
    // offset produces a swallowtail self-intersection.
    t.panels[0]
        .polygon
        .as_mut()
        .unwrap()
        .lines
        .push(InternalLine {
            id: "tight_curve".into(),
            points: vec![
                DVec2::new(0.08, 0.22),
                DVec2::new(0.15, 0.14),
                DVec2::new(0.22, 0.22),
            ],
            tangents: vec![
                DVec2::new(0.01, -0.04),
                DVec2::new(0.03, 0.0),
                DVec2::new(0.01, 0.04),
            ],
            closed: false,
            group: None,
        });
    let panel_id = t.panels[0].id.clone();
    let err_off = authoring::apply(
        &t,
        Command::OffsetAsLines {
            panel: panel_id,
            path: Some("tight_curve".into()),
            count: 2,
            distance_m: 0.020,
            reverse: false,
            extend: false,
        },
    )
    .err()
    .expect("OffsetAsLines swallowtail must be refused");
    assert!(
        err_off.contains("intersects itself") && err_off.contains("'offset_"),
        "L-3 OffsetAsLines swallowtail refusal must name the generated 'offset_*' line, got: {err_off}"
    );
}
