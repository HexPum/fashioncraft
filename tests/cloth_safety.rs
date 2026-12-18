//! Hostile test suite for FashionCraft v0.2.9 — Piece 2 (`t3/v029-cloth-safety`).
//! Covers CS01..CS08a, CS09, and CS11..CS15 as integration tests (CS08b in `src/atelier/i18n.rs`,
//! CS10 white-box unit tests in `src/vbd/local_step.rs`).
//! GPU hardware tests (CS04, CS14) are `#[cfg(feature = "desktop")]` and `#[ignore]`.

use fashioncraft::{
    agent_headless::{HeadlessOptions, HeadlessSession, name_faces_in},
    authoring,
    avatar::SurfaceMesh,
    fitting::FittingProject,
    garment::{CompiledGarment, GarmentTemplate, template::PanelRange},
    model::{Material, Mesh, Pattern, State, Triangle},
    vbd::{Grab, VbdMetrics, VbdSettings, VbdSolver},
};
use glam::{DMat2, DVec2, DVec3};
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

// CS01 (Commit 1 — CPU): Split-substep partial-commit rollback (12.7 mm x 2.44 mm reference
// reproducer) AND warmed solver history preservation (catches naive Default::default() resets).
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

    // Run the collapsing 2-substep fixture against the warmed solver_a so substep 0 mutates
    // `prediction`, `motion`, `contact_refresh_audit`, and `world.candidates` before substep 1
    // refuses; rollback must restore solver_a's warm 3-step history bit-for-bit.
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

    // 2. Split-substep refusal (substep 0 succeeds, substep 1 refuses).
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
    assert_ne!(adapter.get_info().device_type, wgpu::DeviceType::Cpu);
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let gpu = GpuVbd::new(device.clone(), queue.clone());
    let gpu_fresh = GpuVbd::new(device, queue);

    // 1. Split-substep rollback + `take_fixed_moved()` preservation on GPU Err.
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
