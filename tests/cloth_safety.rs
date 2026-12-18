//! Hostile test suite for FashionCraft v0.2.9 — Piece 2 (`t3/v029-cloth-safety`).
//! Covers CS01..CS08a, CS09, and CS11..CS15 as integration tests (CS08b in `src/atelier/i18n.rs`,
//! CS10 white-box unit tests in `src/vbd/local_step.rs`).
//! GPU hardware tests (CS04, CS14) are `#[cfg(feature = "desktop")]` and `#[ignore]`.

use fashioncraft::{
    agent_headless::{HeadlessOptions, HeadlessSession, name_faces_in},
    authoring,
    avatar::SurfaceMesh,
    avatar_animation::{BODY_STEP_M, MIN_ITERATIONS},
    fitting::FittingProject,
    garment::{
        CompiledGarment, GarmentTemplate,
        seam::{BoundaryRef, SeamSpec, Side},
        template::{CompiledLine, Corner, PanelRange, Placement, SeamFold},
    },
    model::{Material, Mesh, Pattern, State, Triangle},
    vbd::{Grab, VbdMetrics, VbdSettings, VbdSolver},
};
use glam::{DMat2, DVec2, DVec3};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn assert_state_bits_eq(a: &State, b: &State, label: &str) {
    assert_eq!(a.x.len(), b.x.len(), "{label}: x.len() mismatch");
    assert_eq!(a.v.len(), b.v.len(), "{label}: v.len() mismatch");
    assert_eq!(
        a.time.to_bits(),
        b.time.to_bits(),
        "{label}: state.time bit mismatch ({} vs {})",
        a.time,
        b.time
    );
    for (i, (pa, pb)) in a.x.iter().zip(&b.x).enumerate() {
        assert_eq!(
            [pa.x.to_bits(), pa.y.to_bits(), pa.z.to_bits()],
            [pb.x.to_bits(), pb.y.to_bits(), pb.z.to_bits()],
            "{label}: state.x[{i}] bit mismatch ({pa:?} vs {pb:?})"
        );
    }
    for (i, (va, vb)) in a.v.iter().zip(&b.v).enumerate() {
        assert_eq!(
            [va.x.to_bits(), va.y.to_bits(), va.z.to_bits()],
            [vb.x.to_bits(), vb.y.to_bits(), vb.z.to_bits()],
            "{label}: state.v[{i}] bit mismatch ({va:?} vs {vb:?})"
        );
    }
}

fn assert_metrics_deterministic_bits_eq(a: &VbdMetrics, b: &VbdMetrics, label: &str) {
    assert_eq!(a.time_s.to_bits(), b.time_s.to_bits(), "{label}: time_s");
    assert_eq!(a.dt_s.to_bits(), b.dt_s.to_bits(), "{label}: dt_s");
    assert_eq!(
        a.residual_rms_n.map(f64::to_bits),
        b.residual_rms_n.map(f64::to_bits),
        "{label}: residual_rms_n ({:?} vs {:?})",
        a.residual_rms_n,
        b.residual_rms_n
    );
    assert_eq!(
        a.broad_phase_rebuilds, b.broad_phase_rebuilds,
        "{label}: broad_phase_rebuilds"
    );
    assert_eq!(
        a.detection_updates, b.detection_updates,
        "{label}: detection_updates"
    );
    assert_eq!(a.contacts, b.contacts, "{label}: contacts");
    assert_eq!(a.contact_terms, b.contact_terms, "{label}: contact_terms");
    assert_eq!(
        a.minimum_distance_m.to_bits(),
        b.minimum_distance_m.to_bits(),
        "{label}: minimum_distance_m"
    );
    match (&a.motion, &b.motion) {
        (Some(ma), Some(mb)) => {
            assert_eq!(
                ma.observed_seconds.to_bits(),
                mb.observed_seconds.to_bits(),
                "{label}: motion.observed_seconds"
            );
            assert_eq!(
                ma.highpass_rms_m.to_bits(),
                mb.highpass_rms_m.to_bits(),
                "{label}: motion.highpass_rms_m"
            );
            assert_eq!(
                ma.speed_rms_m_s.to_bits(),
                mb.speed_rms_m_s.to_bits(),
                "{label}: motion.speed_rms_m_s"
            );
            assert_eq!(
                ma.oscillating_vertices, mb.oscillating_vertices,
                "{label}: motion.oscillating_vertices"
            );
        }
        (None, None) => {}
        _ => panic!("{label}: motion presence mismatch"),
    }
}

