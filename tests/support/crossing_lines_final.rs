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
