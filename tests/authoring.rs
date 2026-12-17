use fashioncraft::{
    authoring::{self, Command, History},
    garment::{
        GarmentTemplate,
        meshing::MeshingSettings,
        presets::{self, GarmentKind},
        seam::{BoundaryRef, Side},
    },
};
use glam::{DVec2, DVec3};

fn rectangle(width: f64) -> Command {
    // Deliberately clockwise, translated input: drawing direction is arbitrary.
    Command::Polygon {
        tangents: vec![],
        points: vec![
            DVec2::new(2., 3.),
            DVec2::new(2., 3.3),
            DVec2::new(2. + width, 3.3),
            DVec2::new(2. + width, 3.),
        ],
        meshing: MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        },
        fabric: "woven-reference".into(),
        replace: true,
    }
}
fn fixture() -> GarmentTemplate {
    authoring::apply(&presets::basic(GarmentKind::Tshirt, 0), rectangle(0.4))
        .unwrap()
        .template
}
fn edge(panel: &str, edge: &str) -> BoundaryRef {
    BoundaryRef {
        reversed: false,
        panel: panel.into(),
        side: Side::Top,
        edge: Some(edge.into()),
        range: [0., 1.],
    }
}

#[test]
fn drawing_roundtrip_preserves_material_shape_and_names() {
    let t = fixture();
    let g = t.compile().unwrap();
    let area: f64 = g.mesh.triangles.iter().map(|t| t.area).sum();
    assert!((area - 0.12).abs() < 1e-10);
    assert_eq!(t.panels[0].polygon.as_ref().unwrap().edges.len(), 4);
    let read: GarmentTemplate = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
    assert_eq!(read.compile().unwrap().mesh.uv, g.mesh.uv);
}

#[test]
fn invalid_edit_is_atomic_and_does_not_enter_history() {
    let t = fixture();
    let before = serde_json::to_vec(&t).unwrap();
    let Command::Polygon {
        meshing, fabric, ..
    } = rectangle(0.4)
    else {
        unreachable!()
    };
    let invalid = Command::Polygon {
        tangents: vec![],
        points: vec![DVec2::ZERO, DVec2::ONE, DVec2::Y, DVec2::X],
        meshing,
        fabric,
        replace: true,
    };
    assert!(authoring::apply(&t, invalid).is_err());
    assert_eq!(before, serde_json::to_vec(&t).unwrap());
    assert!(
        authoring::apply(
            &t,
            Command::RemovePanel {
                panel: "missing".into()
            }
        )
        .is_err()
    );
    // The last piece may go: the garment is empty then, as a new project is.
    let emptied = authoring::apply(
        &t,
        Command::RemovePanel {
            panel: t.panels[0].id.clone(),
        },
    )
    .unwrap();
    assert!(emptied.template.panels.is_empty() && emptied.garment.mesh.uv.is_empty());
    assert_eq!(before, serde_json::to_vec(&t).unwrap());
}

#[test]
fn rigid_gizmo_preserves_pivot_rest_mass_and_triangle_lengths() {
    let t = fixture();
    let old = t.compile().unwrap();
    let p = &t.panels[0];
    let pivot = DVec3::new(0.2, -0.15, 0.);
    let placement = authoring::rotate_about(&p.placement, pivot, DVec3::Y, 1.1);
    assert!(
        placement
            .transform(pivot)
            .distance(p.placement.transform(pivot))
            < 1e-12
    );
    let edit = authoring::apply(
        &t,
        Command::Place {
            panel: p.id.clone(),
            placement,
        },
    )
    .unwrap();
    assert_eq!(old.mesh.uv, edit.garment.mesh.uv);
    assert_eq!(old.mesh.masses, edit.garment.mesh.masses);
    for tri in &old.mesh.triangles {
        let [a, b, c] = tri.vertices;
        for (a, b) in [(a, b), (b, c), (c, a)] {
            let length = old.initial_state.x[a].distance(old.initial_state.x[b]);
            assert!(
                (length
                    - edit.garment.initial_state.x[a].distance(edit.garment.initial_state.x[b]))
                .abs()
                    < 1e-12
            );
        }
    }
}

#[test]
fn seams_survive_remeshing_and_panel_deletion_removes_references() {
    let t = fixture();
    let mut t = authoring::apply(
        &t,
        Command::Duplicate {
            panel: t.panels[0].id.clone(),
        },
    )
    .unwrap()
    .template;
    t.panels[1]
        .polygon
        .as_mut()
        .unwrap()
        .meshing
        .as_mut()
        .unwrap()
        .target_edge_m = 0.03;
    let a = t.panels[0].id.clone();
    let b = t.panels[1].id.clone();
    let edit = authoring::apply(
        &t,
        Command::Sew {
            a: edge(&a, "edge_1"),
            b: edge(&b, "edge_1"),
            reverse: true,
            ease: false,
        },
    )
    .unwrap();
    assert!(!edit.garment.seams.is_empty());
    let dup_err = authoring::apply(
        &edit.template,
        Command::Sew {
            a: edge(&a, "edge_1"),
            b: edge(&b, "edge_1"),
            reverse: true,
            ease: false,
        },
    )
    .err()
    .expect("sewing the same boundary pair twice must fail Rule 2 ownership");
    assert_eq!(
        dup_err,
        format!("Overlapping seam ownership on {a} / edge:edge_1")
    );
    let stacked = authoring::apply(
        &edit.template,
        Command::Sew {
            a: edge(&a, "edge_1"),
            b: edge(&b, "edge_2"),
            reverse: true,
            ease: true,
        },
    )
    .expect("sewing one host edge to a second distinct partner edge must compile");
    assert_eq!(stacked.template.seams.len(), 2);
    assert_eq!(stacked.garment.seams.len(), 2);
    let after = authoring::apply(&stacked.template, Command::RemovePanel { panel: a }).unwrap();
    assert!(after.template.seams.is_empty());
    assert_eq!(after.template.panels.len(), 1);
}

#[test]
fn unequal_seam_lengths_require_explicit_ease() {
    let t = fixture();
    let t = authoring::apply(
        &t,
        Command::Duplicate {
            panel: t.panels[0].id.clone(),
        },
    )
    .unwrap()
    .template;
    let seam = |ease| Command::Sew {
        a: edge(&t.panels[0].id, "edge_1"),
        b: edge(&t.panels[1].id, "edge_2"),
        reverse: false,
        ease,
    };
    assert!(authoring::apply(&t, seam(false)).is_err());
    assert!(authoring::apply(&t, seam(true)).is_ok());
}

#[test]
fn undo_redo_restores_compilable_document_and_branch_clears_redo() {
    let mut history = History::default();
    let a = fixture();
    let b = authoring::apply(
        &a,
        Command::Duplicate {
            panel: a.panels[0].id.clone(),
        },
    )
    .unwrap()
    .template;
    history.record(a.clone());
    let undo = history.restore(&b, false).unwrap();
    assert_eq!(
        serde_json::to_vec(&undo.template).unwrap(),
        serde_json::to_vec(&a).unwrap()
    );
    let redo = history.restore(&undo.template, true).unwrap();
    assert_eq!(
        serde_json::to_vec(&redo.template).unwrap(),
        serde_json::to_vec(&b).unwrap()
    );
    history.restore(&redo.template, false).unwrap();
    history.record(a);
    assert!(!history.can_redo());
}

/// A four-corner rectangle contour with an exact starting size in metres.
fn contour(width: f64, height: f64) -> GarmentTemplate {
    let base = fixture();
    let panel = base.panels[0].id.clone();
    let mut polygon = base.panels[0].polygon.clone().unwrap();
    polygon.points = vec![
        DVec2::ZERO,
        DVec2::new(width, 0.),
        DVec2::new(width, height),
        DVec2::new(0., height),
    ];
    authoring::apply(&base, Command::Shape { panel, polygon })
        .unwrap()
        .template
}

/// A legacy v1 rectangular template without a contour.
fn rectangular_template() -> GarmentTemplate {
    let mut template = fixture();
    for panel in &mut template.panels {
        panel.polygon = None;
    }
    template.version = 1;
    template
}

fn distinct_sorted(values: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    values.dedup();
    values
}

