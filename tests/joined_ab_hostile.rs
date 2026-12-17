//! Hostile integration suite (`JH01`..`JH14`) targeting ONLY Track A (`02df0a4`) × Track B
//! (`2732e37`) join interactions and Commit 2's suppressed/open unequal-length seam warning.

use fashioncraft::{
    authoring::{self, Command, History},
    garment::{
        domain::{Hole, InternalLine},
        markings::{Notch, NotchKind},
        meshing::MeshingSettings,
        pins::{DeactivatedPanel, MaterialPinTarget, topology_fingerprint},
        planar_arrangement::MAX_CANDIDATE_SEGMENT_PAIRS,
        polygon::PolygonPattern,
        seam::{BoundaryCurve, BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side, audit},
        shapes::MirrorAxis,
        template::{GarmentTemplate, LineFold, LineSpring, Panel, SeamFold, SeamZipper},
    },
    model::Pattern,
    ogc::OgcWorld,
    vbd::{VbdSettings, VbdSolver},
    weld,
};
use glam::{DVec2, DVec3};
use std::{collections::BTreeMap, sync::Arc};

const fn v2(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

fn v2_rect_panel(id: &str, origin_2d: DVec2, z_3d: f64, w: f64, h: f64, fabric: &str) -> Panel {
    let pts = vec![DVec2::ZERO, v2(w, 0.0), v2(w, h), v2(0.0, h)];
    let edges = ["edge_1", "edge_2", "edge_3", "edge_4"]
        .map(String::from)
        .to_vec();
    let meshing = Some(MeshingSettings {
        target_edge_m: 0.04,
        ..MeshingSettings::default()
    });
    let polygon = PolygonPattern {
        points: pts,
        edges,
        subdivisions: 0,
        meshing,
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    let mut base = GarmentTemplate::two_panel_demo().panels[0].clone();
    base.id = id.into();
    base.name = id.into();
    base.fabric = fabric.into();
    base.pattern = Pattern {
        width: w,
        height: h,
        nx: 2,
        ny: 2,
    };
    base.polygon = Some(polygon);
    base.pins.clear();
    base.pin_points.clear();
    base.layout_2d = Some(origin_2d);
    base.layout_rotation_degrees = 0.0;
    base.placement.translation = DVec3::new(origin_2d.x, 1.20, z_3d);
    base.placement.rotation_degrees = DVec3::ZERO;
    base
}

fn base_v2_template(panels: &[(&str, DVec2, f64, f64, f64)]) -> GarmentTemplate {
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    let fabric = t.fabrics[0].id.clone();
    t.seams.clear();
    t.panels = panels
        .iter()
        .map(|&(id, o, z, w, h)| v2_rect_panel(id, o, z, w, h, &fabric))
        .collect();
    t
}

fn edge_ref(panel: &str, edge: &str, range: [f64; 2], reversed: bool) -> BoundaryRef {
    BoundaryRef {
        panel: panel.into(),
        side: Side::Top,
        edge: Some(edge.into()),
        range,
        reversed,
    }
}

fn mk_seam(id: &str, a: BoundaryRef, b: BoundaryRef, allow_ease: bool) -> SeamSpec {
    SeamSpec {
        id: id.into(),
        a,
        b,
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease,
    }
}

fn mk_straight_line(id: &str, a: DVec2, b: DVec2) -> InternalLine {
    InternalLine {
        id: id.into(),
        points: vec![a, b],
        tangents: vec![DVec2::ZERO; 2],
        closed: false,
        group: None,
    }
}

fn run_cmd(t: &GarmentTemplate, cmd: Command) -> GarmentTemplate {
    authoring::apply(t, cmd)
        .unwrap_or_else(|e| panic!("authoring::apply failed: {e}"))
        .template
}

fn archive_one(t: &GarmentTemplate, panel: &str) -> GarmentTemplate {
    run_cmd(
        t,
        Command::ArchivePanels {
            panels: vec![panel.into()],
        },
    )
}

fn restore_first(t: &GarmentTemplate) -> GarmentTemplate {
    run_cmd(
        t,
        Command::RestoreArchived {
            id: t.archive[0].id.clone(),
        },
    )
}

fn split_edge(t: &GarmentTemplate, panel: &str, edge: &str, at_m: f64) -> GarmentTemplate {
    run_cmd(
        t,
        Command::SplitBoundary {
            panel: panel.into(),
            edge: edge.into(),
            at_m,
        },
    )
}

fn link_mirror_x(t: &GarmentTemplate, panel: &str) -> (GarmentTemplate, String) {
    let out = run_cmd(
        t,
        Command::LinkedMirror {
            panel: panel.into(),
            axis: MirrorAxis::X,
        },
    );
    let twin = out.mirror_links.last().unwrap().b.clone();
    (out, twin)
}

fn normalize_panel(t: &GarmentTemplate, panel_id: &str) -> GarmentTemplate {
    let idx = t.panels.iter().position(|p| p.id == panel_id).unwrap();
    let p0 = t.panels[idx].polygon.as_ref().unwrap().points[0];
    run_cmd(
        t,
        Command::Anchor {
            panel: panel_id.into(),
            anchor: 0,
            position: p0,
        },
    )
}

fn add_straight_line(t: &GarmentTemplate, panel: &str, a: DVec2, b: DVec2) -> GarmentTemplate {
    run_cmd(
        t,
        Command::InternalLine {
            panel: panel.into(),
            points: vec![a, b],
            tangents: vec![DVec2::ZERO; 2],
        },
    )
}

fn set_curve(t: &mut GarmentTemplate, panel_idx: usize, edge: &str, c1: DVec2, c2: DVec2) {
    t.panels[panel_idx]
        .polygon
        .as_mut()
        .unwrap()
        .curves
        .insert(edge.into(), [c1, c2]);
}

fn attach_all_five_maps(t: &mut GarmentTemplate, seam_id: &str) {
    t.seam_folds.insert(
        seam_id.into(),
        SeamFold {
            angle: 120.0,
            strength: 2.0,
        },
    );
    t.seam_zippers.insert(
        seam_id.into(),
        SeamZipper {
            closed: 0.80,
            width_m: 0.010,
        },
    );
    t.seam_tears.insert(seam_id.into(), vec![[0.20, 0.30]]);
    t.seam_strengths.insert(seam_id.into(), 250.0);
    t.inactive_seams.insert(seam_id.into());
}

fn attach_four_active_maps(t: &mut GarmentTemplate, seam_id: &str) {
    t.seam_folds.insert(
        seam_id.into(),
        SeamFold {
            angle: 120.0,
            strength: 2.0,
        },
    );
    t.seam_zippers.insert(
        seam_id.into(),
        SeamZipper {
            closed: 0.85,
            width_m: 0.010,
        },
    );
    t.seam_tears.insert(seam_id.into(), vec![[0.15, 0.25]]);
    t.seam_strengths.insert(seam_id.into(), 250.0);
}

fn sew_full_all_five(
    t: &mut GarmentTemplate,
    id: &str,
    pa: &str,
    ea: &str,
    pb: &str,
    eb: &str,
    ease: bool,
) {
    t.seams.push(mk_seam(
        id,
        edge_ref(pa, ea, [0.0, 1.0], false),
        edge_ref(pb, eb, [0.0, 1.0], false),
        ease,
    ));
    attach_all_five_maps(t, id);
}

fn assert_all_five_maps_present(t: &GarmentTemplate, seam_id: &str, ctx: &str) {
    assert!(
        t.seams.iter().any(|s| s.id == seam_id),
        "{ctx}: missing seam {seam_id}"
    );
    let ok = t.seam_folds.contains_key(seam_id)
        && t.seam_zippers.contains_key(seam_id)
        && t.seam_tears.contains_key(seam_id)
        && t.seam_strengths.contains_key(seam_id)
        && t.inactive_seams.contains(seam_id);
    assert!(ok, "{ctx}: expected all 5 seam maps to contain {seam_id}");
}

fn assert_all_five_maps_absent(t: &GarmentTemplate, seam_id: &str, ctx: &str) {
    assert!(
        !t.seams.iter().any(|s| s.id == seam_id),
        "{ctx}: unexpected live seam {seam_id}"
    );
    let any_live = t.seam_folds.contains_key(seam_id)
        || t.seam_zippers.contains_key(seam_id)
        || t.seam_tears.contains_key(seam_id)
        || t.seam_strengths.contains_key(seam_id)
        || t.inactive_seams.contains(seam_id);
    assert!(
        !any_live,
        "{ctx}: orphan {seam_id} left in live per-seam maps"
    );
    for entry in &t.archive {
        assert!(
            !entry.seams.iter().any(|s| s.id == seam_id),
            "{ctx}: {seam_id} not pruned from archive"
        );
        let any_arch = entry.seam_folds.contains_key(seam_id)
            || entry.seam_zippers.contains_key(seam_id)
            || entry.seam_tears.contains_key(seam_id)
            || entry.seam_strengths.contains_key(seam_id)
            || entry.inactive_seams.contains(seam_id);
        assert!(
            !any_arch,
            "{ctx}: orphan {seam_id} left in archive[{}] maps",
            entry.id
        );
    }
}

fn point_to_polyline_dist(pts: &[DVec2], q: DVec2) -> f64 {
    pts.windows(2)
        .map(|w| {
            let ab = w[1] - w[0];
            let l2 = ab.length_squared();
            let t = if l2 > 0.0 {
                ((q - w[0]).dot(ab) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            q.distance(w[0] + ab * t)
        })
        .fold(f64::INFINITY, f64::min)
}

fn line_endpoint_gap_to_edge(
    t: &GarmentTemplate,
    panel_id: &str,
    line_id: &str,
    at_end: bool,
    edge_name: &str,
) -> f64 {
    let poly = t
        .panels
        .iter()
        .find(|p| p.id == panel_id)
        .unwrap()
        .polygon
        .as_ref()
        .unwrap();
    let edge_idx = poly.edges.iter().position(|e| e == edge_name).unwrap();
    let edge_pts = poly.edge_points(edge_idx).unwrap();
    let line = poly.lines.iter().find(|l| l.id == line_id).unwrap();
    let q = if at_end {
        *line.points.last().unwrap()
    } else {
        line.points[0]
    };
    point_to_polyline_dist(&edge_pts, q)
}

fn line_endpoint_gap_to_outline(
    t: &GarmentTemplate,
    panel_id: &str,
    line_id: &str,
    at_end: bool,
) -> f64 {
    let poly = t
        .panels
        .iter()
        .find(|p| p.id == panel_id)
        .unwrap()
        .polygon
        .as_ref()
        .unwrap();
    poly.edges
        .iter()
        .map(|e| line_endpoint_gap_to_edge(t, panel_id, line_id, at_end, e))
        .fold(f64::INFINITY, f64::min)
}

/// Universal parity contract: panel/structural errors return `Err` in both `compile()` and
/// `seam::audit::report()`, and seam-level states satisfy `audit.valid == t.compile().is_ok()`.
fn assert_compile_audit_parity(ctx: &str, t: &GarmentTemplate) {
    match (t.compile(), audit::report(t)) {
        (Err(ce), Err(_)) => assert!(!ce.is_empty(), "{ctx}: empty compile error"),
        (Ok(_), Ok(aud)) => assert!(
            aud.valid,
            "{ctx}: compile() Ok requires audit.valid == true"
        ),
        (Err(ce), Ok(aud)) => assert!(
            !aud.valid,
            "{ctx}: compile() Err('{ce}') requires !audit.valid"
        ),
        (Ok(_), Err(ae)) => panic!("{ctx}: compile() Ok must not fail audit::report with '{ae}'"),
    }
}

fn point_on_edge_arclength(poly: &PolygonPattern, edge_name: &str, frac: f64) -> DVec2 {
    let idx = poly.edges.iter().position(|e| e == edge_name).unwrap();
    let pts = poly.edge_points(idx).unwrap();
    let total: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut rem = total * frac;
    for w in pts.windows(2) {
        let d = w[0].distance(w[1]);
        if rem <= d {
            return w[0].lerp(w[1], rem / d.max(1e-30));
        }
        rem -= d;
    }
    *pts.last().unwrap()
}

fn warning_mentions_seam_and_both_lengths(
    msg: &str,
    seam_id: &str,
    len_a_m: f64,
    len_b_m: f64,
) -> bool {
    let mentions_len = |m_val: f64| -> bool {
        let mm = m_val * 1000.0;
        let fmts = [
            format!("{m_val:.6}"),
            format!("{m_val:.4}"),
            format!("{m_val:.3}"),
            format!("{m_val:.2}"),
            format!("{mm:.1}"),
            format!("{mm:.0}"),
        ];
        fmts.iter().any(|tok| msg.contains(tok))
    };
    msg.contains(seam_id) && mentions_len(len_a_m) && mentions_len(len_b_m)
}

fn assert_json_eq(a: &GarmentTemplate, b: &GarmentTemplate, ctx: &str) {
    assert_eq!(
        serde_json::to_value(a).unwrap(),
        serde_json::to_value(b).unwrap(),
        "{ctx}"
    );
}

fn deactivated_targets(
    g: &fashioncraft::garment::CompiledGarment,
    panel_id: &str,
) -> DeactivatedPanel {
    let fp = topology_fingerprint(g, panel_id).unwrap();
    let p_range = g.panels.iter().find(|p| p.id == panel_id).unwrap();
    let targets = p_range
        .vertices
        .clone()
        .map(|v| MaterialPinTarget {
            panel: panel_id.into(),
            uv: g.mesh.uv[v],
            world: g.initial_state.x[v],
        })
        .collect();
    DeactivatedPanel {
        panel: panel_id.into(),
        topology: fp,
        targets,
        sewing: true,
    }
}

fn exec_archive_cmd_restore_undo_redo(
    initial: &GarmentTemplate,
    archive_panel: &str,
    cmd: Command,
    ctx: &str,
) -> (GarmentTemplate, GarmentTemplate, GarmentTemplate) {
    assert_compile_audit_parity(&format!("{ctx}:initial"), initial);
    let mut history = History::default();
    let after_arch = archive_one(initial, archive_panel);
    history.record_named(initial.clone(), "Archive pieces");
    assert_compile_audit_parity(&format!("{ctx}:after_arch"), &after_arch);

    let cmd_name = cmd.name();
    let after_cmd = run_cmd(&after_arch, cmd);
    history.record_named(after_arch.clone(), cmd_name);
    assert_compile_audit_parity(&format!("{ctx}:after_cmd"), &after_cmd);

    let after_rest = restore_first(&after_cmd);
    history.record_named(after_cmd.clone(), "Restore archived");
    assert_compile_audit_parity(&format!("{ctx}:after_rest"), &after_rest);

    let u1 = history.restore(&after_rest, false).unwrap().template;
    assert_json_eq(&u1, &after_cmd, &format!("{ctx}:undo_restore"));
    let u2 = history.restore(&u1, false).unwrap().template;
    assert_json_eq(&u2, &after_arch, &format!("{ctx}:undo_cmd"));
    assert_compile_audit_parity(&format!("{ctx}:undo_cmd_parity"), &u2);

    let r1 = history.restore(&u2, true).unwrap().template;
    assert_json_eq(&r1, &after_cmd, &format!("{ctx}:redo_cmd"));
    let r2 = history.restore(&r1, true).unwrap().template;
    assert_json_eq(&r2, &after_rest, &format!("{ctx}:redo_restore"));
    (after_arch, after_cmd, after_rest)
}

// JH01 — Conflict #1 & #2 (`src/authoring.rs`, `Command::CleanUpPoints`): curved-edge touching-line
// re-attachment + archived-seam pruning (all 5 maps + LinkedMirror twin) + Undo/Redo exactness.
#[test]
fn jh01_cleanup_points_reattaches_curved_touch_and_prunes_archived_across_linked_mirror() {
    for with_linked_mirror in [false, true] {
        let ctx = format!("JH01(linked={with_linked_mirror})");
        let mut t = base_v2_template(&[
            ("P_arch", DVec2::ZERO, 0.0, 0.20, 0.20),
            ("B", v2(0.35, 0.0), 0.02, 0.20, 0.20),
        ]);
        t = split_edge(&t, "B", "edge_1", 0.196);
        t.panels[1].polygon.as_mut().unwrap().points[1] = v2(0.196, -0.002);
        set_curve(&mut t, 1, "edge_1", v2(0.06, -0.016), v2(0.13, -0.016));
        t = normalize_panel(&t, "B");
        let touch_pt =
            point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_1", 0.45);
        t = add_straight_line(&t, "B", touch_pt, v2(0.10, 0.09));
        let dup_pts = vec![v2(0.03, 0.13), v2(0.032, 0.13), v2(0.17, 0.13)];
        t = run_cmd(
            &t,
            Command::InternalLine {
                panel: "B".into(),
                points: dup_pts,
                tangents: vec![DVec2::ZERO; 3],
            },
        );
        t = add_straight_line(&t, "B", v2(0.03, 0.17), v2(0.17, 0.17));
        let target_panel = if with_linked_mirror {
            let (t2, twin) = link_mirror_x(&t, "B");
            t = t2;
            twin
        } else {
            "B".into()
        };
        assert!(line_endpoint_gap_to_edge(&t, "B", "line_1", false, "edge_1") <= 1e-9);
        for (sid, p0_e, b_e, ease) in [
            ("s_chg_edge", "edge_1", "edge_1", true),
            ("s_chg_line", "edge_2", "line_2", true),
            ("s_keep_edge", "edge_3", "edge_3", false),
            ("s_keep_line", "edge_4", "line_3", true),
        ] {
            sew_full_all_five(&mut t, sid, "P_arch", p0_e, &target_panel, b_e, ease);
        }
        let (after_archive, after_clean, after_restore) = exec_archive_cmd_restore_undo_redo(
            &t,
            "P_arch",
            Command::CleanUpPoints {
                panels: vec!["B".into()],
                overlap_m: 0.006,
                straight_degrees: Some(2.0),
            },
            &ctx,
        );
        assert_eq!(after_archive.archive[0].seams.len(), 4);
        assert!(line_endpoint_gap_to_edge(&after_clean, "B", "line_1", false, "edge_1") <= 1e-9);
        if with_linked_mirror {
            assert!(
                line_endpoint_gap_to_edge(&after_clean, &target_panel, "line_1", false, "edge_1")
                    <= 1e-9
            );
        }
        assert_all_five_maps_absent(&after_clean, "s_chg_edge", &ctx);
        assert_all_five_maps_absent(&after_clean, "s_chg_line", &ctx);
        assert_eq!(after_clean.archive[0].seams.len(), 2);
        assert_all_five_maps_absent(&after_restore, "s_chg_edge", &ctx);
        assert_all_five_maps_absent(&after_restore, "s_chg_line", &ctx);
        assert_all_five_maps_present(&after_restore, "s_keep_edge", &ctx);
        assert_all_five_maps_present(&after_restore, "s_keep_line", &ctx);

        let restored_from_pre_edit = restore_first(&after_archive);
        for sid in ["s_chg_edge", "s_chg_line", "s_keep_edge", "s_keep_line"] {
            assert_all_five_maps_present(
                &restored_from_pre_edit,
                sid,
                &format!("{ctx}:pre_edit_restore"),
            );
        }
    }
}

// JH02 — Conflict #3 (`src/authoring.rs`, `Command::OptimizeCurvePoints`): `before.saturating_sub(after)`
// + `reattach_edited_outline_touches(..., Some(2e-3))` + `prune_archived_boundaries` across LinkedMirror.
#[test]
fn jh02_optimize_curve_points_saturating_sub_reattaches_touch_and_prunes_archived_twin() {
    for with_linked_mirror in [false, true] {
        let ctx = format!("JH02(linked={with_linked_mirror})");
        let mut t = base_v2_template(&[
            ("P_arch", DVec2::ZERO, 0.0, 0.20, 0.20),
            ("B", v2(0.35, 0.0), 0.02, 0.20, 0.20),
        ]);
        t = split_edge(&t, "B", "edge_1", 0.10);
        set_curve(&mut t, 1, "edge_1", v2(0.03, -0.010), v2(0.07, 0.0));
        set_curve(&mut t, 1, "edge_1_2", v2(0.13, 0.0), v2(0.17, -0.010));
        t = normalize_panel(&t, "B");
        let touch_pt =
            point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_1", 0.55);
        t = add_straight_line(&t, "B", touch_pt, v2(0.08, 0.09));
        let c_pts = vec![v2(0.03, 0.12), v2(0.10, 0.105), v2(0.17, 0.12)];
        let c_tans = vec![v2(0.025, -0.008), v2(0.025, 0.0), v2(0.025, 0.008)];
        t = run_cmd(
            &t,
            Command::InternalLine {
                panel: "B".into(),
                points: c_pts,
                tangents: c_tans,
            },
        );
        t = add_straight_line(&t, "B", v2(0.03, 0.17), v2(0.17, 0.17));
        let target_panel = if with_linked_mirror {
            let (t2, twin) = link_mirror_x(&t, "B");
            t = t2;
            twin
        } else {
            "B".into()
        };
        for (sid, p0_e, b_e, ease) in [
            ("s_opt_edge", "edge_1", "edge_1", true),
            ("s_opt_line", "edge_2", "line_2", true),
            ("s_keep_edge", "edge_3", "edge_3", false),
            ("s_keep_line", "edge_4", "line_3", true),
        ] {
            sew_full_all_five(&mut t, sid, "P_arch", p0_e, &target_panel, b_e, ease);
        }
        let (after_archive, after_opt, after_restore) = exec_archive_cmd_restore_undo_redo(
            &t,
            "P_arch",
            Command::OptimizeCurvePoints {
                panels: vec!["B".into()],
                ratio: 0.0,
            },
            &ctx,
        );
        assert!(line_endpoint_gap_to_edge(&after_opt, "B", "line_1", false, "edge_1") <= 1e-9);
        if with_linked_mirror {
            assert!(
                line_endpoint_gap_to_edge(&after_opt, &target_panel, "line_1", false, "edge_1")
                    <= 1e-9
            );
        }
        assert_all_five_maps_absent(&after_opt, "s_opt_edge", &ctx);
        assert_all_five_maps_absent(&after_opt, "s_opt_line", &ctx);

        let snap_bytes = serde_json::to_vec(&after_opt).unwrap();
        let no_op_err = authoring::apply(
            &after_opt,
            Command::OptimizeCurvePoints {
                panels: vec!["B".into()],
                ratio: 1.0,
            },
        )
        .err()
        .unwrap();
        assert!(no_op_err.contains("No curve points to optimize"));
        assert_eq!(serde_json::to_vec(&after_opt).unwrap(), snap_bytes);

        assert_all_five_maps_absent(&after_restore, "s_opt_edge", &ctx);
        assert_all_five_maps_absent(&after_restore, "s_opt_line", &ctx);
        assert_all_five_maps_present(&after_restore, "s_keep_edge", &ctx);
        assert_all_five_maps_present(&after_restore, "s_keep_line", &ctx);
        let full_restore = restore_first(&after_archive);
        for sid in ["s_opt_edge", "s_opt_line", "s_keep_edge", "s_keep_line"] {
            assert_all_five_maps_present(&full_restore, sid, &format!("{ctx}:undo_full_restore"));
        }
    }
}

// JH03 — Conflict #4 (`src/authoring.rs`, `Command::Shape`) & auto-merged `Command::ReplaceOutline`
// (`src/authoring/topology.rs`): touch re-attachment + dropped interior archived-seam pruning.
#[test]
fn jh03_shape_and_replace_outline_combine_touch_reattachment_with_archived_pruning() {
    {
        let mut t = base_v2_template(&[
            ("P_arch", DVec2::ZERO, 0.0, 0.24, 0.24),
            ("B", v2(0.40, 0.0), 0.02, 0.24, 0.24),
        ]);
        set_curve(&mut t, 1, "edge_2", v2(0.255, 0.08), v2(0.255, 0.16));
        let h_pts = vec![
            v2(0.04, 0.04),
            v2(0.04, 0.08),
            v2(0.08, 0.08),
            v2(0.08, 0.04),
        ];
        let h_edges = ["h1", "h2", "h3", "h4"].map(String::from).to_vec();
        t.panels[1].polygon.as_mut().unwrap().holes.push(Hole {
            points: h_pts,
            edges: h_edges,
        });
        t = normalize_panel(&t, "B");
        let touch_keep =
            point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_2", 0.35);
        let touch_drop =
            point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_2", 0.70);
        t = add_straight_line(&t, "B", v2(0.13, 0.08), touch_keep);
        t = add_straight_line(&t, "B", v2(0.13, 0.16), touch_drop);
        let (mut t, twin) = link_mirror_x(&t, "B");
        for (sid, p0_e, b_e, ease) in [
            ("s_drop_line", "edge_1", "line_2", true),
            ("s_drop_hole", "edge_2", "h1", true),
            ("s_keep_edge", "edge_3", "edge_3", false),
        ] {
            sew_full_all_five(&mut t, sid, "P_arch", p0_e, &twin, b_e, ease);
        }
        let mut replacement = t.panels[1].polygon.clone().unwrap();
        replacement
            .curves
            .insert("edge_2".into(), [v2(0.275, 0.08), v2(0.275, 0.16)]);
        replacement.lines.retain(|l| l.id != "line_2");
        replacement.holes.clear();

        let (_, after_shape, after_restore) = exec_archive_cmd_restore_undo_redo(
            &t,
            "P_arch",
            Command::Shape {
                panel: "B".into(),
                polygon: replacement,
            },
            "JH03A",
        );
        assert!(line_endpoint_gap_to_edge(&after_shape, "B", "line_1", true, "edge_2") <= 1e-9);
        assert!(line_endpoint_gap_to_edge(&after_shape, &twin, "line_1", true, "edge_2") <= 1e-9);
        assert_all_five_maps_absent(&after_shape, "s_drop_line", "JH03A");
        assert_all_five_maps_absent(&after_shape, "s_drop_hole", "JH03A");
        assert_all_five_maps_absent(&after_restore, "s_drop_line", "JH03A:restored");
        assert_all_five_maps_absent(&after_restore, "s_drop_hole", "JH03A:restored");
        assert_all_five_maps_present(&after_restore, "s_keep_edge", "JH03A:restored");
    }

    {
        let mut t = base_v2_template(&[
            ("P_arch", DVec2::ZERO, 0.0, 0.24, 0.24),
            ("B", v2(0.40, 0.0), 0.02, 0.24, 0.24),
        ]);
        let ring = vec![
            v2(0.02, 0.02),
            v2(0.22, 0.02),
            v2(0.22, 0.22),
            v2(0.02, 0.22),
        ];
        t = run_cmd(
            &t,
            Command::InternalPolygon {
                panel: "B".into(),
                points: ring,
                tangents: vec![],
            },
        );
        let shape_id = t.panels[1].polygon.as_ref().unwrap().lines[0].id.clone();
        t = add_straight_line(&t, "B", v2(0.12, 0.02), v2(0.12, 0.22));
        let inner_line_id = t.panels[1].polygon.as_ref().unwrap().lines[1].id.clone();
        for (sid, p0_e, b_e) in [
            ("s_old_outer", "edge_1", "edge_1"),
            ("s_consumed_shape", "edge_2", shape_id.as_str()),
            ("s_surviving_inner", "edge_3", inner_line_id.as_str()),
        ] {
            sew_full_all_five(&mut t, sid, "P_arch", p0_e, "B", b_e, true);
        }
        let after_archive = archive_one(&t, "P_arch");
        let after_replace = run_cmd(
            &after_archive,
            Command::ReplaceOutline {
                panel: "B".into(),
                line: shape_id,
            },
        );
        assert_compile_audit_parity("JH03B:after_replace", &after_replace);
        assert!(line_endpoint_gap_to_outline(&after_replace, "B", &inner_line_id, false) <= 1e-9);
        assert!(line_endpoint_gap_to_outline(&after_replace, "B", &inner_line_id, true) <= 1e-9);
        assert_all_five_maps_absent(&after_replace, "s_old_outer", "JH03B");
        assert_all_five_maps_absent(&after_replace, "s_consumed_shape", "JH03B");
        let after_restore = restore_first(&after_replace);
        assert_compile_audit_parity("JH03B:after_restore", &after_restore);
        assert_all_five_maps_present(&after_restore, "s_surviving_inner", "JH03B");
    }
}

// JH04 — Transactional atomicity & `L-1-new`/`L-2` attribution when re-attachment or line validation
// fails while `P_arch` is archived with all 5 seam maps.
#[test]
fn jh04_atomicity_reattach_or_line_validation_failure_preserves_archive_and_attribution() {
    let mut t = base_v2_template(&[
        ("P_arch", DVec2::ZERO, 0.0, 0.30, 0.30),
        ("B", v2(0.45, 0.0), 0.02, 0.30, 0.30),
    ]);
    set_curve(&mut t, 1, "edge_2", v2(0.312, 0.10), v2(0.312, 0.20));
    t = normalize_panel(&t, "B");
    let clean_touch =
        point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_2", 0.80);
    {
        let poly = t.panels[1].polygon.as_mut().unwrap();
        poly.lines
            .push(mk_straight_line("L_clean", v2(0.12, 0.24), clean_touch));
        poly.lines.push(mk_straight_line(
            "L_outside",
            v2(0.10, 0.04),
            v2(0.28, 0.04),
        ));
    }
    for (sid, p0_e, b_e) in [
        ("s_arch_edge2", "edge_1", "edge_2"),
        ("s_arch_lout", "edge_2", "L_outside"),
        ("s_arch_keep", "edge_3", "edge_4"),
    ] {
        sew_full_all_five(&mut t, sid, "P_arch", p0_e, "B", b_e, true);
    }
    let mut history = History::default();
    history.record_named(t.clone(), "Initial");
    let archived = archive_one(&t, "P_arch");
    history.record_named(t.clone(), "Archive pieces");
    let before_bytes = serde_json::to_vec(&archived).unwrap();

    let mut bad_poly = archived.panels[0].polygon.clone().unwrap();
    bad_poly.points[1] = v2(0.08, 0.0);
    bad_poly
        .curves
        .insert("edge_2".into(), [v2(0.18, 0.10), v2(0.28, 0.20)]);
    let err = authoring::apply(
        &archived,
        Command::Shape {
            panel: "B".into(),
            polygon: bad_poly,
        },
    )
    .err()
    .unwrap();
    assert!(
        err.contains("'L_outside'") && !err.contains("'L_clean'"),
        "got: {err}"
    );
    assert_eq!(serde_json::to_vec(&archived).unwrap(), before_bytes);

    let mut t_opt = split_edge(&archived, "B", "edge_2", 0.15);
    {
        let poly = t_opt.panels[0].polygon.as_mut().unwrap();
        poly.curves
            .insert("edge_2".into(), [v2(0.34, 0.04), v2(0.34, 0.11)]);
        poly.curves
            .insert("edge_2_2".into(), [v2(0.26, 0.19), v2(0.26, 0.26)]);
        poly.lines[0].points[1] = point_on_edge_arclength(poly, "edge_2", 0.50);
    }
    t_opt = normalize_panel(&t_opt, "B");
    let snap_opt = serde_json::to_vec(&t_opt).unwrap();
    let err_opt = authoring::apply(
        &t_opt,
        Command::OptimizeCurvePoints {
            panels: vec!["B".into()],
            ratio: 0.0,
        },
    )
    .err()
    .unwrap();
    assert!(err_opt.contains("'L_clean'"), "got: {err_opt}");
    assert_eq!(serde_json::to_vec(&t_opt).unwrap(), snap_opt);

    let mut t_notch = archived.clone();
    t_notch.panels[0]
        .polygon
        .as_mut()
        .unwrap()
        .notches
        .insert("edge_2".into(), vec![Notch::new(0.50, 0.008, NotchKind::V)]);
    let len_e2 =
        authoring::edge_length(t_notch.panels[0].polygon.as_ref().unwrap(), "edge_2").unwrap();
    let snap_notch = serde_json::to_vec(&t_notch).unwrap();
    let err_notch = authoring::apply(
        &t_notch,
        Command::SplitBoundary {
            panel: "B".into(),
            edge: "edge_2".into(),
            at_m: 0.50 * len_e2,
        },
    )
    .err()
    .unwrap();
    assert!(!err_notch.contains("'L_clean'"), "got: {err_notch}");
    assert_eq!(serde_json::to_vec(&t_notch).unwrap(), snap_notch);
    assert!(history.can_undo());
    assert_eq!(serde_json::to_vec(&archived).unwrap(), before_bytes);
}

// JH05 — Reverse-order atomicity: BOTH re-attachment AND `prune_archived_boundaries` succeed inside
// `match command`, then `linked::synchronize` or post-edit `template.compile()` refuses.
#[test]
fn jh05_atomicity_post_reattach_and_post_prune_linked_or_multilayer_compile_refusal() {
    let mut t = base_v2_template(&[
        ("P_arch", DVec2::ZERO, 0.0, 0.20, 0.20),
        ("P_live", v2(0.0, 0.30), 0.04, 0.20, 0.20),
        ("B", v2(0.35, 0.0), 0.02, 0.20, 0.20),
    ]);
    t = split_edge(&t, "B", "edge_1", 0.196);
    t.panels[2].polygon.as_mut().unwrap().points[1] = v2(0.196, -0.002);
    set_curve(&mut t, 2, "edge_1", v2(0.06, -0.015), v2(0.13, -0.015));
    t = normalize_panel(&t, "B");
    let tp = point_on_edge_arclength(t.panels[2].polygon.as_ref().unwrap(), "edge_1", 0.45);
    t = add_straight_line(&t, "B", tp, v2(0.10, 0.10));
    t = add_straight_line(&t, "B", v2(0.03, 0.15), v2(0.17, 0.15));
    let (mut t, twin) = link_mirror_x(&t, "B");

    t.seams.push(mk_seam(
        "s_active_strict",
        edge_ref("P_live", "edge_3", [0.0, 1.0], false),
        edge_ref("B", "edge_3", [0.0, 1.0], false),
        false,
    ));
    sew_full_all_five(
        &mut t,
        "s_arch_b_e1",
        "P_arch",
        "edge_1",
        "B",
        "edge_1",
        true,
    );
    sew_full_all_five(
        &mut t,
        "s_arch_twin_l2",
        "P_arch",
        "edge_2",
        &twin,
        "line_2",
        true,
    );

    let mut history = History::default();
    let archived = archive_one(&t, "P_arch");
    history.record_named(t.clone(), "Archive pieces");
    let before_bytes = serde_json::to_vec(&archived).unwrap();

    let err_a = authoring::apply(
        &archived,
        Command::SplitBoundary {
            panel: "B".into(),
            edge: "edge_1".into(),
            at_m: 0.08,
        },
    )
    .err()
    .unwrap();
    assert!(err_a.contains("Unlink the mirrored pair"));
    assert_eq!(serde_json::to_vec(&archived).unwrap(), before_bytes);

    let err_b = authoring::apply(
        &archived,
        Command::CleanUpPoints {
            panels: vec!["B".into(), twin],
            overlap_m: 0.006,
            straight_degrees: Some(2.0),
        },
    )
    .err()
    .unwrap();
    assert!(
        err_b.contains("Edit one member of a mirrored pair at a time")
            && !err_b.contains("'line_1'")
    );
    assert_eq!(serde_json::to_vec(&archived).unwrap(), before_bytes);

    let mut bad_poly = archived
        .panels
        .iter()
        .find(|p| p.id == "B")
        .unwrap()
        .polygon
        .clone()
        .unwrap();
    let idx_tr = bad_poly.points.len() - 2;
    bad_poly.points[idx_tr].x = 0.17;
    bad_poly
        .curves
        .insert("edge_1".into(), [v2(0.06, -0.022), v2(0.13, -0.022)]);
    bad_poly.lines.retain(|l| l.id != "line_2");
    let err_c = authoring::apply(
        &archived,
        Command::Shape {
            panel: "B".into(),
            polygon: bad_poly,
        },
    )
    .err()
    .unwrap();
    assert!(
        err_c.contains("s_active_strict")
            && err_c.contains("unequal lengths")
            && !err_c.contains("'line_1'")
    );
    assert_eq!(serde_json::to_vec(&archived).unwrap(), before_bytes);
    assert_json_eq(
        &history.restore(&archived, false).unwrap().template,
        &t,
        "JH05:history_intact",
    );
}

// JH06 — Conflict #5 (`src/authoring.rs`, `SplitBoundary`, `CutAndExtend`, `apply_split_boundary`):
// `LineSpring` + `LineFold` on both halves, second-half touching line re-attached (`<= 1e-9 m`),
// AND archived crossing seams pruned in BOTH `SplitBoundary` and `CutAndExtend` (split & corner).
#[test]
fn jh06_split_boundary_and_cut_and_extend_carry_springs_reattach_lines_and_prune_archive() {
    let build_curved_partner = || -> GarmentTemplate {
        let mut t = base_v2_template(&[
            ("P_arch", DVec2::ZERO, 0.0, 0.20, 0.20),
            ("B", v2(0.35, 0.0), 0.02, 0.20, 0.20),
        ]);
        set_curve(&mut t, 1, "edge_1", v2(0.06, -0.018), v2(0.14, -0.018));
        t = normalize_panel(&t, "B");
        let tp2 = point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_1", 0.75);
        t = add_straight_line(&t, "B", tp2, v2(0.15, 0.11));
        let e0_pts = t.panels[1]
            .polygon
            .as_ref()
            .unwrap()
            .edge_points(0)
            .unwrap();
        let y_at_07 = e0_pts
            .windows(2)
            .find(|w| (w[0].x <= 0.07 && 0.07 <= w[1].x) || (w[1].x <= 0.07 && 0.07 <= w[0].x))
            .map(|w| w[0].y + ((0.07 - w[0].x) / (w[1].x - w[0].x)) * (w[1].y - w[0].y))
            .unwrap();
        t = add_straight_line(&t, "B", v2(0.07, y_at_07 + 0.025), v2(0.07, 0.13));
        let corner0 = t.panels[1].polygon.as_ref().unwrap().points[0];
        t = add_straight_line(&t, "B", corner0 + v2(0.02, 0.02), corner0 + v2(0.09, 0.09));
        t.line_springs.push(LineSpring::elastic("B", "edge_1"));
        t.line_folds.push(LineFold::new("B", "edge_1"));
        for (sid, p_e, b_e, ease) in [
            ("s_arch_e1", "edge_1", "edge_1", true),
            ("s_arch_l2", "edge_2", "line_2", true),
            ("s_arch_l3", "edge_4", "line_3", true),
            ("s_arch_keep", "edge_3", "edge_3", false),
        ] {
            sew_full_all_five(&mut t, sid, "P_arch", p_e, "B", b_e, ease);
        }
        assert_compile_audit_parity("JH06:base", &t);
        t
    };

    {
        let (_, after_split, after_restore) = exec_archive_cmd_restore_undo_redo(
            &build_curved_partner(),
            "P_arch",
            Command::SplitBoundary {
                panel: "B".into(),
                edge: "edge_1".into(),
                at_m: 0.09,
            },
            "JH06A",
        );
        for half in ["edge_1", "edge_1_2"] {
            assert!(
                after_split
                    .line_springs
                    .iter()
                    .any(|s| s.panel == "B" && s.line == half)
            );
            assert!(
                after_split
                    .line_folds
                    .iter()
                    .any(|f| f.panel == "B" && f.line == half)
            );
        }
        assert!(line_endpoint_gap_to_edge(&after_split, "B", "line_1", false, "edge_1_2") <= 1e-9);
        assert_all_five_maps_absent(&after_split, "s_arch_e1", "JH06A");
        assert_all_five_maps_absent(&after_restore, "s_arch_e1", "JH06A:restored");
        for sid in ["s_arch_l2", "s_arch_l3", "s_arch_keep"] {
            assert_all_five_maps_present(&after_restore, sid, "JH06A:restored");
        }
    }

    {
        let after_arch = archive_one(&build_curved_partner(), "P_arch");
        let pts = after_arch.panels[0]
            .polygon
            .as_ref()
            .unwrap()
            .edge_points(0)
            .unwrap();
        let (mut acc, mut at_m_07) = (0.0, 0.07);
        for w in pts.windows(2) {
            let d = w[0].distance(w[1]);
            if (w[0].x <= 0.07 && 0.07 <= w[1].x) || (w[1].x <= 0.07 && 0.07 <= w[0].x) {
                at_m_07 = acc + ((0.07 - w[0].x) / (w[1].x - w[0].x)) * d;
                break;
            }
            acc += d;
        }
        let after_cut_ext = run_cmd(
            &after_arch,
            Command::CutAndExtend {
                panel: "B".into(),
                line: "line_2".into(),
                at_start: true,
                edge: "edge_1".into(),
                at_m: at_m_07,
            },
        );
        assert_compile_audit_parity("JH06B:after_cut_ext", &after_cut_ext);
        assert!(
            line_endpoint_gap_to_edge(&after_cut_ext, "B", "line_1", false, "edge_1_2") <= 1e-9
        );
        assert_all_five_maps_absent(&after_cut_ext, "s_arch_e1", "JH06B");
        assert_all_five_maps_absent(&after_cut_ext, "s_arch_l2", "JH06B");

        let after_corner_ext = run_cmd(
            &after_cut_ext,
            Command::CutAndExtend {
                panel: "B".into(),
                line: "line_3".into(),
                at_start: true,
                edge: "edge_1".into(),
                at_m: 0.0,
            },
        );
        assert_all_five_maps_absent(&after_corner_ext, "s_arch_l3", "JH06B:corner");
        let restored = restore_first(&after_corner_ext);
        assert_compile_audit_parity("JH06B:restored", &restored);
        assert_all_five_maps_present(&restored, "s_arch_keep", "JH06B:restored");
    }
}

// JH07 — In-place `Command::Mirror` on surviving partner `B` with curved outer edge + touching line
// + archived asymmetric partial seam `[0.1, 0.4]` -> `[0.6, 0.9]` reversed + internal-line seam unflipped.
#[test]
fn jh07_in_place_mirror_rewrites_asymmetric_archived_seam_and_reattaches_curved_touch() {
    let mut t = base_v2_template(&[
        ("P_arch", DVec2::ZERO, 0.0, 0.20, 0.20),
        ("B", v2(0.35, 0.0), 0.02, 0.20, 0.20),
    ]);
    set_curve(&mut t, 1, "edge_1", v2(0.04, -0.022), v2(0.15, -0.006));
    t = normalize_panel(&t, "B");
    let touch_pt = point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_1", 0.33);
    t = add_straight_line(&t, "B", touch_pt, v2(0.11, 0.10));
    t = add_straight_line(&t, "B", v2(0.03, 0.15), v2(0.17, 0.15));

    let e1_len = authoring::edge_length(t.panels[1].polygon.as_ref().unwrap(), "edge_1").unwrap();
    let p0_frac = (0.30 * e1_len) / 0.20;
    let mut s_outer_spec = mk_seam(
        "s_asym_outer",
        edge_ref("P_arch", "edge_1", [0.0, p0_frac], false),
        edge_ref("B", "edge_1", [0.1, 0.4], false),
        false,
    );
    s_outer_spec.notches = vec![[0.35, 0.35], [0.70, 0.70]];
    t.seams.push(s_outer_spec);
    attach_four_active_maps(&mut t, "s_asym_outer");

    let mut s_int_spec = mk_seam(
        "s_asym_internal",
        edge_ref("P_arch", "edge_3", [0.0, 0.42], false),
        edge_ref("B", "line_2", [0.15, 0.75], false),
        false,
    );
    s_int_spec.notches = vec![[0.50, 0.50]];
    t.seams.push(s_int_spec);
    attach_all_five_maps(&mut t, "s_asym_internal");
    assert_compile_audit_parity("JH07:initial", &t);

    let b_width = t.panels[1].pattern.width;
    let pre_uv_start =
        point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_1", 0.1);
    let pre_uv_end = point_on_edge_arclength(t.panels[1].polygon.as_ref().unwrap(), "edge_1", 0.4);

    let (_, after_mirror, after_restore) = exec_archive_cmd_restore_undo_redo(
        &t,
        "P_arch",
        Command::Mirror {
            panel: "B".into(),
            axis: MirrorAxis::X,
            copy_side: None,
        },
        "JH07",
    );
    assert!(line_endpoint_gap_to_edge(&after_mirror, "B", "line_1", false, "edge_1") <= 1e-9);

    let s_outer = after_restore
        .seams
        .iter()
        .find(|s| s.id == "s_asym_outer")
        .unwrap();
    assert!(
        (s_outer.b.range[0] - 0.6).abs() <= 1e-12
            && (s_outer.b.range[1] - 0.9).abs() <= 1e-12
            && s_outer.b.reversed
    );
    assert!(
        after_restore.seam_folds.contains_key("s_asym_outer")
            && after_restore.seam_zippers.contains_key("s_asym_outer")
            && after_restore.seam_tears.contains_key("s_asym_outer")
            && after_restore.seam_strengths.contains_key("s_asym_outer")
    );

    let g_after = after_restore.compile().unwrap();
    let b_idx = after_restore
        .panels
        .iter()
        .position(|p| p.id == "B")
        .unwrap();
    let b_curve = BoundaryCurve::new(
        &g_after.mesh,
        g_after.panels[b_idx].boundaries["edge_1"].clone(),
        s_outer.b.range,
        s_outer.b.reversed,
    )
    .unwrap();
    let uv_at = |u: f64| -> DVec2 {
        b_curve
            .point(u)
            .into_iter()
            .map(|(v, w)| g_after.mesh.uv[v] * w)
            .sum()
    };
    assert!(uv_at(0.0).distance(v2(b_width - pre_uv_start.x, pre_uv_start.y)) <= 3e-4);
    assert!(uv_at(1.0).distance(v2(b_width - pre_uv_end.x, pre_uv_end.y)) <= 3e-4);

    let s_int = after_restore
        .seams
        .iter()
        .find(|s| s.id == "s_asym_internal")
        .unwrap();
    assert_eq!(s_int.b.range, [0.15, 0.75]);
    assert!(!s_int.b.reversed);
    assert_all_five_maps_present(&after_restore, "s_asym_internal", "JH07");

    let twice_mirrored = restore_first(&run_cmd(
        &after_mirror,
        Command::Mirror {
            panel: "B".into(),
            axis: MirrorAxis::X,
            copy_side: None,
        },
    ));
    let s_twice = twice_mirrored
        .seams
        .iter()
        .find(|s| s.id == "s_asym_outer")
        .unwrap();
    assert!(
        (s_twice.b.range[0] - 0.1).abs() <= 1e-12
            && (s_twice.b.range[1] - 0.4).abs() <= 1e-12
            && !s_twice.b.reversed
    );
}

// JH08 — Multi-layer (`2`-layer & `3`-layer) seams on `i0` touching curved `edge_1` AND crossing `i1`
// (`25°`/`90°`, `rot = 0.0`/`0.3`), WITH `SeamFold` across the crossing + 20 CPU `VbdSolver` steps.
#[test]
fn jh08_multilayer_seams_on_crossing_and_outline_touching_line_with_seam_fold_vbd() {
    let count_flat_hinges = |g: &fashioncraft::garment::CompiledGarment, tol: f64| -> usize {
        let (x, uv, vp) = (&g.initial_state.x, &g.mesh.uv, &g.vertex_material);
        g.mesh
            .hinges
            .iter()
            .filter(|h| {
                let [p, q, c, d] = h.vertices;
                let flat_3d = |k: usize| {
                    let (e, r) = (x[q] - x[p], x[k] - x[p]);
                    r.cross(e).length() <= tol * r.length().max(1e-12) * e.length()
                };
                let flat_2d = |k: usize| {
                    vp[p] == vp[q] && vp[p] == vp[k] && {
                        let (e, r) = (uv[q] - uv[p], uv[k] - uv[p]);
                        r.perp_dot(e).abs() <= tol * r.length().max(1e-12) * e.length()
                    }
                };
                flat_3d(c) || flat_3d(d) || flat_2d(c) || flat_2d(d)
            })
            .count()
    };

    for layers in [2usize, 3usize] {
        for &deg in &[25usize, 90usize] {
            for &rot in &[0.0_f64, 0.3_f64] {
                let label = format!("JH08(layers={layers},deg={deg},rot={rot})");
                let mut specs = vec![
                    ("P0", DVec2::ZERO, 0.0, 0.24, 0.24),
                    ("P1", v2(0.32, 0.0), 0.020, 0.14, 0.14),
                ];
                if layers == 3 {
                    specs.push(("P2", v2(0.52, 0.0), -0.020, 0.14, 0.14));
                }
                let mut t = base_v2_template(&specs);
                for p in &mut t.panels {
                    p.polygon.as_mut().unwrap().meshing = Some(MeshingSettings {
                        target_edge_m: 0.03,
                        ..MeshingSettings::default()
                    });
                }
                set_curve(&mut t, 0, "edge_1", v2(0.08, -0.014), v2(0.16, -0.014));
                t = normalize_panel(&t, "P0");

                let touch_start = point_on_edge_arclength(
                    t.panels[0].polygon.as_ref().unwrap(),
                    "edge_1",
                    0.45 + 0.08 * rot,
                );
                let cross_c = v2(0.12, 0.12);
                let dir0 = (cross_c - touch_start).normalize();
                let dir1 = DVec2::from_angle(dir0.to_angle() + (deg as f64).to_radians());
                t.panels[0].polygon.as_mut().unwrap().lines = vec![
                    mk_straight_line("i0", touch_start, cross_c + dir0 * 0.075),
                    mk_straight_line("i1", cross_c - dir1 * 0.065, cross_c + dir1 * 0.065),
                ];
                assert!(line_endpoint_gap_to_edge(&t, "P0", "i0", false, "edge_1") <= 1e-9);

                t.seams.push(mk_seam(
                    "s_p0_p1",
                    edge_ref("P0", "i0", [0.0, 1.0], false),
                    edge_ref("P1", "edge_1", [0.0, 1.0], false),
                    true,
                ));
                t.seam_folds.insert(
                    "s_p0_p1".into(),
                    SeamFold {
                        angle: 90.0,
                        strength: 1.0,
                    },
                );
                if layers == 3 {
                    t.seams.push(mk_seam(
                        "s_p0_p2",
                        edge_ref("P0", "i0", [0.0, 1.0], false),
                        edge_ref("P2", "edge_1", [0.0, 1.0], false),
                        true,
                    ));
                    t.seam_folds.insert(
                        "s_p0_p2".into(),
                        SeamFold {
                            angle: 90.0,
                            strength: 1.0,
                        },
                    );
                }

                assert_compile_audit_parity(&label, &t);
                let g = Arc::new(t.compile().unwrap_or_else(|e| panic!("{label}: {e}")));
                let (i0_v, i1_v) = (&g.panels[0].boundaries["i0"], &g.panels[0].boundaries["i1"]);
                let shared: Vec<usize> =
                    i0_v.iter().copied().filter(|v| i1_v.contains(v)).collect();
                assert_eq!(
                    shared.len(),
                    1,
                    "{label}: expected 1 shared crossing vertex"
                );
                assert!(g.junction_vertices.contains(&shared[0]));

                let tris: Vec<[usize; 3]> = g.mesh.triangles.iter().map(|tr| tr.vertices).collect();
                let welded = weld::weld(&g, &tris, &vec![true; g.panels.len()]);
                if layers == 3 {
                    assert!(!g.extra_seam_exclusions.is_empty());
                    assert!(g.seams.iter().all(|s| s.weld_pairs().is_empty()));
                    assert_eq!(welded.groups, g.mesh.uv.len());
                } else {
                    assert!(!g.seams[0].weld_pairs().is_empty());
                    assert!(welded.groups < g.mesh.uv.len() + welded.added.len());
                }
                assert_eq!(
                    count_flat_hinges(&g, 1e-3),
                    0,
                    "{label}: flat seam-fold wing <= 1e-3"
                );
                assert!(g.mesh.hinges.iter().any(|h| h.rest_angle != 0.0));

                OgcWorld::new(
                    &g.initial_state.x,
                    tris,
                    g.initial_state.x.len(),
                    g.contact_exclusions(),
                )
                .unwrap();
                let mut st = g.initial_state.clone();
                let mut solver = VbdSolver::new(g.clone(), None, &st).unwrap();
                let set = VbdSettings::default();
                for step in 0..20 {
                    let m = solver.step(&mut st, &set, None).unwrap();
                    assert!(
                        m.residual_rms_n.is_some_and(|r| r.is_finite()),
                        "{label}: step {step}"
                    );
                }
                assert!(st.x.iter().all(|p| p.is_finite()));
            }
        }
    }
}

// JH09 — `9`-layer stack straddling a Track B internal-line crossing junction vertex (`8 µm + 8 µm = 16 µm > 10 µm`
// split solely by the crossing mesh vertex at `s = 0.50` of `i0`, with `0` notches!): both `compile()` & `audit` refuse.
#[test]
fn jh09_nine_layer_stack_straddling_internal_line_crossing_junction_vertex_refused() {
    let make_crossing_stack =
        |flap_count: usize, half_span: f64, split_ninth: bool| -> GarmentTemplate {
            let total_flaps = flap_count + usize::from(split_ninth);
            let mut t = base_v2_template(&[("P0", DVec2::ZERO, 0.0, 0.20, 0.20)]);
            let fabric = t.fabrics[0].id.clone();
            for idx in 1..=total_flaps {
                t.panels.push(v2_rect_panel(
                    &format!("P{idx}"),
                    v2(0.25 * idx as f64, 0.0),
                    0.01 * idx as f64,
                    0.10,
                    0.10,
                    &fabric,
                ));
            }
            t.panels[0].polygon.as_mut().unwrap().lines = vec![
                mk_straight_line("i0", v2(0.05, 0.10), v2(0.15, 0.10)),
                mk_straight_line("i1", v2(0.10, 0.05), v2(0.10, 0.15)),
            ];
            let (lo, hi) = (0.50 - half_span, 0.50 + half_span);
            for i in 1..=(flap_count - usize::from(split_ninth)) {
                let ea = if i == 1 { "i0" } else { "edge_1" };
                t.seams.push(mk_seam(
                    &format!("s{i}"),
                    edge_ref(&format!("P{}", i - 1), ea, [lo, hi], false),
                    edge_ref(&format!("P{i}"), "edge_1", [lo, hi], false),
                    false,
                ));
            }
            if split_ninth {
                t.seams.push(mk_seam(
                    "s8_left",
                    edge_ref("P0", "i0", [lo, 0.50], false),
                    edge_ref(&format!("P{flap_count}"), "edge_1", [lo, 0.50], false),
                    false,
                ));
                t.seams.push(mk_seam(
                    "s8_right",
                    edge_ref("P0", "i0", [0.50, hi], false),
                    edge_ref(&format!("P{}", flap_count + 1), "edge_1", [0.50, hi], false),
                    false,
                ));
            }
            t
        };

    for rev_panels in [false, true] {
        let mut t9 = make_crossing_stack(8, 0.00008, false);
        if rev_panels {
            t9.panels.reverse();
        }
        assert_compile_audit_parity(&format!("JH09(chain9,rev={rev_panels})"), &t9);
        let err = t9
            .compile()
            .expect_err("9-layer 16 um stack across crossing vertex must fail");
        assert!(err.contains("8") && (err.contains("layers") || err.contains("More than")));
        for i in 1..=8 {
            assert!(err.contains(&format!("s{i}")), "missing s{i} in '{err}'");
        }
        assert!(!audit::report(&t9).unwrap().valid);
    }

    let t9_split = make_crossing_stack(8, 0.00008, true);
    assert_compile_audit_parity("JH09(split_ninth)", &t9_split);
    let err_split = t9_split
        .compile()
        .expect_err("split 9th layer across crossing must fail");
    assert!(err_split.contains("s8_left") && err_split.contains("s8_right"));
    assert!(!audit::report(&t9_split).unwrap().valid);

    let t8 = make_crossing_stack(7, 0.00008, false);
    assert_compile_audit_parity("JH09(control_8_layers)", &t8);
    assert!(!t8.compile().unwrap().junction_vertices.is_empty());

    let t9_sliver = make_crossing_stack(8, 0.00004, false);
    assert_compile_audit_parity("JH09(control_9_layers_8um_sliver)", &t9_sliver);
    assert!(t9_sliver.compile().is_ok());
}

// JH10 — Dual budget overflow in ONE document: Track B candidate segment-pair budget (`> 4,000,000`)
// AND Track A co-refinement cut budget (`> 4,096`) tested in both panel orders.
#[test]
fn jh10_dual_budget_overflow_segment_pairs_4m_and_corefinement_cuts_4096_in_one_garment() {
    let build_spiral_panel = |id: &str, spiral_count: usize| -> Panel {
        let mut p = v2_rect_panel(id, v2(2.0, 0.0), 0.15, 1.20, 1.20, "cloth");
        let poly = p.polygon.as_mut().unwrap();
        poly.meshing = Some(MeshingSettings {
            target_edge_m: 0.25,
            max_vertices: 40_000,
            ..MeshingSettings::default()
        });
        let center = v2(0.60, 0.60);
        let dirs = [DVec2::X, DVec2::Y, DVec2::NEG_X, DVec2::NEG_Y];
        let step = if spiral_count > 10 { 0.00025 } else { 0.008 };
        for i in 0..spiral_count {
            let pts: Vec<DVec2> = (0..=30)
                .map(|k| {
                    center
                        + dirs[k % 4]
                            * (0.15
                                + (i as f64) * step
                                + (k as f64) * ((spiral_count.max(1) as f64) * step / 4.0))
                })
                .collect();
            poly.lines.push(InternalLine {
                id: format!("sp_{i:03}"),
                tangents: vec![DVec2::ZERO; pts.len()],
                points: pts,
                closed: false,
                group: None,
            });
        }
        p
    };

    let build_dual_template = |spiral_count: usize, dense_first: bool| -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        let fabric = t.fabrics[0].id.clone();
        t.seams.clear();
        let mut dense = build_spiral_panel("P_dense", spiral_count);
        dense.fabric = fabric.clone();
        let mut cut_panels: Vec<Panel> = (0..3)
            .map(|i| {
                let mut p = v2_rect_panel(
                    &format!("P{i}"),
                    v2(0.20 * i as f64, 0.0),
                    0.01 * i as f64,
                    0.10,
                    0.10,
                    &fabric,
                );
                p.polygon.as_mut().unwrap().meshing = Some(MeshingSettings {
                    target_edge_m: 0.25,
                    ..MeshingSettings::default()
                });
                p
            })
            .collect();
        t.panels = if dense_first {
            let mut all = vec![dense];
            all.append(&mut cut_panels);
            all
        } else {
            cut_panels.push(dense);
            cut_panels
        };
        let mut sa = mk_seam(
            "ha",
            edge_ref("P0", "edge_1", [0.0, 1.0], false),
            edge_ref("P1", "edge_1", [0.0, 1.0], false),
            true,
        );
        sa.notches = (1..=2048)
            .map(|i| [(2 * i - 1) as f64 / 4097.0; 2])
            .collect();
        let mut sb = mk_seam(
            "hb",
            edge_ref("P0", "edge_1", [0.0, 1.0], false),
            edge_ref("P2", "edge_1", [0.0, 1.0], false),
            true,
        );
        sb.notches = (1..=2047).map(|i| [(2 * i) as f64 / 4097.0; 2]).collect();
        t.seams = vec![sa, sb];
        t.seam_zippers.insert(
            "hb".into(),
            SeamZipper {
                closed: 4095.5 / 4097.0,
                width_m: 0.008,
            },
        );
        t
    };

    let expected_pair_msg =
        format!("candidate segment-pair budget exceeded ({MAX_CANDIDATE_SEGMENT_PAIRS})");
    for dense_first in [true, false] {
        let t_both = build_dual_template(150, dense_first);
        assert_compile_audit_parity(&format!("JH10(both,dense_first={dense_first})"), &t_both);
        let ce = t_both
            .compile()
            .expect_err("compile must fail on pair budget");
        let ae = audit::report(&t_both).expect_err("audit must fail on pair budget");
        assert!(
            ce.contains(&expected_pair_msg) && !ce.contains("4096"),
            "got: {ce}"
        );
        assert!(
            ae.contains(&expected_pair_msg) && !ae.contains("4096"),
            "got: {ae}"
        );
    }

    for dense_first in [true, false] {
        let t_cuts = build_dual_template(3, dense_first);
        assert_compile_audit_parity(&format!("JH10(cuts,dense_first={dense_first})"), &t_cuts);
        let ce = t_cuts
            .compile()
            .expect_err("compile must fail on 4096 cut budget");
        assert!(
            ce.contains("4096")
                && ce.contains("ha")
                && ce.contains("hb")
                && !ce.contains("4000000")
        );
        let aud = audit::report(&t_cuts).expect("audit::report must succeed when panels mesh");
        assert!(!aud.valid);
        for sid in ["ha", "hb"] {
            let sa = aud.seams.iter().find(|s| s.seam_id == sid).unwrap();
            assert!(
                sa.errors
                    .iter()
                    .any(|d| d.code == "overlapping_ownership" && d.message == ce)
            );
        }
    }
}

// JH11 — Commit 2 + Track B validity rule (`audit.valid == compile().is_ok()`): inactive, deactivated
// (`sewing: true`), and open-zipper (`closed: 0.0`/`1e-9`) `!allow_ease` unequal-length seams (`0.10` vs `0.14 m`).
#[test]
fn jh11_suppressed_and_open_zipper_unequal_length_seams_valid_with_warning_and_reenable_flips() {
    let make_unequal = |allow_ease: bool| -> GarmentTemplate {
        let mut t = base_v2_template(&[
            ("P_short", DVec2::ZERO, 0.0, 0.10, 0.10),
            ("P_long", v2(0.25, 0.0), 0.02, 0.14, 0.10),
        ]);
        t.panels[1].polygon.as_mut().unwrap().lines = vec![
            mk_straight_line("cx0", v2(0.02, 0.05), v2(0.12, 0.05)),
            mk_straight_line("cx1", v2(0.07, 0.02), v2(0.07, 0.08)),
        ];
        t.seams.push(mk_seam(
            "s_unequal",
            edge_ref("P_short", "edge_1", [0.0, 1.0], false),
            edge_ref("P_long", "edge_1", [0.0, 1.0], false),
            allow_ease,
        ));
        t
    };

    let assert_valid_with_one_warning = |ctx: &str, t: &GarmentTemplate| {
        assert_compile_audit_parity(ctx, t);
        assert!(t.compile().is_ok());
        let aud = audit::report(t).unwrap();
        assert!(aud.valid && aud.seams[0].errors.is_empty());
        let count = aud
            .warnings
            .iter()
            .filter(|w| warning_mentions_seam_and_both_lengths(&w.message, "s_unequal", 0.10, 0.14))
            .count();
        assert_eq!(
            count, 1,
            "{ctx}: expected 1 warning naming s_unequal & both lengths, got {:?}",
            aud.warnings
        );
    };

    {
        let mut t1 = make_unequal(false);
        t1.inactive_seams.insert("s_unequal".into());
        assert_valid_with_one_warning("JH11(1:inactive)", &t1);
        assert!(
            authoring::apply(
                &t1,
                Command::SetSeamsActive {
                    seams: vec!["s_unequal".into()],
                    active: true
                }
            )
            .is_err()
        );
        t1.inactive_seams.clear();
        assert_compile_audit_parity("JH11(1:active)", &t1);
        assert!(t1.compile().is_err() && !audit::report(&t1).unwrap().valid);
    }

    {
        let mut t2 = make_unequal(true);
        let g0 = t2.compile().unwrap();
        t2.seams[0].allow_ease = false;
        t2.deactivated_panels
            .push(deactivated_targets(&g0, "P_long"));
        assert_valid_with_one_warning("JH11(2:deactivated_sewing)", &t2);
        let g2 = t2.compile().unwrap();
        assert!(
            authoring::prepare_deactivate_edit(
                &t2,
                &g2,
                &g2.initial_state,
                &["P_long".into()],
                false,
                true
            )
            .is_err()
        );
        t2.deactivated_panels[0].sewing = false;
        assert_compile_audit_parity("JH11(2:sewing_false)", &t2);
        assert!(t2.compile().is_err() && !audit::report(&t2).unwrap().valid);
    }

    for closed_open in [0.0_f64, 1e-9_f64] {
        let mut t3 = make_unequal(false);
        t3.seam_zippers.insert(
            "s_unequal".into(),
            SeamZipper {
                closed: closed_open,
                width_m: 0.008,
            },
        );
        assert_valid_with_one_warning(&format!("JH11(3:closed={closed_open})"), &t3);
        let zip_cmd = Command::SetSeamZipper {
            seam: "s_unequal".into(),
            zipper: Some(SeamZipper {
                closed: 0.25,
                width_m: 0.008,
            }),
        };
        assert!(authoring::apply(&t3, zip_cmd).is_err());
        t3.seam_zippers.get_mut("s_unequal").unwrap().closed = 0.25;
        assert_compile_audit_parity("JH11(3:closed=0.25)", &t3);
        assert!(t3.compile().is_err() && !audit::report(&t3).unwrap().valid);
    }

    {
        let mut t_all = make_unequal(true);
        let g0 = t_all.compile().unwrap();
        t_all.seams[0].allow_ease = false;
        t_all.inactive_seams.insert("s_unequal".into());
        t_all.seam_zippers.insert(
            "s_unequal".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.008,
            },
        );
        t_all
            .deactivated_panels
            .push(deactivated_targets(&g0, "P_long"));
        assert_valid_with_one_warning("JH11(4:triple_dedup)", &t_all);

        let mut t_eased = make_unequal(true);
        t_eased.inactive_seams.insert("s_unequal".into());
        assert_compile_audit_parity("JH11(4:eased)", &t_eased);
        assert!(audit::report(&t_eased).unwrap().warnings.is_empty());
    }
}

// JH12 — Exact compiler vs audit truth on `seam_tears = [[0.0, 1.0]]` (`100%` torn `!allow_ease`
// unequal-length seam) + archive/restore round-trip of an inactive unequal-length crossing seam.
#[test]
fn jh12_torn_100_percent_and_archived_inactive_unequal_seams_exact_compile_audit_parity() {
    let mut t = base_v2_template(&[
        ("P_short", DVec2::ZERO, 0.0, 0.10, 0.10),
        ("P_long", v2(0.25, 0.0), 0.02, 0.14, 0.10),
    ]);
    t.seams.push(mk_seam(
        "s_unequal",
        edge_ref("P_short", "edge_1", [0.0, 1.0], false),
        edge_ref("P_long", "edge_1", [0.0, 1.0], false),
        false,
    ));
    t.seam_tears.insert("s_unequal".into(), vec![[0.0, 1.0]]);

    assert_compile_audit_parity("JH12(1:active_100pct_torn)", &t);
    let err = t
        .compile()
        .expect_err("compile_until_ref rejects active 100% torn !allow_ease unequal seam");
    assert!(err.contains("s_unequal") && err.contains("unequal lengths"));
    let aud = audit::report(&t).unwrap();
    assert!(
        !aud.valid
            && aud.seams[0]
                .errors
                .iter()
                .any(|e| e.code == "invalid_correspondence")
    );

    let mut t_open_torn = t.clone();
    t_open_torn.seam_zippers.insert(
        "s_unequal".into(),
        SeamZipper {
            closed: 0.0,
            width_m: 0.008,
        },
    );
    assert_compile_audit_parity("JH12(2:open_plus_torn)", &t_open_torn);
    let aud_open = audit::report(&t_open_torn).unwrap();
    assert!(aud_open.valid && aud_open.seams[0].errors.is_empty());
    assert_eq!(
        aud_open
            .warnings
            .iter()
            .filter(|w| warning_mentions_seam_and_both_lengths(&w.message, "s_unequal", 0.10, 0.14))
            .count(),
        1
    );

    let mut t_arch = t;
    t_arch.seam_tears.clear();
    t_arch.inactive_seams.insert("s_unequal".into());
    let restored = restore_first(&archive_one(&t_arch, "P_short"));
    assert_compile_audit_parity("JH12(3:restored)", &restored);
    assert!(restored.inactive_seams.contains("s_unequal"));
    let aud_rest = audit::report(&restored).unwrap();
    assert!(aud_rest.valid && aud_rest.seams[0].errors.is_empty());
    assert_eq!(
        aud_rest
            .warnings
            .iter()
            .filter(|w| warning_mentions_seam_and_both_lengths(&w.message, "s_unequal", 0.10, 0.14))
            .count(),
        1
    );
}

// JH13 — Split torn seam + `SNAP = 1e-6` weld equivalence on a Track B crossing internal line,
// plus `SplitLine` archived-seam pruning across a `LinkedMirror` twin.
#[test]
fn jh13_split_torn_seam_on_crossing_line_weld_invariance_and_split_line_archive_pruning() {
    let mut t = base_v2_template(&[
        ("P0", DVec2::ZERO, 0.0, 0.20, 0.20),
        ("P1", v2(0.30, 0.0), 0.02, 0.12, 0.12),
    ]);
    let i0_pts = vec![v2(0.04, 0.10), v2(0.10, 0.10), v2(0.16, 0.10)];
    t.panels[0].polygon.as_mut().unwrap().lines = vec![
        InternalLine {
            id: "i0".into(),
            points: i0_pts,
            tangents: vec![DVec2::ZERO; 3],
            closed: false,
            group: None,
        },
        mk_straight_line("i1", v2(0.10, 0.04), v2(0.10, 0.16)),
    ];
    t.seams.push(mk_seam(
        "s_torn_cross",
        edge_ref("P0", "i0", [0.0, 1.0], false),
        edge_ref("P1", "edge_1", [0.0, 1.0], false),
        false,
    ));
    t.seam_tears
        .insert("s_torn_cross".into(), vec![[0.0, 0.50]]);
    assert_compile_audit_parity("JH13(1:base)", &t);
    let g_fwd = t.compile().unwrap();
    let tris_fwd: Vec<[usize; 3]> = g_fwd.mesh.triangles.iter().map(|tr| tr.vertices).collect();
    let w_fwd = weld::weld(&g_fwd, &tris_fwd, &[true, true]);
    assert_ne!(
        w_fwd.group[g_fwd.panels[0].boundaries["i0"][0]],
        w_fwd.group[g_fwd.panels[1].boundaries["edge_1"][0]]
    );
    assert_eq!(
        w_fwd.group[*g_fwd.panels[0].boundaries["i0"].last().unwrap()],
        w_fwd.group[*g_fwd.panels[1].boundaries["edge_1"].last().unwrap()]
    );

    let mut t_swp = t.clone();
    let s0 = &mut t_swp.seams[0];
    std::mem::swap(&mut s0.a, &mut s0.b);
    t_swp.panels.reverse();
    assert_compile_audit_parity("JH13(1:swapped)", &t_swp);
    let g_swp = t_swp.compile().unwrap();
    let tris_swp: Vec<[usize; 3]> = g_swp.mesh.triangles.iter().map(|tr| tr.vertices).collect();
    assert_eq!(
        w_fwd.groups,
        weld::weld(&g_swp, &tris_swp, &[true, true]).groups
    );

    let t_unsewn = run_cmd(
        &t,
        Command::RemoveSeam {
            seam: "s_torn_cross".into(),
        },
    );
    let (mut t_link, twin) = link_mirror_x(&t_unsewn, "P0");
    sew_full_all_five(&mut t_link, "s_i0_twin", "P1", "edge_1", &twin, "i0", false);
    sew_full_all_five(&mut t_link, "s_i1_twin", "P1", "edge_3", &twin, "i1", false);
    let after_arch = archive_one(&t_link, "P1");
    let after_split = run_cmd(
        &after_arch,
        Command::SplitLine {
            panel: "P0".into(),
            line: "i0".into(),
            point: 1,
        },
    );
    assert_compile_audit_parity("JH13(2:after_split)", &after_split);
    assert_all_five_maps_absent(&after_split, "s_i0_twin", "JH13");
    let restored = restore_first(&after_split);
    assert_compile_audit_parity("JH13(2:restored)", &restored);
    assert_all_five_maps_absent(&restored, "s_i0_twin", "JH13:restored");
    assert_all_five_maps_present(&restored, "s_i1_twin", "JH13:restored");
}

// JH14 — Universal `seam::audit::report(&t)?.valid == t.compile().is_ok()` umbrella sweep across
// every Track A × Track B join failure and success mode.
#[test]
fn jh14_universal_compile_vs_sewing_audit_parity_sweep_across_all_join_states() {
    let mut cases: Vec<(&str, GarmentTemplate, Option<bool>)> = Vec::new();

    {
        let mut t = base_v2_template(&[
            ("P0", DVec2::ZERO, 0.0, 0.20, 0.20),
            ("P1", v2(0.30, 0.0), 0.02, 0.12, 0.12),
        ]);
        t.panels[0].polygon.as_mut().unwrap().lines = vec![
            mk_straight_line("i0", v2(0.04, 0.10), v2(0.16, 0.10)),
            mk_straight_line("i1", v2(0.10, 0.04), v2(0.10, 0.16)),
        ];
        t.seams.push(mk_seam(
            "s_ok",
            edge_ref("P0", "i0", [0.0, 1.0], false),
            edge_ref("P1", "edge_1", [0.0, 1.0], false),
            false,
        ));
        t.seam_folds.insert(
            "s_ok".into(),
            SeamFold {
                angle: 90.0,
                strength: 1.0,
            },
        );
        cases.push(("valid_crossing_fold", t, Some(true)));
    }

    {
        let mut t = base_v2_template(&[("P0", DVec2::ZERO, 0.0, 0.20, 0.20)]);
        let (c, d) = (
            DVec2::splat(0.10),
            DVec2::from_angle(1.0_f64.to_radians()) * 0.06,
        );
        t.panels[0].polygon.as_mut().unwrap().lines = vec![
            mk_straight_line("i0", c - v2(0.06, 0.0), c + v2(0.06, 0.0)),
            mk_straight_line("i1", c - d, c + d),
        ];
        cases.push(("panel_acute_1deg_crossing_err", t, None));
    }

    {
        let mut t = base_v2_template(&[
            ("P0", DVec2::ZERO, 0.0, 0.20, 0.20),
            ("P1", v2(0.30, 0.0), 0.02, 0.16, 0.12),
        ]);
        t.panels[0].polygon.as_mut().unwrap().lines =
            vec![mk_straight_line("i0", v2(0.05, 0.10), v2(0.15, 0.10))];
        t.seams.push(mk_seam(
            "s_bad_len",
            edge_ref("P0", "i0", [0.0, 1.0], false),
            edge_ref("P1", "edge_1", [0.0, 1.0], false),
            false,
        ));
        cases.push(("active_unequal_len_invalid", t.clone(), Some(false)));

        let mut t_inact = t.clone();
        t_inact.inactive_seams.insert("s_bad_len".into());
        cases.push(("inactive_unequal_len_valid", t_inact, Some(true)));

        let mut t_zip0 = t.clone();
        t_zip0.seam_zippers.insert(
            "s_bad_len".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.008,
            },
        );
        cases.push(("zipper_zero_unequal_len_valid", t_zip0, Some(true)));

        let mut t_torn100 = t;
        t_torn100
            .seam_tears
            .insert("s_bad_len".into(), vec![[0.0, 1.0]]);
        cases.push(("active_torn100_unequal_len_invalid", t_torn100, Some(false)));
    }

    {
        let mut t = base_v2_template(&[("P0", DVec2::ZERO, 0.0, 0.20, 0.20)]);
        let fabric = t.fabrics[0].id.clone();
        for i in 1..=7 {
            t.panels.push(v2_rect_panel(
                &format!("P{i}"),
                v2(0.25 * i as f64, 0.0),
                0.01 * i as f64,
                0.10,
                0.10,
                &fabric,
            ));
        }
        t.panels.push(v2_rect_panel(
            "P8_long",
            v2(2.10, 0.0),
            0.09,
            0.14,
            0.10,
            &fabric,
        ));
        t.panels[0].polygon.as_mut().unwrap().lines = vec![
            mk_straight_line("i0", v2(0.05, 0.10), v2(0.15, 0.10)),
            mk_straight_line("i1", v2(0.10, 0.05), v2(0.10, 0.15)),
        ];
        for i in 1..=7 {
            t.seams.push(mk_seam(
                &format!("s{i}"),
                edge_ref("P0", "i0", [0.0, 1.0], false),
                edge_ref(&format!("P{i}"), "edge_1", [0.0, 1.0], false),
                false,
            ));
        }
        t.seams.push(mk_seam(
            "s9_inact_unequal",
            edge_ref("P0", "i0", [0.0, 1.0], false),
            edge_ref("P8_long", "edge_1", [0.0, 1.0], false),
            false,
        ));
        t.inactive_seams.insert("s9_inact_unequal".into());
        let aud = audit::report(&t).unwrap();
        assert!(
            aud.warnings
                .iter()
                .any(|w| w.code == "inactive_overlapping_ownership"
                    && w.message.contains("s9_inact_unequal"))
        );
        assert!(
            aud.warnings
                .iter()
                .any(|w| warning_mentions_seam_and_both_lengths(
                    &w.message,
                    "s9_inact_unequal",
                    0.10,
                    0.14
                ))
        );
        cases.push(("eight_active_plus_ninth_inactive_unequal", t, Some(true)));
    }

    for (label, tmpl, expected_valid) in &cases {
        assert_compile_audit_parity(label, tmpl);
        match expected_valid {
            None => assert!(tmpl.compile().is_err() && audit::report(tmpl).is_err()),
            Some(v) => {
                assert_eq!(tmpl.compile().is_ok(), *v, "{label}");
                assert_eq!(audit::report(tmpl).unwrap().valid, *v, "{label}");
            }
        }
    }
}
