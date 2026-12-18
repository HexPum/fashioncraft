//! Hostile CPU core tests (`AN08`..`AN13`) for v0.2.9 Piece 1 (`dropped_archived_seams`).
//! Runs under `--no-default-features`: zero `egui`, `eframe`, `wgpu`, or `atelier::i18n`.
use fashioncraft::{
    agent_build, agent_edit,
    agent_headless::{HeadlessOptions, HeadlessSession},
    agent_ops,
    authoring::{self, Command, History, arrange2d::SegmentEnd},
    fitting::FittingProject,
    garment::{
        GarmentTemplate,
        meshing::MeshingSettings,
        polygon::PolygonPattern,
        presets::GarmentKind,
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
        shapes::{BooleanOp, MirrorAxis},
        shapes2d::InternalShapeKind,
        template::{Panel, Placement, SeamFold, SeamZipper},
    },
    model::Pattern,
    session_protocol::Session,
};
use glam::{DVec2, DVec3};
use serde_json::json;

fn v2_rect(id: &str, origin: DVec2, width: f64, height: f64) -> Panel {
    Panel {
        id: id.into(),
        name: id.into(),
        pattern: Pattern {
            width,
            height,
            nx: 1,
            ny: 1,
        },
        polygon: Some(PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(width, 0.0),
                DVec2::new(width, height),
                DVec2::new(0.0, height),
            ],
            edges: vec![
                "edge_1".into(),
                "edge_2".into(),
                "edge_3".into(),
                "edge_4".into(),
            ],
            subdivisions: 0,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            }),
            curves: Default::default(),
            holes: vec![],
            lines: vec![],
            target_lengths: Default::default(),
            seam_allowances: Default::default(),
            notches: Default::default(),
            corner_treatments: Default::default(),
        }),
        fabric: "cotton".into(),
        grain_degrees: 90.0,
        placement: Placement {
            translation: DVec3::new(origin.x, 1.2, 0.35 + origin.y * 0.5),
            ..Default::default()
        },
        pins: vec![],
        pin_points: vec![],
        cutting: Default::default(),
        layout_2d: Some(origin),
        layout_rotation_degrees: 0.0,
    }
}

fn legacy_v1_rect(id: &str, origin: DVec2, width: f64, height: f64, fabric: &str) -> Panel {
    Panel {
        id: id.into(),
        name: id.into(),
        pattern: Pattern {
            width,
            height,
            nx: 4,
            ny: 4,
        },
        polygon: None,
        fabric: fabric.into(),
        grain_degrees: 90.0,
        placement: Placement {
            translation: DVec3::new(origin.x, 1.2, 0.35 + origin.y * 0.5),
            ..Default::default()
        },
        pins: vec![],
        pin_points: vec![],
        cutting: Default::default(),
        layout_2d: Some(origin),
        layout_rotation_degrees: 0.0,
    }
}

fn base_v2_template(mut panels: Vec<Panel>) -> GarmentTemplate {
    let mut t = GarmentTemplate::two_panel_demo();
    let fabric = t.fabrics[0].id.clone();
    for p in &mut panels {
        p.fabric = fabric.clone();
    }
    t.version = 2;
    t.panels = panels;
    t.seams.clear();
    t.mirror_links.clear();
    t.archive.clear();
    t.seam_folds.clear();
    t.seam_zippers.clear();
    t.seam_tears.clear();
    t.seam_strengths.clear();
    t.inactive_seams.clear();
    t
}

fn edge_ref(panel: &str, edge: &str, range: [f64; 2], reversed: bool) -> BoundaryRef {
    BoundaryRef {
        panel: panel.into(),
        side: Side::Right,
        edge: Some(edge.into()),
        range,
        reversed,
    }
}