fn state_sha256(state: &State) -> String {
    let mut hasher = Sha256::new();
    hasher.update(state.time.to_bits().to_le_bytes());
    for p in &state.x {
        for c in p.to_array() {
            hasher.update(c.to_bits().to_le_bytes());
        }
    }
    for v in &state.v {
        for c in v.to_array() {
            hasher.update(c.to_bits().to_le_bytes());
        }
    }
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn single_triangle_garment(base_m: f64, height_m: f64, panel_id: &str) -> Arc<CompiledGarment> {
    let uv = vec![
        DVec2::new(0.0, 0.0),
        DVec2::new(base_m, 0.0),
        DVec2::new(0.5 * base_m, height_m),
    ];
    let x = vec![
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(base_m, 0.0, 0.0),
        DVec3::new(0.5 * base_m, height_m, 0.0),
    ];
    let dm = DMat2::from_cols(uv[1] - uv[0], uv[2] - uv[0]);
    let area = 0.5 * dm.determinant().abs();
    let mat = Material::default();
    let mass = area * mat.density / 3.0;
    let mesh = Mesh {
        uv: uv.clone(),
        triangles: vec![Triangle {
            vertices: [0, 1, 2],
            rest: [uv[0], uv[1], uv[2]],
            inv_dm: dm.inverse(),
            area,
            material: 0,
        }],
        hinges: vec![],
        rest_area: vec![area / 3.0; 3],
        masses: vec![mass; 3],
        pins: vec![None; 3],
    };
    let initial_state = State {
        x: x.clone(),
        v: vec![DVec3::ZERO; 3],
        time: 0.0,
    };
    let mut boundaries = BTreeMap::new();
    boundaries.insert("base".into(), vec![0, 1]);
    boundaries.insert("right".into(), vec![1, 2]);
    boundaries.insert("left".into(), vec![2, 0]);
    Arc::new(CompiledGarment {
        mesh,
        initial_state,
        arrangement_positions: x,
        legacy_pins: vec![None; 3],
        authored_holds: vec![false; 3],
        inert: vec![false; 3],
        layers: vec![],
        solid: vec![],
        pressure: vec![],
        lines: vec![],
        materials: vec![mat],
        vertex_material: vec![0; 3],
        seams: vec![],
        junction_vertices: BTreeSet::new(),
        extra_seam_exclusions: vec![],
        panels: vec![PanelRange {
            id: panel_id.into(),
            vertices: 0..3,
            triangles: 0..1,
            material: 0,
            boundaries,
        }],
        warnings: vec![],
    })
}

fn far_obstacle(offset_z: f64) -> SurfaceMesh {
    SurfaceMesh {
        vertices: vec![
            DVec3::new(50.0, 0.5, 50.0 + offset_z),
            DVec3::new(50.1, 0.5, 50.0 + offset_z),
            DVec3::new(50.0, 0.6, 50.0 + offset_z),
        ],
        triangles: vec![[0, 1, 2]],
    }
}

// CS01 (Commit 1 — CPU): Split-substep refusal rollback (12.7 mm x 2.44 mm reference reproducer,
// which after Commit 2 refuses pre-commit on substep 0) AND warmed solver history preservation
// (catches naive Default::default() resets). True substep-0-commit -> substep-1-refuse coverage is
// pinned by `cs01b_*`, `cs01c_*`, and `cs12b_*` below.
#[test]
fn cs01_split_substep_failure_restores_state_and_warm_solver_history_bit_for_bit() {
    // Part A: Cold 12.7 mm x 2.44 mm 1-triangle reference reproducer (2/256 s split into 2 parts).
    let g = single_triangle_garment(0.0127, 0.00244, "tri_piece");
    let mut state = g.initial_state.clone();
    state.v[2] = DVec3::new(0.0, -0.00244 * 256.0, 0.0);
    let snapshot_before = state.clone();

    let mut solver = VbdSolver::new(g.clone(), None, &state).unwrap();
    let split_settings = VbdSettings {
        dt: 2.0 / 256.0,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    assert_eq!(solver.parts(&state, &split_settings), 2);
    assert!(
        solver.step(&mut state, &split_settings, None).is_err(),
        "collapsing 2-substep call must be refused"
    );
    assert_state_bits_eq(&state, &snapshot_before, "CS01-PartA post-Err rollback");

    // Subsequent valid step on the SAME solver must match a brand-new VbdSolver::new bit-for-bit.
    let mut good_reused = g.initial_state.clone();
    good_reused.v[2] = DVec3::new(0.0, 0.05, 0.02);
    let mut good_fresh = good_reused.clone();
    let mut fresh_solver = VbdSolver::new(g.clone(), None, &good_fresh).unwrap();
    let good_settings = VbdSettings {
        dt: 1.0 / 240.0,
        iterations: 16,
        ..Default::default()
    };
    let m_reused = solver.step(&mut good_reused, &good_settings, None).unwrap();
    let m_fresh = fresh_solver
        .step(&mut good_fresh, &good_settings, None)
        .unwrap();
    assert_state_bits_eq(&good_reused, &good_fresh, "CS01-PartA reused vs fresh");
    assert_metrics_deterministic_bits_eq(&m_reused, &m_fresh, "CS01-PartA metrics");

    // Part B: Warmed solver with 3 accepted steps of non-empty Prediction + MotionMonitor +
    // contact_refresh_audit history, followed by a split-step failure on solver_a, then 2 good steps.
    let mut solver_a = VbdSolver::new(g.clone(), None, &g.initial_state).unwrap();
    let mut solver_b = VbdSolver::new(g.clone(), None, &g.initial_state).unwrap();
    solver_a.contact_refresh_audit = Some(vec![]);
    solver_b.contact_refresh_audit = Some(vec![]);
    let mut state_a = g.initial_state.clone();
    let mut state_b = g.initial_state.clone();
    state_a.v[2] = DVec3::new(0.01, 0.03, 0.04);
    state_b.v[2] = DVec3::new(0.01, 0.03, 0.04);
    for _ in 0..3 {
        solver_a.step(&mut state_a, &good_settings, None).unwrap();
        solver_b.step(&mut state_b, &good_settings, None).unwrap();
    }
    assert_state_bits_eq(&state_a, &state_b, "CS01-PartB pre-refusal warm twin");

    // Run the collapsing 2-substep fixture against the warmed solver_a (refuses pre-commit on
    // substep 0 after Commit 2); rollback must preserve solver_a's warm 3-step history bit-for-bit.
    // (See `cs01c_*` below for a fixture where substep 0 genuinely commits before substep 1 fails.)
    let mut doomed = g.initial_state.clone();
    doomed.time = state_a.time;
    doomed.v[2] = DVec3::new(0.0, -0.00244 * 256.0, 0.0);
    let doomed_before = doomed.clone();
    assert_eq!(
        solver_a.parts(&doomed, &split_settings),
        2,
        "doomed warm step must split"
    );
    assert!(solver_a.step(&mut doomed, &split_settings, None).is_err());
    assert_state_bits_eq(&doomed, &doomed_before, "CS01-PartB doomed state unchanged");

    // Resume from state_a on solver_a and compare against untouched twin solver_b on state_b!
    for round in 0..2 {
        let ma = solver_a.step(&mut state_a, &good_settings, None).unwrap();
        let mb = solver_b.step(&mut state_b, &good_settings, None).unwrap();
        assert_state_bits_eq(
            &state_a,
            &state_b,
            &format!("CS01-PartB warm twin round {round}"),
        );
        assert_metrics_deterministic_bits_eq(
            &ma,
            &mb,
            &format!("CS01-PartB warm twin metrics round {round}"),
        );
    }
}

/// Helper for a soft pinned triangle with exact dyadic height `9/2048 m` (4.39453125 mm) so that
/// `dt = 2/256 s`, `v[2].y = -9/16 m/s` (`-0.5625 m/s`) splits into 2 parts where each substep
/// displacement (`9/4096 m = 2.197 mm`) stays strictly inside the `2.70 mm` OGC ball (`0.45 * 6 mm`)
/// with zero clipping on both CPU and GPU: substep 0 genuinely commits at `y = 9/4096 m` (exact in
/// both `f64` and `f32`) and substep 1 collapses to `y = 0` (`|cross|^2 <= 1e-24`).
fn substep1_degenerate_face_fixture() -> (Arc<CompiledGarment>, State, VbdSettings) {
    let mut raw = (*single_triangle_garment(0.0127, 9.0 / 2048.0, "substep1_tri")).clone();
    raw.materials[0].warp = 1e-12;
    raw.materials[0].weft = 1e-12;
    raw.materials[0].shear = 1e-12;
    raw.mesh.pins[0] = Some(raw.initial_state.x[0]);
    raw.mesh.pins[1] = Some(raw.initial_state.x[1]);
    let g = Arc::new(raw);
    let mut state = g.initial_state.clone();
    state.v[2] = DVec3::new(0.0, -9.0 / 16.0, 0.0);
    let settings = VbdSettings {
        dt: 2.0 / 256.0,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    (g, state, settings)
}

// CS01b (M1 — CPU): Genuine multi-substep rollback where substep 0 commits (proved via probe clone)
// and substep 1 refuses with an OGC degenerate-face error; verifies State, contact_refresh_audit,
// OgcWorld::fixed_moved, and OgcWorld::candidates are all restored bit-for-bit.
#[test]
fn cs01b_multi_substep_substep0_commits_then_substep1_degenerate_face_refusal_rolls_back_bit_for_bit()
 {
    let (g, mut state, split_settings) = substep1_degenerate_face_fixture();
    let before = state.clone();

    // Probe clone proof: substep 0 alone genuinely commits (`Ok`, advances time and positions).
    {
        let mut s_probe = before.clone();
        let mut solver_probe =
            VbdSolver::new(g.clone(), Some(&far_obstacle(0.0)), &s_probe).unwrap();
        assert_eq!(solver_probe.parts(&s_probe, &split_settings), 2);
        solver_probe
            .step(&mut s_probe, &split_settings.part(2), None)
            .expect("probe substep 0 must genuinely commit");
        assert!(
            s_probe.time > before.time,
            "probe substep 0 must advance time"
        );
        assert_ne!(
            s_probe.x, before.x,
            "probe substep 0 must move vertex positions"
        );
        let cross_sq = (s_probe.x[1] - s_probe.x[0])
            .cross(s_probe.x[2] - s_probe.x[0])
            .length_squared();
        assert!(
            cross_sq > 1e-12,
            "probe substep 0 must remain well above degenerate threshold (got {cross_sq:.3e})"
        );
    }

    // Full 2-part step on solver with seeded audit buffer and obstacle move flag.
    let mut solver = VbdSolver::new(g.clone(), Some(&far_obstacle(0.0)), &state).unwrap();
    assert!(!solver.world.take_fixed_moved());
    solver.set_obstacle(&state.x, &far_obstacle(0.002)).unwrap();
    solver.contact_refresh_audit = Some(vec![0.5, -0.125]);
    assert_eq!(solver.parts(&state, &split_settings), 2);

    let err = solver
        .step(&mut state, &split_settings, None)
        .expect_err("substep 1 degenerate face must refuse full 2-part step");
    assert!(
        err.contains("OGC degenerate face"),
        "expected OGC degenerate face error, got: {err}"
    );
    assert_state_bits_eq(&state, &before, "CS01b substep-1 degenerate rollback");
    assert_eq!(
        solver.contact_refresh_audit.as_deref(),
        Some(&[0.5, -0.125][..]),
        "CS01b must restore contact_refresh_audit after substep-0 commit + substep-1 Err"
    );
    assert!(
        solver.world.take_fixed_moved(),
        "CS01b must restore OgcWorld::fixed_moved after substep-0 commit + substep-1 Err"
    );

    // Subsequent valid step must match a brand-new solver bit-for-bit, including
    // `broad_phase_rebuilds == 1` (proving `OgcWorld::candidates` built during substep 0 rolled back).
    let mut good_reused = g.initial_state.clone();
    good_reused.v[2] = DVec3::new(0.0, 0.05, 0.02);
    let mut good_fresh = good_reused.clone();
    let mut fresh_solver =
        VbdSolver::new(g.clone(), Some(&far_obstacle(0.002)), &good_fresh).unwrap();
    let calm = VbdSettings {
        dt: 1.0 / 240.0,
        iterations: 16,
        ..Default::default()
    };
    let m_reused = solver.step(&mut good_reused, &calm, None).unwrap();
    let m_fresh = fresh_solver.step(&mut good_fresh, &calm, None).unwrap();
    assert_eq!(
        m_reused.broad_phase_rebuilds, 1,
        "OgcWorld::candidates must be restored to pre-step state so broad_phase_rebuilds == 1"
    );
    assert_state_bits_eq(&good_reused, &good_fresh, "CS01b reused vs fresh");
    assert_metrics_deterministic_bits_eq(&m_reused, &m_fresh, "CS01b reused vs fresh metrics");
}

// CS01c (M1 — CPU): Pins both `Prediction` and `MotionMonitor` restore inside `StepRollback::restore`
// across a genuine substep-0-commit -> substep-1-refuse split step. Omitting either `self.prediction`
// or `self.motion` restore changes the next accepted step's State or VbdMetrics relative to an
// untouched warm twin.
#[test]
fn cs01c_multi_substep_rollback_pins_prediction_and_motion_monitor_history() {
    let mut t = GarmentTemplate::two_panel_demo();
    t.panels.truncate(1);
    t.seams.clear();
    t.fabrics[0].properties.warp = 15.0;
    t.fabrics[0].properties.weft = 15.0;
    let p = &mut t.panels[0];
    p.pattern = Pattern {
        width: 0.12,
        height: 0.12,
        nx: 2,
        ny: 2,
    };
    let mut raw = t.compile().unwrap();
    // Pick a pinned vertex and a free vertex on the same vertical edge; attach two slack
    // tension-only springs that remain inactive during calm gravity drape and substep 0, then
    // overflow the local Hessian on substep 1 when pulled past `rest`.
    let pinned_v = raw
        .mesh
        .pins
        .iter()
        .position(Option::is_some)
        .expect("panel must have a pinned top vertex");
    // Pick the farthest free vertex directly below `pinned_v` (bottom edge, 0.12 m away).
    let free_v = (0..raw.mesh.uv.len())
        .filter(|&i| raw.mesh.pins[i].is_none())
        .max_by(|&a, &b| {
            let da = raw.initial_state.x[a].distance(raw.initial_state.x[pinned_v]);
            let db = raw.initial_state.x[b].distance(raw.initial_state.x[pinned_v]);
            da.total_cmp(&db)
        })
        .expect("panel must have a free vertex");
    let init_dist = raw.initial_state.x[free_v].distance(raw.initial_state.x[pinned_v]);
    let spring_rest = init_dist + 0.0050;
    for _ in 0..2 {
        raw.lines.push(CompiledLine {
            vertices: [pinned_v, free_v],
            rest: spring_rest,
            stiffness: 1.5e308,
        });
    }
    let g = Arc::new(raw);

    // Warm twin solvers on a supported, damped elastic drape (4 iterations so Prediction's starting
    // guess directly governs the final iterate, and actual acceleration != gravity so factor < 1).
    let good_settings = VbdSettings {
        dt: 1.0 / 120.0,
        iterations: 4,
        damping: 0.2,
        gravity: DVec3::new(0.0, -9.81, 0.0),
        ..Default::default()
    };
    let mut state_a = g.initial_state.clone();
    let mut state_b = g.initial_state.clone();
    let mut solver_a = VbdSolver::new(g.clone(), None, &state_a).unwrap();
    let mut solver_b = VbdSolver::new(g.clone(), None, &state_b).unwrap();
    for step in 0..4 {
        let ma = solver_a.step(&mut state_a, &good_settings, None).unwrap();
        let mb = solver_b.step(&mut state_b, &good_settings, None).unwrap();
        assert_state_bits_eq(&state_a, &state_b, &format!("CS01c warm step {step}"));
        assert_metrics_deterministic_bits_eq(&ma, &mb, &format!("CS01c warm metrics {step}"));
    }
    assert!(
        state_a.x[free_v].distance(state_a.x[pinned_v]) < spring_rest - 0.001,
        "slack spring must remain well below rest during calm warm-up"
    );

    // Construct a 2-part split step that genuinely commits substep 0 (mutating both `prediction`
    // and `motion` with a collective velocity impulse) and refuses on substep 1 when the spring engages.
    let dir = (state_a.x[free_v] - state_a.x[pinned_v]).normalize();
    let apply_impulse = |s: &mut State| {
        for (i, v) in s.v.iter_mut().enumerate() {
            if g.mesh.pins[i].is_none() {
                *v = dir * 0.65;
            }
        }
    };
    let mut doomed = state_a.clone();
    apply_impulse(&mut doomed);
    let doomed_before = doomed.clone();
    let split_settings = VbdSettings {
        dt: 2.0 / 256.0,
        iterations: 4,
        damping: 0.2,
        gravity: DVec3::new(0.0, -9.81, 0.0),
        ..Default::default()
    };
    assert_eq!(solver_a.parts(&doomed, &split_settings), 2);

    // Probe clone proof: substep 0 alone genuinely commits on a warmed twin!
    {
        let mut s_probe = g.initial_state.clone();
        let mut solver_probe = VbdSolver::new(g.clone(), None, &s_probe).unwrap();
        for _ in 0..4 {
            solver_probe
                .step(&mut s_probe, &good_settings, None)
                .unwrap();
        }
        apply_impulse(&mut s_probe);
        let probe_before = s_probe.clone();
        solver_probe
            .step(&mut s_probe, &split_settings.part(2), None)
            .expect("CS01c probe substep 0 must genuinely commit");
        assert!(s_probe.time > probe_before.time);
        assert_ne!(s_probe.x, probe_before.x);
        assert!(
            s_probe.x[free_v].distance(s_probe.x[pinned_v]) < spring_rest,
            "CS01c probe substep 0 must stay below spring rest"
        );
    }

    // Run full 2-part step on solver_a: substep 0 commits, substep 1 refuses with non-finite Hessian.
    let err = solver_a
        .step(&mut doomed, &split_settings, None)
        .expect_err("CS01c substep 1 must refuse when tension spring overflows Hessian");
    assert!(
        err.contains("Non-finite VBD local energy"),
        "CS01c expected non-finite local energy error, got: {err}"
    );
    assert_state_bits_eq(&doomed, &doomed_before, "CS01c doomed state rollback");

    // Resume solver_a on state_a vs untouched twin solver_b on state_b.
    // Skipping `self.prediction` restore changes `state_a.x`/`state_a.v`;
    // skipping `self.motion` restore resets `observed_seconds`/`highpass_rms_m`/`speed_rms_m_s`.
    for round in 0..2 {
        let ma = solver_a.step(&mut state_a, &good_settings, None).unwrap();
        let mb = solver_b.step(&mut state_b, &good_settings, None).unwrap();
        assert_state_bits_eq(
            &state_a,
            &state_b,
            &format!("CS01c post-rollback state round {round}"),
        );
        assert_metrics_deterministic_bits_eq(
            &ma,
            &mb,
            &format!("CS01c post-rollback metrics round {round}"),
        );
    }
}

// CS02 (Commit 1 — CPU): Solidified piece `solid_rotation` NaN poison rollback (Case 1b reference
// reproducer with internal_damping = 0.01 s + pre-rotated warm `solid_rotation` preservation).
#[test]
fn cs02_solidified_collinear_refusal_restores_solid_rotation_without_nan_poison() {
    let mut t = GarmentTemplate::two_panel_demo();
    t.panels.truncate(1);
    t.seams.clear();
    t.fabrics[0].properties.internal_damping = 0.01;
    let p = &mut t.panels[0];
    p.pins.clear();
    p.pattern = Pattern {
        width: 0.12,
        height: 0.12,
        nx: 2,
        ny: 2,
    };
    p.placement.rotation_degrees = DVec3::new(90.0, 0.0, 0.0);
    p.placement.translation = DVec3::new(-0.06, 1.0, 0.06);
    let g0 = t.clone().compile().unwrap();
    let id = t.panels[0].id.clone();
    let (edit, good_initial) =
        authoring::prepare_solidify_edit(&t, &g0, &g0.initial_state, &[id], true).unwrap();
    let g = Arc::new(edit.garment);
    let settings = VbdSettings::default();

    // Part A: Cold solver poisoned by one collinear refused step.
    let mut solver = VbdSolver::new(g.clone(), Some(&far_obstacle(0.0)), &good_initial).unwrap();
    let mut bad_state = good_initial.clone();
    for (i, pos) in bad_state.x.iter_mut().enumerate() {
        *pos = DVec3::new(i as f64 * 0.01, 1.0, 0.0);
    }
    let bad_before = bad_state.clone();
    assert!(solver.step(&mut bad_state, &settings, None).is_err());
    assert_state_bits_eq(&bad_state, &bad_before, "CS02-PartA bad_state unchanged");

    let mut good_reused = good_initial.clone();
    let mut good_fresh = good_initial.clone();
    let mut fresh_solver =
        VbdSolver::new(g.clone(), Some(&far_obstacle(0.0)), &good_fresh).unwrap();
    for step in 0..3 {
        let mr = solver.step(&mut good_reused, &settings, None).unwrap();
        let mf = fresh_solver.step(&mut good_fresh, &settings, None).unwrap();
        assert!(
            mr.residual_rms_n.is_some_and(f64::is_finite),
            "CS02-PartA step {step}: residual_rms_n poisoned to {:?}",
            mr.residual_rms_n
        );
        assert_state_bits_eq(
            &good_reused,
            &good_fresh,
            &format!("CS02-PartA step {step}"),
        );
        assert_metrics_deterministic_bits_eq(&mr, &mf, &format!("CS02-PartA metrics {step}"));
    }

    // Part B: Pre-rotated non-identity `solid_rotation` must NOT be cleared to DQuat::IDENTITY!
    let mut solver_a = VbdSolver::new(g.clone(), Some(&far_obstacle(0.0)), &good_initial).unwrap();
    let mut solver_b = VbdSolver::new(g.clone(), Some(&far_obstacle(0.0)), &good_initial).unwrap();
    let mut rot_a = good_initial.clone();
    for pos in &mut rot_a.x {
        let rel = *pos - DVec3::new(0.0, 1.0, 0.0);
        let q = glam::DQuat::from_rotation_z(35.0_f64.to_radians())
            * glam::DQuat::from_rotation_x(20.0_f64.to_radians());
        *pos = DVec3::new(0.0, 1.0, 0.0) + q * rel;
    }
    for (pos, v) in rot_a.x.iter().zip(rot_a.v.iter_mut()) {
        *v = (*pos - DVec3::new(0.0, 1.0, 0.0)).cross(DVec3::new(2.0, 3.0, 1.5));
    }
    let mut rot_b = rot_a.clone();
    for _ in 0..8 {
        solver_a.step(&mut rot_a, &settings, None).unwrap();
        solver_b.step(&mut rot_b, &settings, None).unwrap();
    }
    assert!(solver_a.step(&mut bad_state, &settings, None).is_err());
    let ma = solver_a.step(&mut rot_a, &settings, None).unwrap();
    let mb = solver_b.step(&mut rot_b, &settings, None).unwrap();
    assert_state_bits_eq(&rot_a, &rot_b, "CS02-PartB non-identity solid_rotation");
    assert_metrics_deterministic_bits_eq(&ma, &mb, "CS02-PartB metrics");
}

// CS03 (Commit 1 — CPU): `OgcWorld::take_fixed_moved()` flag and `contact_refresh_audit`
// survive refused calls across early validation, OGC detection refusal, and split-substep refusal.
#[test]
fn cs03_refused_steps_preserve_fixed_moved_flag_and_audit_buffers() {
    let g = single_triangle_garment(0.0127, 0.00244, "tri_piece");
    let mut state = g.initial_state.clone();
    let mut solver = VbdSolver::new(g.clone(), Some(&far_obstacle(0.0)), &state).unwrap();
    assert!(!solver.world.take_fixed_moved());

    // Move obstacle by 2 mm (> FIXED_MOVE_M = 1 um) and seed audit vector.
    solver.set_obstacle(&state.x, &far_obstacle(0.002)).unwrap();
    solver.contact_refresh_audit = Some(vec![0.125, -0.25]);

    // 1. Invalid grab refusal.
    let bad_grab = Grab {
        vertices: [0, 1, 2],
        weights: [0.5, 0.5, 0.0],
        target: DVec3::NAN,
        stiffness: 100.0,
        patch: vec![],
    };
    assert!(
        solver
            .step(&mut state, &VbdSettings::default(), Some(&bad_grab))
            .is_err()
    );

    // 2. Split-substep refusal (refuses pre-commit on substep 0 after Commit 2; genuine
    // substep-0-commit + substep-1-refuse `fixed_moved` & audit rollback is also pinned by CS01b).
    state.v[2] = DVec3::new(0.0, -0.00244 * 256.0, 0.0);
    let split_settings = VbdSettings {
        dt: 2.0 / 256.0,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    assert!(solver.step(&mut state, &split_settings, None).is_err());

    // Both `fixed_moved` and `contact_refresh_audit` must still be intact!
    assert_eq!(
        solver.contact_refresh_audit.as_deref(),
        Some(&[0.125, -0.25][..]),
        "refused step must not wipe pre-existing contact_refresh_audit"
    );
    assert!(
        solver.world.take_fixed_moved(),
        "refused step must not clear OgcWorld::fixed_moved"
    );
}

// CS04 (Commit 1 — Opt-in GPU): `GpuVbd::step` split-substep rollback, `take_fixed_moved`
// restoration (`src/gpu_vbd.rs:303`), and `GpuVbd::prepared` cache invalidation (`375-380`).
#[cfg(feature = "desktop")]
#[test]
#[ignore = "requires an explicitly authorized hardware GPU; run with --ignored"]
fn cs04_gpu_refused_step_restores_state_fixed_moved_and_invalidates_prepared_cache() {
    use eframe::wgpu;
    use fashioncraft::gpu_vbd::GpuVbd;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .unwrap();
    let info = adapter.get_info();
    println!(
        "wgpu adapter: name={:?}, backend={:?}, device_type={:?}",
        info.name, info.backend, info.device_type
    );
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let gpu = GpuVbd::new(device.clone(), queue.clone());
    let gpu_fresh = GpuVbd::new(device, queue);

    // 1. Split-substep rollback + `take_fixed_moved()` preservation on GPU Err (refuses on
    // substep 0 pre-commit after Commit 2; sub-check 3 below pins substep-0 commit -> substep-1 Err).
    let g_tri = single_triangle_garment(0.0127, 0.00244, "tri_piece");
    let mut state_tri = g_tri.initial_state.clone();
    state_tri.v[2] = DVec3::new(0.0, -0.00244 * 256.0, 0.0);
    let before_tri = state_tri.clone();
    let mut solver_tri =
        VbdSolver::new(g_tri.clone(), Some(&far_obstacle(0.0)), &state_tri).unwrap();
    solver_tri
        .set_obstacle(&state_tri.x, &far_obstacle(0.002))
        .unwrap();
    let split_settings = VbdSettings {
        dt: 2.0 / 256.0,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    assert!(
        gpu.step(&mut solver_tri, &mut state_tri, &split_settings, None)
            .is_err()
    );
    assert_state_bits_eq(&state_tri, &before_tri, "CS04 GPU split rollback");
    assert!(
        solver_tri.world.take_fixed_moved(),
        "CS04 GPU refused step must restore fixed_moved cleared by take_fixed_moved()"
    );

    // 2. `GpuVbd::prepared` cache invalidation trap (`src/gpu_vbd.rs:375-380` + `cache.rs:106`).
    let mut t_a = GarmentTemplate::two_panel_demo();
    t_a.panels.truncate(1);
    t_a.seams.clear();
    t_a.fabrics[0].properties.warp = 50_000.0;
    t_a.fabrics[0].properties.weft = 50_000.0;
    let g_a = Arc::new(t_a.compile().unwrap());
    let mut s_a = g_a.initial_state.clone();
    let mut solver_a = VbdSolver::new(g_a, Some(&far_obstacle(0.0)), &s_a).unwrap();
    gpu.step(&mut solver_a, &mut s_a, &VbdSettings::default(), None)
        .unwrap();

    let mut t_b = GarmentTemplate::two_panel_demo();
    t_b.panels.truncate(1);
    t_b.seams.clear();
    t_b.fabrics[0].properties.warp = 25.0;
    t_b.fabrics[0].properties.weft = 25.0;
    let g_b = Arc::new(t_b.compile().unwrap());
    let good_s_b = g_b.initial_state.clone();
    let mut solver_b = VbdSolver::new(g_b.clone(), Some(&far_obstacle(0.0)), &good_s_b).unwrap();
    let mut solver_b_fresh =
        VbdSolver::new(g_b.clone(), Some(&far_obstacle(0.0)), &good_s_b).unwrap();

    let mut bad_s_b = good_s_b.clone();
    for (i, p) in bad_s_b.x.iter_mut().enumerate() {
        *p = DVec3::new(i as f64 * 0.005, 1.0, 0.0); // collinear -> fails in detect() at line 398
    }
    assert!(
        gpu.step(&mut solver_b, &mut bad_s_b, &VbdSettings::default(), None)
            .is_err()
    );

    let mut run_b = good_s_b.clone();
    let mut run_b_fresh = good_s_b;
    for _ in 0..10 {
        gpu.step(&mut solver_b, &mut run_b, &VbdSettings::default(), None)
            .unwrap();
        gpu_fresh
            .step(
                &mut solver_b_fresh,
                &mut run_b_fresh,
                &VbdSettings::default(),
                None,
            )
            .unwrap();
    }
    assert_state_bits_eq(&run_b, &run_b_fresh, "CS04 GPU prepared cache invalidation");

    // 3. Genuine GPU substep-0 commit -> substep-1 degenerate-face refusal rollback (`M1`):
    // proves `capture_commit_state = true` rollback restores State, `fixed_moved`, and invalidates
    // `prepared` after a real committed GPU substep 0.
    let (g_sub, mut s_sub, split_sub) = substep1_degenerate_face_fixture();
    let before_sub = s_sub.clone();
    {
        let mut s_probe = before_sub.clone();
        let mut solver_probe =
            VbdSolver::new(g_sub.clone(), Some(&far_obstacle(0.0)), &s_probe).unwrap();
        assert_eq!(solver_probe.parts(&s_probe, &split_sub), 2);
        gpu_fresh
            .step(&mut solver_probe, &mut s_probe, &split_sub.part(2), None)
            .expect("CS04 Sub-check 3: GPU probe substep 0 must genuinely commit");
        assert!(s_probe.time > before_sub.time);
        assert_ne!(s_probe.x, before_sub.x);
    }

    let mut solver_sub = VbdSolver::new(g_sub.clone(), Some(&far_obstacle(0.0)), &s_sub).unwrap();
    solver_sub
        .set_obstacle(&s_sub.x, &far_obstacle(0.002))
        .unwrap();
    let err_sub = gpu
        .step(&mut solver_sub, &mut s_sub, &split_sub, None)
        .expect_err("CS04 Sub-check 3: GPU substep 1 must refuse degenerate face");
    assert!(
        err_sub.contains("OGC degenerate face"),
        "CS04 Sub-check 3: expected OGC degenerate face error, got: {err_sub}"
    );
    assert_state_bits_eq(
        &s_sub,
        &before_sub,
        "CS04 Sub-check 3 GPU substep-1 rollback",
    );
    assert!(
        solver_sub.world.take_fixed_moved(),
        "CS04 Sub-check 3: GPU substep-1 refusal must restore OgcWorld::fixed_moved"
    );

    // Subsequent valid GPU steps on the rolled-back solver/gpu must match a fresh twin bit-for-bit.
    let mut warm_reused = g_sub.initial_state.clone();
    warm_reused.v[2] = DVec3::new(0.0, 0.05, 0.02);
    let mut warm_fresh = warm_reused.clone();
    let mut solver_sub_fresh =
        VbdSolver::new(g_sub, Some(&far_obstacle(0.002)), &warm_fresh).unwrap();
    let calm = VbdSettings {
        dt: 1.0 / 240.0,
        iterations: 16,
        ..Default::default()
    };
    for round in 0..3 {
        let mr = gpu
            .step(&mut solver_sub, &mut warm_reused, &calm, None)
            .unwrap();
        let mf = gpu_fresh
            .step(&mut solver_sub_fresh, &mut warm_fresh, &calm, None)
            .unwrap();
        assert_state_bits_eq(
            &warm_reused,
            &warm_fresh,
            &format!("CS04 Sub-check 3 GPU post-rollback round {round}"),
        );
        assert_metrics_deterministic_bits_eq(
            &mr,
            &mf,
            &format!("CS04 Sub-check 3 GPU post-rollback metrics round {round}"),
        );
    }
}

// CS05 (Commit 2 — CPU): Pre-commit `|(x1 - x0) x (x2 - x0)|^2 <= 1e-24` check BEFORE committing
// an unsplit step (12.7 mm x 2.44 mm reference reproducer + 0.9025e-24 vs 2.0e-24 boundary).
#[test]
fn cs05_precommit_face_area2_threshold_refuses_before_commit_and_catches_factor_of_4_bug() {
    // 1. Mandatory 12.7 mm x 2.44 mm unsplit 1/256 s reference reproducer.
    let g = single_triangle_garment(0.0127, 0.00244, "tri_piece");
    let mut state = g.initial_state.clone();
    state.v[2] = DVec3::new(0.0, -0.00244 * 256.0, 0.0);
    let before = state.clone();
    let mut solver = VbdSolver::new(g.clone(), None, &state).unwrap();
    let settings = VbdSettings {
        dt: 1.0 / 256.0,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    assert_eq!(solver.parts(&state, &settings), 1);
    assert!(
        solver.step(&mut state, &settings, None).is_err(),
        "unsplit step collapsing triangle to area2 = 0 must be refused BEFORE committing"
    );
    assert_state_bits_eq(&state, &before, "CS05 unsplit rollback");

    // 2. Razor-edge boundary around `|cross|^2 = 1e-24 m^4` with base = 0.01 m (`|cross| = 0.01 * h`):
    let mut g_edge = (*single_triangle_garment(0.01, 0.002, "edge_probe")).clone();
    g_edge.materials[0].warp = 1e-9;
    g_edge.materials[0].weft = 1e-9;
    g_edge.materials[0].shear = 1e-9;
    g_edge.mesh.pins[0] = Some(g_edge.initial_state.x[0]);
    g_edge.mesh.pins[1] = Some(g_edge.initial_state.x[1]);
    let g_edge = Arc::new(g_edge);
    let dt = 1.0 / 256.0;
    let probe_set = VbdSettings {
        dt,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        max_substeps: 1,
        ..Default::default()
    };

    // Sub-threshold (`|cross|^2 ≈ 0.9025e-24 <= 1e-24`): must refuse and restore!
    let mut s_below = g_edge.initial_state.clone();
    s_below.v[2] = DVec3::new(0.0, (0.95e-10 - 0.002) / dt, 0.0);
    let s_below_before = s_below.clone();
    let mut solver_below = VbdSolver::new(g_edge.clone(), None, &s_below).unwrap();
    assert!(
        solver_below.step(&mut s_below, &probe_set, None).is_err(),
        "|cross|^2 = 0.9025e-24 <= 1e-24 must be refused"
    );
    assert_state_bits_eq(&s_below, &s_below_before, "CS05 below-threshold rollback");

    // Above-threshold (`|cross|^2 ≈ 2.0e-24 > 1e-24`): must accept!
    // Catches `(0.5 * |cross|)^2 <= 1e-24` (`0.5e-24 <= 1e-24`), which is off by a factor of 4.
    let mut s_above = g_edge.initial_state.clone();
    s_above.v[2] = DVec3::new(0.0, (1.41421356237e-10 - 0.002) / dt, 0.0);
    let mut solver_above = VbdSolver::new(g_edge, None, &s_above).unwrap();
    assert!(
        solver_above.step(&mut s_above, &probe_set, None).is_ok(),
        "|cross|^2 = 2.0e-24 > 1e-24 must be accepted (guards against 0.5*|cross| factor-of-4 bug)"
    );
    let cross_sq = (s_above.x[1] - s_above.x[0])
        .cross(s_above.x[2] - s_above.x[0])
        .length_squared();
    assert!(
        cross_sq > 1e-24 && cross_sq < 3e-24,
        "unexpected committed cross_sq = {cross_sq:.3e}"
    );
}

// CS06 (Commit 2 — CPU): Pre-commit finite check rejects non-finite positions/velocities
// before committing to `state`, even when entry `state.x`, `state.v`, and `settings` are finite.
#[test]
fn cs06_precommit_finite_check_rejects_velocity_and_time_overflow_before_commit() {
    // Horizontal XZ triangle at y = 1.79e308 keeps |cross|^2 = 1e-4 >> 1e-24 (no cancellation in
    // x/z), while finite `v[2].y = 1.79e308` over `dt = 0.025` overflows the predicted position
    // past `f64::MAX`; pre-commit validation must refuse before mutating `state`.
    let mut raw = (*single_triangle_garment(0.1, 0.1, "overflow_piece")).clone();
    let y0 = 1.79e308_f64;
    raw.initial_state.x = vec![
        DVec3::new(0.0, y0, 0.0),
        DVec3::new(0.1, y0, 0.0),
        DVec3::new(0.05, y0, 0.1),
    ];
    raw.arrangement_positions = raw.initial_state.x.clone();
    raw.mesh.pins[0] = Some(raw.initial_state.x[0]);
    raw.mesh.pins[1] = Some(raw.initial_state.x[1]);
    let g = Arc::new(raw);
    let mut state = g.initial_state.clone();
    let mut solver = VbdSolver::new(g, None, &state).unwrap();
    let settings = VbdSettings {
        dt: 0.025,
        iterations: 1,
        damping: 0.0,
        gravity: DVec3::ZERO,
        max_substeps: 1,
        ..Default::default()
    };
    state.v[2] = DVec3::new(0.0, 1.79e308, 0.0);
    let snapshot = state.clone();
    let res = solver.step(&mut state, &settings, None);
    assert!(
        res.is_err(),
        "step producing non-finite positions/velocities must be refused, got {res:?}"
    );
    assert_state_bits_eq(&state, &snapshot, "CS06 velocity overflow rollback");
}

// CS07 (Commit 2 — CPU): Refusal message names the offending piece (not healthy sibling pieces),
// reports the place on the piece, and states in plain words what to do (undo / reset arrangement).
#[test]
fn cs07_degenerate_face_message_names_offending_piece_place_and_recovery_actions() {
    // Build a 3-panel garment (`front`, `sleeve-left`, `collar-upper`), each a 12.7 mm x 2.44 mm
    // single-triangle panel separated in space so only `sleeve-left` collapses on Step 0.
    let specs = [
        ("front", DVec3::new(-0.30, 1.0, 0.0)),
        ("sleeve-left", DVec3::new(0.0, 1.0, 0.0)),
        ("collar-upper", DVec3::new(0.30, 1.0, 0.0)),
    ];
    let (base_m, height_m) = (0.0127, 0.00244);
    let mat = Material::default();
    let local_uv = [
        DVec2::new(0.0, 0.0),
        DVec2::new(base_m, 0.0),
        DVec2::new(0.5 * base_m, height_m),
    ];
    let dm = DMat2::from_cols(local_uv[1] - local_uv[0], local_uv[2] - local_uv[0]);
    let area = 0.5 * dm.determinant().abs();
    let mass = area * mat.density / 3.0;
    let mut uv = Vec::new();
    let mut x = Vec::new();
    let mut triangles = Vec::new();
    let mut panels = Vec::new();
    for (pi, (id, tx)) in specs.iter().enumerate() {
        let v0 = pi * 3;
        uv.extend_from_slice(&local_uv);
        for p in &local_uv {
            x.push(*tx + DVec3::new(p.x, p.y, 0.0));
        }
        triangles.push(Triangle {
            vertices: [v0, v0 + 1, v0 + 2],
            rest: local_uv,
            inv_dm: dm.inverse(),
            area,
            material: 0,
        });
        let mut boundaries = BTreeMap::new();
        boundaries.insert("base".into(), vec![v0, v0 + 1]);
        boundaries.insert("right".into(), vec![v0 + 1, v0 + 2]);
        boundaries.insert("left".into(), vec![v0 + 2, v0]);
        panels.push(PanelRange {
            id: (*id).into(),
            vertices: v0..v0 + 3,
            triangles: pi..pi + 1,
            material: 0,
            boundaries,
        });
    }
    let n = uv.len();
    let g = Arc::new(CompiledGarment {
        mesh: Mesh {
            uv,
            triangles,
            hinges: vec![],
            rest_area: vec![area / 3.0; n],
            masses: vec![mass; n],
            pins: vec![None; n],
        },
        initial_state: State {
            x: x.clone(),
            v: vec![DVec3::ZERO; n],
            time: 0.0,
        },
        arrangement_positions: x,
        legacy_pins: vec![None; n],
        authored_holds: vec![false; n],
        inert: vec![false; n],
        layers: vec![],
        solid: vec![],
        pressure: vec![],
        lines: vec![],
        materials: vec![mat],
        vertex_material: vec![0; n],
        seams: vec![],
        junction_vertices: BTreeSet::new(),
        extra_seam_exclusions: vec![],
        panels,
        warnings: vec![],
    });
    let mut state = g.initial_state.clone();
    // Collapse ONLY `sleeve-left` (panel index 1, vertex 5).
    let dt = 1.0 / 256.0;
    state.v[5] = DVec3::new(0.0, -height_m / dt, 0.0);
    let before = state.clone();

    let mut solver = VbdSolver::new(g.clone(), None, &state).unwrap();
    let settings = VbdSettings {
        dt,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        max_substeps: 1,
        ..Default::default()
    };
    let err = solver
        .step(&mut state, &settings, None)
        .expect_err("collapsing sleeve-left triangle must refuse");
    assert_state_bits_eq(&state, &before, "CS07 multi-panel rollback");

    let lower = err.to_ascii_lowercase();
    assert!(
        err.contains("sleeve-left") || lower.contains("sleeve left"),
        "diagnostic must name offending piece 'sleeve-left': {err}"
    );
    assert!(
        !err.contains("front") && !err.contains("collar-upper"),
        "diagnostic must not blame healthy sibling panels: {err}"
    );
    assert!(
        err.chars().any(|ch| ch.is_ascii_digit()),
        "diagnostic must report the place (coordinates or triangle location) on the piece: {err}"
    );
    assert!(
        lower.contains("undo") && lower.contains("reset") && lower.contains("arrangement"),
        "diagnostic must tell the user in plain words to undo or reset the arrangement: {err}"
    );
}

// CS08a (Commit 2 — CPU Agent & Existing Suite String-Contract Guard):
// Verifies `name_faces_in`, `HeadlessSession::simulation_problem`, and `crossing_lines_final2`
// substring contracts against Commit 2's degenerate-face diagnostic.
#[test]
fn cs08a_agent_name_faces_in_and_simulation_problem_do_not_corrupt_degenerate_face_message() {
    let dir = tempfile::tempdir().unwrap();
    let avatar = dir.path().join("avatar.obj");
    std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
    let mut project = FittingProject::empty(avatar);
    let mut demo = GarmentTemplate::two_panel_demo();
    demo.panels.truncate(1);
    demo.panels[0].pins.clear();
    demo.panels[0].pattern = Pattern {
        width: 0.05,
        height: 0.05,
        nx: 1,
        ny: 1,
    };
    demo.seams.clear();
    project.template = demo;

    let mut session = HeadlessSession::new(project, HeadlessOptions::default()).unwrap();
    let g = single_triangle_garment(0.0127, 0.00244, "front");
    let mut state = g.initial_state.clone();
    state.v[2] = DVec3::new(0.0, -0.00244 * 256.0, 0.0);
    let mut solver = VbdSolver::new(g, None, &state).unwrap();
    let settings = VbdSettings {
        dt: 1.0 / 256.0,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    let err = solver
        .step(&mut state, &settings, None)
        .expect_err("must refuse degenerate face");

    assert!(
        err.contains("OGC degenerate face"),
        "must preserve 'OGC degenerate face' substring for tests/support/crossing_lines_final2.rs:148: {err}"
    );

    let named = name_faces_in(&session.scene.garment, &session.scene.state.x, &err);
    assert!(
        !named.contains(" touches "),
        "name_faces_in falsely parsed coordinates in degenerate-face message as intersecting face IDs: {named}"
    );
    session.simulation_error = Some(err);
    let problem = session.simulation_problem().expect("simulation_problem");
    assert_eq!(problem["simulation_paused"], serde_json::json!(true));
    assert!(
        !problem["error"]
            .as_str()
            .unwrap_or("")
            .contains(" touches "),
        "simulation_problem corrupted degenerate-face diagnostic: {problem}"
    );
    assert!(
        !problem["what_to_do"]
            .as_str()
            .unwrap_or("")
            .contains("Cloth starts inside other cloth"),
        "mid-drape degenerate face with clear initial start must not blame initial intersection: {problem}"
    );
}

// CS09 (Commit 3 — CPU): 96-combination seam-fold matrix (two flat 0.2 m panels, 4x4 grid,
// one seam, all 96 combinations of side, direction, and fold, dt = 1/60 s, 16 iterations,
// friction = 0.3, 60 steps = 1.0 s -> 0 / 96 refused!).
#[test]
fn cs09_ninety_six_seam_fold_combinations_complete_one_second_with_zero_refusals() {
    let sides = [Side::Top, Side::Right, Side::Bottom, Side::Left];
    let folds = [
        None,
        Some(SeamFold {
            angle: 180.0,
            strength: 10.0,
        }),
        Some(SeamFold {
            angle: 90.0,
            strength: 10.0,
        }),
    ];
    let mut combos = Vec::with_capacity(96);
    for &sa in &sides {
        for &sb in &sides {
            for &rev in &[false, true] {
                for fold in &folds {
                    combos.push((sa, sb, rev, fold.clone()));
                }
            }
        }
    }
    assert_eq!(combos.len(), 96);

    let failures: Vec<String> = combos
        .into_par_iter()
        .filter_map(|(sa, sb, rev, fold_opt)| {
            let mut t = GarmentTemplate::two_panel_demo();
            t.seams.clear();
            t.seam_folds.clear();
            for (k, p) in t.panels.iter_mut().enumerate() {
                p.pins.clear();
                p.pin_points.clear();
                p.grain_degrees = 0.0;
                p.pattern = Pattern {
                    width: 0.2,
                    height: 0.2,
                    nx: 4,
                    ny: 4,
                };
                p.placement = Placement {
                    translation: DVec3::new(if k == 0 { -0.21 } else { 0.01 }, 1.0, 0.0),
                    rotation_degrees: DVec3::ZERO,
                };
            }
            t.seams.push(SeamSpec {
                id: "seam_0".into(),
                a: BoundaryRef {
                    reversed: false,
                    panel: t.panels[0].id.clone(),
                    side: sa,
                    edge: None,
                    range: [0.0, 1.0],
                },
                b: BoundaryRef {
                    reversed: false,
                    panel: t.panels[1].id.clone(),
                    side: sb,
                    edge: None,
                    range: [0.0, 1.0],
                },
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: rev,
                notches: vec![],
                stiffness: 50_000.0,
                allow_ease: false,
            });
            if let Some(fold) = fold_opt.clone() {
                t.seam_folds.insert("seam_0".into(), fold);
            }
            let g = Arc::new(t.compile().unwrap());
            let mut st = g.initial_state.clone();
            let mut solver = VbdSolver::new(g.clone(), None, &st).unwrap();
            let settings = VbdSettings {
                dt: 1.0 / 60.0,
                iterations: 16,
                friction: 0.3,
                ..Default::default()
            };
            for step in 0..60 {
                match solver.step(&mut st, &settings, None) {
                    Ok(m) => {
                        if !m.residual_rms_n.is_some_and(f64::is_finite) {
                            return Some(format!(
                                "({sa:?},{sb:?},rev={rev},fold={fold_opt:?}) step {step}: non-finite residual {:?}",
                                m.residual_rms_n
                            ));
                        }
                    }
                    Err(e) => {
                        return Some(format!(
                            "({sa:?},{sb:?},rev={rev},fold={fold_opt:?}) step {step}: {e}"
                        ));
                    }
                }
            }
            for (ti, tri) in g.mesh.triangles.iter().enumerate() {
                let [a, b, c] = tri.vertices.map(|i| st.x[i]);
                let cross_sq = (b - a).cross(c - a).length_squared();
                if cross_sq.is_nan() || cross_sq <= 1e-24 {
                    return Some(format!(
                        "({sa:?},{sb:?},rev={rev},fold={fold_opt:?}) final tri {ti} degenerate ({cross_sq:.3e})"
                    ));
                }
            }
            None
        })
        .collect();

    assert!(
        failures.is_empty(),
        "{} / 96 seam-fold combinations failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// CS11 (Commit 3 — CPU): Combined stress scene with friction (0.3) + pins + solidified panel
// (internal_damping = 0.01 s) + SeamFold + moving kinematic cylinder obstacle (`set_obstacle`).
#[test]
fn cs11_friction_pins_solidified_damped_and_moving_kinematic_body_drape_cleanly() {
    const R: f64 = 0.05;
    const H: f64 = 0.5;
    const SIDES: usize = 24;
    let cylinder = |z: f64| {
        let mut vertices = Vec::new();
        for y in [0.6, 0.6 + H] {
            for k in 0..SIDES {
                let a = k as f64 * std::f64::consts::TAU / SIDES as f64;
                vertices.push(DVec3::new(R * a.cos(), y, z + R * a.sin()));
            }
        }
        vertices.push(DVec3::new(0.0, 0.6, z));
        vertices.push(DVec3::new(0.0, 0.6 + H, z));
        let (bot, top) = (2 * SIDES, 2 * SIDES + 1);
        let mut triangles = Vec::new();
        for k in 0..SIDES {
            let j = (k + 1) % SIDES;
            triangles.push([k, j, SIDES + j]);
            triangles.push([k, SIDES + j, SIDES + k]);
            triangles.push([bot, j, k]);
            triangles.push([top, SIDES + k, SIDES + j]);
        }
        SurfaceMesh {
            vertices,
            triangles,
        }
    };

    let mut t = GarmentTemplate::two_panel_demo();
    t.seams.clear();
    t.fabrics[0].properties.internal_damping = 0.01;
    for (k, p) in t.panels.iter_mut().enumerate() {
        p.pin_points.clear();
        p.grain_degrees = if k == 0 { 0.0 } else { 30.0 };
        p.pattern = Pattern {
            width: 0.16,
            height: 0.16,
            nx: 4,
            ny: 4,
        };
        p.pins = if k == 0 {
            vec![Corner::TopLeft, Corner::TopRight]
        } else {
            vec![]
        };
        p.placement = Placement {
            translation: DVec3::new(-0.08, if k == 0 { 1.05 } else { 0.88 }, R + 0.012),
            rotation_degrees: DVec3::ZERO,
        };
    }
    t.seams.push(SeamSpec {
        id: "waist_join".into(),
        a: BoundaryRef {
            reversed: false,
            panel: t.panels[0].id.clone(),
            side: Side::Bottom,
            edge: None,
            range: [0.0, 1.0],
        },
        b: BoundaryRef {
            reversed: false,
            panel: t.panels[1].id.clone(),
            side: Side::Top,
            edge: None,
            range: [0.0, 1.0],
        },
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: true,
        notches: vec![],
        stiffness: 50_000.0,
        allow_ease: false,
    });
    t.seam_folds.insert(
        "waist_join".into(),
        SeamFold {
            angle: 110.0,
            strength: 15.0,
        },
    );
    let g0 = t.clone().compile().unwrap();
    let solid_id = t.panels[1].id.clone();
    let (edit, mut state) =
        authoring::prepare_solidify_edit(&t, &g0, &g0.initial_state, &[solid_id], true).unwrap();
    let g = Arc::new(edit.garment);
    let mut solver = VbdSolver::new(g, Some(&cylinder(0.0)), &state).unwrap();
    let base_settings = VbdSettings {
        dt: 1.0 / 120.0,
        iterations: MIN_ITERATIONS.max(16),
        friction: 0.3,
        ..Default::default()
    };

    let mut z = 0.0;
    let r_inscribed = R * (std::f64::consts::PI / SIDES as f64).cos() - 1e-4;
    for step in 0..30 {
        z += 0.8 * BODY_STEP_M;
        solver.set_obstacle(&state.x, &cylinder(z)).unwrap();
        let m = solver
            .step(&mut state, &base_settings, None)
            .unwrap_or_else(|e| panic!("CS11 step {step} failed: {e}"));
        assert!(
            m.residual_rms_n.is_some_and(f64::is_finite),
            "CS11 step {step}: non-finite residual {:?}",
            m.residual_rms_n
        );
        assert!(state.x.iter().chain(&state.v).all(|p| p.is_finite()));
        for (vi, p) in state.x.iter().enumerate() {
            if (0.6..1.1).contains(&p.y) {
                let radial = DVec2::new(p.x, p.z - z).length();
                assert!(
                    radial >= r_inscribed,
                    "CS11 step {step}: vertex {vi} penetrated moving cylinder (r={radial:.5} < {r_inscribed:.5})"
                );
            }
        }
    }
}

// CS12 (Commit 3 + Commit 1 — CPU): Non-finite energy/gradient/Hessian inside `local_step`
// MUST return `Err(...)` (never silently freezing vertices!) and restore `state` bit-for-bit.
// (Here `0.050 + 0.00244 = 0.05244 > 0.052`, so substep 0 itself hits the non-finite Hessian;
// `cs12b_*` below pins the genuine substep-0-commits -> substep-1-overflows path.)
#[test]
fn cs12_mid_solve_nonfinite_local_energy_returns_err_and_rolls_back_earlier_substeps() {
    let mut raw = (*single_triangle_garment(0.05, 0.05, "line_overflow_piece")).clone();
    // Initial distance between vertex 0 `(0, 0, 0)` and vertex 1 `(0.05, 0, 0)` is `0.050 m`.
    // Two parallel tension-only springs (`rest = 0.052 m`, `stiffness = 1.5e308`) activate as soon
    // as warm-start moves `x[1].x` past `0.052 m` (`1.5e308 + 1.5e308 = +INFINITY` Hessian inside
    // `local_step` while entry `state.x` and `state.v` are 100% finite).
    for _ in 0..2 {
        raw.lines.push(CompiledLine {
            vertices: [0, 1],
            rest: 0.052,
            stiffness: 1.5e308,
        });
    }
    raw.mesh.pins[0] = Some(DVec3::ZERO);
    raw.mesh.pins[2] = Some(raw.initial_state.x[2]);
    let g2 = Arc::new(raw);
    let mut state = g2.initial_state.clone();
    state.v[1] = DVec3::new(0.00244 * 256.0, 0.0, 0.0);
    let before = state.clone();

    let mut solver = VbdSolver::new(g2, None, &state).unwrap();
    let settings = VbdSettings {
        dt: 2.0 / 256.0,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    assert_eq!(solver.parts(&state, &settings), 2);
    let res = solver.step(&mut state, &settings, None);
    assert!(
        res.is_err(),
        "non-finite Hessian inside local_step on substep 1 must return Err, not silently skip vertex 1"
    );
    assert_state_bits_eq(
        &state,
        &before,
        "CS12 substep-1 local_step non-finite rollback",
    );
}

// CS12b (M1 — CPU): Genuine substep-0-commits (slack spring, verified via probe clone) ->
// substep-1 tension-activated non-finite local energy/Hessian refusal + bit-identical rollback.
#[test]
fn cs12b_multi_substep_substep0_commits_slack_then_substep1_tension_nonfinite_rolls_back_bit_for_bit()
 {
    let mut raw = (*single_triangle_garment(0.05, 0.05, "line_substep1_overflow")).clone();
    raw.materials[0].warp = 1e-9;
    raw.materials[0].weft = 1e-9;
    raw.materials[0].shear = 1e-9;
    for _ in 0..2 {
        raw.lines.push(CompiledLine {
            vertices: [0, 1],
            rest: 0.053,
            stiffness: 1.5e308,
        });
    }
    raw.mesh.pins[0] = Some(DVec3::ZERO);
    raw.mesh.pins[2] = Some(raw.initial_state.x[2]);
    let g = Arc::new(raw);
    let mut state = g.initial_state.clone();
    state.v[1] = DVec3::new(0.00244 * 256.0, 0.0, 0.0);
    let before = state.clone();

    let settings = VbdSettings {
        dt: 2.0 / 256.0,
        iterations: 16,
        damping: 0.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };

    // Probe clone proof: substep 0 alone stays slack (`|x1 - x0| < 0.053`) and genuinely commits.
    {
        let mut s_probe = before.clone();
        let mut solver_probe = VbdSolver::new(g.clone(), None, &s_probe).unwrap();
        assert_eq!(solver_probe.parts(&s_probe, &settings), 2);
        solver_probe
            .step(&mut s_probe, &settings.part(2), None)
            .expect("CS12b probe substep 0 must stay slack and genuinely commit");
        assert!(s_probe.time > before.time);
        assert_ne!(s_probe.x, before.x);
        assert!(
            (s_probe.x[1] - s_probe.x[0]).length() < 0.053,
            "CS12b probe substep 0 must remain slack below rest=0.053"
        );
    }

    let mut solver = VbdSolver::new(g.clone(), None, &state).unwrap();
    assert_eq!(solver.parts(&state, &settings), 2);
    let err = solver
        .step(&mut state, &settings, None)
        .expect_err("CS12b substep 1 must refuse non-finite local energy/Hessian");
    assert!(
        err.contains("Non-finite VBD local energy"),
        "CS12b expected non-finite local energy error, got: {err}"
    );
    assert_state_bits_eq(
        &state,
        &before,
        "CS12b substep-1 tension non-finite rollback",
    );

    // Subsequent valid calm step must match a brand-new solver bit-for-bit.
    let mut good_reused = g.initial_state.clone();
    let mut good_fresh = good_reused.clone();
    let mut fresh_solver = VbdSolver::new(g, None, &good_fresh).unwrap();
    let calm = VbdSettings {
        dt: 1.0 / 240.0,
        iterations: 16,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    let m_reused = solver.step(&mut good_reused, &calm, None).unwrap();
    let m_fresh = fresh_solver.step(&mut good_fresh, &calm, None).unwrap();
    assert_state_bits_eq(&good_reused, &good_fresh, "CS12b reused vs fresh");
    assert_metrics_deterministic_bits_eq(&m_reused, &m_fresh, "CS12b reused vs fresh metrics");
}

// CS13 (Commit 4 — CPU Naga + Source Audit + Host Decoder, ZERO GPU):
// Validates `vbd.wgsl` (portable + subgroup) via Naga without a GPU, audits that `vbd.wgsl` uses
// IEEE-754 `bitcast<u32>` with `0x7f800000` (not fast-math-fragile `x != x`), and tests IEEE-754
// bit patterns for non-finite and `1e30` sentinel classification.
#[test]
fn cs13_wgsl_naga_validation_bitcast_audit_and_ieee754_sentinel_bit_patterns() {
    let wgsl = include_str!("../src/vbd.wgsl");

    // 1. Portable and subgroup Naga validation without a GPU.
    let portable = format!(
        "{wgsl}\n{}",
        include_str!("../src/gpu_vbd/reduce_portable.wgsl")
    );
    let module = naga::front::wgsl::parse_str(&portable).unwrap_or_else(|e| {
        panic!(
            "portable vbd.wgsl parse error:\n{}",
            e.emit_to_string(&portable)
        )
    });
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .expect("portable vbd.wgsl must validate in Naga");

    let subgroup_src = format!(
        "{}\n{}",
        wgsl.replace(
            "@builtin(local_invocation_index)",
            "@builtin(subgroup_invocation_id)",
        ),
        include_str!("../src/gpu_vbd/reduce_subgroup.wgsl")
    );
    let sub_module = naga::front::wgsl::parse_str(&subgroup_src).unwrap_or_else(|e| {
        panic!(
            "subgroup vbd.wgsl parse error:\n{}",
            e.emit_to_string(&subgroup_src)
        )
    });
    let mut sub_validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::SUBGROUP,
    );
    sub_validator.subgroup_stages(naga::valid::ShaderStages::COMPUTE);
    sub_validator.subgroup_operations(naga::valid::SubgroupOperationSet::all());
    sub_validator
        .validate(&sub_module)
        .expect("subgroup vbd.wgsl must validate in Naga");

    // 2. Source-level Commit 4 contract audit:
    let normalized = wgsl.to_ascii_lowercase().replace('_', "");
    assert!(
        normalized.contains("bitcast<u32>") && normalized.contains("0x7f800000"),
        "vbd.wgsl must test IEEE-754 u32 exponent bits via bitcast<u32> and 0x7f80_0000u"
    );
    for token in wgsl.lines() {
        let code = token.split("//").next().unwrap_or("");
        if let Some((lhs, rhs)) = code.split_once("!=") {
            let l = lhs.split_whitespace().last().unwrap_or("");
            let r = rhs
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.')
                .find(|s| !s.is_empty())
                .unwrap_or("");
            assert!(
                l.is_empty() || l != r,
                "fast-math unsafe float self-comparison `{l} != {r}` in vbd.wgsl: {code}"
            );
        }
    }

    // 3. Exhaustive IEEE-754 u32 mask equivalence across finite, subnormal, +-0, +-Inf, qNaN, sNaN.
    let is_nonfinite_bits = |bits: u32| (bits & 0x7f80_0000) == 0x7f80_0000;
    let finite_cases: &[u32] = &[
        0.0_f32.to_bits(),
        (-0.0_f32).to_bits(),
        1.0_f32.to_bits(), // pinned / on_cpu flag in positions[v].w — MUST be finite!
        0x0000_0001,       // smallest positive subnormal
        0x8000_0001,       // smallest negative subnormal
        0x007f_ffff,       // largest subnormal
        1.0e30_f32.to_bits(),
        f32::MIN_POSITIVE.to_bits(),
        f32::MAX.to_bits(),
        f32::MIN.to_bits(),
    ];
    for &bits in finite_cases {
        assert!(
            !is_nonfinite_bits(bits) && f32::from_bits(bits).is_finite(),
            "finite bits {bits:#010x} misclassified"
        );
    }
    let nonfinite_cases: &[u32] = &[
        0x7f80_0000, // +Inf
        0xff80_0000, // -Inf
        0x7fc0_0000, // canonical +qNaN
        0xffc0_0000, // negative -qNaN
        0x7f80_0001, // +sNaN (min payload)
        0xff80_0001, // -sNaN (min payload)
        0x7fff_ffff, // +NaN (max payload)
        0xffff_ffff, // -NaN (max payload)
    ];
    for &bits in nonfinite_cases {
        assert!(
            is_nonfinite_bits(bits) && !f32::from_bits(bits).is_finite(),
            "non-finite bits {bits:#010x} misclassified"
        );
    }
}

// CS14 (Commit 4 — Opt-in GPU): `GpuVbd::step` reports `positions[v].w` non-finite & `1e30`
// sentinels (including under `refresh == true`), while `abs(det) <= 1e-20` (`src/vbd.wgsl`)
// MUST NOT become an error!
#[cfg(feature = "desktop")]
#[test]
#[ignore = "requires an explicitly authorized hardware GPU; run with --ignored"]
fn cs14_gpu_positions_w_reports_nonfinite_and_1e30_sentinels_but_allows_singular_det() {
    use eframe::wgpu;
    use fashioncraft::gpu_vbd::GpuVbd;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .unwrap();
    let info = adapter.get_info();
    println!(
        "wgpu adapter: name={:?}, backend={:?}, device_type={:?}",
        info.name, info.backend, info.device_type
    );
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let gpu = GpuVbd::new(device, queue);

    // 1. CRITICAL NON-ERROR CHECK: `abs(det) <= 1e-20` in `vbd.wgsl` MUST NOT error!
    let mut g_sing = (*single_triangle_garment(0.08, 0.08, "singular_det_ok")).clone();
    g_sing.materials[0].warp = 1e-12;
    g_sing.materials[0].weft = 1e-12;
    g_sing.materials[0].shear = 1e-12;
    g_sing.mesh.masses[2] = 0.0;
    g_sing.mesh.pins[0] = Some(g_sing.initial_state.x[0]);
    g_sing.mesh.pins[1] = Some(g_sing.initial_state.x[1]);
    let g_sing = Arc::new(g_sing);
    let mut s_sing = g_sing.initial_state.clone();
    let mut solver_sing = VbdSolver::new(g_sing, Some(&far_obstacle(0.0)), &s_sing).unwrap();
    let calm = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 8,
        gravity: DVec3::ZERO,
        max_substeps: 1,
        ..Default::default()
    };
    gpu.step(&mut solver_sing, &mut s_sing, &calm, None).expect(
        "singular det (abs(det) <= 1e-20) with finite energy/gradient/Hessian MUST NOT error",
    );

    // 2. `f32` non-finite overflow inside `vbd.wgsl` (with `refresh == true` active!).
    // Two `3.0e38` elastic lines on `[0, 2]` are each finite in `f32`, while their assembled
    // Hessian sum `6.0e38` overflows to `+Inf` in `f32`, hitting `bad_nf` (`positions[v].w = 2.0`)
    // rather than the `e >= 1e29` (`w = 3.0`) sentinel.
    let mut g_inf = (*single_triangle_garment(0.08, 0.08, "gpu_nonfinite")).clone();
    for _ in 0..2 {
        g_inf.lines.push(CompiledLine {
            vertices: [0, 2],
            rest: 0.01,
            stiffness: 3.0e38,
        });
    }
    g_inf.mesh.pins[0] = Some(g_inf.initial_state.x[0]);
    g_inf.mesh.pins[1] = Some(g_inf.initial_state.x[1]);
    let g_inf = Arc::new(g_inf);
    let mut s_inf = g_inf.initial_state.clone();
    let before_inf = s_inf.clone();
    let mut solver_inf = VbdSolver::new(g_inf, Some(&far_obstacle(0.0)), &s_inf).unwrap();
    solver_inf
        .set_obstacle(&s_inf.x, &far_obstacle(0.002))
        .unwrap();
    let res_inf = gpu.step(&mut solver_inf, &mut s_inf, &calm, None);
    assert!(
        res_inf.is_err(),
        "f32 non-finite energy/gradient/Hessian in vbd.wgsl must report via positions[v].w and return Err"
    );
    let err_inf = res_inf.unwrap_err();
    assert!(
        err_inf.contains("Non-finite GPU VBD"),
        "expected w=2.0 non-finite error, got: {err_inf}"
    );
    assert_state_bits_eq(&s_inf, &before_inf, "CS14 GPU non-finite rollback");

    // 3. `1e30` hinge sentinel inside `vbd.wgsl` (`min(la, lb) < 1e-12`).
    // Use two well-shaped, well-separated 4 cm triangles (|cross|^2 >> 1e-24 both before and after
    // a step, and wide OGC clearances so vertex 2 stays strictly on the GPU path with `on_cpu[2] ==
    // false`), while hinge `[0, 1, 2, 3]` has unpinned moving vertex `2` collinear with `(0, 1)`.
    let uv = vec![
        DVec2::new(0.0, 0.0),
        DVec2::new(0.04, 0.0),
        DVec2::new(0.08, 0.0),
        DVec2::new(0.12, -0.04),
        DVec2::new(0.02, 0.04),
        DVec2::new(0.12, 0.04),
    ];
    let x0 = vec![
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.04, 0.0, 0.0),
        DVec3::new(0.08, 0.0, 0.0), // unpinned moving vertex, collinear with (0, 1)
        DVec3::new(0.12, -0.04, 0.0),
        DVec3::new(0.02, 0.04, 0.0),
        DVec3::new(0.12, 0.04, 0.0),
    ];
    let make_tri = |verts: [usize; 3]| {
        let r = verts.map(|i| uv[i]);
        let dm = DMat2::from_cols(r[1] - r[0], r[2] - r[0]);
        Triangle {
            vertices: verts,
            rest: r,
            inv_dm: dm.inverse(),
            area: 0.5 * dm.determinant().abs(),
            material: 0,
        }
    };
    let t0 = make_tri([0, 1, 4]);
    let t1 = make_tri([2, 3, 5]);
    let make_garment = |hinges: Vec<fashioncraft::model::Hinge>| {
        let mesh = Mesh {
            uv: uv.clone(),
            rest_area: vec![
                t0.area / 3.0,
                t0.area / 3.0,
                t1.area / 3.0,
                t1.area / 3.0,
                t0.area / 3.0,
                t1.area / 3.0,
            ],
            masses: vec![1e-3; 6],
            pins: vec![
                Some(x0[0]),
                Some(x0[1]),
                None,
                Some(x0[3]),
                Some(x0[4]),
                Some(x0[5]),
            ],
            hinges,
            triangles: vec![t0.clone(), t1.clone()],
        };
        let mut bmap = BTreeMap::new();
        bmap.insert("outer".into(), vec![0, 1, 4]);
        Arc::new(CompiledGarment {
            mesh,
            initial_state: State {
                x: x0.clone(),
                v: vec![
                    DVec3::ZERO,
                    DVec3::ZERO,
                    // Moves vertex 2 along +X (still collinear with axis (0, 1) during predict).
                    DVec3::new(0.06, 0.0, 0.0),
                    DVec3::ZERO,
                    DVec3::ZERO,
                    DVec3::ZERO,
                ],
                time: 0.0,
            },
            arrangement_positions: x0.clone(),
            legacy_pins: vec![None; 6],
            authored_holds: vec![false; 6],
            inert: vec![false; 6],
            layers: vec![],
            solid: vec![],
            pressure: vec![],
            lines: vec![],
            materials: vec![Material::default()],
            vertex_material: vec![0; 6],
            seams: vec![],
            junction_vertices: BTreeSet::new(),
            extra_seam_exclusions: vec![],
            panels: vec![PanelRange {
                id: "hinge_1e30".into(),
                vertices: 0..6,
                triangles: 0..2,
                material: 0,
                boundaries: bmap,
            }],
            warnings: vec![],
        })
    };
    let g_1e30 = make_garment(vec![fashioncraft::model::Hinge {
        vertices: [0, 1, 2, 3],
        weight: 1.0,
        across: DVec2::Y,
        material: 0,
        rest_angle: 0.0,
    }]);
    let mut s_1e30 = g_1e30.initial_state.clone();
    let before_1e30 = s_1e30.clone();

    // Prove precondition 1: vertex 2 has wide isotropic OGC clearance and no directional bounds,
    // so `on_cpu[2] == false` (`positions[2].w == 0.0`) and vertex 2 enters GPU `order`.
    {
        let mut precheck =
            VbdSolver::new(g_1e30.clone(), Some(&far_obstacle(0.0)), &s_1e30).unwrap();
        let world_x = precheck.world.positions(&s_1e30.x);
        let rq = calm.contact.radius * 2.0;
        let contacts = precheck.world.detect(&world_x, rq, &calm.contact).unwrap();
        let n = s_1e30.x.len();
        let origin = s_1e30.x.iter().copied().sum::<DVec3>() / n as f64;
        let roundoff = 16.0
            * (f32::EPSILON as f64)
            * (contacts.centers[2] - origin).abs().max_element().max(1.0);
        assert!(g_1e30.mesh.pins[2].is_none());
        assert!(
            contacts.directional.at(2).is_empty(),
            "CS14 Sub-check 3 precondition: vertex 2 must have no directional bounds"
        );
        assert!(
            contacts.radii[2] >= 4.0 * roundoff,
            "CS14 Sub-check 3 precondition: contacts.radii[2] ({:e}) must be >= 4 * roundoff ({:e})",
            contacts.radii[2],
            4.0 * roundoff
        );
    }

    // Prove precondition 2: an identical control clone without the flat hinge runs 1 live GPU step
    // with 0 precision/directional vertices and moves vertex 2 on the GPU.
    {
        let g_ctrl = make_garment(vec![]);
        let mut s_ctrl = g_ctrl.initial_state.clone();
        let mut solver_ctrl =
            VbdSolver::new(g_ctrl.clone(), Some(&far_obstacle(0.0)), &s_ctrl).unwrap();
        let ctrl_metrics = gpu
            .step(&mut solver_ctrl, &mut s_ctrl, &calm, None)
            .expect("CS14 Sub-check 3 control clone without flat hinge must succeed on GPU");
        assert_eq!(ctrl_metrics.precision_vertices, 0);
        assert_eq!(ctrl_metrics.directional_vertices, 0);
        assert_ne!(
            s_ctrl.x[2], x0[2],
            "CS14 Sub-check 3 control clone must update vertex 2 on the GPU"
        );
    }

    let mut solver_1e30 = VbdSolver::new(g_1e30, Some(&far_obstacle(0.0)), &s_1e30).unwrap();
    let res_1e30 = gpu.step(&mut solver_1e30, &mut s_1e30, &calm, None);
    assert!(
        res_1e30.is_err(),
        "1e30 hinge sentinel in vbd.wgsl must report via positions[v].w and refuse step"
    );
    let err_1e30 = res_1e30.unwrap_err();
    assert!(
        err_1e30.contains("singular contact/bending sentinel"),
        "expected w=3.0 sentinel error, got: {err_1e30}"
    );
    assert_state_bits_eq(&s_1e30, &before_1e30, "CS14 GPU 1e30 sentinel rollback");
}

// CS15 (Commits 1..4 — CPU): Representative regimes where `h.inverse()` of the shifted local
// Hessian is finite (with finite determinant) preserve their exact `b59771d` trajectories bit for
// bit. (When IEEE-754 cancellation in the Gershgorin shift `1e-8 - lower + 0.01 * inertia` yields
// an exactly singular shifted Hessian around `~1e15–1e17`, `b59771d` left that vertex unmoved for
// that sweep whereas `884bdb7` moves it along the `solve_spd(h, -g)` / `-g / trace(h)` descent
// fallback, so trajectories in that singular-shift regime intentionally differ.)
#[test]
fn cs15_working_garments_preserve_exact_b59771d_positions_bit_for_bit() {
    // Fixture 1: Nonmatching two_panel_demo (anisotropic grain 0/45 deg, pins, seam, gravity).
    let g1 = Arc::new(GarmentTemplate::two_panel_demo().compile().unwrap());
    let mut s1 = g1.initial_state.clone();
    let mut solver1 = VbdSolver::new(g1.clone(), None, &s1).unwrap();
    for _ in 0..10 {
        solver1
            .step(&mut s1, &VbdSettings::default(), None)
            .unwrap();
    }
    let h1 = state_sha256(&s1);

    // Fixture 2: Solidified + internal damping (0.01 s) + friction (0.3) + floor (0.0).
    let mut t2 = GarmentTemplate::two_panel_demo();
    t2.panels.truncate(1);
    t2.seams.clear();
    t2.fabrics[0].properties.internal_damping = 0.01;
    let p = &mut t2.panels[0];
    p.pins.clear();
    p.pattern = Pattern {
        width: 0.16,
        height: 0.16,
        nx: 3,
        ny: 3,
    };
    p.placement = Placement {
        translation: DVec3::new(-0.08, 0.012, 0.08),
        rotation_degrees: DVec3::new(90.0, 0.0, 0.0),
    };
    let g2_base = t2.clone().compile().unwrap();
    let p_id = t2.panels[0].id.clone();
    let (edit2, mut s2) =
        authoring::prepare_solidify_edit(&t2, &g2_base, &g2_base.initial_state, &[p_id], true)
            .unwrap();
    let floor = far_obstacle(0.0).with_floor(0.0);
    let g2 = Arc::new(edit2.garment);
    let mut solver2 = VbdSolver::new(g2.clone(), Some(&floor), &s2).unwrap();
    let set2 = VbdSettings {
        dt: 1.0 / 120.0,
        iterations: 16,
        friction: 0.3,
        floor: Some(0.0),
        ..Default::default()
    };
    for _ in 0..10 {
        solver2.step(&mut s2, &set2, None).unwrap();
    }
    let h2 = state_sha256(&s2);

    // Fixture 3: Folded seam (90 deg) + split-substep fast fall (`parts >= 2`).
    let mut t3 = GarmentTemplate::two_panel_demo();
    t3.seams.clear();
    for (k, p) in t3.panels.iter_mut().enumerate() {
        p.pins.clear();
        p.pattern = Pattern {
            width: 0.12,
            height: 0.12,
            nx: 3,
            ny: 3,
        };
        p.placement = Placement {
            translation: DVec3::new(k as f64 * 0.14, 1.0, 0.0),
            rotation_degrees: DVec3::new(90.0, 0.0, 0.0),
        };
    }
    t3.seams.push(SeamSpec {
        id: "fold_seam".into(),
        a: BoundaryRef {
            reversed: false,
            panel: t3.panels[0].id.clone(),
            side: Side::Right,
            edge: None,
            range: [0.0, 1.0],
        },
        b: BoundaryRef {
            reversed: false,
            panel: t3.panels[1].id.clone(),
            side: Side::Left,
            edge: None,
            range: [0.0, 1.0],
        },
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: true,
        notches: vec![],
        stiffness: 50_000.0,
        allow_ease: false,
    });
    t3.seam_folds.insert(
        "fold_seam".into(),
        SeamFold {
            angle: 90.0,
            strength: 15.0,
        },
    );
    let g3 = Arc::new(t3.compile().unwrap());
    let mut s3 = g3.initial_state.clone();
    s3.v.fill(DVec3::new(0.0, -0.6, 0.0));
    let mut solver3 = VbdSolver::new(g3.clone(), None, &s3).unwrap();
    let set3 = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 16,
        ..Default::default()
    };
    assert!(solver3.parts(&s3, &set3) >= 2);
    for _ in 0..10 {
        solver3.step(&mut s3, &set3, None).unwrap();
    }
    let h3 = state_sha256(&s3);

    for (label, g, s) in [("H1", &g1, &s1), ("H2", &g2, &s2), ("H3", &g3, &s3)] {
        assert!(
            s.x.iter().chain(&s.v).all(|v| v.is_finite()) && s.time.is_finite(),
            "CS15 {label}: non-finite state"
        );
        for tri in &g.mesh.triangles {
            let [a, b, c] = tri.vertices.map(|i| s.x[i]);
            assert!(
                (b - a).cross(c - a).length_squared() > 1e-24,
                "CS15 {label}: degenerate triangle"
            );
        }
    }

    // Exact IEEE-754 SHA-256 bit-fingerprints at base commit `b59771d` on representative regimes
    // where `h.inverse()` of the shifted local Hessian is finite (with finite determinant):
    // measured to match identically on both Linux x86_64 and macOS aarch64 for H1–H3; other
    // untested targets remain gated here and still run finiteness and `MIN_INITIAL_FACE_CROSS_SQ`
    // checks above.
    #[cfg(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
    ))]
    {
        assert_eq!(
            h1, "08e077e9c1a402461a60181bff260e4cf3634a32cdff52d47035bd59ceb83097",
            "CS15 Fixture 1 (two_panel_demo, finite shifted h.inverse()) drifted from b59771d bit-for-bit trajectory"
        );
        assert_eq!(
            h2, "b5ea082972a11c14dfa8448b50b2c7a8abbd800628bfd206d88bcb511e3c2ff9",
            "CS15 Fixture 2 (solidified + damped + friction + floor, finite shifted h.inverse()) drifted from b59771d"
        );
        assert_eq!(
            h3, "ffe603cffbb2d7fb4a226d5926256a001933aaa204a04ccfb640bbbc9747a889",
            "CS15 Fixture 3 (SeamFold + split-substep fall, finite shifted h.inverse()) drifted from b59771d"
        );
    }
    let _ = (&h1, &h2, &h3);
}