#[test]
fn numeric_dimensions_keep_the_exact_millimetre_size_through_save_load() {
    // The start rectangle is 310 x 470 mm: scaling it proportionally would give
    // 0.4000000000000001 m, so every exact comparison below rejects approximation.
    let start = contour(0.31, 0.47);
    assert_eq!(start.panels[0].pattern.width, 0.31);
    assert_eq!(start.panels[0].pattern.height, 0.47);
    let edit = authoring::apply(
        &start,
        Command::Dimensions {
            panel: start.panels[0].id.clone(),
            width: 400. / 1000.,
            height: 600. / 1000.,
        },
    )
    .unwrap();
    let panel = &edit.template.panels[0];
    assert_eq!(panel.pattern.width, 0.4);
    assert_eq!(panel.pattern.height, 0.6);
    let polygon = panel.polygon.as_ref().unwrap();
    assert_eq!(
        distinct_sorted(polygon.points.iter().map(|p| p.x)),
        vec![0., 0.4]
    );
    assert_eq!(
        distinct_sorted(polygon.points.iter().map(|p| p.y)),
        vec![0., 0.6]
    );
    // Save/load is JSON with exact floating-point round trips.
    let json = serde_json::to_string(&edit.template).unwrap();
    assert!(json.contains("\"width\":0.4"), "{json}");
    assert!(json.contains("\"height\":0.6"), "{json}");
    let read: GarmentTemplate = serde_json::from_str(&json).unwrap();
    assert_eq!(
        serde_json::to_vec(&read).unwrap(),
        serde_json::to_vec(&edit.template).unwrap()
    );
    assert_eq!(read.panels[0].pattern.width, 0.4);
    assert_eq!(read.panels[0].pattern.height, 0.6);
    assert_eq!(read.compile().unwrap().mesh.uv, edit.garment.mesh.uv);
    // The product path is a file: save/load must not round the size either.
    let path = std::env::temp_dir().join(format!(
        "fashioncraft-dimensions-{}.json",
        std::process::id()
    ));
    edit.template.save(&path).unwrap();
    let loaded = GarmentTemplate::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(loaded.panels[0].pattern.width, 0.4);
    assert_eq!(loaded.panels[0].pattern.height, 0.6);
    assert_eq!(
        distinct_sorted(
            loaded.panels[0]
                .polygon
                .as_ref()
                .unwrap()
                .points
                .iter()
                .map(|p| p.x)
        ),
        vec![0., 0.4]
    );
    assert!(edit.reset_simulation);
}

#[test]
fn numeric_dimensions_resize_a_legacy_rectangle_exactly() {
    let start = rectangular_template();
    assert!(start.panels[0].polygon.is_none());
    let edit = authoring::apply(
        &start,
        Command::Dimensions {
            panel: start.panels[0].id.clone(),
            width: 400. / 1000.,
            height: 600. / 1000.,
        },
    )
    .unwrap();
    assert_eq!(edit.template.panels[0].pattern.width, 0.4);
    assert_eq!(edit.template.panels[0].pattern.height, 0.6);
    assert!(edit.reset_simulation);
    let json = serde_json::to_string(&edit.template).unwrap();
    assert!(json.contains("\"width\":0.4"), "{json}");
    assert!(json.contains("\"height\":0.6"), "{json}");
    let read: GarmentTemplate = serde_json::from_str(&json).unwrap();
    assert_eq!(read.panels[0].pattern.width, 0.4);
    assert_eq!(read.panels[0].pattern.height, 0.6);
}