fn plain_seam(id: &str, a: BoundaryRef, b: BoundaryRef, allow_ease: bool) -> SeamSpec {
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

fn attach_all_five_maps(t: &mut GarmentTemplate, seam_id: &str) {
    t.seam_folds.insert(
        seam_id.into(),
        SeamFold {
            angle: 115.0,
            strength: 1.4,
        },
    );
    t.seam_zippers.insert(
        seam_id.into(),
        SeamZipper {
            closed: 0.75,
            width_m: 0.008,
        },
    );
    t.seam_tears.insert(seam_id.into(), vec![[0.1, 0.2]]);
    t.seam_strengths.insert(seam_id.into(), 260.0);
    t.inactive_seams.insert(seam_id.into());
}

/// AN08: Zero-lost (`0`) partner edits and archive commands:
/// - ArchivePanels -> 0.
/// - Explicit DeleteArchived -> 0.
/// - Command::Mirror (in-place) rewriting partial range [0.1, 0.4] onto [0.6, 0.9] reversed (outer reversed, internal line unflipped) -> 0.
/// - Command::Mirror (copy_side: Some(1)) -> 0.
/// - Command::Shape keeping outer-edge & surviving internal-line archived seams -> 0 (vs dropping an internal line -> 1).
/// - Command::Boolean { keep_tool: true } keeping cutter's archived seam (1 dropped on target `a`, 0 on `b`) vs `keep_tool: false` (2 dropped).
#[test]
fn an08_zero_lost_partner_edits_mirror_rewrite_shape_keep_and_explicit_delete_archived() {
    let mut t = base_v2_template(vec![
        v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
        v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
    ]);
    t = authoring::apply(
        &t,
        Command::InternalLine {
            panel: "B".into(),
            points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
            tangents: vec![DVec2::ZERO; 2],
        },
    )
    .unwrap()
    .template;
    t.seams.push(plain_seam(
        "s_outer_partial",
        edge_ref("A1", "edge_1", [0.1, 0.4], false),
        edge_ref("B", "edge_1", [0.1, 0.4], false),
        false,
    ));
    t.seams.push(plain_seam(
        "s_inner_line",
        edge_ref("A1", "edge_3", [0.0, 0.6], false),
        edge_ref("B", "line_1", [0.0, 1.0], false),
        false,
    ));
    t.compile().unwrap();

    let arch = authoring::apply(
        &t,
        Command::ArchivePanels {
            panels: vec!["A1".into()],
        },
    )
    .unwrap();
    assert_eq!(arch.dropped_archived_seams, 0);

    // 1. Explicit DeleteArchived -> 0 dropped
    let aid = arch.template.archive[0].id.clone();
    let del =
        authoring::apply(&arch.template, Command::DeleteArchived { id: aid.clone() }).unwrap();
    assert_eq!(del.dropped_archived_seams, 0);

    // 2. In-place Mirror rewrites outer range [0.1, 0.4] -> [0.6, 0.9] reversed and keeps line_1 unflipped -> 0 dropped!
    let mir = authoring::apply(
        &arch.template,
        Command::Mirror {
            panel: "B".into(),
            axis: MirrorAxis::X,
            copy_side: None,
        },
    )
    .unwrap();
    assert_eq!(mir.dropped_archived_seams, 0);
    let b_outer = &mir.template.archive[0].seams[0].b;
    assert!(b_outer.reversed);
    assert!((b_outer.range[0] - 0.6).abs() < 1e-12 && (b_outer.range[1] - 0.9).abs() < 1e-12);
    let b_line = &mir.template.archive[0].seams[1].b;
    assert!(!b_line.reversed);
    let rest_after_mir =
        authoring::apply(&mir.template, Command::RestoreArchived { id: aid }).unwrap();
    assert_eq!(rest_after_mir.dropped_archived_seams, 0);
    assert_eq!(rest_after_mir.template.seams.len(), 2);

    // 3. Mirror copy -> 0 dropped
    let mir_copy = authoring::apply(
        &arch.template,
        Command::Mirror {
            panel: "B".into(),
            axis: MirrorAxis::X,
            copy_side: Some(1),
        },
    )
    .unwrap();
    assert_eq!(mir_copy.dropped_archived_seams, 0);

    // 4. Command::Shape keeping outer edges and line_1 -> 0 dropped; dropping line_1 -> 1 dropped!
    let mut poly_keep = arch.template.panels[0].polygon.clone().unwrap();
    poly_keep.points[1].x = 0.22;
    poly_keep.points[2].x = 0.22;
    let shape_keep = authoring::apply(
        &arch.template,
        Command::Shape {
            panel: "B".into(),
            polygon: poly_keep.clone(),
        },
    )
    .unwrap();
    assert_eq!(shape_keep.dropped_archived_seams, 0);

    poly_keep.lines.clear();
    let shape_drop = authoring::apply(
        &arch.template,
        Command::Shape {
            panel: "B".into(),
            polygon: poly_keep,
        },
    )
    .unwrap();
    assert_eq!(shape_drop.dropped_archived_seams, 1);

    // 5. Command::Boolean keep_tool: true (1 dropped) vs keep_tool: false (2 dropped)
    let mut tb = base_v2_template(vec![
        v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
        v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
        v2_rect("cutter", DVec2::new(0.47, 0.05), 0.12, 0.10),
    ]);
    tb.seams.push(plain_seam(
        "s_on_b",
        edge_ref("A1", "edge_1", [0.0, 1.0], false),
        edge_ref("B", "edge_1", [0.0, 1.0], false),
        true,
    ));
    tb.seams.push(plain_seam(
        "s_on_cutter",
        edge_ref("A1", "edge_3", [0.0, 1.0], false),
        edge_ref("cutter", "edge_1", [0.0, 1.0], false),
        true,
    ));
    let tb_arch = authoring::apply(
        &tb,
        Command::ArchivePanels {
            panels: vec!["A1".into()],
        },
    )
    .unwrap()
    .template;
    let b_keep = authoring::apply(
        &tb_arch,
        Command::Boolean {
            a: "B".into(),
            b: "cutter".into(),
            op: BooleanOp::Difference,
            keep_tool: true,
        },
    )
    .unwrap();
    assert_eq!(b_keep.dropped_archived_seams, 1);

    let b_drop = authoring::apply(
        &tb_arch,
        Command::Boolean {
            a: "B".into(),
            b: "cutter".into(),
            op: BooleanOp::Difference,
            keep_tool: false,
        },
    )
    .unwrap();
    assert_eq!(b_drop.dropped_archived_seams, 2);
}

/// AN09: Internal seams between two archived pieces (`A1 <-> A2`):
/// - Joint archive (`[A1, A2]`): editing third panel `C`'s unsewn edge -> 0; splitting `B`'s sewn edge -> 1 (never double-counting `A1 <-> A2`); restoring -> 0.
/// - Sequential archive (`[A1]` then `[A2]`): restoring `A2` then `A1` -> 0 on both; restoring `A1` *while `A2` is still archived* drops `A1 <-> A2` (`!refs_exist`) -> reports 1!
#[test]
fn an09_internal_seams_between_archived_pieces_joint_and_sequential_never_double_counted() {
    let mut t = base_v2_template(vec![
        v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
        v2_rect("A2", DVec2::new(0.0, 0.30), 0.20, 0.20),
        v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
        v2_rect("C", DVec2::new(0.65, 0.0), 0.20, 0.20),
    ]);
    t.seams.push(plain_seam(
        "s_a1_a2",
        edge_ref("A1", "edge_3", [0.0, 1.0], false),
        edge_ref("A2", "edge_1", [0.0, 1.0], false),
        false,
    ));
    t.seams.push(plain_seam(
        "s_a1_b",
        edge_ref("A1", "edge_1", [0.0, 1.0], false),
        edge_ref("B", "edge_1", [0.0, 1.0], false),
        false,
    ));
    t.seams.push(plain_seam(
        "s_a2_c",
        edge_ref("A2", "edge_3", [0.0, 1.0], false),
        edge_ref("C", "edge_3", [0.0, 1.0], false),
        false,
    ));
    t.compile().unwrap();

    // Part A: Joint archive of [A1, A2]
    let joint = authoring::apply(
        &t,
        Command::ArchivePanels {
            panels: vec!["A1".into(), "A2".into()],
        },
    )
    .unwrap();
    assert_eq!(joint.dropped_archived_seams, 0);
    assert_eq!(joint.template.archive[0].pieces.seam_count(), 1);
    assert_eq!(joint.template.archive[0].seams.len(), 2);

    let edit_c_unsewn = authoring::apply(
        &joint.template,
        Command::SplitBoundary {
            panel: "C".into(),
            edge: "edge_1".into(),
            at_m: 0.10,
        },
    )
    .unwrap();
    assert_eq!(edit_c_unsewn.dropped_archived_seams, 0);

    let edit_b_sewn = authoring::apply(
        &edit_c_unsewn.template,
        Command::SplitBoundary {
            panel: "B".into(),
            edge: "edge_1".into(),
            at_m: 0.10,
        },
    )
    .unwrap();
    assert_eq!(edit_b_sewn.dropped_archived_seams, 1);

    let joint_id = edit_b_sewn.template.archive[0].id.clone();
    let rest_joint = authoring::apply(
        &edit_b_sewn.template,
        Command::RestoreArchived { id: joint_id },
    )
    .unwrap();
    assert_eq!(rest_joint.dropped_archived_seams, 0);
    assert_eq!(rest_joint.template.seams.len(), 2);

    // Part B: Sequential archive [A1], then [A2]
    let seq1 = authoring::apply(
        &t,
        Command::ArchivePanels {
            panels: vec!["A1".into()],
        },
    )
    .unwrap();
    assert_eq!(seq1.dropped_archived_seams, 0);
    let id_a1 = seq1.template.archive[0].id.clone();

    let seq2 = authoring::apply(
        &seq1.template,
        Command::ArchivePanels {
            panels: vec!["A2".into()],
        },
    )
    .unwrap();
    assert_eq!(seq2.dropped_archived_seams, 0);
    let id_a2 = seq2.template.archive[1].id.clone();

    // Restore in dependency order (A2 first, then A1) -> 0 dropped on both!
    let r_a2_first = authoring::apply(
        &seq2.template,
        Command::RestoreArchived { id: id_a2.clone() },
    )
    .unwrap();
    assert_eq!(r_a2_first.dropped_archived_seams, 0);
    let r_a1_second = authoring::apply(
        &r_a2_first.template,
        Command::RestoreArchived { id: id_a1.clone() },
    )
    .unwrap();
    assert_eq!(r_a1_second.dropped_archived_seams, 0);
    assert_eq!(r_a1_second.template.seams.len(), 3);

    // Restore out of order (A1 while A2 is still archived in archive_2): s_a1_a2 fails refs_exist -> 1 dropped!
    let r_a1_early =
        authoring::apply(&seq2.template, Command::RestoreArchived { id: id_a1 }).unwrap();
    assert_eq!(
        r_a1_early.dropped_archived_seams, 1,
        "s_a1_a2 was stored in archive_1 and dropped because A2 was still off the board"
    );
}

/// AN10: Seams vs boundary-reference counting:
/// - 1 M:N chain archived seam referencing 2 invalidated boundaries on B (`edge_1` and `edge_2`) == 1 dropped seam (NOT 2!).
/// - 3 stacked/partial archived seams all referencing 1 split boundary `(B, "edge_1")` == 3 dropped seams (NOT 1!).
#[test]
fn an10_mn_chain_seam_vs_multilayer_stacked_seams_count_seams_not_boundary_refs() {
    let mut t = base_v2_template(vec![
        v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
        v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
    ]);
    t = authoring::apply(
        &t,
        Command::InternalShape {
            panel: "B".into(),
            kind: InternalShapeKind::Rectangle,
            center: DVec2::new(0.10, 0.10),
            size: DVec2::new(0.12, 0.12),
            count: 1,
            interval_m: 0.0,
            angle_degrees: 0.0,
        },
    )
    .unwrap()
    .template;
    t.seams.push(SeamSpec {
        id: "s_mn_chain".into(),
        a: edge_ref("A1", "edge_1", [0.0, 1.0], false),
        b: edge_ref("B", "edge_1", [0.0, 1.0], false),
        a_tail: vec![edge_ref("A1", "edge_2", [0.0, 1.0], false)],
        b_tail: vec![edge_ref("B", "edge_2", [0.0, 1.0], false)],
        reverse_b: false,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    let arch = authoring::apply(
        &t,
        Command::ArchivePanels {
            panels: vec!["A1".into()],
        },
    )
    .unwrap()
    .template;
    let rep = authoring::apply(
        &arch,
        Command::ReplaceOutline {
            panel: "B".into(),
            line: "shape_1".into(),
        },
    )
    .unwrap();
    assert_eq!(
        rep.dropped_archived_seams, 1,
        "1 M:N chain seam with 2 invalidated partner refs is still 1 seam"
    );

    // 3 stacked/partial seams on 1 edge:
    let mut ts = base_v2_template(vec![
        v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
        v2_rect("A2", DVec2::new(0.0, 0.30), 0.20, 0.20),
        v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
    ]);
    ts.seams.push(plain_seam(
        "s_stack_1",
        edge_ref("A1", "edge_1", [0.0, 1.0], false),
        edge_ref("B", "edge_1", [0.0, 1.0], false),
        false,
    ));
    ts.seams.push(plain_seam(
        "s_stack_2",
        edge_ref("A2", "edge_1", [0.0, 1.0], false),
        edge_ref("B", "edge_1", [0.0, 1.0], false),
        false,
    ));
    ts.seams.push(plain_seam(
        "s_stack_3",
        edge_ref("A1", "edge_3", [0.0, 0.5], false),
        edge_ref("B", "edge_1", [0.0, 0.5], false),
        false,
    ));
    let ts_arch = authoring::apply(
        &ts,
        Command::ArchivePanels {
            panels: vec!["A1".into(), "A2".into()],
        },
    )
    .unwrap()
    .template;
    let split = authoring::apply(
        &ts_arch,
        Command::SplitBoundary {
            panel: "B".into(),
            edge: "edge_1".into(),
            at_m: 0.10,
        },
    )
    .unwrap();
    assert_eq!(split.dropped_archived_seams, 3);
}

/// AN11: `!is_active` (`inactive_seams` / `SeamZipper(0.0)`) and legacy v1 rectangular partner (`L-1-new`)
/// exactness on `RestoreArchived`:
/// - Inactive unequal-length seam passes `refs_exist` + `trial.compile()` and returns to `template.seams` -> 0 dropped!
/// - Legacy v1 rectangular partner (`edge: None`) replaced by v2 polygon (`(None, Some(_)) => false`) -> 1 dropped!
#[test]
fn an11_inactive_open_zipper_and_legacy_rect_restore_archived_exactness() {
    let mut t = base_v2_template(vec![
        v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
        v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
    ]);
    t.seams.push(plain_seam(
        "s_inact",
        edge_ref("A1", "edge_1", [0.0, 1.0], false),
        edge_ref("B", "edge_1", [0.0, 1.0], false),
        false,
    ));
    t.inactive_seams.insert("s_inact".into());
    let arch = authoring::apply(
        &t,
        Command::ArchivePanels {
            panels: vec!["A1".into()],
        },
    )
    .unwrap()
    .template;
    let resized = authoring::apply(
        &arch,
        Command::SetLength {
            panel: "B".into(),
            edge: "edge_1".into(),
            length_m: 0.32,
            moving: SegmentEnd::End,
        },
    )
    .unwrap()
    .template;
    let aid = resized.archive[0].id.clone();
    let restored = authoring::apply(&resized, Command::RestoreArchived { id: aid }).unwrap();
    assert_eq!(
        restored.dropped_archived_seams, 0,
        "inactive unequal-length seam compiles and returns to live template.seams"
    );
    assert!(restored.template.seams.iter().any(|s| s.id == "s_inact"));

    // Legacy v1 rectangular partner replaced by v2 polygon reusing the ID (pre-reservation legacy doc):
    let mut tl = GarmentTemplate::two_panel_demo();
    tl.version = 2;
    let fab = tl.fabrics[0].id.clone();
    tl.panels = vec![
        legacy_v1_rect("A_rect", DVec2::new(0.0, 0.0), 0.20, 0.20, &fab),
        legacy_v1_rect("B_rect", DVec2::new(0.35, 0.0), 0.20, 0.20, &fab),
    ];
    tl.seams = vec![plain_seam(
        "s_legacy",
        BoundaryRef {
            panel: "A_rect".into(),
            side: Side::Right,
            edge: None,
            range: [0.0, 1.0],
            reversed: false,
        },
        BoundaryRef {
            panel: "B_rect".into(),
            side: Side::Left,
            edge: None,
            range: [0.0, 1.0],
            reversed: false,
        },
        true,
    )];
    attach_all_five_maps(&mut tl, "s_legacy");
    let mut arch_leg = authoring::apply(
        &tl,
        Command::ArchivePanels {
            panels: vec!["A_rect".into()],
        },
    )
    .unwrap()
    .template;
    let mut b_v2 = v2_rect("B_rect", DVec2::new(0.35, 0.0), 0.20, 0.20);
    b_v2.fabric = fab;
    arch_leg.panels = vec![b_v2];
    let aid_leg = arch_leg.archive[0].id.clone();
    let rest_leg = authoring::apply(&arch_leg, Command::RestoreArchived { id: aid_leg }).unwrap();
    assert_eq!(rest_leg.dropped_archived_seams, 1);
    assert!(rest_leg.template.seams.is_empty());
}

/// AN12: Assistant & protocol entry paths (`agent_ops::plan`, `agent_edit::parse`,
/// `agent_build::compose`, `HeadlessSession`, and `session_protocol::Session`).
#[test]
fn an12_agent_ops_compose_headless_session_and_session_protocol_audit() {
    let mut t = base_v2_template(vec![
        v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
        v2_rect("A2", DVec2::new(0.0, 0.30), 0.20, 0.20),
        v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
    ]);
    t.seams.push(plain_seam(
        "s1",
        edge_ref("A1", "edge_1", [0.0, 1.0], false),
        edge_ref("B", "edge_1", [0.0, 1.0], false),
        false,
    ));
    t.seams.push(plain_seam(
        "s2",
        edge_ref("A1", "edge_3", [0.0, 1.0], false),
        edge_ref("B", "edge_3", [0.0, 1.0], false),
        false,
    ));
    t.seams.push(plain_seam(
        "s3",
        edge_ref("A2", "edge_3", [0.0, 1.0], false),
        edge_ref("B", "edge_3", [0.0, 1.0], false),
        false,
    ));

    // 1. agent_edit::parse + agent_ops::plan + agent_build::compose accumulation:
    let cmd_arch = agent_edit::parse("ArchivePanels", &json!({"panels": ["A1", "A2"]})).unwrap();
    let plan_pt1 = agent_ops::plan(
        &t,
        "add_point",
        &json!({"piece": "B", "segment": "edge_1", "at_cm": 10.0}),
    )
    .unwrap();
    let plan_dart3 = agent_ops::plan(
        &t,
        "add_dart",
        &json!({"piece": "B", "segment": "edge_3", "width_cm": 2.0, "depth_cm": 5.0}),
    )
    .unwrap();
    let composed = agent_build::compose(
        &t,
        &[cmd_arch.clone(), plan_pt1.command, plan_dart3.command],
    )
    .unwrap();
    assert_eq!(
        composed.dropped_archived_seams, 3,
        "agent_build::compose must sum 0 + 1 + 2 = 3 dropped archived seams"
    );

    // 2. HeadlessSession (fashioncraft-cli mcp --headless): pure CPU, no GUI status bar.
    let dir = tempfile::tempdir().unwrap();
    let avatar = dir.path().join("avatar.obj");
    std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
    let mut project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
    project.template = t.clone();
    project.state = None;
    project.mesh_signature = None;
    let mut hs = HeadlessSession::new(
        project,
        HeadlessOptions {
            documents_dir: dir.path().join("docs"),
            work_dir: dir.path().join("work"),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        !hs.call_tool(
            "edit",
            &json!({"op": "ArchivePanels", "fields": {"panels": ["A1", "A2"]}})
        )
        .is_error
    );
    assert!(
        !hs.call_tool(
            "add_point",
            &json!({"piece": "B", "segment": "edge_1", "at_cm": 10.0})
        )
        .is_error
    );
    assert_eq!(hs.project.template.archive[0].seams.len(), 2);
    hs.undo(false).unwrap();
    assert_eq!(hs.project.template.archive[0].seams.len(), 3);
    assert!(!hs.status.contains("stored seam"));
    hs.undo(true).unwrap();
    assert_eq!(hs.project.template.archive[0].seams.len(), 2);
    assert!(!hs.status.contains("stored seam"));

    // 3. session_protocol::Session (cloth-session wire protocol): pure JSON snapshot, no status bar.
    let arch_t = authoring::apply(&t, cmd_arch).unwrap().template;
    let mut sess = Session::new().unwrap();
    let hello = sess.handle_line(
        r#"{"protocol":"fashioncraft.authoring","protocolVersion":1,"requestId":"1","payload":{"op":"hello"}}"#,
    );
    let sid = hello["data"]["session"]["documentSession"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = sess.handle_line(
        &json!({
            "protocol": "fashioncraft.authoring",
            "protocolVersion": 1,
            "requestId": "2",
            "payload": {
                "op": "open",
                "guard": { "documentSession": sid, "expectedRevision": 0 },
                "template": arch_t,
            }
        })
        .to_string(),
    );
    assert_eq!(opened["ok"], true);
    assert!(opened["data"].get("status").is_none());
    let sid2 = opened["data"]["documentSession"]
        .as_str()
        .unwrap()
        .to_owned();
    let mirrored = sess.handle_line(
        &json!({
            "protocol": "fashioncraft.authoring",
            "protocolVersion": 1,
            "requestId": "3",
            "payload": {
                "op": "edit",
                "guard": { "documentSession": sid2, "expectedRevision": 0 },
                "command": { "kind": "mirror", "panel": "B", "axis": "x", "copy_side": null }
            }
        })
        .to_string(),
    );
    assert_eq!(mirrored["ok"], true);
    assert_eq!(
        mirrored["data"]["template"]["archive"][0]["seams"][0]["b"]["reversed"],
        true
    );
    assert!(mirrored["data"].get("status").is_none());
}

/// AN13: Architecture boundary (`src/authoring.rs` & `src/authoring/*.rs` stay 100% free of
/// `egui`, `eframe`, `wgpu`, and `atelier` / `i18n`) + 5-map cleanup accounting parity.
#[test]
fn an13_authoring_architecture_boundary_and_five_seam_map_accounting_parity() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![repo.join("src/authoring.rs")];
    for entry in std::fs::read_dir(repo.join("src/authoring")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            files.push(path);
        }
    }
    for path in files {
        let src = std::fs::read_to_string(&path).unwrap();
        for line in src.lines() {
            let code = line.split("//").next().unwrap_or("");
            for forbidden in ["egui", "eframe", "wgpu", "atelier", "i18n::"] {
                assert!(
                    !code.contains(forbidden),
                    "{} must stay independent of UI/i18n ({forbidden:?} in {code:?})",
                    path.display()
                );
            }
        }
    }

    // Five-map cleanup parity: dropped_archived_seams equals exact number of seam IDs purged from all 5 maps,
    // and History::restore always sets dropped_archived_seams == 0 on both Undo and Redo.
    let mut t = base_v2_template(vec![
        v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
        v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
    ]);
    t.seams.push(plain_seam(
        "s_drop",
        edge_ref("A1", "edge_1", [0.0, 1.0], false),
        edge_ref("B", "edge_1", [0.0, 1.0], false),
        false,
    ));
    t.seams.push(plain_seam(
        "s_keep",
        edge_ref("A1", "edge_3", [0.0, 1.0], false),
        edge_ref("B", "edge_3", [0.0, 1.0], false),
        false,
    ));
    attach_all_five_maps(&mut t, "s_drop");
    attach_all_five_maps(&mut t, "s_keep");

    let mut history = History::default();
    let arch = authoring::apply(
        &t,
        Command::ArchivePanels {
            panels: vec!["A1".into()],
        },
    )
    .unwrap();
    assert_eq!(arch.dropped_archived_seams, 0);
    history.record_named(t, "Archive");

    let split = authoring::apply(
        &arch.template,
        Command::SplitBoundary {
            panel: "B".into(),
            edge: "edge_1".into(),
            at_m: 0.10,
        },
    )
    .unwrap();
    assert_eq!(split.dropped_archived_seams, 1);
    history.record_named(arch.template, "Split");

    let entry = &split.template.archive[0];
    assert_eq!(entry.seams.len(), 1);
    assert_eq!(entry.seam_folds.len(), 1);
    assert_eq!(entry.seam_zippers.len(), 1);
    assert_eq!(entry.seam_tears.len(), 1);
    assert_eq!(entry.seam_strengths.len(), 1);
    assert_eq!(entry.inactive_seams.len(), 1);
    assert!(entry.seam_folds.contains_key("s_keep"));

    let undone = history.restore(&split.template, false).unwrap();
    assert_eq!(undone.dropped_archived_seams, 0);
    let redone = history.restore(&undone.template, true).unwrap();
    assert_eq!(redone.dropped_archived_seams, 0);
}