#[test]
fn invalid_numeric_dimensions_leave_the_document_untouched() {
    let start = contour(0.31, 0.47);
    let id = start.panels[0].id.clone();
    let before = serde_json::to_vec(&start).unwrap();
    for (width, height) in [
        (0.0, 0.6),
        (-0.4, 0.6),
        (f64::NAN, 0.6),
        (f64::INFINITY, 0.6),
        (0.4, 0.0),
        (0.4, f64::NEG_INFINITY),
    ] {
        assert!(
            authoring::apply(
                &start,
                Command::Dimensions {
                    panel: id.clone(),
                    width,
                    height,
                },
            )
            .is_err(),
            "{width} x {height}"
        );
    }
    // A general quadrilateral is rejected instead of being resized approximately.
    let mut polygon = start.panels[0].polygon.clone().unwrap();
    polygon.points[2] = DVec2::new(0.25, 0.4);
    let skewed = authoring::apply(
        &start,
        Command::Shape {
            panel: id.clone(),
            polygon,
        },
    )
    .unwrap()
    .template;
    assert!(
        authoring::apply(
            &skewed,
            Command::Dimensions {
                panel: id.clone(),
                width: 0.4,
                height: 0.6,
            },
        )
        .is_err()
    );
    // A curved outline cannot carry an exact rectangular size either.
    let mut polygon = start.panels[0].polygon.clone().unwrap();
    polygon.curves.insert(
        "edge_1".into(),
        [DVec2::new(0.1, 0.05), DVec2::new(0.2, 0.05)],
    );
    let curved = authoring::apply(
        &start,
        Command::Shape {
            panel: id.clone(),
            polygon,
        },
    )
    .unwrap()
    .template;
    assert!(
        authoring::apply(
            &curved,
            Command::Dimensions {
                panel: id,
                width: 0.4,
                height: 0.6,
            },
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_vec(&start).unwrap());
}

#[test]
fn one_numeric_dimension_edit_is_one_undo_entry() {
    let start = contour(0.31, 0.47);
    let before = serde_json::to_vec(&start).unwrap();
    let edit = authoring::apply(
        &start,
        Command::Dimensions {
            panel: start.panels[0].id.clone(),
            width: 400. / 1000.,
            height: 600. / 1000.,
        },
    )
    .unwrap();
    let mut history = History::default();
    history.record(start.clone());
    assert!(history.can_undo());
    // One edit recorded: a single restore returns the exact previous document and
    // leaves nothing else to undo.
    let undo = history.restore(&edit.template, false).unwrap();
    assert_eq!(serde_json::to_vec(&undo.template).unwrap(), before);
    assert!(!history.can_undo());
    let redo = history.restore(&undo.template, true).unwrap();
    assert_eq!(redo.template.panels[0].pattern.width, 0.4);
    assert_eq!(redo.template.panels[0].pattern.height, 0.6);
}

#[test]
fn numeric_anchor_moves_are_exact_and_atomic() {
    let start = contour(0.31, 0.47);
    let id = start.panels[0].id.clone();
    let before = start.panels[0].clone();
    // Moving the lower-right corner to exactly 400 x 0 mm needs no re-basing.
    let edit = authoring::apply(
        &start,
        Command::Anchor {
            panel: id.clone(),
            anchor: 1,
            position: DVec2::new(400. / 1000., 0.),
        },
    )
    .unwrap();
    let panel = &edit.template.panels[0];
    assert_eq!(
        panel.polygon.as_ref().unwrap().points[1],
        DVec2::new(400. / 1000., 0.)
    );
    assert_eq!(panel.pattern.width, 0.4);
    assert_eq!(panel.pattern.height, 0.47);
    assert!(edit.reset_simulation);
    // Untouched points keep their board and world position.
    for k in [0, 2, 3] {
        let old = before.polygon.as_ref().unwrap().points[k];
        let new = panel.polygon.as_ref().unwrap().points[k];
        let board_old =
            before.layout_2d.unwrap() + authoring::rotate_2d(old, before.layout_rotation_degrees);
        let board_new =
            panel.layout_2d.unwrap() + authoring::rotate_2d(new, panel.layout_rotation_degrees);
        assert!(board_new.distance(board_old) < 1e-12);
        let world_old = before.placement.transform(DVec3::new(old.x, -old.y, 0.));
        let world_new = panel.placement.transform(DVec3::new(new.x, -new.y, 0.));
        assert!(world_new.distance(world_old) < 1e-12);
    }
    // A re-basing move still lands the requested point at the requested position.
    let target = DVec2::new(-0.05, 0.5);
    let edit = authoring::apply(
        &start,
        Command::Anchor {
            panel: id.clone(),
            anchor: 3,
            position: target,
        },
    )
    .unwrap();
    let panel = &edit.template.panels[0];
    let uv = panel.polygon.as_ref().unwrap().points[3];
    let actual = panel.placement.transform(DVec3::new(uv.x, -uv.y, 0.));
    let expected = before
        .placement
        .transform(DVec3::new(target.x, -target.y, 0.));
    assert!(actual.distance(expected) < 1e-12);
    // Invalid, out-of-range and contour-less targets are rejected atomically.
    let bytes = serde_json::to_vec(&start).unwrap();
    assert!(
        authoring::apply(
            &start,
            Command::Anchor {
                panel: id.clone(),
                anchor: 4,
                position: DVec2::ZERO,
            },
        )
        .is_err()
    );
    assert!(
        authoring::apply(
            &start,
            Command::Anchor {
                panel: id.clone(),
                anchor: 0,
                position: DVec2::new(f64::NAN, 0.),
            },
        )
        .is_err()
    );
    let legacy = rectangular_template();
    assert!(
        authoring::apply(
            &legacy,
            Command::Anchor {
                panel: legacy.panels[0].id.clone(),
                anchor: 0,
                position: DVec2::ZERO,
            },
        )
        .is_err()
    );
    assert_eq!(bytes, serde_json::to_vec(&start).unwrap());
}

#[test]
fn rename_panel_preserves_physics_validates_and_undoes() {
    let start = presets::basic(GarmentKind::Tshirt, 0);
    let id = start.panels[0].id.clone();
    let old_name = start.panels[0].name.clone();
    let before = serde_json::to_vec(&start).unwrap();
    assert!(!authoring::only_appearance_changed(&start, &start));

    let edit = authoring::apply(
        &start,
        Command::RenamePanel {
            panel: id.clone(),
            name: "  Front Bodice  ".into(),
        },
    )
    .unwrap();
    assert_eq!(edit.template.panels[0].id, id);
    assert_eq!(edit.template.panels[0].name, "Front Bodice");
    assert_eq!(edit.template.seams.len(), start.seams.len());
    assert!(!edit.reset_simulation);
    assert!(authoring::same_physics(&start, &edit.template));
    assert!(authoring::only_appearance_changed(&start, &edit.template));
    assert!(!authoring::only_appearance_changed(
        &edit.template,
        &edit.template
    ));

    // Rejects empty, >80 chars, control chars, unknown panel, and no-op rename.
    for bad in [
        Command::RenamePanel {
            panel: id.clone(),
            name: "   ".into(),
        },
        Command::RenamePanel {
            panel: id.clone(),
            name: "x".repeat(81),
        },
        Command::RenamePanel {
            panel: id.clone(),
            name: "Front\nBodice".into(),
        },
        Command::RenamePanel {
            panel: "missing_panel".into(),
            name: "Collar".into(),
        },
        Command::RenamePanel {
            panel: id.clone(),
            name: old_name,
        },
    ] {
        assert!(authoring::apply(&start, bad).is_err());
    }
    assert_eq!(serde_json::to_vec(&start).unwrap(), before);

    // 1-step undo/redo.
    let mut history = History::default();
    history.record(start.clone());
    let undone = history.restore(&edit.template, false).unwrap();
    assert_eq!(serde_json::to_vec(&undone.template).unwrap(), before);
    let redone = history.restore(&undone.template, true).unwrap();
    assert_eq!(redone.template.panels[0].name, "Front Bodice");
}

mod track_a_fix_m1 {
    use fashioncraft::{
        authoring::{self, Command, History, SpreadSide, clipboard::PatternClipboard},
        fcraft,
        fitting::FittingProject,
        garment::{
            GarmentTemplate,
            meshing::MeshingSettings,
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side, audit},
            shapes::MirrorAxis,
            template::{SeamFold, SeamZipper},
        },
    };
    use glam::{DVec2, DVec3};
    use std::path::PathBuf;

    fn apply_recorded(
        template: &mut GarmentTemplate,
        history: &mut History,
        cmd: Command,
    ) -> Result<authoring::Edit, String> {
        let before = template.clone();
        let label = cmd.name();
        let edit = authoring::apply(template, cmd)?;
        history.record_named(before, label);
        *template = edit.template.clone();
        Ok(edit)
    }

    fn assert_undo_redo(
        tag: &str,
        before: &GarmentTemplate,
        after: &GarmentTemplate,
        history: &mut History,
    ) {
        let undone = history.restore(after, false).unwrap();
        assert_eq!(
            serde_json::to_value(&undone.template).unwrap(),
            serde_json::to_value(before).unwrap(),
            "{tag}: undo mismatch"
        );
        let redone = history.restore(&undone.template, true).unwrap();
        assert_eq!(
            serde_json::to_value(&redone.template).unwrap(),
            serde_json::to_value(after).unwrap(),
            "{tag}: redo mismatch"
        );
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

    fn draft_rect(t: &mut GarmentTemplate, id: &str, w: f64, h: f64, z: f64, origin_x: f64) {
        let fabric = t.fabrics[0].id.clone();
        let edit = authoring::apply(
            t,
            Command::Polygon {
                points: vec![
                    DVec2::new(origin_x, 0.0),
                    DVec2::new(origin_x + w, 0.0),
                    DVec2::new(origin_x + w, h),
                    DVec2::new(origin_x, h),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric,
                replace: false,
            },
        )
        .unwrap();
        *t = edit.template;
        let p = t.panels.last_mut().unwrap();
        p.id = id.into();
        p.name = id.into();
        p.placement.translation = DVec3::new(0.0, 1.2, z);
    }

    fn rich_stack_template() -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        draft_rect(&mut t, "H", 0.20, 0.30, 0.000, 0.00);
        draft_rect(&mut t, "A", 0.20, 0.30, 0.005, 0.30);
        draft_rect(&mut t, "B", 0.20, 0.30, 0.010, 0.60);
        draft_rect(&mut t, "C", 0.20, 0.09, 0.015, 0.90);

        t.seams = vec![
            SeamSpec {
                id: "s_ha".into(),
                a: edge_ref("H", "edge_2", [0.0, 1.0], false),
                b: edge_ref("A", "edge_4", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
            SeamSpec {
                id: "s_hb_inact".into(),
                a: edge_ref("H", "edge_2", [0.0, 1.0], false),
                b: edge_ref("B", "edge_4", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
            SeamSpec {
                id: "s_ha_dup_inact".into(),
                a: edge_ref("H", "edge_2", [0.0, 1.0], false),
                b: edge_ref("A", "edge_4", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
            SeamSpec {
                id: "s_hc_sub".into(),
                a: edge_ref("H", "edge_2", [0.05, 0.35], false),
                b: edge_ref("C", "edge_4", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
        ];

        t.seam_folds.insert(
            "s_ha".into(),
            SeamFold {
                angle: 125.0,
                strength: 2.2,
            },
        );
        t.seam_strengths.insert("s_ha".into(), 450.0);

        t.inactive_seams.insert("s_hb_inact".into());
        t.seam_folds.insert(
            "s_hb_inact".into(),
            SeamFold {
                angle: 65.0,
                strength: 1.5,
            },
        );
        t.seam_strengths.insert("s_hb_inact".into(), 320.0);

        t.inactive_seams.insert("s_ha_dup_inact".into());
        t.seam_folds.insert(
            "s_ha_dup_inact".into(),
            SeamFold {
                angle: 180.0,
                strength: 3.0,
            },
        );
        t.seam_strengths.insert("s_ha_dup_inact".into(), 610.0);

        t.seam_zippers.insert(
            "s_hc_sub".into(),
            SeamZipper {
                closed: 0.60,
                width_m: 0.010,
            },
        );
        t.seam_tears.insert("s_hc_sub".into(), vec![[0.10, 0.25]]);
        t.seam_folds.insert(
            "s_hc_sub".into(),
            SeamFold {
                angle: 95.0,
                strength: 1.3,
            },
        );
        t.seam_strengths.insert("s_hc_sub".into(), 280.0);

        t.compile().unwrap();
        t
    }

    fn cut_line_cmd() -> Command {
        Command::InternalLine {
            panel: "H".into(),
            points: vec![DVec2::new(0.03, 0.15), DVec2::new(0.17, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
        }
    }

    fn verify_split_stack_settings(tag: &str, t: &GarmentTemplate, expected_seams: usize) {
        assert_eq!(t.seams.len(), expected_seams, "{tag}: seam count");
        let a_seams: Vec<&SeamSpec> = t
            .seams
            .iter()
            .filter(|s| s.references().any(|r| r.panel == "A"))
            .collect();
        assert_eq!(a_seams.len(), 4, "{tag}: expected 4 seams touching A");
        let a_active: Vec<&&SeamSpec> = a_seams
            .iter()
            .filter(|s| !t.inactive_seams.contains(&s.id))
            .collect();
        let a_inact: Vec<&&SeamSpec> = a_seams
            .iter()
            .filter(|s| t.inactive_seams.contains(&s.id))
            .collect();
        assert_eq!(a_active.len(), 2, "{tag}: expected 2 active halves of s_ha");
        assert_eq!(
            a_inact.len(),
            2,
            "{tag}: expected 2 inactive halves of s_ha_dup_inact"
        );
        for s in a_active {
            assert_eq!(
                t.seam_folds.get(&s.id),
                Some(&SeamFold {
                    angle: 125.0,
                    strength: 2.2
                }),
                "{tag}: active half {} fold",
                s.id
            );
            assert_eq!(
                t.seam_strengths.get(&s.id),
                Some(&450.0),
                "{tag}: active half {} strength",
                s.id
            );
        }
        for s in a_inact {
            assert_eq!(
                t.seam_folds.get(&s.id),
                Some(&SeamFold {
                    angle: 180.0,
                    strength: 3.0
                }),
                "{tag}: inactive dup half {} fold",
                s.id
            );
            assert_eq!(
                t.seam_strengths.get(&s.id),
                Some(&610.0),
                "{tag}: inactive dup half {} strength",
                s.id
            );
        }
        let b_seams: Vec<&SeamSpec> = t
            .seams
            .iter()
            .filter(|s| s.references().any(|r| r.panel == "B"))
            .collect();
        assert_eq!(b_seams.len(), 2, "{tag}: expected 2 halves of s_hb_inact");
        for s in b_seams {
            assert!(
                t.inactive_seams.contains(&s.id),
                "{tag}: half {} of s_hb_inact must stay inactive",
                s.id
            );
            assert_eq!(
                t.seam_folds.get(&s.id),
                Some(&SeamFold {
                    angle: 65.0,
                    strength: 1.5
                }),
                "{tag}: half {} fold",
                s.id
            );
            assert_eq!(
                t.seam_strengths.get(&s.id),
                Some(&320.0),
                "{tag}: half {} strength",
                s.id
            );
        }
        // Un-split s_hc_sub retains all 4 maps & rescaled range [0.10, 0.70]
        let hc = t.seams.iter().find(|s| s.id == "s_hc_sub").unwrap();
        let h_ref = hc
            .references()
            .find(|r| r.panel != "C")
            .expect("host ref on s_hc_sub");
        assert!(
            (h_ref.range[0] - 0.10).abs() < 1e-9 && (h_ref.range[1] - 0.70).abs() < 1e-9,
            "{tag}: s_hc_sub rescaled range {:?}",
            h_ref.range
        );
        assert_eq!(
            t.seam_zippers.get("s_hc_sub"),
            Some(&SeamZipper {
                closed: 0.60,
                width_m: 0.010
            })
        );
        assert_eq!(t.seam_tears.get("s_hc_sub"), Some(&vec![[0.10, 0.25]]));
        assert_eq!(
            t.seam_folds.get("s_hc_sub"),
            Some(&SeamFold {
                angle: 95.0,
                strength: 1.3
            })
        );
        assert_eq!(t.seam_strengths.get("s_hc_sub"), Some(&280.0));
        t.compile().unwrap();
        assert!(audit::report(t).unwrap().valid, "{tag}: audit invalid");
    }

    #[test]
    fn hostile_afix_h09_cut_and_sew_carries_all_settings_and_guards_crossing_tear_zipper() {
        // H09a: canonical (H on seam.a) + companion variants (H on seam.b, reverse_b false/true, reversed ref)
        for (variant, swap_to_b, reverse_b, ref_rev) in [
            ("canon", false, true, false),
            ("h_on_b_rev_true", true, true, false),
            ("h_on_b_rev_false", true, false, false),
            ("h_ref_reversed", false, true, true),
        ] {
            let mut t = rich_stack_template();
            for s in &mut t.seams {
                s.reverse_b = reverse_b;
                if ref_rev {
                    s.a.reversed = true;
                }
                if swap_to_b {
                    std::mem::swap(&mut s.a, &mut s.b);
                }
            }
            let start = t.clone();
            let mut history = History::default();
            apply_recorded(&mut t, &mut history, cut_line_cmd()).unwrap();
            let after_line = t.clone();
            apply_recorded(
                &mut t,
                &mut history,
                Command::CutAndSew {
                    panel: "H".into(),
                    line: "line_1".into(),
                },
            )
            .unwrap();
            let after_cut = t.clone();
            assert_eq!(after_cut.panels.len(), 5, "{variant}: panel count");
            verify_split_stack_settings(&format!("h09a_{variant}"), &after_cut, 8);

            // Undo CutAndSew -> Redo CutAndSew -> Undo twice -> Redo twice
            assert_undo_redo(
                &format!("h09a_{variant}_cut"),
                &after_line,
                &after_cut,
                &mut history,
            );
            let u1 = history.restore(&after_cut, false).unwrap();
            assert_eq!(
                serde_json::to_value(&u1.template).unwrap(),
                serde_json::to_value(&after_line).unwrap()
            );
            let u2 = history.restore(&u1.template, false).unwrap();
            assert_eq!(
                serde_json::to_value(&u2.template).unwrap(),
                serde_json::to_value(&start).unwrap()
            );
            let r1 = history.restore(&u2.template, true).unwrap();
            assert_eq!(
                serde_json::to_value(&r1.template).unwrap(),
                serde_json::to_value(&after_line).unwrap()
            );
            let r2 = history.restore(&r1.template, true).unwrap();
            assert_eq!(
                serde_json::to_value(&r2.template).unwrap(),
                serde_json::to_value(&after_cut).unwrap()
            );
        }

        // H09b: crossing seam carrying zipper (open or partial) or tear is refused explicitly
        for (sub, mutate) in [
            (
                "open_zipper",
                Box::new(|t: &mut GarmentTemplate| {
                    t.seam_zippers.insert(
                        "s_ha".into(),
                        SeamZipper {
                            closed: 0.0,
                            width_m: 0.012,
                        },
                    );
                }) as Box<dyn Fn(&mut GarmentTemplate)>,
            ),
            (
                "partial_zipper",
                Box::new(|t: &mut GarmentTemplate| {
                    t.seam_zippers.insert(
                        "s_ha".into(),
                        SeamZipper {
                            closed: 0.40,
                            width_m: 0.012,
                        },
                    );
                }),
            ),
            (
                "crossing_tear",
                Box::new(|t: &mut GarmentTemplate| {
                    t.seam_tears.insert("s_ha".into(), vec![[0.20, 0.80]]);
                }),
            ),
        ] {
            let mut t = rich_stack_template();
            mutate(&mut t);
            t = authoring::apply(&t, cut_line_cmd()).unwrap().template;
            let before_bytes = serde_json::to_vec(&t).unwrap();
            let err = authoring::apply(
                &t,
                Command::CutAndSew {
                    panel: "H".into(),
                    line: "line_1".into(),
                },
            )
            .err()
            .unwrap_or_else(|| panic!("h09b_{sub}: CutAndSew must refuse crossing tear/zipper"));
            assert!(
                err.contains("s_ha") && err.contains("tear or a zipper"),
                "h09b_{sub}: unexpected error: {err}"
            );
            assert_eq!(serde_json::to_vec(&t).unwrap(), before_bytes);
        }
    }

    #[test]
    fn hostile_afix_h10_slash_spread_carries_all_settings_and_guards_crossing_tear_zipper() {
        for side in [SpreadSide::Left, SpreadSide::Right, SpreadSide::Both] {
            let mut t = rich_stack_template();
            let mut history = History::default();
            apply_recorded(&mut t, &mut history, cut_line_cmd()).unwrap();
            let before = t.clone();
            apply_recorded(
                &mut t,
                &mut history,
                Command::SlashSpread {
                    panel: "H".into(),
                    line: "line_1".into(),
                    degrees: 12.0,
                    side,
                },
            )
            .unwrap();
            let after = t.clone();
            assert_eq!(after.panels.len(), 4);
            verify_split_stack_settings(&format!("h10_{side:?}"), &after, 7);
            assert_undo_redo(&format!("h10_{side:?}"), &before, &after, &mut history);
        }

        // Crossing tear / zipper refusal on SlashSpread
        for (sub, closed_opt, tear_opt) in [
            ("open_zipper", Some(0.0), None),
            ("partial_zipper", Some(0.40), None),
            ("tear", None, Some(vec![[0.20, 0.80]])),
        ] {
            let mut t = rich_stack_template();
            if let Some(c) = closed_opt {
                t.seam_zippers.insert(
                    "s_ha".into(),
                    SeamZipper {
                        closed: c,
                        width_m: 0.012,
                    },
                );
            }
            if let Some(tears) = tear_opt {
                t.seam_tears.insert("s_ha".into(), tears);
            }
            t = authoring::apply(&t, cut_line_cmd()).unwrap().template;
            let err = authoring::apply(
                &t,
                Command::SlashSpread {
                    panel: "H".into(),
                    line: "line_1".into(),
                    degrees: 12.0,
                    side: SpreadSide::Both,
                },
            )
            .err()
            .unwrap_or_else(|| panic!("h10_{sub}: must refuse crossing tear/zipper"));
            assert!(
                err.contains("s_ha") && err.contains("tear or a zipper"),
                "{err}"
            );
        }
    }

    #[test]
    fn hostile_afix_h11_clipboard_capture_and_paste_preserve_all_5_maps_without_bystander_leak() {
        let mut t = rich_stack_template();
        t.seam_tears.insert("s_hb_inact".into(), vec![[0.40, 0.60]]);
        t.seam_zippers.insert(
            "s_hb_inact".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.014,
            },
        );
        // Add 5th bystander panel "Other" with self-seam "s_other" carrying all 5 maps
        draft_rect(&mut t, "Other", 0.15, 0.15, 0.03, 1.30);
        t.seams.push(SeamSpec {
            id: "s_other".into(),
            a: edge_ref("Other", "edge_1", [0.0, 1.0], false),
            b: edge_ref("Other", "edge_3", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.inactive_seams.insert("s_other".into());
        t.seam_folds.insert(
            "s_other".into(),
            SeamFold {
                angle: 77.0,
                strength: 1.9,
            },
        );
        t.seam_tears.insert("s_other".into(), vec![[0.1, 0.2]]);
        t.seam_zippers.insert(
            "s_other".into(),
            SeamZipper {
                closed: 0.5,
                width_m: 0.008,
            },
        );
        t.seam_strengths.insert("s_other".into(), 199.0);
        t.compile().unwrap();

        let clip = PatternClipboard::capture(&t, &["H".into(), "A".into(), "B".into(), "C".into()])
            .unwrap();
        let text = clip.to_text().unwrap();
        assert!(!text.contains("Other"), "clipboard leaked bystander panel");
        assert!(!text.contains("s_other"), "clipboard leaked bystander seam");
        let clip = PatternClipboard::from_text(&text).unwrap();

        let before = t.clone();
        let mut history = History::default();
        apply_recorded(
            &mut t,
            &mut history,
            Command::Paste {
                clipboard: clip,
                center: DVec2::new(0.85, 0.20),
            },
        )
        .unwrap();
        assert_eq!(t.panels.len(), 9);
        assert_eq!(t.seams.len(), 9);

        let pasted_seams: Vec<&SeamSpec> = t
            .seams
            .iter()
            .filter(|s| {
                ![
                    "s_ha",
                    "s_hb_inact",
                    "s_ha_dup_inact",
                    "s_hc_sub",
                    "s_other",
                ]
                .contains(&s.id.as_str())
            })
            .collect();
        assert_eq!(pasted_seams.len(), 4);

        let p_ha = pasted_seams
            .iter()
            .find(|s| !t.inactive_seams.contains(&s.id) && s.a.range == [0.0, 1.0])
            .unwrap();
        assert_eq!(
            t.seam_folds.get(&p_ha.id),
            Some(&SeamFold {
                angle: 125.0,
                strength: 2.2
            })
        );
        assert_eq!(t.seam_strengths.get(&p_ha.id), Some(&450.0));

        let p_hb = pasted_seams
            .iter()
            .find(|s| t.seam_tears.get(&s.id) == Some(&vec![[0.40, 0.60]]))
            .unwrap();
        assert!(t.inactive_seams.contains(&p_hb.id));
        assert_eq!(
            t.seam_folds.get(&p_hb.id),
            Some(&SeamFold {
                angle: 65.0,
                strength: 1.5
            })
        );
        assert_eq!(t.seam_strengths.get(&p_hb.id), Some(&320.0));
        assert_eq!(
            t.seam_zippers.get(&p_hb.id),
            Some(&SeamZipper {
                closed: 0.0,
                width_m: 0.014
            })
        );

        let p_dup = pasted_seams
            .iter()
            .find(|s| t.seam_strengths.get(&s.id) == Some(&610.0))
            .unwrap();
        assert!(t.inactive_seams.contains(&p_dup.id));
        assert_eq!(
            t.seam_folds.get(&p_dup.id),
            Some(&SeamFold {
                angle: 180.0,
                strength: 3.0
            })
        );

        let p_sub = pasted_seams
            .iter()
            .find(|s| s.a.range == [0.05, 0.35])
            .unwrap();
        assert_eq!(
            t.seam_zippers.get(&p_sub.id),
            Some(&SeamZipper {
                closed: 0.60,
                width_m: 0.010
            })
        );
        assert_eq!(t.seam_tears.get(&p_sub.id), Some(&vec![[0.10, 0.25]]));
        assert_eq!(
            t.seam_folds.get(&p_sub.id),
            Some(&SeamFold {
                angle: 95.0,
                strength: 1.3
            })
        );
        assert_eq!(t.seam_strengths.get(&p_sub.id), Some(&280.0));

        // Bystander untouched
        assert!(t.inactive_seams.contains("s_other"));
        assert_eq!(t.seam_strengths.get("s_other"), Some(&199.0));

        assert_undo_redo("h11_paste", &before, &t, &mut history);
    }

    #[test]
    fn hostile_afix_h12_archive_and_restore_crossing_internal_collisions_and_deleted_partner() {
        let mannequin =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
        let tmp = tempfile::tempdir().unwrap();

        // H12a: crossing stacked seams + JSON & .fcraft persistence while archived
        {
            let mut t = rich_stack_template();
            t.seam_tears.insert("s_hb_inact".into(), vec![[0.40, 0.60]]);
            t.seam_zippers.insert(
                "s_hb_inact".into(),
                SeamZipper {
                    closed: 0.0,
                    width_m: 0.014,
                },
            );
            let start = t.clone();
            let mut history = History::default();
            apply_recorded(
                &mut t,
                &mut history,
                Command::ArchivePanels {
                    panels: vec!["A".into(), "B".into(), "C".into()],
                },
            )
            .unwrap();
            let archived = t.clone();
            assert!(archived.seams.is_empty());
            assert!(archived.inactive_seams.is_empty());
            assert!(archived.seam_folds.is_empty());
            assert!(archived.seam_zippers.is_empty());
            assert!(archived.seam_tears.is_empty());
            assert!(archived.seam_strengths.is_empty());
            archived.compile().unwrap();

            // JSON + .fcraft round-trip while archived
            let t_json: GarmentTemplate =
                serde_json::from_str(&serde_json::to_string(&archived).unwrap()).unwrap();
            let mut proj = FittingProject::empty(mannequin.clone());
            proj.template = t_json;
            proj.state = None;
            let fc_path = tmp.path().join("h12a_archived.fcraft");
            fcraft::save(&proj, &fc_path).unwrap();
            let mut t_loaded = fcraft::open(&fc_path).unwrap().project.template;
            let archive_id = t_loaded.archive[0].id.clone();

            let mut hist_loaded = History::default();
            let before_restore = t_loaded.clone();
            apply_recorded(
                &mut t_loaded,
                &mut hist_loaded,
                Command::RestoreArchived {
                    id: archive_id.clone(),
                },
            )
            .unwrap();
            assert_eq!(t_loaded.inactive_seams, start.inactive_seams);
            assert_eq!(t_loaded.seam_folds, start.seam_folds);
            assert_eq!(t_loaded.seam_zippers, start.seam_zippers);
            assert_eq!(t_loaded.seam_tears, start.seam_tears);
            assert_eq!(t_loaded.seam_strengths, start.seam_strengths);
            t_loaded.compile().unwrap();
            assert!(audit::report(&t_loaded).unwrap().valid);
            assert_undo_redo(
                "h12a_loaded_restore",
                &before_restore,
                &t_loaded,
                &mut hist_loaded,
            );

            // Undo/Redo twice on live history across Archive -> Restore
            apply_recorded(
                &mut t,
                &mut history,
                Command::RestoreArchived { id: archive_id },
            )
            .unwrap();
            let after_restore = t.clone();
            assert_undo_redo("h12a_restore", &archived, &after_restore, &mut history);
            let u1 = history.restore(&after_restore, false).unwrap();
            let u2 = history.restore(&u1.template, false).unwrap();
            assert_eq!(
                serde_json::to_value(&u2.template).unwrap(),
                serde_json::to_value(&start).unwrap()
            );
            let r1 = history.restore(&u2.template, true).unwrap();
            assert_eq!(
                serde_json::to_value(&r1.template).unwrap(),
                serde_json::to_value(&archived).unwrap()
            );
            let r2 = history.restore(&r1.template, true).unwrap();
            assert_eq!(
                serde_json::to_value(&r2.template).unwrap(),
                serde_json::to_value(&after_restore).unwrap()
            );
        }

        // H12b: internal archived stack (all 4 stack panels archived together while Other stays)
        {
            let mut t = rich_stack_template();
            t.seam_tears.insert("s_hb_inact".into(), vec![[0.40, 0.60]]);
            t.seam_zippers.insert(
                "s_hb_inact".into(),
                SeamZipper {
                    closed: 0.0,
                    width_m: 0.014,
                },
            );
            draft_rect(&mut t, "Other", 0.15, 0.15, 0.03, 1.30);
            let mut history = History::default();
            apply_recorded(
                &mut t,
                &mut history,
                Command::ArchivePanels {
                    panels: vec!["H".into(), "A".into(), "B".into(), "C".into()],
                },
            )
            .unwrap();
            assert!(t.archive[0].seams.is_empty());
            // JSON round-trip while archived
            t = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
            let before_restore = t.clone();
            let aid = t.archive[0].id.clone();
            apply_recorded(&mut t, &mut history, Command::RestoreArchived { id: aid }).unwrap();
            assert_eq!(t.seams.len(), 4);
            assert_eq!(t.inactive_seams.len(), 2);
            assert_eq!(t.seam_folds.len(), 4);
            assert_eq!(t.seam_zippers.len(), 2);
            assert_eq!(t.seam_tears.len(), 2);
            assert_eq!(t.seam_strengths.len(), 4);
            t.compile().unwrap();
            assert!(audit::report(&t).unwrap().valid);
            assert_undo_redo("h12b_restore", &before_restore, &t, &mut history);
        }

        // H12c: panel & seam ID collision created on the board while archived
        {
            let mut t = GarmentTemplate::two_panel_demo();
            t.version = 2;
            t.panels.clear();
            t.seams.clear();
            draft_rect(&mut t, "panel_1", 0.20, 0.20, 0.0, 0.0);
            draft_rect(&mut t, "panel_2", 0.20, 0.20, 0.005, 0.30);
            draft_rect(&mut t, "panel_3", 0.20, 0.20, 0.010, 0.60);
            t.seams = vec![
                SeamSpec {
                    id: "seam_1".into(),
                    a: edge_ref("panel_1", "edge_2", [0.0, 1.0], false),
                    b: edge_ref("panel_2", "edge_4", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: true,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                },
                SeamSpec {
                    id: "seam_2".into(),
                    a: edge_ref("panel_1", "edge_2", [0.0, 1.0], false),
                    b: edge_ref("panel_3", "edge_4", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: true,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                },
            ];
            t.inactive_seams.insert("seam_2".into());
            t.seam_folds.insert(
                "seam_2".into(),
                SeamFold {
                    angle: 55.0,
                    strength: 2.0,
                },
            );
            t.seam_tears.insert("seam_2".into(), vec![[0.2, 0.4]]);
            t.seam_zippers.insert(
                "seam_2".into(),
                SeamZipper {
                    closed: 0.5,
                    width_m: 0.009,
                },
            );
            t.seam_strengths.insert("seam_2".into(), 333.0);
            t.compile().unwrap();

            let mut history = History::default();
            apply_recorded(
                &mut t,
                &mut history,
                Command::ArchivePanels {
                    panels: vec!["panel_3".into()],
                },
            )
            .unwrap();
            let aid = t.archive[0].id.clone();

            // Create colliding panel_3 and seam_2 on the board while archived
            let fabric = t.fabrics[0].id.clone();
            apply_recorded(
                &mut t,
                &mut history,
                Command::Polygon {
                    points: vec![
                        DVec2::new(1.0, 0.0),
                        DVec2::new(1.2, 0.0),
                        DVec2::new(1.2, 0.2),
                        DVec2::new(1.0, 0.2),
                    ],
                    tangents: vec![],
                    meshing: MeshingSettings {
                        target_edge_m: 0.05,
                        ..Default::default()
                    },
                    fabric,
                    replace: false,
                },
            )
            .unwrap();
            assert!(t.panels.iter().any(|p| p.id == "panel_3"));
            apply_recorded(
                &mut t,
                &mut history,
                Command::Sew {
                    a: edge_ref("panel_2", "edge_2", [0.0, 1.0], false),
                    b: edge_ref("panel_3", "edge_4", [0.0, 1.0], false),
                    reverse: true,
                    ease: false,
                },
            )
            .unwrap();
            assert!(t.seams.iter().any(|s| s.id == "seam_2"));
            apply_recorded(
                &mut t,
                &mut history,
                Command::SetSeamFold {
                    seam: "seam_2".into(),
                    fold: Some(SeamFold {
                        angle: 170.0,
                        strength: 1.0,
                    }),
                },
            )
            .unwrap();

            let before_restore = t.clone();
            apply_recorded(&mut t, &mut history, Command::RestoreArchived { id: aid }).unwrap();
            assert!(t.panels.iter().any(|p| p.id == "panel_4"));
            assert!(t.seams.iter().any(|s| s.id == "seam_3"));

            // Board seam_2 untouched
            assert!(!t.inactive_seams.contains("seam_2"));
            assert_eq!(
                t.seam_folds.get("seam_2"),
                Some(&SeamFold {
                    angle: 170.0,
                    strength: 1.0
                })
            );
            assert!(!t.seam_tears.contains_key("seam_2"));
            assert!(!t.seam_zippers.contains_key("seam_2"));
            assert!(!t.seam_strengths.contains_key("seam_2"));

            // Collision-renamed seam_3 got all 5 archived settings
            assert!(t.inactive_seams.contains("seam_3"));
            assert_eq!(
                t.seam_folds.get("seam_3"),
                Some(&SeamFold {
                    angle: 55.0,
                    strength: 2.0
                })
            );
            assert_eq!(t.seam_tears.get("seam_3"), Some(&vec![[0.2, 0.4]]));
            assert_eq!(
                t.seam_zippers.get("seam_3"),
                Some(&SeamZipper {
                    closed: 0.5,
                    width_m: 0.009
                })
            );
            assert_eq!(t.seam_strengths.get("seam_3"), Some(&333.0));
            assert_undo_redo("h12c_restore", &before_restore, &t, &mut history);
        }

        // H12d: board partner deleted while archived + DeleteArchived undo -> RestoreArchived
        {
            let mut t = rich_stack_template();
            let mut history = History::default();
            apply_recorded(
                &mut t,
                &mut history,
                Command::ArchivePanels {
                    panels: vec!["B".into(), "C".into()],
                },
            )
            .unwrap();
            let aid = t.archive[0].id.clone();
            apply_recorded(
                &mut t,
                &mut history,
                Command::RemovePanel { panel: "H".into() },
            )
            .unwrap();
            apply_recorded(&mut t, &mut history, Command::RestoreArchived { id: aid }).unwrap();
            assert!(t.seams.is_empty());
            assert!(t.inactive_seams.is_empty());
            assert!(t.seam_folds.is_empty());
            assert!(t.seam_tears.is_empty());
            assert!(t.seam_zippers.is_empty());
            assert!(t.seam_strengths.is_empty());
            t.compile().unwrap();

            // DeleteArchived -> Undo -> RestoreArchived
            let mut t2 = rich_stack_template();
            let mut h2 = History::default();
            apply_recorded(
                &mut t2,
                &mut h2,
                Command::ArchivePanels {
                    panels: vec!["B".into(), "C".into()],
                },
            )
            .unwrap();
            let aid2 = t2.archive[0].id.clone();
            let del_edit = apply_recorded(
                &mut t2,
                &mut h2,
                Command::DeleteArchived { id: aid2.clone() },
            )
            .unwrap();
            assert!(!del_edit.reset_simulation);
            let undone = h2.restore(&t2, false).unwrap();
            t2 = undone.template;
            apply_recorded(&mut t2, &mut h2, Command::RestoreArchived { id: aid2 }).unwrap();
            assert!(t2.inactive_seams.contains("s_hb_inact"));
            assert_eq!(
                t2.seam_zippers.get("s_hc_sub"),
                Some(&SeamZipper {
                    closed: 0.60,
                    width_m: 0.010
                })
            );
            assert_eq!(t2.seam_tears.get("s_hc_sub"), Some(&vec![[0.10, 0.25]]));
            assert_eq!(t2.seam_strengths.get("s_hb_inact"), Some(&320.0));
        }
    }

    #[test]
    fn hostile_afix_h13_all_remaining_cut_rename_copy_merge_unfold_remove_deactivate_commands() {
        // H13a: SplitBoundary -> RemovePoint
        {
            let mut t = rich_stack_template();
            let start = t.clone();
            let mut history = History::default();
            let split_edit = apply_recorded(
                &mut t,
                &mut history,
                Command::SplitBoundary {
                    panel: "H".into(),
                    edge: "edge_2".into(),
                    at_m: 0.15,
                },
            )
            .unwrap();
            let after_split = t.clone();
            assert_eq!(after_split.inactive_seams, start.inactive_seams);
            assert_eq!(after_split.seam_folds, start.seam_folds);
            assert_eq!(after_split.seam_zippers, start.seam_zippers);
            assert_eq!(after_split.seam_tears, start.seam_tears);
            assert_eq!(after_split.seam_strengths, start.seam_strengths);
            assert_undo_redo("h13a_split", &start, &after_split, &mut history);

            let pt = split_edit.new_point.unwrap();
            apply_recorded(
                &mut t,
                &mut history,
                Command::RemovePoint {
                    panel: "H".into(),
                    point: pt,
                },
            )
            .unwrap();
            assert_eq!(t.inactive_seams, start.inactive_seams);
            assert_eq!(t.seam_folds, start.seam_folds);
            assert_eq!(t.seam_zippers, start.seam_zippers);
            assert_eq!(t.seam_tears, start.seam_tears);
            assert_eq!(t.seam_strengths, start.seam_strengths);
            assert_undo_redo("h13a_remove_point", &after_split, &t, &mut history);
        }

        // H13b: DartCutSew (crossing halves + survivor ID rename + non-crossing tear/zipper + refusal)
        {
            let mut t = rich_stack_template();
            t.seams.push(SeamSpec {
                id: "s_mouth_tail".into(),
                a: edge_ref("H", "edge_2", [0.52, 1.0], false),
                b: edge_ref("B", "edge_2", [0.0, 0.48], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t.inactive_seams.insert("s_mouth_tail".into());
            t.seam_folds.insert(
                "s_mouth_tail".into(),
                SeamFold {
                    angle: 45.0,
                    strength: 1.7,
                },
            );
            t.seam_strengths.insert("s_mouth_tail".into(), 210.0);
            t.compile().unwrap();

            let before = t.clone();
            let mut history = History::default();
            apply_recorded(
                &mut t,
                &mut history,
                Command::DartCutSew {
                    panel: "H".into(),
                    edge: "edge_2".into(),
                    left_t: 0.50,
                    right_t: 0.60,
                    apex: DVec2::new(0.15, 0.165),
                },
            )
            .unwrap();
            assert!(t.inactive_seams.contains("s_mouth_tail"));
            assert_eq!(t.seam_strengths.get("s_mouth_tail"), Some(&210.0));
            assert!(
                !t.seam_strengths
                    .keys()
                    .any(|k| k.starts_with("s_mouth_tail_part_")),
                "leftover s_mouth_tail_part_* key"
            );
            for base_id in ["s_ha", "s_hb_inact", "s_ha_dup_inact"] {
                let parts: Vec<&SeamSpec> = t
                    .seams
                    .iter()
                    .filter(|s| s.id == base_id || s.id.starts_with(&format!("{base_id}_part_")))
                    .collect();
                assert_eq!(parts.len(), 2, "h13b: {base_id} halves");
                for p in parts {
                    assert_eq!(t.seam_folds.get(&p.id), before.seam_folds.get(base_id));
                    assert_eq!(
                        t.seam_strengths.get(&p.id),
                        before.seam_strengths.get(base_id)
                    );
                    assert_eq!(
                        t.inactive_seams.contains(&p.id),
                        before.inactive_seams.contains(base_id)
                    );
                }
            }
            // Non-crossing s_hc_sub keeps tear & zipper untouched
            assert_eq!(
                t.seam_zippers.get("s_hc_sub"),
                before.seam_zippers.get("s_hc_sub")
            );
            assert_eq!(
                t.seam_tears.get("s_hc_sub"),
                before.seam_tears.get("s_hc_sub")
            );
            assert_undo_redo("h13b_dart", &before, &t, &mut history);

            // Second DartCutSew across s_hc_sub on [0.15, 0.25] of original (which is [0.30, 0.50] of left half)
            let err = authoring::apply(
                &t,
                Command::DartCutSew {
                    panel: "H".into(),
                    edge: "edge_2".into(),
                    left_t: 0.30,
                    right_t: 0.50,
                    apex: DVec2::new(0.15, 0.06),
                },
            )
            .err()
            .expect("dart cutting across torn/zipped seam must fail");
            assert!(err.contains("has a tear or a zipper"), "got {err}");
        }

        // H13c: RenamePanel and SewChain { seam: Some(id), .. }
        {
            let mut t = rich_stack_template();
            let before = t.clone();
            let mut history = History::default();
            let rename_edit = apply_recorded(
                &mut t,
                &mut history,
                Command::RenamePanel {
                    panel: "H".into(),
                    name: "Waistband Host".into(),
                },
            )
            .unwrap();
            assert!(!rename_edit.reset_simulation);
            assert_eq!(t.inactive_seams, before.inactive_seams);
            assert_eq!(t.seam_folds, before.seam_folds);
            assert_eq!(t.seam_zippers, before.seam_zippers);
            assert_eq!(t.seam_tears, before.seam_tears);
            assert_eq!(t.seam_strengths, before.seam_strengths);
            assert_undo_redo("h13c_rename", &before, &t, &mut history);

            let before_chain = t.clone();
            apply_recorded(
                &mut t,
                &mut history,
                Command::SewChain {
                    seam: Some("s_hc_sub".into()),
                    a: vec![edge_ref("H", "edge_2", [0.10, 0.40], false)],
                    b: vec![edge_ref("C", "edge_4", [0.0, 1.0], false)],
                    reverse: true,
                    ease: false,
                },
            )
            .unwrap();
            assert_eq!(
                t.seam_zippers.get("s_hc_sub"),
                before.seam_zippers.get("s_hc_sub")
            );
            assert_eq!(
                t.seam_tears.get("s_hc_sub"),
                before.seam_tears.get("s_hc_sub")
            );
            assert_eq!(
                t.seam_folds.get("s_hc_sub"),
                before.seam_folds.get("s_hc_sub")
            );
            assert_eq!(
                t.seam_strengths.get("s_hc_sub"),
                before.seam_strengths.get("s_hc_sub")
            );
            assert_undo_redo("h13c_sew_chain", &before_chain, &t, &mut history);
        }

        // H13d: Mirror (in-place & copy), LinkedMirror + MovePoints + UnlinkMirror, Duplicate
        {
            let mut t = rich_stack_template();
            let before = t.clone();
            let mut history = History::default();
            apply_recorded(
                &mut t,
                &mut history,
                Command::Mirror {
                    panel: "H".into(),
                    axis: MirrorAxis::Y,
                    copy_side: None,
                },
            )
            .unwrap();
            let hc = t.seams.iter().find(|s| s.id == "s_hc_sub").unwrap();
            assert!(hc.a.reversed);
            assert!((hc.a.range[0] - 0.65).abs() < 1e-9 && (hc.a.range[1] - 0.95).abs() < 1e-9);
            assert_eq!(t.inactive_seams, before.inactive_seams);
            assert_eq!(t.seam_folds, before.seam_folds);
            assert_eq!(t.seam_zippers, before.seam_zippers);
            assert_eq!(t.seam_tears, before.seam_tears);
            assert_eq!(t.seam_strengths, before.seam_strengths);
            assert_undo_redo("h13d_mirror_inplace", &before, &t, &mut history);

            let mut t2 = rich_stack_template();
            let mut h2 = History::default();
            for (label, cmd) in [
                ("dup", Command::Duplicate { panel: "H".into() }),
                (
                    "mirror_copy",
                    Command::Mirror {
                        panel: "H".into(),
                        axis: MirrorAxis::X,
                        copy_side: Some(1),
                    },
                ),
                (
                    "linked_mirror",
                    Command::LinkedMirror {
                        panel: "C".into(),
                        axis: MirrorAxis::X,
                    },
                ),
                (
                    "linked_move",
                    Command::MovePoints {
                        panel: "C".into(),
                        points: vec![1, 2],
                        delta: DVec2::new(0.01, 0.0),
                    },
                ),
                ("unlink", Command::UnlinkMirror { panel: "C".into() }),
            ] {
                let prev = t2.clone();
                apply_recorded(&mut t2, &mut h2, cmd).unwrap();
                assert_eq!(t2.inactive_seams, before.inactive_seams, "h13d_{label}");
                assert_eq!(t2.seam_folds, before.seam_folds, "h13d_{label}");
                assert_eq!(t2.seam_zippers, before.seam_zippers, "h13d_{label}");
                assert_eq!(t2.seam_tears, before.seam_tears, "h13d_{label}");
                assert_eq!(t2.seam_strengths, before.seam_strengths, "h13d_{label}");
                assert_undo_redo(&format!("h13d_{label}"), &prev, &t2, &mut h2);
            }
        }

        // H13e: MergeAlongSeam (with boundary-collision rename) & Unfold
        {
            let mut t = rich_stack_template();
            draft_rect(&mut t, "H_ext", 0.20, 0.30, 0.0, -0.30);
            t.seams.push(SeamSpec {
                id: "s_merge".into(),
                a: edge_ref("H_ext", "edge_2", [0.0, 1.0], false),
                b: edge_ref("H", "edge_4", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t.seam_folds.insert(
                "s_merge".into(),
                SeamFold {
                    angle: 110.0,
                    strength: 1.0,
                },
            );
            t.compile().unwrap();
            let before_merge = t.clone();
            let mut history = History::default();
            apply_recorded(
                &mut t,
                &mut history,
                Command::MergeAlongSeam {
                    seam: "s_merge".into(),
                },
            )
            .unwrap();
            assert!(!t.seam_folds.contains_key("s_merge"));
            let s_ha = t.seams.iter().find(|s| s.id == "s_ha").unwrap();
            assert_eq!(s_ha.a.panel, "H_ext");
            assert_eq!(s_ha.a.edge.as_deref(), Some("edge_2_2"));
            assert_eq!(t.inactive_seams, before_merge.inactive_seams);
            assert_eq!(t.seam_zippers, before_merge.seam_zippers);
            assert_eq!(t.seam_tears, before_merge.seam_tears);
            assert_eq!(t.seam_strengths, before_merge.seam_strengths);
            assert_eq!(t.seam_folds.len(), 4);
            assert_undo_redo("h13e_merge", &before_merge, &t, &mut history);

            // Unfold across unsewn H.edge_4
            let mut tu = rich_stack_template();
            let before_unfold = tu.clone();
            let mut hu = History::default();
            apply_recorded(
                &mut tu,
                &mut hu,
                Command::Unfold {
                    panel: "H".into(),
                    edge: "edge_4".into(),
                },
            )
            .unwrap();
            assert_eq!(tu.inactive_seams, before_unfold.inactive_seams);
            assert_eq!(tu.seam_folds, before_unfold.seam_folds);
            assert_eq!(tu.seam_zippers, before_unfold.seam_zippers);
            assert_eq!(tu.seam_tears, before_unfold.seam_tears);
            assert_eq!(tu.seam_strengths, before_unfold.seam_strengths);
            assert_undo_redo("h13e_unfold", &before_unfold, &tu, &mut hu);
        }

        // H13f: RemoveSeam, RemoveSeams, RemovePanel, RemovePanels, prepare_deactivate_edit
        {
            for (label, cmd, gone_ids) in [
                (
                    "remove_seam",
                    Command::RemoveSeam {
                        seam: "s_hc_sub".into(),
                    },
                    vec!["s_hc_sub"],
                ),
                (
                    "remove_seams",
                    Command::RemoveSeams {
                        seams: vec!["s_hb_inact".into(), "s_ha_dup_inact".into()],
                    },
                    vec!["s_hb_inact", "s_ha_dup_inact"],
                ),
                (
                    "remove_panel",
                    Command::RemovePanel { panel: "C".into() },
                    vec!["s_hc_sub"],
                ),
                (
                    "remove_panels",
                    Command::RemovePanels {
                        panels: vec!["B".into(), "C".into()],
                    },
                    vec!["s_hb_inact", "s_hc_sub"],
                ),
            ] {
                let mut t = rich_stack_template();
                let before = t.clone();
                let mut history = History::default();
                apply_recorded(&mut t, &mut history, cmd).unwrap();
                for gone in &gone_ids {
                    assert!(!t.inactive_seams.contains(*gone), "h13f_{label}: {gone}");
                    assert!(!t.seam_folds.contains_key(*gone), "h13f_{label}: {gone}");
                    assert!(!t.seam_zippers.contains_key(*gone), "h13f_{label}: {gone}");
                    assert!(!t.seam_tears.contains_key(*gone), "h13f_{label}: {gone}");
                    assert!(
                        !t.seam_strengths.contains_key(*gone),
                        "h13f_{label}: {gone}"
                    );
                }
                // Surviving s_ha always retains its fold & strength
                assert_eq!(t.seam_folds.get("s_ha"), before.seam_folds.get("s_ha"));
                assert_eq!(
                    t.seam_strengths.get("s_ha"),
                    before.seam_strengths.get("s_ha")
                );
                assert_undo_redo(&format!("h13f_{label}"), &before, &t, &mut history);
            }

            // prepare_deactivate_edit toggle + undo/redo
            let t = rich_stack_template();
            let compiled = t.compile().unwrap();
            let mut history = History::default();
            let (deact, _) = authoring::prepare_deactivate_edit(
                &t,
                &compiled,
                &compiled.initial_state,
                &["B".into()],
                true,
                true,
            )
            .unwrap();
            history.record_named(t.clone(), "Deactivate piece");
            assert_eq!(deact.template.inactive_seams, t.inactive_seams);
            assert_eq!(deact.template.seam_folds, t.seam_folds);
            assert_eq!(deact.template.seam_zippers, t.seam_zippers);
            assert_eq!(deact.template.seam_tears, t.seam_tears);
            assert_eq!(deact.template.seam_strengths, t.seam_strengths);
            assert_undo_redo("h13f_deactivate", &t, &deact.template, &mut history);

            let (react, _) = authoring::prepare_deactivate_edit(
                &deact.template,
                &deact.garment,
                &deact.garment.initial_state,
                &["B".into()],
                false,
                true,
            )
            .unwrap();
            history.record_named(deact.template.clone(), "Activate piece");
            assert_eq!(react.template.inactive_seams, t.inactive_seams);
            assert_eq!(react.template.seam_folds, t.seam_folds);
            assert_eq!(react.template.seam_zippers, t.seam_zippers);
            assert_eq!(react.template.seam_tears, t.seam_tears);
            assert_eq!(react.template.seam_strengths, t.seam_strengths);
            assert_undo_redo(
                "h13f_reactivate",
                &deact.template,
                &react.template,
                &mut history,
            );
        }
    }
}
