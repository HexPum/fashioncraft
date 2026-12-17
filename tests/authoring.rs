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

            // Create a new panel and colliding seam_2 on the board while panel_3 is archived.
            // Under fix2 Item 3, Command::Polygon skips archived panel_3 and allocates panel_4;
            // seam_2 still collides and is renamed to seam_3 on restore.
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
            assert!(t.panels.iter().any(|p| p.id == "panel_4"));
            apply_recorded(
                &mut t,
                &mut history,
                Command::Sew {
                    a: edge_ref("panel_2", "edge_2", [0.0, 1.0], false),
                    b: edge_ref("panel_4", "edge_4", [0.0, 1.0], false),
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

            // Also verify pre-fix2 legacy panel+seam collision (panel_3 already occupied on board
            // when loaded from a pre-fix2 file) still renames restored panel_3 -> panel_4 and
            // seam_2 -> seam_3 with all 5 archived settings preserved.
            {
                let mut legacy = t.clone();
                legacy
                    .panels
                    .iter_mut()
                    .find(|p| p.id == "panel_4")
                    .unwrap()
                    .id = "panel_3".into();
                legacy
                    .seams
                    .iter_mut()
                    .find(|s| s.id == "seam_2")
                    .unwrap()
                    .b
                    .panel = "panel_3".into();
                let legacy_restored =
                    authoring::apply(&legacy, Command::RestoreArchived { id: aid.clone() })
                        .unwrap()
                        .template;
                assert!(legacy_restored.panels.iter().any(|p| p.id == "panel_4"));
                assert!(legacy_restored.seams.iter().any(|s| s.id == "seam_3"));
                assert!(legacy_restored.inactive_seams.contains("seam_3"));
                assert_eq!(
                    legacy_restored.seam_folds.get("seam_3"),
                    Some(&SeamFold {
                        angle: 55.0,
                        strength: 2.0
                    })
                );
                assert_eq!(
                    legacy_restored.seam_tears.get("seam_3"),
                    Some(&vec![[0.2, 0.4]])
                );
                assert_eq!(
                    legacy_restored.seam_zippers.get("seam_3"),
                    Some(&SeamZipper {
                        closed: 0.5,
                        width_m: 0.009
                    })
                );
                assert_eq!(legacy_restored.seam_strengths.get("seam_3"), Some(&333.0));
            }

            let before_restore = t.clone();
            apply_recorded(&mut t, &mut history, Command::RestoreArchived { id: aid }).unwrap();
            assert!(t.panels.iter().any(|p| p.id == "panel_3"));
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

mod track_a_fix2_archive_ids {
    use fashioncraft::{
        authoring::{self, Command, History, SpreadSide, clipboard::PatternClipboard},
        fcraft,
        fitting::FittingProject,
        garment::{
            dxf_aama::{self, Dialect, ReadOptions, Units, WriteOptions, template::PieceOptions},
            dxf_import,
            meshing::MeshingSettings,
            presets::GarmentKind,
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
            shapes::{BooleanOp, MirrorAxis, Primitive},
            shapes2d::{InternalShapeKind, Spiral},
            svg_import,
            template::{GarmentTemplate, SeamFold, SeamZipper},
        },
        pattern_import,
    };
    use glam::{DVec2, DVec3};
    use std::path::PathBuf;

    fn run(t: &GarmentTemplate, cmd: Command) -> GarmentTemplate {
        authoring::apply(t, cmd)
            .unwrap_or_else(|e| panic!("command failed: {e}"))
            .template
    }

    fn make_v2_archive_fixture(partner_id: &str) -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        let fabric = t.fabrics[0].id.clone();
        t.panels.clear();
        t.seams.clear();
        t.version = 2;

        let rect = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.20),
            DVec2::new(0.0, 0.20),
        ];
        for (i, (id, name)) in [
            ("P0", "ArchivedHost"),
            (partner_id, "Partner"),
            ("P2", "Unrelated"),
        ]
        .into_iter()
        .enumerate()
        {
            t = run(
                &t,
                Command::Polygon {
                    points: rect.clone(),
                    tangents: vec![DVec2::ZERO; 4],
                    meshing: MeshingSettings::default(),
                    fabric: fabric.clone(),
                    replace: false,
                },
            );
            let p = t.panels.last_mut().unwrap();
            p.id = id.into();
            p.name = name.into();
            p.layout_2d = Some(DVec2::new(i as f64 * 0.40, 0.0));
            p.placement.translation.x = i as f64 * 0.40;
        }
        // Give P2 an open vertical line_1 at x=0.10 and a closed shape_1 at (0.05, 0.10).
        t = run(
            &t,
            Command::InternalLine {
                panel: "P2".into(),
                points: vec![DVec2::new(0.10, 0.02), DVec2::new(0.10, 0.18)],
                tangents: vec![DVec2::ZERO; 2],
            },
        );
        t = run(
            &t,
            Command::InternalShape {
                panel: "P2".into(),
                kind: InternalShapeKind::Rectangle,
                center: DVec2::new(0.05, 0.10),
                size: DVec2::new(0.05, 0.05),
                count: 1,
                interval_m: 0.0,
                angle_degrees: 0.0,
            },
        );
        t.seams.push(SeamSpec {
            id: "s_cross".into(),
            a: BoundaryRef {
                panel: "P0".into(),
                side: Side::Top,
                edge: Some("edge_1".into()),
                range: [0.0, 1.0],
                reversed: false,
            },
            b: BoundaryRef {
                panel: partner_id.into(),
                side: Side::Top,
                edge: Some("edge_1".into()),
                range: [0.0, 1.0],
                reversed: false,
            },
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![[0.25, 0.25]],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.seam_folds.insert(
            "s_cross".into(),
            SeamFold {
                angle: 120.0,
                strength: 2.0,
            },
        );
        t.seam_zippers.insert(
            "s_cross".into(),
            SeamZipper {
                closed: 0.6,
                width_m: 0.01,
            },
        );
        t.seam_tears.insert("s_cross".into(), vec![[0.1, 0.3]]);
        t.seam_strengths.insert("s_cross".into(), 240.0);
        t.inactive_seams.insert("s_cross".into());
        t.compile().expect("fixture must compile");
        t
    }

    fn assert_orphan_dropped_cleanly(label: &str, t: &GarmentTemplate, forbidden_id: &str) {
        assert!(
            !t.panels.iter().any(|p| p.id == forbidden_id),
            "{label}: forbidden archived partner ID {forbidden_id} must not be reused"
        );
        let aid = t.archive[0].id.clone();
        let restored = run(t, Command::RestoreArchived { id: aid });
        assert!(
            !restored
                .seams
                .iter()
                .any(|s| s.id == "s_cross" || s.references().any(|r| r.panel == "P0")),
            "{label}: orphaned crossing seam must be dropped on restore, got {:?}",
            restored.seams
        );
        assert!(
            !restored.seam_folds.contains_key("s_cross")
                && !restored.seam_zippers.contains_key("s_cross")
                && !restored.seam_tears.contains_key("s_cross")
                && !restored.seam_strengths.contains_key("s_cross")
                && !restored.inactive_seams.contains("s_cross"),
            "{label}: orphaned crossing seam settings must not leak"
        );
        restored.compile().expect("restored template must compile");
    }

    #[test]
    fn fix2_h11_copy_clone_allocators_skip_archived_partner_id() {
        let base = make_v2_archive_fixture("panel_1");
        let clip_p2 = PatternClipboard::capture(&base, &["P2".into()]).unwrap();
        let archived = run(
            &base,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        let deleted = run(
            &archived,
            Command::RemovePanel {
                panel: "panel_1".into(),
            },
        );

        let h11a = run(&deleted, Command::Duplicate { panel: "P2".into() });
        assert_orphan_dropped_cleanly("H11a_Duplicate", &h11a, "panel_1");

        let h11b = run(
            &deleted,
            Command::Paste {
                clipboard: clip_p2,
                center: DVec2::new(1.0, 0.2),
            },
        );
        assert_orphan_dropped_cleanly("H11b_Paste", &h11b, "panel_1");

        let h11c = run(
            &deleted,
            Command::Mirror {
                panel: "P2".into(),
                axis: MirrorAxis::X,
                copy_side: Some(1),
            },
        );
        assert_orphan_dropped_cleanly("H11c_MirrorCopy", &h11c, "panel_1");

        let h11d = run(
            &deleted,
            Command::LinkedMirror {
                panel: "P2".into(),
                axis: MirrorAxis::X,
            },
        );
        assert_orphan_dropped_cleanly("H11d_LinkedMirror", &h11d, "panel_1");
    }

    #[test]
    fn fix2_h12_drafting_and_topology_commands_skip_archived_partner_id() {
        let base = make_v2_archive_fixture("panel_1");
        let fabric = base.fabrics[0].id.clone();
        let archived = run(
            &base,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        let deleted = run(
            &archived,
            Command::RemovePanel {
                panel: "panel_1".into(),
            },
        );
        let rect_0_20 = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.20),
            DVec2::new(0.0, 0.20),
        ];

        // H12a: Polygon add
        let h12a = run(
            &deleted,
            Command::Polygon {
                points: rect_0_20.clone(),
                tangents: vec![DVec2::ZERO; 4],
                meshing: MeshingSettings::default(),
                fabric: fabric.clone(),
                replace: false,
            },
        );
        assert_orphan_dropped_cleanly("H12a_Polygon", &h12a, "panel_1");

        // H12b: Primitive add
        let h12b = run(
            &deleted,
            Command::Primitive {
                kind: Primitive::Rectangle,
                origin: DVec2::new(1.2, 0.0),
                size: DVec2::splat(0.20),
                sweep_degrees: 180.0,
                meshing: MeshingSettings::default(),
                fabric: fabric.clone(),
                replace: false,
            },
        );
        assert_orphan_dropped_cleanly("H12b_Primitive", &h12b, "panel_1");

        // H12c: Freehand
        let h12c = run(
            &deleted,
            Command::Freehand {
                samples: vec![
                    DVec2::new(1.2, 0.0),
                    DVec2::new(1.4, 0.0),
                    DVec2::new(1.4, 0.2),
                    DVec2::new(1.2, 0.2),
                    DVec2::new(1.2, 0.0),
                ],
                tolerance_m: 0.002,
                meshing: MeshingSettings::default(),
                fabric: fabric.clone(),
            },
        );
        assert_orphan_dropped_cleanly("H12c_Freehand", &h12c, "panel_1");

        // H12d: Ruffle
        let h12d = run(
            &deleted,
            Command::Ruffle {
                panel: "P2".into(),
                line: "line_1".into(),
                width: 0.04,
                ratio: 1.5,
            },
        );
        assert_orphan_dropped_cleanly("H12d_Ruffle", &h12d, "panel_1");

        // H12e: Spiral
        let h12e = run(
            &deleted,
            Command::Spiral {
                spiral: Spiral {
                    radius_m: 0.06,
                    inner_length_m: 0.25,
                    inner_width_m: 0.03,
                    outer_width_m: 0.03,
                    offset_m: 0.06,
                    clockwise: true,
                },
                origin: DVec2::new(1.5, 0.0),
                meshing: MeshingSettings::default(),
                fabric: fabric.clone(),
            },
        );
        assert_orphan_dropped_cleanly("H12e_Spiral", &h12e, "panel_1");

        // H12f: CloneShapeAsPanel
        let h12f = run(
            &deleted,
            Command::CloneShapeAsPanel {
                panel: "P2".into(),
                line: "shape_1".into(),
                origin: DVec2::new(1.6, 0.0),
            },
        );
        assert_orphan_dropped_cleanly("H12f_CloneShape", &h12f, "panel_1");

        // H12g: RemovePanels + CutAndSew
        let del_multi = run(
            &archived,
            Command::RemovePanels {
                panels: vec!["panel_1".into()],
            },
        );
        let h12g = run(
            &del_multi,
            Command::CutAndSew {
                panel: "P2".into(),
                line: "line_1".into(),
            },
        );
        assert_orphan_dropped_cleanly("H12g_CutAndSew", &h12g, "panel_1");

        // H12h: Polygon replace=true and Primitive replace=true directly after ArchivePanels
        let h12h_poly = run(
            &archived,
            Command::Polygon {
                points: rect_0_20,
                tangents: vec![DVec2::ZERO; 4],
                meshing: MeshingSettings::default(),
                fabric: fabric.clone(),
                replace: true,
            },
        );
        assert_orphan_dropped_cleanly("H12h_PolygonReplace", &h12h_poly, "panel_1");

        let h12h_prim = run(
            &archived,
            Command::Primitive {
                kind: Primitive::Rectangle,
                origin: DVec2::new(0.0, 0.0),
                size: DVec2::splat(0.20),
                sweep_degrees: 180.0,
                meshing: MeshingSettings::default(),
                fabric: fabric.clone(),
                replace: true,
            },
        );
        assert_orphan_dropped_cleanly("H12h_PrimitiveReplace", &h12h_prim, "panel_1");

        // H12i: Boolean 2-island split
        {
            let mut tb = deleted.clone();
            // Clear internal lines on P2 so Boolean accepts it.
            tb.panels
                .iter_mut()
                .find(|p| p.id == "P2")
                .unwrap()
                .polygon
                .as_mut()
                .unwrap()
                .lines
                .clear();
            tb = run(
                &tb,
                Command::Primitive {
                    kind: Primitive::Rectangle,
                    origin: DVec2::new(0.88, -0.05),
                    size: DVec2::new(0.04, 0.30),
                    sweep_degrees: 180.0,
                    meshing: MeshingSettings::default(),
                    fabric: fabric.clone(),
                    replace: false,
                },
            );
            let cutter_id = tb.panels.last().unwrap().id.clone();
            let h12i = run(
                &tb,
                Command::Boolean {
                    a: "P2".into(),
                    b: cutter_id,
                    op: BooleanOp::Difference,
                    keep_tool: false,
                },
            );
            assert!(h12i.panels.len() >= 2, "H12i must produce 2 islands");
            assert_orphan_dropped_cleanly("H12i_BooleanSplit", &h12i, "panel_1");
        }

        // H12j: SlashSpread -> Unfold -> Duplicate
        {
            let t1 = run(
                &deleted,
                Command::SlashSpread {
                    panel: "P2".into(),
                    line: "line_1".into(),
                    degrees: 15.0,
                    side: SpreadSide::Right,
                },
            );
            let t2 = run(
                &t1,
                Command::Unfold {
                    panel: "P2".into(),
                    edge: "edge_4".into(),
                },
            );
            let h12j = run(&t2, Command::Duplicate { panel: "P2".into() });
            assert_orphan_dropped_cleanly("H12j_SlashUnfoldDup", &h12j, "panel_1");
        }
    }

    #[test]
    fn fix2_h13_importers_skip_archived_partner_ids() {
        // H13a: Plain ASCII DXF -> must allocate dxf_2, never dxf_1
        {
            let base = make_v2_archive_fixture("dxf_1");
            let archived = run(
                &base,
                Command::ArchivePanels {
                    panels: vec!["P0".into()],
                },
            );
            let deleted = run(
                &archived,
                Command::RemovePanel {
                    panel: "dxf_1".into(),
                },
            );
            let dxf_text = "\
0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n\
10\n0.0\n20\n0.0\n\
10\n200.0\n20\n0.0\n\
10\n200.0\n20\n200.0\n\
10\n0.0\n20\n200.0\n\
0\nENDSEC\n0\nEOF\n";
            let dxf = dxf_import::read_ascii(
                dxf_text,
                dxf_import::Options {
                    metres_per_unit: Some(0.001),
                    ..Default::default()
                },
            )
            .unwrap();
            let fabric = deleted.fabrics[0].id.clone();
            let prep = pattern_import::prepare(
                &deleted,
                &dxf,
                &[0],
                &fabric,
                MeshingSettings::default(),
                DVec3::new(1.0, 1.5, 0.4),
            )
            .unwrap()
            .template;
            assert!(
                prep.panels.iter().any(|p| p.id == "dxf_2"),
                "H13a must allocate dxf_2, got {:?}",
                prep.panels.iter().map(|p| &p.id).collect::<Vec<_>>()
            );
            assert_orphan_dropped_cleanly("H13a_DxfImport", &prep, "dxf_1");
        }

        // H13b: SVG -> must allocate svg_2, never svg_1
        {
            let base = make_v2_archive_fixture("svg_1");
            let archived = run(
                &base,
                Command::ArchivePanels {
                    panels: vec!["P0".into()],
                },
            );
            let deleted = run(
                &archived,
                Command::RemovePanel {
                    panel: "svg_1".into(),
                },
            );
            let svg_text = r#"<svg xmlns="http://www.w3.org/2000/svg" width="300mm" height="300mm" viewBox="0 0 300 300"><polygon points="0,0 200,0 200,200 0,200"/></svg>"#;
            let svg = svg_import::read_svg(svg_text, svg_import::Options::default()).unwrap();
            let fabric = deleted.fabrics[0].id.clone();
            let prep = svg_import::prepare(
                &deleted,
                &svg,
                &[0],
                &fabric,
                MeshingSettings::default(),
                DVec3::new(1.0, 1.5, 0.4),
            )
            .unwrap()
            .template;
            assert!(
                prep.panels.iter().any(|p| p.id == "svg_2"),
                "H13b must allocate svg_2, got {:?}",
                prep.panels.iter().map(|p| &p.id).collect::<Vec<_>>()
            );
            assert_orphan_dropped_cleanly("H13b_SvgImport", &prep, "svg_1");
        }

        // H13c: DXF-AAMA -> must allocate dxf_2, never dxf_1
        {
            let base = make_v2_archive_fixture("dxf_1");
            let mut single = base.clone();
            single.panels.retain(|p| p.id == "P2");
            single.seams.clear();
            single.seam_folds.clear();
            single.seam_zippers.clear();
            single.seam_tears.clear();
            single.seam_strengths.clear();
            single.inactive_seams.clear();
            let pieces = dxf_aama::template::pieces(&single, &PieceOptions::default()).unwrap();
            let bytes = dxf_aama::write(
                &pieces,
                &WriteOptions {
                    dialect: Dialect::Aama,
                    units: Units::Millimetres,
                    ..WriteOptions::default()
                },
            )
            .unwrap();
            let aama_text = String::from_utf8(bytes).unwrap();
            let aama_file = dxf_aama::read(&aama_text, ReadOptions::default()).unwrap();

            let archived = run(
                &base,
                Command::ArchivePanels {
                    panels: vec!["P0".into()],
                },
            );
            let deleted = run(
                &archived,
                Command::RemovePanel {
                    panel: "dxf_1".into(),
                },
            );
            let fabric = deleted.fabrics[0].id.clone();
            let prep = dxf_aama::template::prepare(
                &deleted,
                &aama_file,
                &[0],
                &fabric,
                MeshingSettings::default(),
                DVec3::new(1.0, 1.5, 0.4),
            )
            .unwrap()
            .template;
            assert!(
                prep.panels.iter().any(|p| p.id == "dxf_2"),
                "H13c must allocate dxf_2, got {:?}",
                prep.panels.iter().map(|p| &p.id).collect::<Vec<_>>()
            );
            assert_orphan_dropped_cleanly("H13c_DxfAamaImport", &prep, "dxf_1");
        }
    }

    #[test]
    fn fix2_h14_multiple_archives_preserve_own_and_partner_ids() {
        // H14a: Solo archive ID reservation
        {
            let base = make_v2_archive_fixture("panel_1");
            let a = run(
                &base,
                Command::ArchivePanels {
                    panels: vec!["panel_1".into()],
                },
            );
            let dup = run(&a, Command::Duplicate { panel: "P2".into() });
            assert!(
                !dup.panels.iter().any(|p| p.id == "panel_1"),
                "H14a Duplicate must not steal archived panel_1 ID"
            );
            let aid = dup.archive[0].id.clone();
            let rest = run(&dup, Command::RestoreArchived { id: aid });
            let partner = rest.panels.iter().find(|p| p.id == "panel_1").unwrap();
            assert_eq!(partner.name, "Partner");
        }

        // H14b: Two separate archives sharing crossing seam s_cross
        {
            let base = make_v2_archive_fixture("panel_1");
            let t1 = run(
                &base,
                Command::ArchivePanels {
                    panels: vec!["P0".into()],
                },
            );
            let a0 = t1.archive[0].id.clone();
            let t2 = run(
                &t1,
                Command::ArchivePanels {
                    panels: vec!["panel_1".into()],
                },
            );
            let a1 = t2.archive[1].id.clone();
            let dup = run(&t2, Command::Duplicate { panel: "P2".into() });
            assert!(
                !dup.panels.iter().any(|p| p.id == "panel_1"),
                "H14b Duplicate must allocate panel_2, not panel_1"
            );

            // Order 1: Restore a1 (panel_1) then a0 (P0) -> reconnects to real Partner!
            let o1 = run(&dup, Command::RestoreArchived { id: a1.clone() });
            let o1 = run(&o1, Command::RestoreArchived { id: a0.clone() });
            let s = o1
                .seams
                .iter()
                .find(|s| s.id == "s_cross")
                .expect("H14b Order 1 must reconnect s_cross to real Partner");
            let b_panel = o1.panels.iter().find(|p| p.id == s.b.panel).unwrap();
            assert_eq!(b_panel.name, "Partner");

            // Order 2: Restore a0 (P0) then a1 (panel_1) -> must NEVER sew to Unrelated copy!
            let o2 = run(&dup, Command::RestoreArchived { id: a0 });
            let o2 = run(&o2, Command::RestoreArchived { id: a1 });
            for s in &o2.seams {
                for r in s.references() {
                    let p = o2.panels.iter().find(|p| p.id == r.panel).unwrap();
                    assert_ne!(
                        p.name, "Unrelated copy",
                        "H14b Order 2 must never sew P0 to Unrelated copy"
                    );
                }
            }
        }
    }

    #[test]
    fn fix2_h15_save_reload_json_fcraft_and_history_undo_redo() {
        let base = make_v2_archive_fixture("panel_1");
        let mannequin =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
        let mut proj = FittingProject::basic(GarmentKind::Tshirt, 0, mannequin);
        proj.template = base.clone();

        let mut history = History::default();
        let mut snaps = vec![base.clone()];
        let mut curr = base;

        let apply_step = |curr: &mut GarmentTemplate,
                          history: &mut History,
                          snaps: &mut Vec<GarmentTemplate>,
                          cmd: Command| {
            let ed = authoring::apply(curr, cmd).unwrap();
            history.record_named(curr.clone(), "step");
            *curr = ed.template;
            snaps.push(curr.clone());
        };
        apply_step(
            &mut curr,
            &mut history,
            &mut snaps,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        apply_step(
            &mut curr,
            &mut history,
            &mut snaps,
            Command::RemovePanel {
                panel: "panel_1".into(),
            },
        );

        // Round-trip via JSON and .fcraft BEFORE Duplicate
        let json_rt: GarmentTemplate =
            serde_json::from_str(&serde_json::to_string(&curr).unwrap()).unwrap();
        let dup_json = run(&json_rt, Command::Duplicate { panel: "P2".into() });
        assert_orphan_dropped_cleanly("H15_JsonReload", &dup_json, "panel_1");

        let tmp = tempfile::tempdir().unwrap();
        let fc_path = tmp.path().join("archived.fcraft");
        proj.template = curr.clone();
        fcraft::save(&proj, &fc_path).unwrap();
        let loaded = fcraft::open(&fc_path).unwrap().project.template;
        let dup_fc = run(&loaded, Command::Duplicate { panel: "P2".into() });
        assert_orphan_dropped_cleanly("H15_FcraftReload", &dup_fc, "panel_1");

        // Continue live history through Duplicate -> RestoreArchived, then full Undo/Redo walk.
        apply_step(
            &mut curr,
            &mut history,
            &mut snaps,
            Command::Duplicate { panel: "P2".into() },
        );
        assert!(!curr.panels.iter().any(|p| p.id == "panel_1"));
        let aid = curr.archive[0].id.clone();
        apply_step(
            &mut curr,
            &mut history,
            &mut snaps,
            Command::RestoreArchived { id: aid },
        );
        assert!(curr.seams.is_empty());

        for expected in snaps.iter().rev().skip(1) {
            let prev = history.restore(&curr, false).unwrap();
            curr = prev.template;
            curr.compile().unwrap();
            assert_eq!(
                serde_json::to_vec(&curr).unwrap(),
                serde_json::to_vec(expected).unwrap()
            );
        }
        for expected in snaps.iter().skip(1) {
            let next = history.restore(&curr, true).unwrap();
            curr = next.template;
            curr.compile().unwrap();
            assert_eq!(
                serde_json::to_vec(&curr).unwrap(),
                serde_json::to_vec(expected).unwrap()
            );
        }
    }

    #[test]
    fn fix2_h16_pre_fix2_legacy_reused_id_never_traps_archive() {
        // Construct exact pre-fix2 legacy JSON where panel_1 was deleted and reused by a
        // 0.35 m x 0.20 m piece while archive[0].seams[0] has active s_cross (allow_ease=false).
        let mut base = make_v2_archive_fixture("panel_1");
        base.seams[0].allow_ease = false;
        base.inactive_seams.clear();
        let archived = run(
            &base,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        let mut legacy = run(
            &archived,
            Command::RemovePanel {
                panel: "panel_1".into(),
            },
        );
        let fabric = legacy.fabrics[0].id.clone();
        legacy = run(
            &legacy,
            Command::Primitive {
                kind: Primitive::Rectangle,
                origin: DVec2::new(1.2, 0.0),
                size: DVec2::new(0.35, 0.20),
                sweep_degrees: 180.0,
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        );
        // Force the pre-fix2 reused ID "panel_1" onto the newly created incompatible piece.
        legacy.panels.last_mut().unwrap().id = "panel_1".into();
        let legacy_json = serde_json::to_string(&legacy).unwrap();
        let loaded: GarmentTemplate = serde_json::from_str(&legacy_json).unwrap();
        let aid = loaded.archive[0].id.clone();
        let restored = authoring::apply(&loaded, Command::RestoreArchived { id: aid })
            .expect("H16: RestoreArchived must never permanently trap archived pieces")
            .template;
        assert!(restored.archive.is_empty());
        assert!(restored.panels.iter().any(|p| p.id == "P0"));
        assert!(
            restored.seams.is_empty(),
            "H16: incompatible stale crossing seam must be dropped cleanly"
        );
        assert!(
            restored.seam_folds.is_empty()
                && restored.seam_zippers.is_empty()
                && restored.seam_tears.is_empty()
                && restored.seam_strengths.is_empty()
                && restored.inactive_seams.is_empty(),
            "H16: dropped seam settings must not leak"
        );
        restored.compile().unwrap();
    }
}

mod track_a_fix2_partner_mirror {
    use fashioncraft::{
        authoring::{self, Command, History, SpreadSide},
        fcraft,
        fitting::FittingProject,
        garment::{
            CompiledGarment,
            meshing::MeshingSettings,
            presets::GarmentKind,
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
            shapes::MirrorAxis,
            shapes2d::InternalShapeKind,
            template::{GarmentTemplate, SeamFold, SeamZipper},
        },
        gltf_export::front_triangles,
        weld::{Welded, weld},
    };
    use glam::DVec2;
    use std::{collections::HashMap, path::PathBuf};

    fn run(t: &GarmentTemplate, cmd: Command) -> GarmentTemplate {
        authoring::apply(t, cmd)
            .unwrap_or_else(|e| panic!("command failed: {e}"))
            .template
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

    fn seam_uvs_on_panel(g: &CompiledGarment, seam_id: &str, panel_id: &str) -> Vec<DVec2> {
        let pr = g.panels.iter().find(|p| p.id == panel_id).unwrap();
        let cs = g.seams.iter().find(|s| s.id == seam_id).unwrap();
        cs.samples
            .iter()
            .map(|samp| {
                let mut uv = DVec2::ZERO;
                let mut wsum = 0.0;
                for &(v, w) in &samp.point.terms {
                    if pr.vertices.contains(&v) {
                        uv += g.mesh.uv[v] * w.abs();
                        wsum += w.abs();
                    }
                }
                uv / wsum
            })
            .collect()
    }

    fn open_boundary_max_degree(w: &Welded) -> usize {
        let mut uses: HashMap<(usize, usize), usize> = HashMap::new();
        for list in &w.triangles {
            for t in list {
                for i in 0..3 {
                    let (a, b) = (w.group[t[i]], w.group[t[(i + 1) % 3]]);
                    *uses.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
        }
        let mut deg: HashMap<usize, usize> = HashMap::new();
        for ((a, b), u) in uses {
            if u == 1 {
                *deg.entry(a).or_default() += 1;
                *deg.entry(b).or_default() += 1;
            }
        }
        deg.values().copied().max().unwrap_or(0)
    }

    fn max_uv_diff(a: &[DVec2], b: &[DVec2]) -> f64 {
        assert_eq!(a.len(), b.len(), "sample counts must match");
        a.iter()
            .zip(b)
            .map(|(u, v)| u.distance(*v))
            .fold(0.0f64, f64::max)
    }

    fn two_v2_panels(p0_w: f64, b_w: f64) -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        let fabric = t.fabrics[0].id.clone();
        t.panels.clear();
        t.seams.clear();
        t.version = 2;
        for (i, (id, w)) in [("P0", p0_w), ("B", b_w)].into_iter().enumerate() {
            t = run(
                &t,
                Command::Polygon {
                    points: vec![
                        DVec2::new(0.0, 0.0),
                        DVec2::new(w, 0.0),
                        DVec2::new(w, 0.20),
                        DVec2::new(0.0, 0.20),
                    ],
                    tangents: vec![DVec2::ZERO; 4],
                    meshing: MeshingSettings::default(),
                    fabric: fabric.clone(),
                    replace: false,
                },
            );
            let p = t.panels.last_mut().unwrap();
            p.id = id.into();
            p.name = id.into();
            p.layout_2d = Some(DVec2::new(i as f64 * 0.40, 0.0));
            p.placement.translation.x = i as f64 * 0.40;
        }
        t
    }

    #[test]
    fn fix2_h17_mirror_x_and_y_on_surviving_partner_outer_edge_straight_and_curved() {
        for curved in [false, true] {
            for axis in [MirrorAxis::X, MirrorAxis::Y] {
                let mut t = two_v2_panels(0.20, 0.20);
                if curved {
                    let b_poly = t.panels[1].polygon.as_mut().unwrap();
                    b_poly.curves.insert(
                        "edge_1".into(),
                        [DVec2::new(0.02, -0.08), DVec2::new(0.19, -0.005)],
                    );
                    let len = authoring::edge_length(b_poly, "edge_1").unwrap();
                    let w = 0.3 * len;
                    let p0_poly = t.panels[0].polygon.as_mut().unwrap();
                    p0_poly.points[1].x = w;
                    p0_poly.points[2].x = w;
                    t.panels[0].pattern.width = w;
                }
                t.seams.push(SeamSpec {
                    id: "s_ab".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                    b: edge_ref("B", "edge_1", [0.1, 0.4], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: if curved {
                        vec![[0.25, 0.25]]
                    } else {
                        vec![[0.25, 0.6]]
                    },
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: !curved,
                });
                t.seam_zippers.insert(
                    "s_ab".into(),
                    SeamZipper {
                        closed: 0.75,
                        width_m: 0.01,
                    },
                );
                t.seam_tears.insert("s_ab".into(), vec![[0.20, 0.45]]);
                t.seam_folds.insert(
                    "s_ab".into(),
                    SeamFold {
                        angle: 110.0,
                        strength: 2.0,
                    },
                );
                t.seam_strengths.insert("s_ab".into(), 310.0);
                t.compile().expect("initial H17 template must compile");

                // Active-mirror control
                let ed_ctrl = authoring::apply(
                    &t,
                    Command::Mirror {
                        panel: "B".into(),
                        axis,
                        copy_side: None,
                    },
                )
                .unwrap();

                // Archive P0 -> Mirror B -> Restore P0
                let archived = run(
                    &t,
                    Command::ArchivePanels {
                        panels: vec!["P0".into()],
                    },
                );
                let mirrored = run(
                    &archived,
                    Command::Mirror {
                        panel: "B".into(),
                        axis,
                        copy_side: None,
                    },
                );
                let aid = mirrored.archive[0].id.clone();
                let ed_rest =
                    authoring::apply(&mirrored, Command::RestoreArchived { id: aid }).unwrap();

                let s = ed_rest
                    .template
                    .seams
                    .iter()
                    .find(|s| s.id == "s_ab")
                    .expect("s_ab must be restored");
                assert!(
                    (s.b.range[0] - 0.6).abs() < 1e-12
                        && (s.b.range[1] - 0.9).abs() < 1e-12
                        && s.b.reversed,
                    "H17(curved={curved},axis={axis:?}): expected b.range=[0.6,0.9] reversed=true, got {:?}",
                    s.b
                );
                assert_eq!(ed_rest.template.seam_zippers, ed_ctrl.template.seam_zippers);
                assert_eq!(ed_rest.template.seam_tears, ed_ctrl.template.seam_tears);
                assert_eq!(ed_rest.template.seam_folds, ed_ctrl.template.seam_folds);
                assert_eq!(
                    ed_rest.template.seam_strengths,
                    ed_ctrl.template.seam_strengths
                );
                assert_eq!(
                    s.notches,
                    if curved {
                        vec![[0.25, 0.25]]
                    } else {
                        vec![[0.25, 0.6]]
                    }
                );

                let uvs_ctrl = seam_uvs_on_panel(&ed_ctrl.garment, "s_ab", "B");
                let uvs_rest = seam_uvs_on_panel(&ed_rest.garment, "s_ab", "B");
                let err = max_uv_diff(&uvs_ctrl, &uvs_rest);
                assert!(
                    err < 1e-12,
                    "H17(curved={curved},axis={axis:?}): UV error vs active control = {err:.3e}"
                );
                let tris = front_triangles(&ed_rest.template, &ed_rest.garment);
                let pieces = vec![true; ed_rest.garment.panels.len()];
                let welded = weld(&ed_rest.garment, &tris, &pieces);
                assert!(open_boundary_max_degree(&welded) <= 2);
            }
        }
    }

    #[test]
    fn fix2_h18_mirror_partner_internal_line_unflipped_vs_hole_edge_flipped() {
        let mut t = two_v2_panels(0.20, 0.20);
        t = run(
            &t,
            Command::InternalLine {
                panel: "B".into(),
                points: vec![DVec2::new(0.03, 0.04), DVec2::new(0.16, 0.07)],
                tangents: vec![DVec2::ZERO; 2],
            },
        );
        t = run(
            &t,
            Command::InternalShape {
                panel: "B".into(),
                kind: InternalShapeKind::Rectangle,
                center: DVec2::new(0.08, 0.14),
                size: DVec2::new(0.08, 0.06),
                count: 1,
                interval_m: 0.0,
                angle_degrees: 0.0,
            },
        );
        t = run(
            &t,
            Command::ConvertToHole {
                panel: "B".into(),
                line: "shape_1".into(),
            },
        );
        let hole_edge = t.panels[1].polygon.as_ref().unwrap().holes[0].edges[0].clone();

        t.seams.push(SeamSpec {
            id: "s_line".into(),
            a: edge_ref("P0", "edge_1", [0.0, 0.5], false),
            b: edge_ref("B", "line_1", [0.1, 0.4], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.seams.push(SeamSpec {
            id: "s_hole".into(),
            a: edge_ref("P0", "edge_2", [0.0, 0.5], false),
            b: edge_ref("B", &hole_edge, [0.1, 0.4], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.compile().unwrap();

        let ed_ctrl = authoring::apply(
            &t,
            Command::Mirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
                copy_side: None,
            },
        )
        .unwrap();
        let archived = run(
            &t,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        let mirrored = run(
            &archived,
            Command::Mirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
                copy_side: None,
            },
        );
        let aid = mirrored.archive[0].id.clone();
        let ed_rest = authoring::apply(&mirrored, Command::RestoreArchived { id: aid }).unwrap();

        let err_line = max_uv_diff(
            &seam_uvs_on_panel(&ed_ctrl.garment, "s_line", "B"),
            &seam_uvs_on_panel(&ed_rest.garment, "s_line", "B"),
        );
        let err_hole = max_uv_diff(
            &seam_uvs_on_panel(&ed_ctrl.garment, "s_hole", "B"),
            &seam_uvs_on_panel(&ed_rest.garment, "s_hole", "B"),
        );
        assert!(
            err_line < 1e-12,
            "H18 internal line UV error = {err_line:.3e}"
        );
        assert!(err_hole < 1e-12, "H18 hole edge UV error = {err_hole:.3e}");
    }

    #[test]
    fn fix2_h19_v1_rectangular_mirror_fails_atomically_preserving_archive() {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 1;
        t.panels[0].id = "P0".into();
        t.panels[0].polygon = None;
        t.panels[1].id = "B".into();
        t.panels[1].polygon = None;
        t.seams = vec![SeamSpec {
            id: "s_top".into(),
            a: BoundaryRef {
                panel: "P0".into(),
                side: Side::Top,
                edge: None,
                range: [0.1, 0.4],
                reversed: false,
            },
            b: BoundaryRef {
                panel: "B".into(),
                side: Side::Top,
                edge: None,
                range: [0.1, 0.4],
                reversed: false,
            },
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        }];
        let archived = run(
            &t,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        for axis in [MirrorAxis::X, MirrorAxis::Y] {
            let err = authoring::apply(
                &archived,
                Command::Mirror {
                    panel: "B".into(),
                    axis,
                    copy_side: None,
                },
            )
            .err()
            .expect("H19: v1 rectangular Mirror remains explicitly unsupported");
            assert!(err.contains("v2 polygonal"), "got: {err}");
        }
        // Restoring after refused Mirror succeeds identically.
        let aid = archived.archive[0].id.clone();
        let restored = run(&archived, Command::RestoreArchived { id: aid });
        assert_eq!(restored.seams[0].b.range, [0.1, 0.4]);
    }

    #[test]
    fn fix2_h20_mn_tail_outer_line_hole_double_mirror_save_reload_and_undo_redo() {
        let mut t = two_v2_panels(0.20, 0.20);
        t = run(
            &t,
            Command::InternalLine {
                panel: "B".into(),
                points: vec![DVec2::new(0.03, 0.04), DVec2::new(0.16, 0.07)],
                tangents: vec![DVec2::ZERO; 2],
            },
        );
        t = run(
            &t,
            Command::InternalShape {
                panel: "B".into(),
                kind: InternalShapeKind::Rectangle,
                center: DVec2::new(0.08, 0.14),
                size: DVec2::new(0.08, 0.06),
                count: 1,
                interval_m: 0.0,
                angle_degrees: 0.0,
            },
        );
        t = run(
            &t,
            Command::ConvertToHole {
                panel: "B".into(),
                line: "shape_1".into(),
            },
        );
        let hole_edge = t.panels[1].polygon.as_ref().unwrap().holes[0].edges[0].clone();
        t.seams.push(SeamSpec {
            id: "s_chain".into(),
            a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
            a_tail: vec![edge_ref("P0", "edge_2", [0.0, 1.0], false)],
            b: edge_ref("B", "edge_1", [0.1, 0.4], false),
            b_tail: vec![
                edge_ref("B", "line_1", [0.1, 0.6], false),
                edge_ref("B", &hole_edge, [0.2, 0.7], false),
            ],
            reverse_b: false,
            notches: vec![[0.2, 0.25], [0.7, 0.75]],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        let g0 = t.compile().unwrap();
        let uvs0 = seam_uvs_on_panel(&g0, "s_chain", "B");

        // Active single-mirror control
        let ed_ctrl = authoring::apply(
            &t,
            Command::Mirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
                copy_side: None,
            },
        )
        .unwrap();
        let uvs_ctrl = seam_uvs_on_panel(&ed_ctrl.garment, "s_chain", "B");

        // History: Archive -> Mirror(X) -> JSON/.fcraft reload -> Restore
        let mut history = History::default();
        let mut snaps = vec![t.clone()];
        let mut curr = t.clone();
        let apply_step = |curr: &mut GarmentTemplate,
                          history: &mut History,
                          snaps: &mut Vec<GarmentTemplate>,
                          cmd: Command| {
            let ed = authoring::apply(curr, cmd).unwrap();
            history.record_named(curr.clone(), "step");
            *curr = ed.template;
            snaps.push(curr.clone());
        };
        apply_step(
            &mut curr,
            &mut history,
            &mut snaps,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        apply_step(
            &mut curr,
            &mut history,
            &mut snaps,
            Command::Mirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
                copy_side: None,
            },
        );

        // Save/reload JSON and .fcraft while archived
        let json_rt: GarmentTemplate =
            serde_json::from_str(&serde_json::to_string(&curr).unwrap()).unwrap();
        let aid = json_rt.archive[0].id.clone();
        let ed_json = authoring::apply(&json_rt, Command::RestoreArchived { id: aid }).unwrap();
        assert!(
            max_uv_diff(
                &uvs_ctrl,
                &seam_uvs_on_panel(&ed_json.garment, "s_chain", "B")
            ) < 1e-12,
            "H20 single mirror + JSON reload must match active control"
        );

        let tmp = tempfile::tempdir().unwrap();
        let fc_path = tmp.path().join("h20.fcraft");
        let mannequin =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
        let mut proj = FittingProject::basic(GarmentKind::Tshirt, 0, mannequin);
        proj.template = curr.clone();
        fcraft::save(&proj, &fc_path).unwrap();
        let fc_loaded = fcraft::open(&fc_path).unwrap().project.template;
        let aid_fc = fc_loaded.archive[0].id.clone();
        let ed_fc = authoring::apply(&fc_loaded, Command::RestoreArchived { id: aid_fc }).unwrap();
        assert!(
            max_uv_diff(
                &uvs_ctrl,
                &seam_uvs_on_panel(&ed_fc.garment, "s_chain", "B")
            ) < 1e-12,
            "H20 single mirror + .fcraft reload must match active control"
        );

        // Double-mirror involution while archived -> restores exact initial uvs0
        let twice = run(
            &curr,
            Command::Mirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
                copy_side: None,
            },
        );
        let aid2 = twice.archive[0].id.clone();
        let ed_twice = authoring::apply(&twice, Command::RestoreArchived { id: aid2 }).unwrap();
        assert!(
            max_uv_diff(&uvs0, &seam_uvs_on_panel(&ed_twice.garment, "s_chain", "B")) < 1e-12,
            "H20 double mirror must restore exact initial UVs"
        );

        // Restore + full Undo/Redo traversal
        let aid_live = curr.archive[0].id.clone();
        apply_step(
            &mut curr,
            &mut history,
            &mut snaps,
            Command::RestoreArchived { id: aid_live },
        );
        for expected in snaps.iter().rev().skip(1) {
            curr = history.restore(&curr, false).unwrap().template;
            curr.compile().unwrap();
            assert_eq!(
                serde_json::to_vec(&curr).unwrap(),
                serde_json::to_vec(expected).unwrap()
            );
        }
        for expected in snaps.iter().skip(1) {
            curr = history.restore(&curr, true).unwrap().template;
            curr.compile().unwrap();
            assert_eq!(
                serde_json::to_vec(&curr).unwrap(),
                serde_json::to_vec(expected).unwrap()
            );
        }
    }

    #[test]
    fn fix2_h21_linked_mirror_sync_unlink_and_mirror_while_archived() {
        let mut t = two_v2_panels(0.20, 0.20);
        t.seams.push(SeamSpec {
            id: "s_ab".into(),
            a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
            b: edge_ref("B", "edge_1", [0.1, 0.4], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        let linked = run(
            &t,
            Command::LinkedMirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
            },
        );
        let b_mirror = linked
            .panels
            .iter()
            .find(|p| p.id != "P0" && p.id != "B")
            .unwrap()
            .id
            .clone();

        // Active control sequence
        let ctrl1 = run(
            &linked,
            Command::MovePoints {
                panel: b_mirror.clone(),
                points: vec![1],
                delta: DVec2::new(0.01, -0.015),
            },
        );
        let ctrl2 = run(&ctrl1, Command::UnlinkMirror { panel: "B".into() });
        let ed_ctrl = authoring::apply(
            &ctrl2,
            Command::Mirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
                copy_side: None,
            },
        )
        .unwrap();

        // Archived sequence
        let arch = run(
            &linked,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        assert!(
            authoring::apply(
                &arch,
                Command::Mirror {
                    panel: "B".into(),
                    axis: MirrorAxis::X,
                    copy_side: None,
                },
            )
            .is_err(),
            "H21: direct Mirror while linked must fail atomically"
        );
        let a1 = run(
            &arch,
            Command::MovePoints {
                panel: b_mirror,
                points: vec![1],
                delta: DVec2::new(0.01, -0.015),
            },
        );
        let a2 = run(&a1, Command::UnlinkMirror { panel: "B".into() });
        let a3 = run(
            &a2,
            Command::Mirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
                copy_side: None,
            },
        );
        let aid = a3.archive[0].id.clone();
        let ed_rest = authoring::apply(&a3, Command::RestoreArchived { id: aid }).unwrap();
        let err = max_uv_diff(
            &seam_uvs_on_panel(&ed_ctrl.garment, "s_ab", "B"),
            &seam_uvs_on_panel(&ed_rest.garment, "s_ab", "B"),
        );
        assert!(err < 1e-12, "H21 UV error vs active control = {err:.3e}");
    }

    #[test]
    fn fix2_h22_inplace_topology_edits_on_surviving_partner_never_strand_archive() {
        let make_fixture = |target_edge: &str, allow_ease: bool| {
            let mut t = two_v2_panels(0.20, 0.20);
            t = run(
                &t,
                Command::InternalLine {
                    panel: "B".into(),
                    points: vec![DVec2::new(0.10, 0.02), DVec2::new(0.10, 0.18)],
                    tangents: vec![DVec2::ZERO; 2],
                },
            );
            t.seams.push(SeamSpec {
                id: "s_cross".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                b: edge_ref("B", target_edge, [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease,
            });
            t.seam_folds.insert(
                "s_cross".into(),
                SeamFold {
                    angle: 110.0,
                    strength: 1.5,
                },
            );
            t.compile().unwrap();
            run(
                &t,
                Command::ArchivePanels {
                    panels: vec!["P0".into()],
                },
            )
        };

        // H22a: SplitBoundary (both allow_ease=false and allow_ease=true) -> RestoreArchived succeeds cleanly
        for allow_ease in [false, true] {
            let arch = make_fixture("edge_1", allow_ease);
            let split = run(
                &arch,
                Command::SplitBoundary {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                    at_m: 0.10,
                },
            );
            let aid = split.archive[0].id.clone();
            let rest = run(&split, Command::RestoreArchived { id: aid });
            assert!(rest.archive.is_empty());
            assert!(rest.panels.iter().any(|p| p.id == "P0"));
            assert!(
                rest.seams.is_empty() && rest.seam_folds.is_empty(),
                "H22a(allow_ease={allow_ease}): invalidated archived seam must be pruned cleanly"
            );
            rest.compile().unwrap();
        }

        // H22b: RemoveLine on B.line_1
        {
            let arch = make_fixture("line_1", true);
            let removed = run(
                &arch,
                Command::RemoveLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                },
            );
            let aid = removed.archive[0].id.clone();
            let rest = run(&removed, Command::RestoreArchived { id: aid });
            assert!(rest.archive.is_empty() && rest.seams.is_empty() && rest.seam_folds.is_empty());
            rest.compile().unwrap();
        }

        // H22c: DartCutSew on B.edge_1 (without internal line on B)
        {
            let mut arch = make_fixture("edge_1", false);
            arch.panels
                .iter_mut()
                .find(|p| p.id == "B")
                .unwrap()
                .polygon
                .as_mut()
                .unwrap()
                .lines
                .clear();
            let dart = run(
                &arch,
                Command::DartCutSew {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                    left_t: 0.35,
                    right_t: 0.65,
                    apex: DVec2::new(0.10, 0.07),
                },
            );
            let aid = dart.archive[0].id.clone();
            let rest = run(&dart, Command::RestoreArchived { id: aid });
            assert!(rest.archive.is_empty() && rest.panels.iter().any(|p| p.id == "P0"));
            assert!(!rest.seams.iter().any(|s| s.id == "s_cross"));
            assert!(!rest.seam_folds.contains_key("s_cross"));
            rest.compile().unwrap();
        }

        // H22d: CutAndSew & SlashSpread on B.line_1
        for use_slash in [false, true] {
            let arch = make_fixture("edge_1", false);
            let edited = if use_slash {
                run(
                    &arch,
                    Command::SlashSpread {
                        panel: "B".into(),
                        line: "line_1".into(),
                        degrees: 15.0,
                        side: SpreadSide::Right,
                    },
                )
            } else {
                run(
                    &arch,
                    Command::CutAndSew {
                        panel: "B".into(),
                        line: "line_1".into(),
                    },
                )
            };
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            assert!(rest.archive.is_empty() && rest.panels.iter().any(|p| p.id == "P0"));
            assert!(!rest.seams.iter().any(|s| s.id == "s_cross"));
            assert!(!rest.seam_folds.contains_key("s_cross"));
            rest.compile().unwrap();
        }

        // H22e: Unfold on B.edge_1
        {
            let arch = make_fixture("edge_1", true);
            let unfolded = run(
                &arch,
                Command::Unfold {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                },
            );
            let aid = unfolded.archive[0].id.clone();
            let rest = run(&unfolded, Command::RestoreArchived { id: aid });
            assert!(rest.archive.is_empty() && rest.seams.is_empty() && rest.seam_folds.is_empty());
            rest.compile().unwrap();
        }
    }
}

mod track_a_fix3 {
    use super::*;
    use fashioncraft::garment::polygon::PolygonPattern;
    use fashioncraft::garment::seam::{DEFAULT_SEAM_STIFFNESS, SeamSpec};
    use fashioncraft::garment::shapes::{BooleanOp, MirrorAxis};
    use fashioncraft::garment::shapes2d::InternalShapeKind;
    use fashioncraft::garment::template::{Panel, Placement, SeamFold, SeamZipper};
    use fashioncraft::model::Pattern;

    fn edge_ref(panel: &str, edge: &str, range: [f64; 2], reversed: bool) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side: Side::Top,
            edge: Some(edge.into()),
            range,
            reversed,
        }
    }

    fn run(t: &GarmentTemplate, cmd: Command) -> GarmentTemplate {
        authoring::apply(t, cmd)
            .expect("command must succeed")
            .template
    }

    fn v2_square(id: &str, origin: DVec2, width: f64, height: f64) -> Panel {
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
                translation: DVec3::new(origin.x, 1.2, 0.35),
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

    fn assert_seam_maps_absent(t: &GarmentTemplate, seam_id: &str, ctx: &str) {
        assert!(
            !t.seams.iter().any(|s| s.id == seam_id),
            "{ctx}: seam {seam_id} should be pruned"
        );
        assert!(
            !t.seam_folds.contains_key(seam_id),
            "{ctx}: seam_folds[{seam_id}] should be pruned"
        );
        assert!(
            !t.seam_zippers.contains_key(seam_id),
            "{ctx}: seam_zippers[{seam_id}] should be pruned"
        );
        assert!(
            !t.seam_tears.contains_key(seam_id),
            "{ctx}: seam_tears[{seam_id}] should be pruned"
        );
        assert!(
            !t.seam_strengths.contains_key(seam_id),
            "{ctx}: seam_strengths[{seam_id}] should be pruned"
        );
        assert!(
            !t.inactive_seams.contains(seam_id),
            "{ctx}: inactive_seams[{seam_id}] should be pruned"
        );
    }

    fn assert_seam_maps_present(t: &GarmentTemplate, seam_id: &str, ctx: &str) {
        assert!(
            t.seams.iter().any(|s| s.id == seam_id),
            "{ctx}: untouched seam {seam_id} should be kept"
        );
        assert!(
            t.seam_folds.contains_key(seam_id),
            "{ctx}: seam_folds[{seam_id}] should be kept"
        );
        assert!(
            t.seam_zippers.contains_key(seam_id),
            "{ctx}: seam_zippers[{seam_id}] should be kept"
        );
        assert!(
            t.seam_tears.contains_key(seam_id),
            "{ctx}: seam_tears[{seam_id}] should be kept"
        );
        assert!(
            t.seam_strengths.contains_key(seam_id),
            "{ctx}: seam_strengths[{seam_id}] should be kept"
        );
        assert!(
            t.inactive_seams.contains(seam_id),
            "{ctx}: inactive_seams[{seam_id}] should be kept"
        );
    }

    #[test]
    fn fix3_m1_boolean_prunes_a_and_dropped_b_keeps_kept_b() {
        for allow_ease in [false, true] {
            for keep_tool in [false, true] {
                for is_inactive in [false, true] {
                    let mut t = base_v2_template(vec![
                        v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                        v2_square("P1", DVec2::new(0.0, 0.40), 0.04, 0.24),
                        v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                        v2_square("cutter", DVec2::new(0.48, -0.02), 0.04, 0.24),
                    ]);
                    t.seams.push(SeamSpec {
                        id: "s_a".into(),
                        a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                        b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                        a_tail: vec![],
                        b_tail: vec![],
                        reverse_b: false,
                        notches: vec![],
                        stiffness: DEFAULT_SEAM_STIFFNESS,
                        allow_ease,
                    });
                    t.seams.push(SeamSpec {
                        id: "s_b".into(),
                        a: edge_ref("P1", "edge_1", [0.0, 1.0], false),
                        b: edge_ref("cutter", "edge_1", [0.0, 1.0], false),
                        a_tail: vec![],
                        b_tail: vec![],
                        reverse_b: false,
                        notches: vec![],
                        stiffness: DEFAULT_SEAM_STIFFNESS,
                        allow_ease,
                    });
                    t.compile().unwrap();
                    attach_all_five_maps(&mut t, "s_a");
                    attach_all_five_maps(&mut t, "s_b");
                    if !is_inactive {
                        t.inactive_seams.clear();
                    }
                    t.compile().unwrap();

                    let mut history = History::default();
                    let arch_ed = authoring::apply(
                        &t,
                        Command::ArchivePanels {
                            panels: vec!["P0".into(), "P1".into()],
                        },
                    )
                    .unwrap();
                    history.record_named(t.clone(), "Archive pieces");
                    t = arch_ed.template;

                    let bool_ed = authoring::apply(
                        &t,
                        Command::Boolean {
                            a: "B".into(),
                            b: "cutter".into(),
                            op: BooleanOp::Difference,
                            keep_tool,
                        },
                    )
                    .unwrap();
                    history.record_named(t.clone(), "Boolean");
                    t = bool_ed.template;

                    let ctx = format!(
                        "Boolean(allow_ease={allow_ease}, keep_tool={keep_tool}, inactive={is_inactive})"
                    );
                    assert!(
                        !t.archive[0].seams.iter().any(|s| s.id == "s_a"),
                        "{ctx}: s_a must be pruned immediately from archive"
                    );
                    if keep_tool {
                        assert!(
                            t.archive[0].seams.iter().any(|s| s.id == "s_b"),
                            "{ctx}: s_b on kept tool must remain in archive"
                        );
                    } else {
                        assert!(
                            !t.archive[0].seams.iter().any(|s| s.id == "s_b"),
                            "{ctx}: s_b on removed tool must be pruned immediately from archive"
                        );
                    }

                    let aid = t.archive[0].id.clone();
                    let rest_ed =
                        authoring::apply(&t, Command::RestoreArchived { id: aid }).unwrap();
                    history.record_named(t.clone(), "Restore archived");
                    t = rest_ed.template;
                    t.compile().unwrap();

                    assert_seam_maps_absent(&t, "s_a", &ctx);
                    if keep_tool {
                        assert!(t.seams.iter().any(|s| s.id == "s_b"), "{ctx}: s_b kept");
                        assert!(t.seam_folds.contains_key("s_b"));
                        assert!(t.seam_zippers.contains_key("s_b"));
                        assert!(t.seam_tears.contains_key("s_b"));
                        assert!(t.seam_strengths.contains_key("s_b"));
                        assert_eq!(t.inactive_seams.contains("s_b"), is_inactive);
                    } else {
                        assert_seam_maps_absent(&t, "s_b", &ctx);
                    }

                    // Undo RestoreArchived + Undo Boolean restores pre-Boolean archive state cleanly.
                    let undone_restore = history.restore(&t, false).unwrap().template;
                    let undone_bool = history.restore(&undone_restore, false).unwrap().template;
                    assert!(undone_bool.archive[0].seams.iter().any(|s| s.id == "s_a"));
                    assert!(undone_bool.archive[0].seams.iter().any(|s| s.id == "s_b"));
                    let redone_bool = history.restore(&undone_bool, true).unwrap().template;
                    let redone_restore = history.restore(&redone_bool, true).unwrap().template;
                    assert_seam_maps_absent(&redone_restore, "s_a", &ctx);
                    if keep_tool {
                        assert!(redone_restore.seams.iter().any(|s| s.id == "s_b"));
                    } else {
                        assert_seam_maps_absent(&redone_restore, "s_b", &ctx);
                    }
                }
            }
        }
    }

    #[test]
    fn fix3_m1_split_trim_extend_line_prune_changed_keep_untouched() {
        let make_line_fixture = |points: Vec<DVec2>, closed: bool| -> GarmentTemplate {
            let mut t = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
            ]);
            let tangents = vec![DVec2::ZERO; points.len()];
            t = if closed {
                run(
                    &t,
                    Command::InternalPolygon {
                        panel: "B".into(),
                        points,
                        tangents,
                    },
                )
            } else {
                run(
                    &t,
                    Command::InternalLine {
                        panel: "B".into(),
                        points,
                        tangents,
                    },
                )
            };
            let line_id = t.panels[1].polygon.as_ref().unwrap().lines[0].id.clone();
            t.seams.push(SeamSpec {
                id: "s_line".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                b: edge_ref("B", &line_id, [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            });
            t.seams.push(SeamSpec {
                id: "s_keep".into(),
                a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                b: edge_ref("B", "edge_3", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t.compile().unwrap();
            attach_all_five_maps(&mut t, "s_line");
            attach_all_five_maps(&mut t, "s_keep");
            t.compile().unwrap();
            run(
                &t,
                Command::ArchivePanels {
                    panels: vec!["P0".into()],
                },
            )
        };

        // SplitLine
        {
            let arch = make_line_fixture(
                vec![
                    DVec2::new(0.02, 0.10),
                    DVec2::new(0.10, 0.10),
                    DVec2::new(0.18, 0.10),
                ],
                false,
            );
            let edited = run(
                &arch,
                Command::SplitLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                    point: 1,
                },
            );
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(&rest, "s_line", "SplitLine");
            assert_seam_maps_present(&rest, "s_keep", "SplitLine");
        }

        // TrimLine (end segment -> single surviving line_1)
        {
            let arch = make_line_fixture(
                vec![
                    DVec2::new(0.02, 0.10),
                    DVec2::new(0.10, 0.10),
                    DVec2::new(0.18, 0.10),
                ],
                false,
            );
            let edited = run(
                &arch,
                Command::TrimLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                    segment: 1,
                },
            );
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(&rest, "s_line", "TrimLine(end)");
            assert_seam_maps_present(&rest, "s_keep", "TrimLine(end)");
        }

        // TrimLine (middle segment -> splits into line_1 + line_1_2)
        {
            let arch = make_line_fixture(
                vec![
                    DVec2::new(0.02, 0.10),
                    DVec2::new(0.07, 0.10),
                    DVec2::new(0.13, 0.10),
                    DVec2::new(0.18, 0.10),
                ],
                false,
            );
            let edited = run(
                &arch,
                Command::TrimLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                    segment: 1,
                },
            );
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(&rest, "s_line", "TrimLine(mid)");
            assert_seam_maps_present(&rest, "s_keep", "TrimLine(mid)");
        }

        // TrimLine (closed shape -> opens shape_1)
        {
            let arch = make_line_fixture(
                vec![
                    DVec2::new(0.05, 0.05),
                    DVec2::new(0.15, 0.05),
                    DVec2::new(0.15, 0.15),
                    DVec2::new(0.05, 0.15),
                ],
                true,
            );
            let edited = run(
                &arch,
                Command::TrimLine {
                    panel: "B".into(),
                    line: "shape_1".into(),
                    segment: 0,
                },
            );
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(&rest, "s_line", "TrimLine(closed)");
            assert_seam_maps_present(&rest, "s_keep", "TrimLine(closed)");
        }

        // ExtendLine (both ends)
        for at_start in [false, true] {
            let arch =
                make_line_fixture(vec![DVec2::new(0.05, 0.10), DVec2::new(0.15, 0.10)], false);
            let edited = run(
                &arch,
                Command::ExtendLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                    at_start,
                },
            );
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            let ctx = format!("ExtendLine(at_start={at_start})");
            assert_seam_maps_absent(&rest, "s_line", &ctx);
            assert_seam_maps_present(&rest, "s_keep", &ctx);
        }
    }

    #[test]
    fn fix3_m1_clean_up_points_prunes_merged_edges_and_mutated_lines_keeps_untouched() {
        let mut t = base_v2_template(vec![
            v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
            v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
        ]);
        t = run(
            &t,
            Command::SplitBoundary {
                panel: "B".into(),
                edge: "edge_1".into(),
                at_m: 0.10,
            },
        );
        // line_1 has an overlapping interior anchor (< 2 mm); line_2 is clean.
        t = run(
            &t,
            Command::InternalLine {
                panel: "B".into(),
                points: vec![
                    DVec2::new(0.03, 0.06),
                    DVec2::new(0.10, 0.06),
                    DVec2::new(0.1008, 0.06),
                    DVec2::new(0.17, 0.06),
                ],
                tangents: vec![DVec2::ZERO; 4],
            },
        );
        t = run(
            &t,
            Command::InternalLine {
                panel: "B".into(),
                points: vec![DVec2::new(0.03, 0.14), DVec2::new(0.17, 0.14)],
                tangents: vec![DVec2::ZERO; 2],
            },
        );
        t.seams.push(SeamSpec {
            id: "s_half".into(),
            a: edge_ref("P0", "edge_1", [0.0, 0.5], false),
            b: edge_ref("B", "edge_1", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.seams.push(SeamSpec {
            id: "s_edge_keep".into(),
            a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
            b: edge_ref("B", "edge_3", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seams.push(SeamSpec {
            id: "s_line_mut".into(),
            a: edge_ref("P0", "edge_2", [0.0, 1.0], false),
            b: edge_ref("B", "line_1", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.seams.push(SeamSpec {
            id: "s_line_keep".into(),
            a: edge_ref("P0", "edge_4", [0.0, 1.0], false),
            b: edge_ref("B", "line_2", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.compile().unwrap();
        for id in ["s_half", "s_edge_keep", "s_line_mut", "s_line_keep"] {
            attach_all_five_maps(&mut t, id);
        }
        t.compile().unwrap();

        let arch = run(
            &t,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        let cleaned = run(
            &arch,
            Command::CleanUpPoints {
                panels: vec!["B".into()],
                overlap_m: 0.002,
                straight_degrees: Some(5.0),
            },
        );
        let aid = cleaned.archive[0].id.clone();
        let rest = run(&cleaned, Command::RestoreArchived { id: aid });
        rest.compile().unwrap();

        assert_seam_maps_absent(&rest, "s_half", "CleanUpPoints(edge)");
        assert_seam_maps_absent(&rest, "s_line_mut", "CleanUpPoints(line)");
        assert_seam_maps_present(&rest, "s_edge_keep", "CleanUpPoints(edge)");
        assert_seam_maps_present(&rest, "s_line_keep", "CleanUpPoints(line)");
    }

    #[test]
    fn fix3_m1_convert_to_internal_shape_prunes_hole_edges_keeps_untouched() {
        let mut t = base_v2_template(vec![
            v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
            v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
        ]);
        t = run(
            &t,
            Command::InternalShape {
                panel: "B".into(),
                kind: InternalShapeKind::Rectangle,
                center: DVec2::new(0.10, 0.10),
                size: DVec2::new(0.08, 0.08),
                count: 1,
                interval_m: 0.0,
                angle_degrees: 0.0,
            },
        );
        t = run(
            &t,
            Command::ConvertToHole {
                panel: "B".into(),
                line: "shape_1".into(),
            },
        );
        let hole_edge = t.panels[1].polygon.as_ref().unwrap().holes[0].edges[0].clone();
        t.seams.push(SeamSpec {
            id: "s_hole".into(),
            a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
            b: edge_ref("B", &hole_edge, [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.seams.push(SeamSpec {
            id: "s_keep".into(),
            a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
            b: edge_ref("B", "edge_3", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.compile().unwrap();
        attach_all_five_maps(&mut t, "s_hole");
        attach_all_five_maps(&mut t, "s_keep");
        t.compile().unwrap();

        let arch = run(
            &t,
            Command::ArchivePanels {
                panels: vec!["P0".into()],
            },
        );
        let filled = run(
            &arch,
            Command::ConvertToInternalShape {
                panel: "B".into(),
                hole: 0,
            },
        );
        assert!(
            !filled.archive[0].seams.iter().any(|s| s.id == "s_hole"),
            "ConvertToInternalShape must prune s_hole immediately"
        );
        // Cut a brand-new hole reusing the same hole edge name before RestoreArchived.
        let recut = run(
            &filled,
            Command::ConvertToHole {
                panel: "B".into(),
                line: "shape_1".into(),
            },
        );
        let aid = recut.archive[0].id.clone();
        let rest = run(&recut, Command::RestoreArchived { id: aid });
        rest.compile().unwrap();

        assert_seam_maps_absent(&rest, "s_hole", "ConvertToInternalShape");
        assert_seam_maps_present(&rest, "s_keep", "ConvertToInternalShape");
    }

    #[test]
    fn fix3_m1_linked_mirror_partner_pruning_across_synced_commands() {
        // Helper: P0 archived with seams onto B_mirror (the linked mirror twin of B),
        // then mutate B (which synchronizes onto B_mirror via linked::synchronize).
        let setup_linked = |prep: &dyn Fn(&GarmentTemplate) -> GarmentTemplate,
                            target_edge: &str,
                            allow_ease: bool|
         -> (GarmentTemplate, String) {
            let mut t = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
            ]);
            t = prep(&t);
            let linked = run(
                &t,
                Command::LinkedMirror {
                    panel: "B".into(),
                    axis: MirrorAxis::X,
                },
            );
            let twin_id = linked.mirror_links[0].b.clone();
            let mut t = linked;
            t.seams.push(SeamSpec {
                id: "s_twin_changed".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                b: edge_ref(&twin_id, target_edge, [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease,
            });
            t.seams.push(SeamSpec {
                id: "s_twin_keep".into(),
                a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                b: edge_ref(&twin_id, "edge_3", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t.compile().unwrap();
            attach_all_five_maps(&mut t, "s_twin_changed");
            attach_all_five_maps(&mut t, "s_twin_keep");
            t.compile().unwrap();
            let arch = run(
                &t,
                Command::ArchivePanels {
                    panels: vec!["P0".into()],
                },
            );
            (arch, twin_id)
        };

        // 1. RemoveLine on B -> synced to twin (and re-add line_1 before restore)
        {
            let (arch, _) = setup_linked(
                &|t| {
                    run(
                        t,
                        Command::InternalLine {
                            panel: "B".into(),
                            points: vec![DVec2::new(0.03, 0.10), DVec2::new(0.17, 0.10)],
                            tangents: vec![DVec2::ZERO; 2],
                        },
                    )
                },
                "line_1",
                true,
            );
            let edited = run(
                &arch,
                Command::RemoveLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                },
            );
            let readded = run(
                &edited,
                Command::InternalLine {
                    panel: "B".into(),
                    points: vec![DVec2::new(0.03, 0.05), DVec2::new(0.17, 0.05)],
                    tangents: vec![DVec2::ZERO; 2],
                },
            );
            let aid = readded.archive[0].id.clone();
            let rest = run(&readded, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(&rest, "s_twin_changed", "LinkedMirror+RemoveLine");
            assert_seam_maps_present(&rest, "s_twin_keep", "LinkedMirror+RemoveLine");
        }

        // 2. ConvertToHole on B -> synced to twin
        {
            let (arch, _) = setup_linked(
                &|t| {
                    run(
                        t,
                        Command::InternalShape {
                            panel: "B".into(),
                            kind: InternalShapeKind::Rectangle,
                            center: DVec2::new(0.10, 0.10),
                            size: DVec2::new(0.06, 0.06),
                            count: 1,
                            interval_m: 0.0,
                            angle_degrees: 0.0,
                        },
                    )
                },
                "shape_1",
                true,
            );
            let edited = run(
                &arch,
                Command::ConvertToHole {
                    panel: "B".into(),
                    line: "shape_1".into(),
                },
            );
            assert!(
                !edited.archive[0]
                    .seams
                    .iter()
                    .any(|s| s.id == "s_twin_changed"),
                "LinkedMirror+ConvertToHole must prune archived seam on linked twin immediately"
            );
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(&rest, "s_twin_changed", "LinkedMirror+ConvertToHole");
            assert_seam_maps_present(&rest, "s_twin_keep", "LinkedMirror+ConvertToHole");
        }

        // 3. ConvertToInternalShape on B -> synced to twin
        {
            let (arch, _) = setup_linked(
                &|t| {
                    let t = run(
                        t,
                        Command::InternalShape {
                            panel: "B".into(),
                            kind: InternalShapeKind::Rectangle,
                            center: DVec2::new(0.10, 0.10),
                            size: DVec2::new(0.06, 0.06),
                            count: 1,
                            interval_m: 0.0,
                            angle_degrees: 0.0,
                        },
                    );
                    run(
                        &t,
                        Command::ConvertToHole {
                            panel: "B".into(),
                            line: "shape_1".into(),
                        },
                    )
                },
                "shape_1_1",
                true,
            );
            let edited = run(
                &arch,
                Command::ConvertToInternalShape {
                    panel: "B".into(),
                    hole: 0,
                },
            );
            assert!(
                !edited.archive[0]
                    .seams
                    .iter()
                    .any(|s| s.id == "s_twin_changed"),
                "LinkedMirror+ConvertToInternalShape must prune archived seam on linked twin"
            );
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(
                &rest,
                "s_twin_changed",
                "LinkedMirror+ConvertToInternalShape",
            );
            assert_seam_maps_present(&rest, "s_twin_keep", "LinkedMirror+ConvertToInternalShape");
        }

        // 4. SplitLine, TrimLine, ExtendLine on B -> synced to twin
        for (label, cmd) in [
            (
                "LinkedMirror+SplitLine",
                Command::SplitLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                    point: 1,
                },
            ),
            (
                "LinkedMirror+TrimLine",
                Command::TrimLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                    segment: 1,
                },
            ),
            (
                "LinkedMirror+ExtendLine",
                Command::ExtendLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                    at_start: false,
                },
            ),
        ] {
            let (arch, _) = setup_linked(
                &|t| {
                    run(
                        t,
                        Command::InternalLine {
                            panel: "B".into(),
                            points: vec![
                                DVec2::new(0.03, 0.10),
                                DVec2::new(0.10, 0.10),
                                DVec2::new(0.17, 0.10),
                            ],
                            tangents: vec![DVec2::ZERO; 3],
                        },
                    )
                },
                "line_1",
                true,
            );
            let edited = run(&arch, cmd);
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(&rest, "s_twin_changed", label);
            assert_seam_maps_present(&rest, "s_twin_keep", label);
        }

        // 5. CleanUpPoints on B -> synced to twin
        {
            let (arch, _) = setup_linked(
                &|t| {
                    run(
                        t,
                        Command::SplitBoundary {
                            panel: "B".into(),
                            edge: "edge_1".into(),
                            at_m: 0.10,
                        },
                    )
                },
                "edge_1",
                true,
            );
            let edited = run(
                &arch,
                Command::CleanUpPoints {
                    panels: vec!["B".into()],
                    overlap_m: 0.001,
                    straight_degrees: Some(5.0),
                },
            );
            let aid = edited.archive[0].id.clone();
            let rest = run(&edited, Command::RestoreArchived { id: aid });
            rest.compile().unwrap();
            assert_seam_maps_absent(&rest, "s_twin_changed", "LinkedMirror+CleanUpPoints");
            assert_seam_maps_present(&rest, "s_twin_keep", "LinkedMirror+CleanUpPoints");
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ArchivedSeamPolicy {
        /// Never mutates, renames, or removes existing boundaries or panels; archived crossing
        /// seams remain intact.
        Kept,
        /// Preserves boundary identities while changing geometry/length (or active seams);
        /// archived crossing seams remain in `archive` and are re-validated by `RestoreArchived`
        /// (`refs_exist` + `trial.compile()`).
        KeptRevalidatedOnRestore,
        /// Rewrites or renames archived crossing seam references in place (`Mirror` in-place
        /// reverses outer/hole ranges & directions while keeping internal lines unflipped;
        /// `MergeAlongSeam` prunes dissolved edges and remaps surviving `b_id` references to
        /// `a_id`).
        RewrittenOrPruned,
        /// Prunes archived crossing seams (and all 5 per-seam maps) referencing mutated, split,
        /// merged, renumbered, or removed boundaries on affected panels (and linked mirror
        /// partners when `linked::synchronize` propagates the edit), keeping untouched boundaries.
        PrunedChangedBoundaries,
        /// Removes surviving partner panel(s) from `template.panels`; archived crossing seams
        /// remain in `archive` so `reserved_panel_ids()` prevents ID reuse until `RestoreArchived`
        /// cleanly drops the orphaned seam and its 5 maps.
        DroppedOnRestorePanelRemoved,
        /// Directly manages `template.archive` entries or replaces the full template.
        ArchiveOrWholeTemplate,
    }

    /// Exhaustive policy table over EVERY variant of `authoring::Command` — strictly NO wildcard
    /// `_` arm so adding any future `Command` variant fails to compile until its archived-seam
    /// policy is explicitly decided and tested.
    fn archived_seam_policy(cmd: &Command) -> (ArchivedSeamPolicy, &'static str) {
        match cmd {
            // --- Commands that prune changed boundaries (keeping untouched boundaries) ---
            Command::Boolean { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "shapes::boolean renumbers output edges on a; prunes a and also b when !keep_tool, keeps b when keep_tool",
            ),
            Command::RemoveLine { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "deletes internal line on panel (and linked mirror twin); prunes that line, keeps untouched boundaries",
            ),
            Command::ConvertToHole { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "replaces closed internal shape with hole edges on panel (and linked mirror twin); prunes the shape",
            ),
            Command::ConvertToInternalShape { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "removes hole rim edges on panel (and linked mirror twin); prunes hole edges, keeps untouched boundaries",
            ),
            Command::SplitBoundary { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "splits outer edge into two halves; prunes the split edge, keeps untouched boundaries",
            ),
            Command::CutAndExtend { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "splits outer edge (unless snapping to an existing corner) and extends internal line; prunes split edge and extended line, keeps untouched boundaries",
            ),
            Command::DartCutSew { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "cuts dart wedge out of straight outer edge; prunes that edge, keeps untouched boundaries",
            ),
            Command::RemovePoint { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "merges incoming and outgoing edges into incoming; prunes both, keeps untouched boundaries",
            ),
            Command::CutAndSew { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "cuts panel into two pieces along line; prunes archived seams referencing panel",
            ),
            Command::SlashSpread { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "cuts and spreads panel via split_along; prunes archived seams referencing panel",
            ),
            Command::ExtendLine { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "prolongs internal line on panel (and linked mirror twin); prunes that line, keeps untouched boundaries",
            ),
            Command::SplitLine { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "splits internal line into two parts on panel (and linked mirror twin); prunes that line",
            ),
            Command::TrimLine { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "trims/opens/splits internal line on panel (and linked mirror twin); prunes that line",
            ),
            Command::Unfold { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "dissolves fold edge inside unfolded piece; prunes fold edge, keeps other original boundaries",
            ),
            Command::ReplaceOutline { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "replaces outer contour with closed shape; prunes old outer edges and shape, keeps inner lines/holes",
            ),
            Command::CleanUpPoints { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "removes contour vertices (merging edges) and overlapping line points on panels (and linked twins); prunes changed edges/lines",
            ),
            Command::OptimizeCurvePoints { .. } => (
                ArchivedSeamPolicy::PrunedChangedBoundaries,
                "merges smooth curve spans and simplifies curved internal lines on panels (and linked twins); prunes changed edges/lines",
            ),

            // --- Commands that rewrite/rename archived seam references (or prune dissolved edges) ---
            Command::Mirror {
                copy_side: None, ..
            } => (
                ArchivedSeamPolicy::RewrittenOrPruned,
                "in-place mirror reverses outer/hole BoundaryRefs in archive in lockstep with live seams; leaves internal lines unflipped",
            ),
            Command::Mirror {
                copy_side: Some(_), ..
            } => (
                ArchivedSeamPolicy::Kept,
                "mirror copy creates a new panel with a fresh reserved-safe ID without mutating existing boundaries",
            ),
            Command::MergeAlongSeam { .. } => (
                ArchivedSeamPolicy::RewrittenOrPruned,
                "prunes dissolved seam edges and remaps surviving b_id archived references (and renamed edges) onto a_id",
            ),

            // --- Commands that remove surviving board panels (ID stays reserved; dropped on restore) ---
            Command::RemovePanel { .. } => (
                ArchivedSeamPolicy::DroppedOnRestorePanelRemoved,
                "removes surviving partner panel while keeping its ID reserved via archive.seams until RestoreArchived drops orphaned seam",
            ),
            Command::RemovePanels { .. } => (
                ArchivedSeamPolicy::DroppedOnRestorePanelRemoved,
                "removes surviving partner panels while keeping IDs reserved until RestoreArchived drops orphaned seams",
            ),
            Command::Primitive { replace: true, .. } => (
                ArchivedSeamPolicy::DroppedOnRestorePanelRemoved,
                "replaces board panels with a new reserved-safe panel; RestoreArchived drops orphaned seams to cleared partners",
            ),
            Command::Polygon { replace: true, .. } => (
                ArchivedSeamPolicy::DroppedOnRestorePanelRemoved,
                "replaces board panels with a new reserved-safe panel; RestoreArchived drops orphaned seams to cleared partners",
            ),

            // --- Archive management and full-template script replacement ---
            Command::ArchivePanels { .. } => (
                ArchivedSeamPolicy::ArchiveOrWholeTemplate,
                "creates a new ArchivedPieces entry without mutating existing archive entries",
            ),
            Command::RestoreArchived { .. } => (
                ArchivedSeamPolicy::ArchiveOrWholeTemplate,
                "restores archived entry, checks refs_exist, and trial-compiles each crossing seam (dropping incompatible ones)",
            ),
            Command::DeleteArchived { .. } => (
                ArchivedSeamPolicy::ArchiveOrWholeTemplate,
                "drops the specified archive entry permanently without touching other archive entries",
            ),
            Command::RunScript { .. } => (
                ArchivedSeamPolicy::ArchiveOrWholeTemplate,
                "replaces template with script output; RestoreArchived validates and trial-compiles any archived seams",
            ),

            // --- Geometry/length/shape edits that keep boundary names stable (re-validated on restore) ---
            Command::Shape { .. } => (
                ArchivedSeamPolicy::KeptRevalidatedOnRestore,
                "keeps outer boundary names stable (pruning any removed internal line/hole edges on panel and linked twin) and re-validates on RestoreArchived",
            ),
            Command::ConstructPoint { .. }
            | Command::Dimensions { .. }
            | Command::Anchor { .. }
            | Command::MovePoints { .. }
            | Command::StyleLine { .. }
            | Command::MovePointGroups { .. }
            | Command::Nudge { .. }
            | Command::CurvePoint { .. }
            | Command::TargetLength { .. }
            | Command::TransformPointGroups { .. }
            | Command::AlignPointGroups { .. }
            | Command::ScalePanel { .. }
            | Command::FitPieces { .. }
            | Command::SetLength { .. } => (
                ArchivedSeamPolicy::KeptRevalidatedOnRestore,
                "keeps boundary identities stable; archived seams reattach if compatible or are dropped by RestoreArchived trial compile",
            ),

            // --- Active-seam creation (may conflict on restore; handled by RestoreArchived trial compile) ---
            Command::Sew { .. }
            | Command::SewMany { .. }
            | Command::SewChain { .. }
            | Command::Ruffle { .. } => (
                ArchivedSeamPolicy::KeptRevalidatedOnRestore,
                "adds active seams (and new reserved-safe strip for Ruffle) without mutating boundaries; RestoreArchived trial-compiles conflicts",
            ),

            // --- Panel-adding, layout, metadata, look, fabric, and active-seam-only commands ---
            Command::Freehand { .. }
            | Command::Paste { .. }
            | Command::Primitive { replace: false, .. }
            | Command::Polygon { replace: false, .. }
            | Command::LinkedMirror { .. }
            | Command::Duplicate { .. }
            | Command::Spiral { .. }
            | Command::CloneShapeAsPanel { .. } => (
                ArchivedSeamPolicy::Kept,
                "adds new panel(s) using reserved-safe IDs without mutating existing boundaries",
            ),
            Command::InternalLine { .. }
            | Command::InternalPolygon { .. }
            | Command::InternalShape { .. }
            | Command::DiamondDart { .. }
            | Command::ClonePanelAsShape { .. }
            | Command::OffsetAsLines { .. }
            | Command::PerpendicularLine { .. }
            | Command::AddPleats { .. } => (
                ArchivedSeamPolicy::Kept,
                "adds new internal lines/shapes/holes with fresh unused names without mutating existing boundaries",
            ),
            Command::UnlinkMirror { .. }
            | Command::LayoutGroup { .. }
            | Command::Place { .. }
            | Command::Arrange { .. }
            | Command::PlaceGroup { .. }
            | Command::SeamAllowance { .. }
            | Command::SetCornerTreatment { .. }
            | Command::SetNotch { .. }
            | Command::SetNotchPair { .. }
            | Command::RemoveNotch { .. }
            | Command::Layout { .. }
            | Command::BoardTransform { .. }
            | Command::AlignPanels { .. }
            | Command::DistributePanels { .. }
            | Command::MatchUp { .. }
            | Command::TackPleats { .. }
            | Command::GroupLines { .. }
            | Command::UngroupLines { .. }
            | Command::SetBoardLocks { .. }
            | Command::AttachPins { .. }
            | Command::FlipNormals { .. }
            | Command::RemoveSeam { .. }
            | Command::RemoveSeams { .. }
            | Command::SetSeamsActive { .. }
            | Command::SetSeamTears { .. }
            | Command::SetSeamStrength { .. }
            | Command::BreakStitches { .. }
            | Command::SetSeamFold { .. }
            | Command::SetSeamZipper { .. }
            | Command::AddTack { .. }
            | Command::RemoveTacks { .. }
            | Command::SetLineFold { .. }
            | Command::SetLineSpring { .. }
            | Command::SetPanelGrain { .. }
            | Command::SetPanelCutting { .. }
            | Command::SetTextureOffset { .. }
            | Command::SetUvLayout { .. }
            | Command::SetMeshQuads { .. }
            | Command::SetMeshRefinement { .. }
            | Command::AddSteam { .. }
            | Command::RemoveSteam { .. }
            | Command::FabricAppearance { .. }
            | Command::PanelFabricAppearance { .. }
            | Command::RenamePanel { .. }
            | Command::SetShrink { .. }
            | Command::SetPressure { .. }
            | Command::Strengthen { .. }
            | Command::SetLayer { .. }
            | Command::SetGraphic { .. }
            | Command::RemoveGraphic { .. }
            | Command::SetTrim { .. }
            | Command::RemoveTrim { .. }
            | Command::RepeatTrim { .. }
            | Command::Fabric { .. }
            | Command::DuplicateFabric { .. }
            | Command::AssignFabric { .. } => (
                ArchivedSeamPolicy::Kept,
                "layout, arrangement, metadata, fabric, or active-seam-only edit; does not change boundaries or archive",
            ),
        }
    }

    /// Execute `ArchivePanels -> cmd -> RestoreArchived -> Undo -> Undo -> Redo -> Redo`,
    /// asserting compilation at every step and exact undo/redo round-trip.
    fn exec_archive_edit_restore_undo_redo(
        initial: &GarmentTemplate,
        archive_panels: Vec<String>,
        cmd: Command,
        expected_policy: ArchivedSeamPolicy,
    ) -> (GarmentTemplate, GarmentTemplate, GarmentTemplate) {
        let (policy, rationale) = archived_seam_policy(&cmd);
        assert_eq!(policy, expected_policy, "policy mismatch: {rationale}");
        assert!(!rationale.is_empty());

        let mut history = History::default();
        let mut t = initial.clone();
        t.compile().unwrap();

        let arch_ed = authoring::apply(
            &t,
            Command::ArchivePanels {
                panels: archive_panels,
            },
        )
        .expect("ArchivePanels must succeed");
        history.record_named(t.clone(), "Archive pieces");
        t = arch_ed.template;
        let after_archive = t.clone();
        t.compile().unwrap();

        let cmd_name = cmd.name();
        let edit_ed =
            authoring::apply(&t, cmd).unwrap_or_else(|e| panic!("Command {cmd_name} failed: {e}"));
        history.record_named(t.clone(), cmd_name);
        t = edit_ed.template;
        let after_edit = t.clone();
        t.compile().unwrap();

        let aid = t.archive[0].id.clone();
        let rest_ed = authoring::apply(&t, Command::RestoreArchived { id: aid })
            .expect("RestoreArchived must succeed");
        history.record_named(t.clone(), "Restore archived");
        t = rest_ed.template;
        let after_restore = t.clone();
        t.compile().unwrap();

        // Undo RestoreArchived -> matches after_edit
        let undo_1 = history
            .restore(&t, false)
            .expect("undo RestoreArchived must succeed")
            .template;
        undo_1.compile().unwrap();
        assert_eq!(
            serde_json::to_value(&undo_1).unwrap(),
            serde_json::to_value(&after_edit).unwrap(),
            "{cmd_name}: undo RestoreArchived must match post-command state"
        );

        // Undo Command -> matches after_archive
        let undo_2 = history
            .restore(&undo_1, false)
            .expect("undo Command must succeed")
            .template;
        undo_2.compile().unwrap();
        assert_eq!(
            serde_json::to_value(&undo_2).unwrap(),
            serde_json::to_value(&after_archive).unwrap(),
            "{cmd_name}: undo Command must match post-archive state"
        );

        // Redo Command -> matches after_edit
        let redo_1 = history
            .restore(&undo_2, true)
            .expect("redo Command must succeed")
            .template;
        redo_1.compile().unwrap();
        assert_eq!(
            serde_json::to_value(&redo_1).unwrap(),
            serde_json::to_value(&after_edit).unwrap(),
            "{cmd_name}: redo Command must match post-command state"
        );

        // Redo RestoreArchived -> matches after_restore
        let redo_2 = history
            .restore(&redo_1, true)
            .expect("redo RestoreArchived must succeed")
            .template;
        redo_2.compile().unwrap();
        assert_eq!(
            serde_json::to_value(&redo_2).unwrap(),
            serde_json::to_value(&after_restore).unwrap(),
            "{cmd_name}: redo RestoreArchived must match post-restore state"
        );

        (after_archive, after_edit, after_restore)
    }

    #[test]
    fn fix3_exhaustive_command_archived_seam_matrix() {
        use fashioncraft::authoring::SpreadSide;
        use fashioncraft::garment::shapes::Primitive;

        // 1. OptimizeCurvePoints (7th boundary-mutating command uncovered by exhaustive audit):
        //    both smooth curved outline spans and curved internal lines, plus linked mirror twin!
        {
            let make_curved_fixture = |with_linked_mirror: bool| -> (GarmentTemplate, String) {
                let mut t = base_v2_template(vec![
                    v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                    v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                ]);
                // Split B.edge_1 at 0.10 m and add smooth cubic handles across edge_1 and edge_1_2.
                t = run(
                    &t,
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                );
                {
                    let poly = t.panels[1].polygon.as_mut().unwrap();
                    poly.curves.insert(
                        "edge_1".into(),
                        [DVec2::new(0.03, -0.01), DVec2::new(0.07, 0.0)],
                    );
                    poly.curves.insert(
                        "edge_1_2".into(),
                        [DVec2::new(0.13, 0.0), DVec2::new(0.17, -0.01)],
                    );
                }
                // Add curved internal line_1 (3 curved anchors -> middle removed by ratio 0.0)
                // and straight internal line_2 (untouched).
                t = run(
                    &t,
                    Command::InternalLine {
                        panel: "B".into(),
                        points: vec![
                            DVec2::new(0.03, 0.08),
                            DVec2::new(0.10, 0.065),
                            DVec2::new(0.17, 0.08),
                        ],
                        tangents: vec![
                            DVec2::new(0.025, -0.008),
                            DVec2::new(0.025, 0.0),
                            DVec2::new(0.025, 0.008),
                        ],
                    },
                );
                t = run(
                    &t,
                    Command::InternalLine {
                        panel: "B".into(),
                        points: vec![DVec2::new(0.03, 0.15), DVec2::new(0.17, 0.15)],
                        tangents: vec![DVec2::ZERO; 2],
                    },
                );
                let target_panel = if with_linked_mirror {
                    t = run(
                        &t,
                        Command::LinkedMirror {
                            panel: "B".into(),
                            axis: MirrorAxis::X,
                        },
                    );
                    t.mirror_links[0].b.clone()
                } else {
                    "B".into()
                };
                t.seams.push(SeamSpec {
                    id: "s_curve_edge".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 0.5], false),
                    b: edge_ref(&target_panel, "edge_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t.seams.push(SeamSpec {
                    id: "s_curve_line".into(),
                    a: edge_ref("P0", "edge_2", [0.0, 1.0], false),
                    b: edge_ref(&target_panel, "line_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t.seams.push(SeamSpec {
                    id: "s_edge_keep".into(),
                    a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                    b: edge_ref(&target_panel, "edge_3", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                });
                t.seams.push(SeamSpec {
                    id: "s_line_keep".into(),
                    a: edge_ref("P0", "edge_4", [0.0, 1.0], false),
                    b: edge_ref(&target_panel, "line_2", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t.compile().unwrap();
                for id in ["s_curve_edge", "s_curve_line", "s_edge_keep", "s_line_keep"] {
                    attach_all_five_maps(&mut t, id);
                }
                t.compile().unwrap();
                (t, target_panel)
            };

            for with_linked in [false, true] {
                let (t, _) = make_curved_fixture(with_linked);
                let (_, after_edit, after_restore) = exec_archive_edit_restore_undo_redo(
                    &t,
                    vec!["P0".into()],
                    Command::OptimizeCurvePoints {
                        panels: vec!["B".into()],
                        ratio: 0.0,
                    },
                    ArchivedSeamPolicy::PrunedChangedBoundaries,
                );
                let ctx = format!("OptimizeCurvePoints(linked={with_linked})");
                assert!(
                    !after_edit.archive[0]
                        .seams
                        .iter()
                        .any(|s| s.id == "s_curve_edge" || s.id == "s_curve_line"),
                    "{ctx}: optimized edge and curved line seams must be pruned immediately"
                );
                assert_seam_maps_absent(&after_restore, "s_curve_edge", &ctx);
                assert_seam_maps_absent(&after_restore, "s_curve_line", &ctx);
                assert_seam_maps_present(&after_restore, "s_edge_keep", &ctx);
                assert_seam_maps_present(&after_restore, "s_line_keep", &ctx);
            }
        }

        // 2. Command::Shape:
        //    (a) normal handle/point reshape keeps boundary names & re-validates on restore;
        //    (b) dropping an internal line/hole inside PolygonPattern prunes that line/hole
        //        (including on linked mirror twin) while keeping untouched boundaries!
        {
            let mut t = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
            ]);
            t = run(
                &t,
                Command::InternalLine {
                    panel: "B".into(),
                    points: vec![DVec2::new(0.03, 0.10), DVec2::new(0.17, 0.10)],
                    tangents: vec![DVec2::ZERO; 2],
                },
            );
            t = run(
                &t,
                Command::LinkedMirror {
                    panel: "B".into(),
                    axis: MirrorAxis::X,
                },
            );
            let twin_id = t.mirror_links[0].b.clone();
            t.seams.push(SeamSpec {
                id: "s_line".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                b: edge_ref(&twin_id, "line_1", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            });
            t.seams.push(SeamSpec {
                id: "s_keep".into(),
                a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                b: edge_ref(&twin_id, "edge_3", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t.compile().unwrap();
            attach_all_five_maps(&mut t, "s_line");
            attach_all_five_maps(&mut t, "s_keep");
            t.compile().unwrap();

            // (a) Keep lines/edges intact, just curve edge_2 -> both seams kept!
            let mut bent = t.panels[1].polygon.clone().unwrap();
            bent.curves.insert(
                "edge_2".into(),
                [DVec2::new(0.21, 0.06), DVec2::new(0.21, 0.14)],
            );
            let (_, _, rest_a) = exec_archive_edit_restore_undo_redo(
                &t,
                vec!["P0".into()],
                Command::Shape {
                    panel: "B".into(),
                    polygon: bent,
                },
                ArchivedSeamPolicy::KeptRevalidatedOnRestore,
            );
            assert_seam_maps_present(&rest_a, "s_line", "Shape(curve)");
            assert_seam_maps_present(&rest_a, "s_keep", "Shape(curve)");

            // (b) Drop line_1 inside PolygonPattern -> s_line pruned immediately even on twin!
            let mut dropped_line = t.panels[1].polygon.clone().unwrap();
            dropped_line.lines.clear();
            let (_, after_edit_b, rest_b) = exec_archive_edit_restore_undo_redo(
                &t,
                vec!["P0".into()],
                Command::Shape {
                    panel: "B".into(),
                    polygon: dropped_line,
                },
                ArchivedSeamPolicy::KeptRevalidatedOnRestore,
            );
            assert!(
                !after_edit_b.archive[0]
                    .seams
                    .iter()
                    .any(|s| s.id == "s_line"),
                "Shape dropping an internal line must prune archived seam on panel and linked twin"
            );
            assert_seam_maps_absent(&rest_b, "s_line", "Shape(drop_line)");
            assert_seam_maps_present(&rest_b, "s_keep", "Shape(drop_line)");
        }

        // 3. Remaining boundary-pruning commands: SplitBoundary, RemovePoint, DartCutSew,
        //    CutAndSew, SlashSpread, Unfold, ReplaceOutline, RemoveLine, ConvertToHole,
        //    ConvertToInternalShape, SplitLine, TrimLine, ExtendLine, CleanUpPoints, Boolean.
        {
            // SplitBoundary -> changed edge_1 pruned, untouched edge_3 kept
            let mut t = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
            ]);
            t.seams.push(SeamSpec {
                id: "s_chg".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            });
            t.seams.push(SeamSpec {
                id: "s_keep".into(),
                a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                b: edge_ref("B", "edge_3", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t.compile().unwrap();
            attach_all_five_maps(&mut t, "s_chg");
            attach_all_five_maps(&mut t, "s_keep");
            t.compile().unwrap();

            let (_, _, rest) = exec_archive_edit_restore_undo_redo(
                &t,
                vec!["P0".into()],
                Command::SplitBoundary {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                    at_m: 0.10,
                },
                ArchivedSeamPolicy::PrunedChangedBoundaries,
            );
            assert_seam_maps_absent(&rest, "s_chg", "SplitBoundary");
            assert_seam_maps_present(&rest, "s_keep", "SplitBoundary");

            // CutAndExtend -> both interior-split (prunes split edge_1 and extended line_1)
            // and existing-corner snap (prunes extended line_2) keep untouched edge_3.
            {
                let mut t_ce = t.clone();
                t_ce = run(
                    &t_ce,
                    Command::InternalLine {
                        panel: "B".into(),
                        points: vec![DVec2::new(0.10, 0.04), DVec2::new(0.10, 0.14)],
                        tangents: vec![DVec2::ZERO; 2],
                    },
                );
                t_ce = run(
                    &t_ce,
                    Command::InternalLine {
                        panel: "B".into(),
                        points: vec![DVec2::new(0.03, 0.03), DVec2::new(0.09, 0.09)],
                        tangents: vec![DVec2::ZERO; 2],
                    },
                );
                t_ce.seams.push(SeamSpec {
                    id: "s_ce_l1".into(),
                    a: edge_ref("P0", "edge_2", [0.0, 1.0], false),
                    b: edge_ref("B", "line_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t_ce.seams.push(SeamSpec {
                    id: "s_ce_l2".into(),
                    a: edge_ref("P0", "edge_4", [0.0, 1.0], false),
                    b: edge_ref("B", "line_2", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t_ce.compile().unwrap();
                attach_all_five_maps(&mut t_ce, "s_ce_l1");
                attach_all_five_maps(&mut t_ce, "s_ce_l2");
                t_ce.compile().unwrap();

                let (_, after_split, rest_split) = exec_archive_edit_restore_undo_redo(
                    &t_ce,
                    vec!["P0".into()],
                    Command::CutAndExtend {
                        panel: "B".into(),
                        line: "line_1".into(),
                        at_start: true,
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                    ArchivedSeamPolicy::PrunedChangedBoundaries,
                );
                assert!(
                    !after_split.archive[0]
                        .seams
                        .iter()
                        .any(|s| s.id == "s_chg" || s.id == "s_ce_l1"),
                    "CutAndExtend (split) must prune archived seams on split edge and extended line"
                );
                assert_seam_maps_absent(&rest_split, "s_chg", "CutAndExtend(split)");
                assert_seam_maps_absent(&rest_split, "s_ce_l1", "CutAndExtend(split)");
                assert_seam_maps_present(&rest_split, "s_ce_l2", "CutAndExtend(split)");
                assert_seam_maps_present(&rest_split, "s_keep", "CutAndExtend(split)");

                let (_, after_corner, rest_corner) = exec_archive_edit_restore_undo_redo(
                    &t_ce,
                    vec!["P0".into()],
                    Command::CutAndExtend {
                        panel: "B".into(),
                        line: "line_2".into(),
                        at_start: true,
                        edge: "edge_1".into(),
                        at_m: 0.0,
                    },
                    ArchivedSeamPolicy::PrunedChangedBoundaries,
                );
                assert!(
                    !after_corner.archive[0]
                        .seams
                        .iter()
                        .any(|s| s.id == "s_ce_l2"),
                    "CutAndExtend (existing_corner) must prune archived seam on extended line"
                );
                assert_seam_maps_absent(&rest_corner, "s_ce_l2", "CutAndExtend(corner)");
                assert_seam_maps_present(&rest_corner, "s_chg", "CutAndExtend(corner)");
                assert_seam_maps_present(&rest_corner, "s_keep", "CutAndExtend(corner)");
            }

            // DartCutSew -> changed edge_1 pruned, untouched edge_3 kept
            let (_, _, rest) = exec_archive_edit_restore_undo_redo(
                &t,
                vec!["P0".into()],
                Command::DartCutSew {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                    left_t: 0.35,
                    right_t: 0.65,
                    apex: DVec2::new(0.10, 0.07),
                },
                ArchivedSeamPolicy::PrunedChangedBoundaries,
            );
            assert_seam_maps_absent(&rest, "s_chg", "DartCutSew");
            assert_seam_maps_present(&rest, "s_keep", "DartCutSew");

            // Unfold -> fold edge_1 pruned, untouched edge_3 kept
            let (_, _, rest) = exec_archive_edit_restore_undo_redo(
                &t,
                vec!["P0".into()],
                Command::Unfold {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                },
                ArchivedSeamPolicy::PrunedChangedBoundaries,
            );
            assert_seam_maps_absent(&rest, "s_chg", "Unfold");
            assert_seam_maps_present(&rest, "s_keep", "Unfold");

            // RemovePoint -> split edge_1 first, then remove the midpoint: incoming/outgoing pruned, edge_3 kept
            let mut t_rp = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
            ]);
            let split_ed = authoring::apply(
                &t_rp,
                Command::SplitBoundary {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                    at_m: 0.10,
                },
            )
            .unwrap();
            let mid_pt = split_ed.new_point.unwrap();
            t_rp = split_ed.template;
            t_rp.seams.push(SeamSpec {
                id: "s_chg".into(),
                a: edge_ref("P0", "edge_1", [0.0, 0.5], false),
                b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            });
            t_rp.seams.push(SeamSpec {
                id: "s_keep".into(),
                a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                b: edge_ref("B", "edge_3", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t_rp.compile().unwrap();
            attach_all_five_maps(&mut t_rp, "s_chg");
            attach_all_five_maps(&mut t_rp, "s_keep");
            t_rp.compile().unwrap();
            let (_, _, rest) = exec_archive_edit_restore_undo_redo(
                &t_rp,
                vec!["P0".into()],
                Command::RemovePoint {
                    panel: "B".into(),
                    point: mid_pt,
                },
                ArchivedSeamPolicy::PrunedChangedBoundaries,
            );
            assert_seam_maps_absent(&rest, "s_chg", "RemovePoint");
            assert_seam_maps_present(&rest, "s_keep", "RemovePoint");

            // CutAndSew & SlashSpread -> seams on cut panel B pruned, seam on unrelated panel C kept
            let mut t_cut = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                v2_square("C", DVec2::new(0.80, 0.0), 0.20, 0.20),
            ]);
            t_cut = run(
                &t_cut,
                Command::InternalLine {
                    panel: "B".into(),
                    points: vec![DVec2::new(0.10, 0.02), DVec2::new(0.10, 0.18)],
                    tangents: vec![DVec2::ZERO; 2],
                },
            );
            t_cut.seams.push(SeamSpec {
                id: "s_b".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t_cut.seams.push(SeamSpec {
                id: "s_c".into(),
                a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                b: edge_ref("C", "edge_3", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t_cut.compile().unwrap();
            attach_all_five_maps(&mut t_cut, "s_b");
            attach_all_five_maps(&mut t_cut, "s_c");
            t_cut.compile().unwrap();

            let (_, _, rest_cut) = exec_archive_edit_restore_undo_redo(
                &t_cut,
                vec!["P0".into()],
                Command::CutAndSew {
                    panel: "B".into(),
                    line: "line_1".into(),
                },
                ArchivedSeamPolicy::PrunedChangedBoundaries,
            );
            assert_seam_maps_absent(&rest_cut, "s_b", "CutAndSew");
            assert_seam_maps_present(&rest_cut, "s_c", "CutAndSew");

            let (_, _, rest_slash) = exec_archive_edit_restore_undo_redo(
                &t_cut,
                vec!["P0".into()],
                Command::SlashSpread {
                    panel: "B".into(),
                    line: "line_1".into(),
                    degrees: 15.0,
                    side: SpreadSide::Right,
                },
                ArchivedSeamPolicy::PrunedChangedBoundaries,
            );
            assert_seam_maps_absent(&rest_slash, "s_b", "SlashSpread");
            assert_seam_maps_present(&rest_slash, "s_c", "SlashSpread");

            // ReplaceOutline -> old outer edge pruned, inner surviving line kept
            let mut t_ro = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
            ]);
            t_ro = run(
                &t_ro,
                Command::InternalShape {
                    panel: "B".into(),
                    kind: InternalShapeKind::Rectangle,
                    center: DVec2::new(0.10, 0.10),
                    size: DVec2::new(0.14, 0.14),
                    count: 1,
                    interval_m: 0.0,
                    angle_degrees: 0.0,
                },
            );
            t_ro = run(
                &t_ro,
                Command::InternalLine {
                    panel: "B".into(),
                    points: vec![DVec2::new(0.06, 0.10), DVec2::new(0.14, 0.10)],
                    tangents: vec![DVec2::ZERO; 2],
                },
            );
            t_ro.seams.push(SeamSpec {
                id: "s_outer".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            });
            t_ro.seams.push(SeamSpec {
                id: "s_inner_keep".into(),
                a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                b: edge_ref("B", "line_1", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            });
            t_ro.compile().unwrap();
            attach_all_five_maps(&mut t_ro, "s_outer");
            attach_all_five_maps(&mut t_ro, "s_inner_keep");
            t_ro.compile().unwrap();
            let (_, _, rest_ro) = exec_archive_edit_restore_undo_redo(
                &t_ro,
                vec!["P0".into()],
                Command::ReplaceOutline {
                    panel: "B".into(),
                    line: "shape_1".into(),
                },
                ArchivedSeamPolicy::PrunedChangedBoundaries,
            );
            assert_seam_maps_absent(&rest_ro, "s_outer", "ReplaceOutline");
            assert_seam_maps_present(&rest_ro, "s_inner_keep", "ReplaceOutline");

            // Boolean, RemoveLine, ConvertToHole, ConvertToInternalShape, SplitLine, TrimLine,
            // ExtendLine, CleanUpPoints via full Archive -> Command -> Restore -> Undo -> Redo.
            {
                let mut t_bool = base_v2_template(vec![
                    v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                    v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                    v2_square("cutter", DVec2::new(0.48, -0.02), 0.04, 0.24),
                ]);
                t_bool.seams.push(SeamSpec {
                    id: "s_a".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                    b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                });
                t_bool.compile().unwrap();
                let (_, _, rest_b) = exec_archive_edit_restore_undo_redo(
                    &t_bool,
                    vec!["P0".into()],
                    Command::Boolean {
                        a: "B".into(),
                        b: "cutter".into(),
                        op: BooleanOp::Difference,
                        keep_tool: false,
                    },
                    ArchivedSeamPolicy::PrunedChangedBoundaries,
                );
                assert_seam_maps_absent(&rest_b, "s_a", "Matrix::Boolean");
            }

            {
                let mut t_ln = base_v2_template(vec![
                    v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                    v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                ]);
                t_ln = run(
                    &t_ln,
                    Command::InternalLine {
                        panel: "B".into(),
                        points: vec![
                            DVec2::new(0.03, 0.10),
                            DVec2::new(0.10, 0.10),
                            DVec2::new(0.17, 0.10),
                        ],
                        tangents: vec![DVec2::ZERO; 3],
                    },
                );
                t_ln.seams.push(SeamSpec {
                    id: "s_ln".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                    b: edge_ref("B", "line_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t_ln.seams.push(SeamSpec {
                    id: "s_keep".into(),
                    a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                    b: edge_ref("B", "edge_3", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                });
                t_ln.compile().unwrap();
                for cmd in [
                    Command::RemoveLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                    },
                    Command::SplitLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        point: 1,
                    },
                    Command::TrimLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        segment: 1,
                    },
                    Command::ExtendLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        at_start: false,
                    },
                ] {
                    let label = cmd.name();
                    let (_, _, rest_ln) = exec_archive_edit_restore_undo_redo(
                        &t_ln,
                        vec!["P0".into()],
                        cmd,
                        ArchivedSeamPolicy::PrunedChangedBoundaries,
                    );
                    assert_seam_maps_absent(&rest_ln, "s_ln", label);
                    assert!(rest_ln.seams.iter().any(|s| s.id == "s_keep"));
                }
            }

            {
                let mut t_sh = base_v2_template(vec![
                    v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                    v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                ]);
                t_sh = run(
                    &t_sh,
                    Command::InternalShape {
                        panel: "B".into(),
                        kind: InternalShapeKind::Rectangle,
                        center: DVec2::new(0.10, 0.10),
                        size: DVec2::new(0.06, 0.06),
                        count: 1,
                        interval_m: 0.0,
                        angle_degrees: 0.0,
                    },
                );
                t_sh.seams.push(SeamSpec {
                    id: "s_sh".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                    b: edge_ref("B", "shape_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t_sh.compile().unwrap();
                let (_, _, rest_ch) = exec_archive_edit_restore_undo_redo(
                    &t_sh,
                    vec!["P0".into()],
                    Command::ConvertToHole {
                        panel: "B".into(),
                        line: "shape_1".into(),
                    },
                    ArchivedSeamPolicy::PrunedChangedBoundaries,
                );
                assert_seam_maps_absent(&rest_ch, "s_sh", "Matrix::ConvertToHole");

                let mut t_h = base_v2_template(vec![
                    v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                    v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                ]);
                t_h = run(
                    &t_h,
                    Command::InternalShape {
                        panel: "B".into(),
                        kind: InternalShapeKind::Rectangle,
                        center: DVec2::new(0.10, 0.10),
                        size: DVec2::new(0.06, 0.06),
                        count: 1,
                        interval_m: 0.0,
                        angle_degrees: 0.0,
                    },
                );
                t_h = run(
                    &t_h,
                    Command::ConvertToHole {
                        panel: "B".into(),
                        line: "shape_1".into(),
                    },
                );
                let hedge = t_h.panels[1].polygon.as_ref().unwrap().holes[0].edges[0].clone();
                t_h.seams.push(SeamSpec {
                    id: "s_hl".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                    b: edge_ref("B", &hedge, [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t_h.compile().unwrap();
                let (_, _, rest_ci) = exec_archive_edit_restore_undo_redo(
                    &t_h,
                    vec!["P0".into()],
                    Command::ConvertToInternalShape {
                        panel: "B".into(),
                        hole: 0,
                    },
                    ArchivedSeamPolicy::PrunedChangedBoundaries,
                );
                assert_seam_maps_absent(&rest_ci, "s_hl", "Matrix::ConvertToInternalShape");
            }

            {
                let mut t_cu = base_v2_template(vec![
                    v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                    v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                ]);
                t_cu = run(
                    &t_cu,
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                );
                t_cu.seams.push(SeamSpec {
                    id: "s_cu".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 0.5], false),
                    b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                });
                t_cu.seams.push(SeamSpec {
                    id: "s_keep".into(),
                    a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                    b: edge_ref("B", "edge_3", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                });
                t_cu.compile().unwrap();
                let (_, _, rest_cu) = exec_archive_edit_restore_undo_redo(
                    &t_cu,
                    vec!["P0".into()],
                    Command::CleanUpPoints {
                        panels: vec!["B".into()],
                        overlap_m: 0.001,
                        straight_degrees: Some(5.0),
                    },
                    ArchivedSeamPolicy::PrunedChangedBoundaries,
                );
                assert_seam_maps_absent(&rest_cu, "s_cu", "Matrix::CleanUpPoints");
                assert!(rest_cu.seams.iter().any(|s| s.id == "s_keep"));
            }
        }

        // 4. RewrittenOrPruned commands: Mirror (in-place) and MergeAlongSeam
        {
            let mut t_m = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
            ]);
            t_m.seams.push(SeamSpec {
                id: "s_mir".into(),
                a: edge_ref("P0", "edge_1", [0.0, 0.5], false),
                b: edge_ref("B", "edge_1", [0.0, 0.5], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t_m.compile().unwrap();
            attach_all_five_maps(&mut t_m, "s_mir");
            t_m.compile().unwrap();
            let (_, after_mir, rest_mir) = exec_archive_edit_restore_undo_redo(
                &t_m,
                vec!["P0".into()],
                Command::Mirror {
                    panel: "B".into(),
                    axis: MirrorAxis::X,
                    copy_side: None,
                },
                ArchivedSeamPolicy::RewrittenOrPruned,
            );
            let b_ref = &after_mir.archive[0].seams[0].b;
            assert!(b_ref.reversed, "Mirror in-place must reverse outer b ref");
            assert!((b_ref.range[0] - 0.5).abs() < 1e-12 && (b_ref.range[1] - 1.0).abs() < 1e-12);
            assert_seam_maps_present(&rest_mir, "s_mir", "Mirror(in-place)");

            // MergeAlongSeam: A and B joined along edge_2/edge_4; P0 sewn to B.edge_3 (surviving, remapped to A)
            // and P0 sewn to B.edge_4 (dissolved -> pruned).
            let mut t_mg = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("A", DVec2::new(0.40, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.65, 0.0), 0.20, 0.20),
            ]);
            t_mg.seams.push(SeamSpec {
                id: "s_merge".into(),
                a: edge_ref("A", "edge_2", [0.0, 1.0], false),
                b: edge_ref("B", "edge_4", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t_mg.seams.push(SeamSpec {
                id: "s_b_keep".into(),
                a: edge_ref("P0", "edge_3", [0.0, 1.0], false),
                b: edge_ref("B", "edge_3", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t_mg.compile().unwrap();
            attach_all_five_maps(&mut t_mg, "s_b_keep");
            t_mg.compile().unwrap();
            let (_, after_mg, rest_mg) = exec_archive_edit_restore_undo_redo(
                &t_mg,
                vec!["P0".into()],
                Command::MergeAlongSeam {
                    seam: "s_merge".into(),
                },
                ArchivedSeamPolicy::RewrittenOrPruned,
            );
            assert_eq!(
                after_mg.archive[0].seams[0].b.panel, "A",
                "MergeAlongSeam must remap surviving archived b_id reference to a_id"
            );
            assert_seam_maps_present(&rest_mg, "s_b_keep", "MergeAlongSeam");
        }

        // 5. DroppedOnRestorePanelRemoved commands: RemovePanel, RemovePanels,
        //    Primitive(replace=true), Polygon(replace=true)
        {
            let make_rm_fixture = || -> GarmentTemplate {
                let mut t = base_v2_template(vec![
                    v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                    v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                ]);
                t.seams.push(SeamSpec {
                    id: "s_rm".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                    b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                });
                t.compile().unwrap();
                attach_all_five_maps(&mut t, "s_rm");
                t.compile().unwrap();
                t
            };
            let fabric = make_rm_fixture().fabrics[0].id.clone();
            for cmd in [
                Command::RemovePanel { panel: "B".into() },
                Command::RemovePanels {
                    panels: vec!["B".into()],
                },
                Command::Primitive {
                    kind: Primitive::Rectangle,
                    size: DVec2::new(0.20, 0.20),
                    sweep_degrees: 180.0,
                    origin: DVec2::new(0.5, 0.0),
                    meshing: MeshingSettings {
                        target_edge_m: 0.05,
                        ..Default::default()
                    },
                    fabric: fabric.clone(),
                    replace: true,
                },
                Command::Polygon {
                    points: vec![
                        DVec2::new(0.5, 0.0),
                        DVec2::new(0.7, 0.0),
                        DVec2::new(0.7, 0.2),
                        DVec2::new(0.5, 0.2),
                    ],
                    tangents: vec![],
                    meshing: MeshingSettings {
                        target_edge_m: 0.05,
                        ..Default::default()
                    },
                    fabric,
                    replace: true,
                },
            ] {
                let label = cmd.name();
                let t = make_rm_fixture();
                let (_, after_edit, rest) = exec_archive_edit_restore_undo_redo(
                    &t,
                    vec!["P0".into()],
                    cmd,
                    ArchivedSeamPolicy::DroppedOnRestorePanelRemoved,
                );
                assert!(
                    after_edit.reserved_panel_ids().contains("B"),
                    "{label}: removed partner ID must remain reserved while archived"
                );
                assert_seam_maps_absent(&rest, "s_rm", label);
            }
        }

        // 6. Representative KeptRevalidatedOnRestore & Kept commands:
        //    SetLength (allow_ease=false drops on mismatch; allow_ease=true keeps),
        //    MovePoints, ScalePanel, RenamePanel, Layout
        {
            for allow_ease in [false, true] {
                let mut t = base_v2_template(vec![
                    v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                    v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
                ]);
                t.seams.push(SeamSpec {
                    id: "s_len".into(),
                    a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                    b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease,
                });
                t.compile().unwrap();
                let (_, _, rest) = exec_archive_edit_restore_undo_redo(
                    &t,
                    vec!["P0".into()],
                    Command::SetLength {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        length_m: 0.30,
                        moving: fashioncraft::authoring::arrange2d::SegmentEnd::End,
                    },
                    ArchivedSeamPolicy::KeptRevalidatedOnRestore,
                );
                assert_eq!(
                    rest.seams.iter().any(|s| s.id == "s_len"),
                    allow_ease,
                    "SetLength(allow_ease={allow_ease}) revalidation on RestoreArchived"
                );
            }

            let mut t = base_v2_template(vec![
                v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20),
            ]);
            t.seams.push(SeamSpec {
                id: "s_kept".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0], false),
                b: edge_ref("B", "edge_1", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            t.compile().unwrap();
            attach_all_five_maps(&mut t, "s_kept");
            t.compile().unwrap();

            for cmd in [
                Command::RenamePanel {
                    panel: "B".into(),
                    name: "Back".into(),
                },
                Command::Layout {
                    panel: "B".into(),
                    origin: DVec2::new(0.90, 0.20),
                },
            ] {
                let label = cmd.name();
                let (_, _, rest) = exec_archive_edit_restore_undo_redo(
                    &t,
                    vec!["P0".into()],
                    cmd,
                    ArchivedSeamPolicy::Kept,
                );
                assert_seam_maps_present(&rest, "s_kept", label);
            }
        }
    }
}

mod join_fix1_b2 {
    use fashioncraft::{
        authoring::{self, Command, History},
        garment::{
            domain::{Hole, InternalLine},
            meshing::MeshingSettings,
            pins::{DeactivatedPanel, MaterialPinTarget, topology_fingerprint},
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side, audit},
            shapes::{self, MirrorAxis, Primitive},
            template::{GarmentTemplate, Panel, Placement, SeamZipper},
        },
        model::Pattern,
    };
    use glam::{DVec2, DVec3};

    #[derive(Clone, Copy)]
    enum InactiveMode {
        InactiveSeam,
        DeactivatedPartner,
        ZipperZero,
    }

    impl InactiveMode {
        const ALL: [Self; 3] = [
            Self::InactiveSeam,
            Self::DeactivatedPartner,
            Self::ZipperZero,
        ];

        fn name(self) -> &'static str {
            match self {
                Self::InactiveSeam => "inactive_seams",
                Self::DeactivatedPartner => "deactivated_panels(sewing:true)",
                Self::ZipperZero => "zipper(0.0)",
            }
        }

        fn apply(self, t: &mut GarmentTemplate, seam_id: &str, partner_panel: &str) {
            match self {
                Self::InactiveSeam => {
                    t.inactive_seams.insert(seam_id.into());
                }
                Self::DeactivatedPartner => {
                    let mut clean = t.clone();
                    clean.seams.clear();
                    clean.inactive_seams.clear();
                    clean.seam_zippers.clear();
                    clean.deactivated_panels.clear();
                    let g0 = clean.compile().unwrap();
                    let pr = g0.panels.iter().find(|p| p.id == partner_panel).unwrap();
                    let targets = pr
                        .vertices
                        .clone()
                        .map(|v| MaterialPinTarget {
                            panel: partner_panel.into(),
                            uv: g0.mesh.uv[v],
                            world: g0.initial_state.x[v],
                        })
                        .collect();
                    t.deactivated_panels.push(DeactivatedPanel {
                        panel: partner_panel.into(),
                        topology: topology_fingerprint(&g0, partner_panel).unwrap(),
                        targets,
                        sewing: true,
                    });
                }
                Self::ZipperZero => {
                    t.seam_zippers.insert(
                        seam_id.into(),
                        SeamZipper {
                            closed: 0.0,
                            width_m: 0.012,
                        },
                    );
                }
            }
        }
    }

    fn v2_square(id: &str, origin: DVec2, w: f64, h: f64, fabric: &str) -> Panel {
        let ms = MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        };
        Panel {
            id: id.into(),
            name: id.into(),
            pattern: Pattern {
                width: w,
                height: h,
                nx: 1,
                ny: 1,
            },
            polygon: Some(
                shapes::primitive(Primitive::Rectangle, DVec2::new(w, h), 90.0, ms).unwrap(),
            ),
            fabric: fabric.into(),
            grain_degrees: 90.0,
            placement: Placement {
                translation: DVec3::new(origin.x, 1.2, 0.35 + origin.y),
                ..Default::default()
            },
            pins: vec![],
            pin_points: vec![],
            cutting: Default::default(),
            layout_2d: Some(origin),
            layout_rotation_degrees: 0.0,
        }
    }

    fn base_two_panel() -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            v2_square("P0", DVec2::new(0.0, 0.0), 0.20, 0.20, &fabric),
            v2_square("B", DVec2::new(0.40, 0.0), 0.20, 0.20, &fabric),
        ];
        t.seams.clear();
        t.inactive_seams.clear();
        t.deactivated_panels.clear();
        t.seam_zippers.clear();
        t.seam_tears.clear();
        t.seam_folds.clear();
        t.seam_strengths.clear();
        t
    }

    fn add_linked_twin(t: &GarmentTemplate, panel: &str) -> (GarmentTemplate, String) {
        let ed = authoring::apply(
            t,
            Command::LinkedMirror {
                panel: panel.into(),
                axis: MirrorAxis::X,
            },
        )
        .unwrap();
        let twin = ed.selected.clone().unwrap();
        (ed.template, twin)
    }

    fn attach_live_seam(
        t: &mut GarmentTemplate,
        seam_id: &str,
        target_panel: &str,
        target_edge: &str,
        mode: InactiveMode,
    ) {
        t.seams.push(SeamSpec {
            id: seam_id.into(),
            a: BoundaryRef {
                panel: "P0".into(),
                side: Side::Right,
                edge: Some("edge_1".into()),
                range: [0.0, 1.0],
                reversed: false,
            },
            b: BoundaryRef {
                panel: target_panel.into(),
                side: Side::Left,
                edge: Some(target_edge.into()),
                range: [0.0, 1.0],
                reversed: false,
            },
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        mode.apply(t, seam_id, "P0");
        assert!(t.compile().is_ok(), "fixture must compile cleanly");
        let aud = audit::report(t).unwrap();
        assert!(aud.valid, "fixture must audit valid");
        assert!(
            aud.warnings.is_empty(),
            "fixture must have 0 warnings before command, got {:?}",
            aud.warnings
        );
    }

    fn assert_refused_atomically(
        t: &GarmentTemplate,
        cmd: Command,
        label: &str,
        expected_substr: Option<&str>,
    ) {
        let before_json = serde_json::to_string(t).unwrap();
        let mut current = t.clone();
        let mut hist = History::default();
        let res = authoring::apply(&current, cmd);
        let err = match res {
            Ok(ed) => {
                hist.record(current);
                current = ed.template;
                panic!(
                    "{label}: command must be refused rather than committing a dangling live seam (seams={:?}, audit={:?})",
                    current.seams,
                    audit::report(&current)
                );
            }
            Err(e) => e,
        };
        if let Some(sub) = expected_substr {
            assert!(
                err.contains(sub),
                "{label}: error '{err}' should mention '{sub}'"
            );
        }
        assert_eq!(
            serde_json::to_string(&current).unwrap(),
            before_json,
            "{label}: template must be 100% byte-identical after refusal"
        );
        assert!(
            !hist.can_undo() && !hist.can_redo(),
            "{label}: History must remain untouched after refusal"
        );
        let aud = audit::report(&current).unwrap();
        assert!(aud.valid && aud.warnings.is_empty());
    }

    #[test]
    fn b2_shape_refuses_dropping_sewn_interior_line_or_hole_including_linked_twin() {
        for mode in InactiveMode::ALL {
            for linked in [false, true] {
                // 1. Dropping an internal line sewn on B (or on LinkedMirror twin).
                {
                    let mut t = base_two_panel();
                    t.panels[1]
                        .polygon
                        .as_mut()
                        .unwrap()
                        .lines
                        .push(InternalLine {
                            id: "line_1".into(),
                            points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                            tangents: vec![DVec2::ZERO; 2],
                            closed: false,
                            group: None,
                        });
                    let target_panel = if linked {
                        let (t2, twin) = add_linked_twin(&t, "B");
                        t = t2;
                        twin
                    } else {
                        "B".into()
                    };
                    attach_live_seam(&mut t, "s_line", &target_panel, "line_1", mode);
                    let mut dropped = t.panels[1].polygon.clone().unwrap();
                    dropped.lines.clear();
                    assert_refused_atomically(
                        &t,
                        Command::Shape {
                            panel: "B".into(),
                            polygon: dropped,
                        },
                        &format!("Shape drop line ({}, linked={linked})", mode.name()),
                        Some("line_1"),
                    );
                }

                // 2. Dropping a hole sewn on B (or on LinkedMirror twin).
                {
                    let mut t = base_two_panel();
                    t.panels[1].polygon.as_mut().unwrap().holes.push(Hole {
                        points: vec![
                            DVec2::new(0.06, 0.06),
                            DVec2::new(0.06, 0.14),
                            DVec2::new(0.14, 0.14),
                            DVec2::new(0.14, 0.06),
                        ],
                        edges: vec!["h1".into(), "h2".into(), "h3".into(), "h4".into()],
                    });
                    let target_panel = if linked {
                        let (t2, twin) = add_linked_twin(&t, "B");
                        t = t2;
                        twin
                    } else {
                        "B".into()
                    };
                    attach_live_seam(&mut t, "s_hole", &target_panel, "h2", mode);
                    let mut dropped = t.panels[1].polygon.clone().unwrap();
                    dropped.holes.clear();
                    assert_refused_atomically(
                        &t,
                        Command::Shape {
                            panel: "B".into(),
                            polygon: dropped,
                        },
                        &format!("Shape drop hole ({}, linked={linked})", mode.name()),
                        Some("h2"),
                    );
                }
            }
        }

        // Positive control: dropping an UNSEWN internal line via Command::Shape still succeeds.
        let mut t = base_two_panel();
        t.panels[1]
            .polygon
            .as_mut()
            .unwrap()
            .lines
            .push(InternalLine {
                id: "line_free".into(),
                points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
        let (t, _) = add_linked_twin(&t, "B");
        let mut dropped = t.panels[1].polygon.clone().unwrap();
        dropped.lines.clear();
        let ed = authoring::apply(
            &t,
            Command::Shape {
                panel: "B".into(),
                polygon: dropped,
            },
        )
        .unwrap();
        assert!(
            ed.template.panels[1]
                .polygon
                .as_ref()
                .unwrap()
                .lines
                .is_empty()
        );
        assert!(
            ed.template.panels[2]
                .polygon
                .as_ref()
                .unwrap()
                .lines
                .is_empty()
        );
    }

    #[test]
    fn b2_linked_mirror_guards_protect_live_inactive_seams_across_all_commands() {
        for mode in InactiveMode::ALL {
            let mname = mode.name();

            // 1. RemoveLine on B while twin carries !is_active seam on line_1.
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "line_1".into(),
                        points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                        tangents: vec![DVec2::ZERO; 2],
                        closed: false,
                        group: None,
                    });
                let (mut t, twin) = add_linked_twin(&t, "B");
                attach_live_seam(&mut t, "s_twin", &twin, "line_1", mode);
                assert_refused_atomically(
                    &t,
                    Command::RemoveLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                    },
                    &format!("RemoveLine ({mname})"),
                    None,
                );
            }

            // 2. ConvertToHole on B while twin carries !is_active seam on shape_1.
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "shape_1".into(),
                        points: vec![
                            DVec2::new(0.06, 0.06),
                            DVec2::new(0.14, 0.06),
                            DVec2::new(0.14, 0.14),
                            DVec2::new(0.06, 0.14),
                        ],
                        tangents: vec![DVec2::ZERO; 4],
                        closed: true,
                        group: None,
                    });
                let (mut t, twin) = add_linked_twin(&t, "B");
                attach_live_seam(&mut t, "s_twin", &twin, "shape_1", mode);
                assert_refused_atomically(
                    &t,
                    Command::ConvertToHole {
                        panel: "B".into(),
                        line: "shape_1".into(),
                    },
                    &format!("ConvertToHole ({mname})"),
                    None,
                );
            }

            // 3. ConvertToInternalShape on B while twin carries !is_active seam on hole edge h2.
            {
                let mut t = base_two_panel();
                t.panels[1].polygon.as_mut().unwrap().holes.push(Hole {
                    points: vec![
                        DVec2::new(0.06, 0.06),
                        DVec2::new(0.06, 0.14),
                        DVec2::new(0.14, 0.14),
                        DVec2::new(0.14, 0.06),
                    ],
                    edges: vec!["h1".into(), "h2".into(), "h3".into(), "h4".into()],
                });
                let (mut t, twin) = add_linked_twin(&t, "B");
                attach_live_seam(&mut t, "s_twin", &twin, "h2", mode);
                assert_refused_atomically(
                    &t,
                    Command::ConvertToInternalShape {
                        panel: "B".into(),
                        hole: 0,
                    },
                    &format!("ConvertToInternalShape ({mname})"),
                    None,
                );
            }

            // 4. SplitLine, TrimLine, ExtendLine on B while twin carries !is_active seam on line_1.
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "line_1".into(),
                        points: vec![
                            DVec2::new(0.04, 0.10),
                            DVec2::new(0.10, 0.10),
                            DVec2::new(0.16, 0.10),
                        ],
                        tangents: vec![DVec2::ZERO; 3],
                        closed: false,
                        group: None,
                    });
                let (mut t, twin) = add_linked_twin(&t, "B");
                attach_live_seam(&mut t, "s_twin", &twin, "line_1", mode);
                assert_refused_atomically(
                    &t,
                    Command::SplitLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        point: 1,
                    },
                    &format!("SplitLine ({mname})"),
                    None,
                );
                assert_refused_atomically(
                    &t,
                    Command::TrimLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        segment: 0,
                    },
                    &format!("TrimLine ({mname})"),
                    None,
                );
                assert_refused_atomically(
                    &t,
                    Command::ExtendLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        at_start: true,
                    },
                    &format!("ExtendLine ({mname})"),
                    None,
                );
            }

            // 5. CleanUpPoints on B while twin carries !is_active seam on the collinear split edge.
            {
                let t0 = base_two_panel();
                let split = authoring::apply(
                    &t0,
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                )
                .unwrap();
                let new_edge = split.template.panels[1]
                    .polygon
                    .as_ref()
                    .unwrap()
                    .edges
                    .iter()
                    .find(|e| e.starts_with("edge_1_"))
                    .unwrap()
                    .clone();
                let (mut t, twin) = add_linked_twin(&split.template, "B");
                attach_live_seam(&mut t, "s_twin", &twin, &new_edge, mode);
                assert_refused_atomically(
                    &t,
                    Command::CleanUpPoints {
                        panels: vec!["B".into()],
                        overlap_m: 1e-4,
                        straight_degrees: Some(1.0),
                    },
                    &format!("CleanUpPoints ({mname})"),
                    None,
                );
            }

            // 6. OptimizeCurvePoints on B while twin carries !is_active seam on a smooth curved outer edge.
            {
                let t0 = base_two_panel();
                // Bend edge_1 gently and split it so its midpoint is a smooth removable curve vertex.
                let mut poly = t0.panels[1].polygon.clone().unwrap();
                let a = poly.points[0];
                let b = poly.points[1];
                poly.curves.insert(
                    "edge_1".into(),
                    [
                        a + (b - a) / 3.0 + DVec2::new(0.0, -0.02),
                        a + (b - a) * (2.0 / 3.0) + DVec2::new(0.0, -0.02),
                    ],
                );
                let mut t1 = authoring::apply(
                    &t0,
                    Command::Shape {
                        panel: "B".into(),
                        polygon: poly,
                    },
                )
                .unwrap()
                .template;
                let half_len =
                    authoring::edge_length(t1.panels[1].polygon.as_ref().unwrap(), "edge_1")
                        .unwrap()
                        * 0.5;
                t1 = authoring::apply(
                    &t1,
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: half_len,
                    },
                )
                .unwrap()
                .template;
                let new_edge = t1.panels[1]
                    .polygon
                    .as_ref()
                    .unwrap()
                    .edges
                    .iter()
                    .find(|e| e.starts_with("edge_1_"))
                    .unwrap()
                    .clone();
                let (mut t, twin) = add_linked_twin(&t1, "B");
                attach_live_seam(&mut t, "s_twin", &twin, &new_edge, mode);
                assert_refused_atomically(
                    &t,
                    Command::OptimizeCurvePoints {
                        panels: vec!["B".into()],
                        ratio: 0.0,
                    },
                    &format!("OptimizeCurvePoints outer edge ({mname})"),
                    None,
                );
            }

            // 7. OptimizeCurvePoints on B while twin carries !is_active seam on a curved internal line.
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "curve_line".into(),
                        points: vec![
                            DVec2::new(0.03, 0.10),
                            DVec2::new(0.10, 0.12),
                            DVec2::new(0.17, 0.10),
                        ],
                        tangents: vec![
                            DVec2::new(0.02, 0.01),
                            DVec2::new(0.02, 0.0),
                            DVec2::new(0.02, -0.01),
                        ],
                        closed: false,
                        group: None,
                    });
                let (mut t, twin) = add_linked_twin(&t, "B");
                attach_live_seam(&mut t, "s_twin", &twin, "curve_line", mode);
                assert_refused_atomically(
                    &t,
                    Command::OptimizeCurvePoints {
                        panels: vec!["B".into()],
                        ratio: 0.0,
                    },
                    &format!("OptimizeCurvePoints internal line ({mname})"),
                    None,
                );
            }

            // 8. ReplaceOutline on unlinked B with !is_active seam on old outer edge or shape,
            //    and on linked B (refused by mirror_links guard).
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "shape_1".into(),
                        points: vec![
                            DVec2::new(0.04, 0.04),
                            DVec2::new(0.16, 0.04),
                            DVec2::new(0.16, 0.16),
                            DVec2::new(0.04, 0.16),
                        ],
                        tangents: vec![DVec2::ZERO; 4],
                        closed: true,
                        group: None,
                    });
                // 8a. Unlinked B with !is_active seam on old outline edge_1.
                let mut t_edge = t.clone();
                attach_live_seam(&mut t_edge, "s_out", "B", "edge_1", mode);
                assert_refused_atomically(
                    &t_edge,
                    Command::ReplaceOutline {
                        panel: "B".into(),
                        line: "shape_1".into(),
                    },
                    &format!("ReplaceOutline unlinked outer edge ({mname})"),
                    None,
                );
                // 8b. Unlinked B with !is_active seam on shape_1.
                let mut t_shape = t.clone();
                attach_live_seam(&mut t_shape, "s_shape", "B", "shape_1", mode);
                assert_refused_atomically(
                    &t_shape,
                    Command::ReplaceOutline {
                        panel: "B".into(),
                        line: "shape_1".into(),
                    },
                    &format!("ReplaceOutline unlinked shape ({mname})"),
                    None,
                );
                // 8c. Linked B with !is_active seam on twin.
                let (mut t_linked, twin) = add_linked_twin(&t, "B");
                attach_live_seam(&mut t_linked, "s_twin", &twin, "edge_1", mode);
                assert_refused_atomically(
                    &t_linked,
                    Command::ReplaceOutline {
                        panel: "B".into(),
                        line: "shape_1".into(),
                    },
                    &format!("ReplaceOutline linked ({mname})"),
                    None,
                );
            }
        }
    }
}

mod join_fix2_b2_rem {
    use fashioncraft::{
        authoring::{self, Command, History, SpreadSide},
        garment::{
            domain::{Hole, InternalLine},
            meshing::MeshingSettings,
            pins::{DeactivatedPanel, MaterialPinTarget, topology_fingerprint},
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side, audit},
            shapes::{self, BooleanOp, Primitive},
            template::{GarmentTemplate, Panel, Placement, SeamZipper},
        },
        model::Pattern,
    };
    use glam::{DVec2, DVec3};

    #[derive(Clone, Copy)]
    enum SeamActivation {
        Active,
        InactiveSeam,
        DeactivatedPartner,
        ZipperZero,
    }

    impl SeamActivation {
        const INACTIVE: [Self; 3] = [
            Self::InactiveSeam,
            Self::DeactivatedPartner,
            Self::ZipperZero,
        ];
        const ALL: [Self; 4] = [
            Self::Active,
            Self::InactiveSeam,
            Self::DeactivatedPartner,
            Self::ZipperZero,
        ];

        fn name(self) -> &'static str {
            match self {
                Self::Active => "active",
                Self::InactiveSeam => "inactive_seams",
                Self::DeactivatedPartner => "deactivated_panels(sewing:true)",
                Self::ZipperZero => "zipper(0.0)",
            }
        }

        fn apply(self, t: &mut GarmentTemplate, seam_id: &str, partner_panel: &str) {
            match self {
                Self::Active => {}
                Self::InactiveSeam => {
                    t.inactive_seams.insert(seam_id.into());
                }
                Self::DeactivatedPartner => {
                    let mut clean = t.clone();
                    clean.seams.clear();
                    clean.inactive_seams.clear();
                    clean.seam_zippers.clear();
                    clean.deactivated_panels.clear();
                    let g0 = clean.compile().unwrap();
                    let pr = g0.panels.iter().find(|p| p.id == partner_panel).unwrap();
                    let targets = pr
                        .vertices
                        .clone()
                        .map(|v| MaterialPinTarget {
                            panel: partner_panel.into(),
                            uv: g0.mesh.uv[v],
                            world: g0.initial_state.x[v],
                        })
                        .collect();
                    t.deactivated_panels.push(DeactivatedPanel {
                        panel: partner_panel.into(),
                        topology: topology_fingerprint(&g0, partner_panel).unwrap(),
                        targets,
                        sewing: true,
                    });
                }
                Self::ZipperZero => {
                    t.seam_zippers.insert(
                        seam_id.into(),
                        SeamZipper {
                            closed: 0.0,
                            width_m: 0.012,
                        },
                    );
                }
            }
        }
    }

    fn v2_rect(id: &str, origin: DVec2, w: f64, h: f64, fabric: &str) -> Panel {
        let ms = MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        };
        Panel {
            id: id.into(),
            name: id.into(),
            pattern: Pattern {
                width: w,
                height: h,
                nx: 1,
                ny: 1,
            },
            polygon: Some(
                shapes::primitive(Primitive::Rectangle, DVec2::new(w, h), 90.0, ms).unwrap(),
            ),
            fabric: fabric.into(),
            grain_degrees: 90.0,
            placement: Placement {
                translation: DVec3::new(origin.x, 1.2, 0.35 + origin.y),
                ..Default::default()
            },
            pins: vec![],
            pin_points: vec![],
            cutting: Default::default(),
            layout_2d: Some(origin),
            layout_rotation_degrees: 0.0,
        }
    }

    fn base_two_panel() -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            v2_rect("P0", DVec2::new(0.0, 0.0), 0.20, 0.20, &fabric),
            v2_rect("B", DVec2::new(0.40, 0.0), 0.20, 0.20, &fabric),
        ];
        t.seams.clear();
        t.inactive_seams.clear();
        t.deactivated_panels.clear();
        t.seam_zippers.clear();
        t.seam_tears.clear();
        t.seam_folds.clear();
        t.seam_strengths.clear();
        t
    }

    fn edge_ref(panel: &str, edge: &str, range: [f64; 2]) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side: Side::Top,
            edge: Some(edge.into()),
            range,
            reversed: false,
        }
    }

    fn attach_seam(
        t: &mut GarmentTemplate,
        seam_id: &str,
        target_panel: &str,
        target_edge: &str,
        mode: SeamActivation,
    ) {
        t.seams.push(SeamSpec {
            id: seam_id.into(),
            a: edge_ref("P0", "edge_1", [0.0, 1.0]),
            b: edge_ref(target_panel, target_edge, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        mode.apply(t, seam_id, "P0");
        assert!(t.compile().is_ok(), "initial fixture must compile");
        let aud = audit::report(t).unwrap();
        assert!(
            aud.valid && aud.warnings.is_empty(),
            "initial fixture must audit valid with 0 warnings, got valid={} warnings={:?}",
            aud.valid,
            aud.warnings
        );
    }

    fn assert_no_dangling_live_seams(t: &GarmentTemplate, label: &str) {
        assert!(
            t.compile().is_ok(),
            "{label}: committed template must compile, got {:?}",
            t.compile().err()
        );
        let aud = audit::report(t).unwrap();
        assert!(
            aud.valid,
            "{label}: committed template must audit valid, got {:?}",
            aud.seams
        );
        let bad_warnings: Vec<_> = aud
            .warnings
            .iter()
            .filter(|w| w.code == "inactive_invalid_reference")
            .collect();
        assert!(
            bad_warnings.is_empty(),
            "{label}: committed template must have 0 inactive_invalid_reference warnings, got {bad_warnings:?}"
        );
        for s in &t.seams {
            for r in s.references() {
                let p = t
                    .panels
                    .iter()
                    .find(|p| p.id == r.panel)
                    .unwrap_or_else(|| {
                        panic!(
                            "{label}: live seam {} references missing panel {}",
                            s.id, r.panel
                        )
                    });
                if let (Some(edge), Some(poly)) = (&r.edge, &p.polygon) {
                    let exists = poly.edges.iter().any(|e| e == edge)
                        || poly.lines.iter().any(|l| l.id == *edge)
                        || poly.holes.iter().any(|h| h.edges.iter().any(|e| e == edge));
                    assert!(
                        exists,
                        "{label}: live seam {} references missing boundary {}.{}",
                        s.id, r.panel, edge
                    );
                }
            }
        }
    }

    fn assert_refused_atomically(t: &GarmentTemplate, cmd: Command, label: &str) {
        let before_json = serde_json::to_string(t).unwrap();
        let mut current = t.clone();
        let mut hist = History::default();
        if let Ok(ed) = authoring::apply(&current, cmd) {
            hist.record(current);
            current = ed.template;
            panic!(
                "{label}: command must be refused rather than committing a dangling live seam (seams={:?}, audit={:?})",
                current.seams,
                audit::report(&current)
            );
        }
        assert_eq!(
            serde_json::to_string(&current).unwrap(),
            before_json,
            "{label}: template must be byte-identical after refusal"
        );
        assert!(
            !hist.can_undo() && !hist.can_redo(),
            "{label}: History must remain untouched after refusal"
        );
        assert_no_dangling_live_seams(&current, label);
    }

    #[test]
    fn b2_rem_cut_and_sew_and_slash_spread_refuse_sewn_cut_line() {
        for mode in SeamActivation::ALL {
            let mname = mode.name();
            let mut t = base_two_panel();
            t.panels[1]
                .polygon
                .as_mut()
                .unwrap()
                .lines
                .push(InternalLine {
                    id: "line_1".into(),
                    points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                });
            attach_seam(&mut t, "s_cut_line", "B", "line_1", mode);

            assert_refused_atomically(
                &t,
                Command::CutAndSew {
                    panel: "B".into(),
                    line: "line_1".into(),
                },
                &format!("CutAndSew along sewn B.line_1 ({mname})"),
            );
            assert_refused_atomically(
                &t,
                Command::SlashSpread {
                    panel: "B".into(),
                    line: "line_1".into(),
                    degrees: 15.0,
                    side: SpreadSide::Right,
                },
                &format!("SlashSpread along sewn B.line_1 ({mname})"),
            );
        }
    }

    #[test]
    fn b2_rem_cut_and_sew_remaps_seams_on_b_half_internal_lines() {
        for mode in SeamActivation::ALL {
            let mname = mode.name();
            let mut t = base_two_panel();
            let b_poly = t.panels[1].polygon.as_mut().unwrap();
            b_poly.lines.push(InternalLine {
                id: "line_cut".into(),
                points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            b_poly.lines.push(InternalLine {
                id: "line_sewn".into(),
                points: vec![DVec2::new(0.04, 0.16), DVec2::new(0.16, 0.16)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            attach_seam(&mut t, "s_other_line", "B", "line_sewn", mode);

            let mut hist = History::default();
            let ed = authoring::apply(
                &t,
                Command::CutAndSew {
                    panel: "B".into(),
                    line: "line_cut".into(),
                },
            )
            .unwrap_or_else(|e| {
                panic!("CutAndSew with uncrossed B.line_sewn ({mname}) must succeed, got: {e}")
            });
            hist.record(t.clone());
            let after = ed.template;

            // Find the newly created second half b_id.
            let b_id = after
                .panels
                .iter()
                .find(|p| p.id != "P0" && p.id != "B")
                .expect("CutAndSew must create second half panel")
                .id
                .clone();
            assert!(
                !after
                    .panels
                    .iter()
                    .find(|p| p.id == "B")
                    .unwrap()
                    .polygon
                    .as_ref()
                    .unwrap()
                    .lines
                    .iter()
                    .any(|l| l.id == "line_sewn"),
                "line_sewn must move off B ({mname})"
            );
            assert!(
                after
                    .panels
                    .iter()
                    .find(|p| p.id == b_id)
                    .unwrap()
                    .polygon
                    .as_ref()
                    .unwrap()
                    .lines
                    .iter()
                    .any(|l| l.id == "line_sewn"),
                "line_sewn must land on {b_id} ({mname})"
            );
            let seam = after
                .seams
                .iter()
                .find(|s| s.id == "s_other_line")
                .expect("s_other_line must remain present");
            assert_eq!(
                seam.b.panel, b_id,
                "s_other_line must be remapped onto {b_id} ({mname}), got {:?}",
                seam.b
            );
            assert_eq!(seam.b.edge.as_deref(), Some("line_sewn"));
            assert_no_dangling_live_seams(&after, &format!("CutAndSew remap b_lines ({mname})"));

            // Reactivating / closing the zipper after CutAndSew must also compile cleanly.
            let mut reactivated = after.clone();
            reactivated.inactive_seams.clear();
            reactivated.deactivated_panels.clear();
            reactivated.seam_zippers.clear();
            assert_no_dangling_live_seams(
                &reactivated,
                &format!("CutAndSew remap b_lines reactivated ({mname})"),
            );

            // Undo / Redo round-trip.
            let undone = hist.restore(&after, false).unwrap().template;
            assert_eq!(
                serde_json::to_string(&undone).unwrap(),
                serde_json::to_string(&t).unwrap()
            );
            let redone = hist.restore(&undone, true).unwrap().template;
            assert_eq!(
                serde_json::to_string(&redone).unwrap(),
                serde_json::to_string(&after).unwrap()
            );
        }

        // Also verify M:N tail references (`b_tail`) pointing to an internal line in the b_id half.
        {
            let mut t = base_two_panel();
            let b_poly = t.panels[1].polygon.as_mut().unwrap();
            b_poly.lines.push(InternalLine {
                id: "line_cut".into(),
                points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            b_poly.lines.push(InternalLine {
                id: "line_sewn".into(),
                points: vec![DVec2::new(0.04, 0.16), DVec2::new(0.16, 0.16)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            t.seams.push(SeamSpec {
                id: "s_tail_line".into(),
                a: edge_ref("P0", "edge_1", [0.0, 1.0]),
                b: edge_ref("B", "edge_3", [0.0, 0.5]),
                a_tail: vec![],
                b_tail: vec![edge_ref("B", "line_sewn", [0.0, 1.0])],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            });
            t.inactive_seams.insert("s_tail_line".into());
            assert_no_dangling_live_seams(&t, "tail fixture");
            let ed = authoring::apply(
                &t,
                Command::CutAndSew {
                    panel: "B".into(),
                    line: "line_cut".into(),
                },
            )
            .unwrap();
            let b_id = ed
                .template
                .panels
                .iter()
                .find(|p| p.id != "P0" && p.id != "B")
                .unwrap()
                .id
                .clone();
            let seam = ed
                .template
                .seams
                .iter()
                .find(|s| s.id == "s_tail_line")
                .unwrap();
            assert_eq!(seam.b_tail[0].panel, b_id);
            assert_eq!(seam.b_tail[0].edge.as_deref(), Some("line_sewn"));
            assert_no_dangling_live_seams(&ed.template, "CutAndSew b_tail remap");
        }
    }

    #[test]
    fn b2_rem_cut_and_sew_and_slash_spread_refuse_crossed_sewn_internal_line() {
        for mode in SeamActivation::ALL {
            let mname = mode.name();
            let mut t = base_two_panel();
            let b_poly = t.panels[1].polygon.as_mut().unwrap();
            b_poly.lines.push(InternalLine {
                id: "line_cut".into(),
                points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            b_poly.lines.push(InternalLine {
                id: "line_cross".into(),
                points: vec![DVec2::new(0.10, 0.04), DVec2::new(0.10, 0.16)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            attach_seam(&mut t, "s_cross_line", "B", "line_cross", mode);

            assert_refused_atomically(
                &t,
                Command::CutAndSew {
                    panel: "B".into(),
                    line: "line_cut".into(),
                },
                &format!("CutAndSew with crossed sewn B.line_cross ({mname})"),
            );
            assert_refused_atomically(
                &t,
                Command::SlashSpread {
                    panel: "B".into(),
                    line: "line_cut".into(),
                    degrees: 15.0,
                    side: SpreadSide::Right,
                },
                &format!("SlashSpread with crossed sewn B.line_cross ({mname})"),
            );
        }
    }

    #[test]
    fn b2_rem_exhaustive_19_command_inactive_no_dangling_live_seam_sweep() {
        let check_outcome =
            |t: &GarmentTemplate, cmd: Command, label: &str, expect_ok: Option<bool>| {
                let before_json = serde_json::to_string(t).unwrap();
                match authoring::apply(t, cmd) {
                    Ok(ed) => {
                        if expect_ok == Some(false) {
                            panic!(
                                "{label}: expected Err but succeeded (seams={:?}, audit={:?})",
                                ed.template.seams,
                                audit::report(&ed.template)
                            );
                        }
                        assert_no_dangling_live_seams(&ed.template, label);
                    }
                    Err(err) => {
                        if expect_ok == Some(true) {
                            panic!("{label}: expected Ok but got Err({err})");
                        }
                        assert_eq!(serde_json::to_string(t).unwrap(), before_json);
                    }
                }
            };

        for mode in SeamActivation::INACTIVE {
            let mname = mode.name();

            // 1. Command::Shape (dropping sewn line)
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "line_1".into(),
                        points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                        tangents: vec![DVec2::ZERO; 2],
                        closed: false,
                        group: None,
                    });
                attach_seam(&mut t, "s_1", "B", "line_1", mode);
                let mut poly = t.panels[1].polygon.clone().unwrap();
                poly.lines.clear();
                check_outcome(
                    &t,
                    Command::Shape {
                        panel: "B".into(),
                        polygon: poly,
                    },
                    &format!("01 Shape ({mname})"),
                    Some(false),
                );
            }

            // 2. Command::RemoveLine
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "line_1".into(),
                        points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                        tangents: vec![DVec2::ZERO; 2],
                        closed: false,
                        group: None,
                    });
                attach_seam(&mut t, "s_2", "B", "line_1", mode);
                check_outcome(
                    &t,
                    Command::RemoveLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                    },
                    &format!("02 RemoveLine ({mname})"),
                    Some(false),
                );
            }

            // 3. Command::ConvertToHole
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "shape_1".into(),
                        points: vec![
                            DVec2::new(0.06, 0.06),
                            DVec2::new(0.14, 0.06),
                            DVec2::new(0.14, 0.14),
                            DVec2::new(0.06, 0.14),
                        ],
                        tangents: vec![DVec2::ZERO; 4],
                        closed: true,
                        group: None,
                    });
                attach_seam(&mut t, "s_3", "B", "shape_1", mode);
                check_outcome(
                    &t,
                    Command::ConvertToHole {
                        panel: "B".into(),
                        line: "shape_1".into(),
                    },
                    &format!("03 ConvertToHole ({mname})"),
                    Some(false),
                );
            }

            // 4. Command::ConvertToInternalShape
            {
                let mut t = base_two_panel();
                t.panels[1].polygon.as_mut().unwrap().holes.push(Hole {
                    points: vec![
                        DVec2::new(0.06, 0.06),
                        DVec2::new(0.06, 0.14),
                        DVec2::new(0.14, 0.14),
                        DVec2::new(0.14, 0.06),
                    ],
                    edges: vec!["h1".into(), "h2".into(), "h3".into(), "h4".into()],
                });
                attach_seam(&mut t, "s_4", "B", "h1", mode);
                check_outcome(
                    &t,
                    Command::ConvertToInternalShape {
                        panel: "B".into(),
                        hole: 0,
                    },
                    &format!("04 ConvertToInternalShape ({mname})"),
                    Some(false),
                );
            }

            // 5, 6, 7. SplitLine, TrimLine, ExtendLine
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "line_1".into(),
                        points: vec![
                            DVec2::new(0.04, 0.10),
                            DVec2::new(0.10, 0.10),
                            DVec2::new(0.16, 0.10),
                        ],
                        tangents: vec![DVec2::ZERO; 3],
                        closed: false,
                        group: None,
                    });
                attach_seam(&mut t, "s_567", "B", "line_1", mode);
                check_outcome(
                    &t,
                    Command::SplitLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        point: 1,
                    },
                    &format!("05 SplitLine ({mname})"),
                    Some(false),
                );
                check_outcome(
                    &t,
                    Command::TrimLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        segment: 0,
                    },
                    &format!("06 TrimLine ({mname})"),
                    Some(false),
                );
                check_outcome(
                    &t,
                    Command::ExtendLine {
                        panel: "B".into(),
                        line: "line_1".into(),
                        at_start: true,
                    },
                    &format!("07 ExtendLine ({mname})"),
                    Some(false),
                );
            }

            // 8. Command::CutAndExtend (sewn line refusal AND sewn outer edge chain-rewrite)
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "line_1".into(),
                        points: vec![DVec2::new(0.10, 0.04), DVec2::new(0.10, 0.16)],
                        tangents: vec![DVec2::ZERO; 2],
                        closed: false,
                        group: None,
                    });
                let mut t_line = t.clone();
                attach_seam(&mut t_line, "s_8a", "B", "line_1", mode);
                check_outcome(
                    &t_line,
                    Command::CutAndExtend {
                        panel: "B".into(),
                        line: "line_1".into(),
                        at_start: true,
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                    &format!("08a CutAndExtend sewn line ({mname})"),
                    Some(false),
                );
                let mut t_edge = t;
                attach_seam(&mut t_edge, "s_8b", "B", "edge_1", mode);
                check_outcome(
                    &t_edge,
                    Command::CutAndExtend {
                        panel: "B".into(),
                        line: "line_1".into(),
                        at_start: true,
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                    &format!("08b CutAndExtend sewn edge ({mname})"),
                    Some(true),
                );
            }

            // 9. Command::CleanUpPoints
            {
                let t0 = base_two_panel();
                let mut t = authoring::apply(
                    &t0,
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                )
                .unwrap()
                .template;
                let new_edge = t.panels[1]
                    .polygon
                    .as_ref()
                    .unwrap()
                    .edges
                    .iter()
                    .find(|e| e.starts_with("edge_1_"))
                    .unwrap()
                    .clone();
                attach_seam(&mut t, "s_9", "B", &new_edge, mode);
                check_outcome(
                    &t,
                    Command::CleanUpPoints {
                        panels: vec!["B".into()],
                        overlap_m: 1e-4,
                        straight_degrees: Some(1.0),
                    },
                    &format!("09 CleanUpPoints ({mname})"),
                    Some(false),
                );
            }

            // 10. Command::OptimizeCurvePoints
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "curve_line".into(),
                        points: vec![
                            DVec2::new(0.03, 0.10),
                            DVec2::new(0.10, 0.12),
                            DVec2::new(0.17, 0.10),
                        ],
                        tangents: vec![
                            DVec2::new(0.02, 0.01),
                            DVec2::new(0.02, 0.0),
                            DVec2::new(0.02, -0.01),
                        ],
                        closed: false,
                        group: None,
                    });
                attach_seam(&mut t, "s_10", "B", "curve_line", mode);
                check_outcome(
                    &t,
                    Command::OptimizeCurvePoints {
                        panels: vec!["B".into()],
                        ratio: 0.0,
                    },
                    &format!("10 OptimizeCurvePoints ({mname})"),
                    Some(false),
                );
            }

            // 11. Command::RemovePoint (collinear join rewrite + non-collinear refusal)
            {
                let t0 = base_two_panel();
                let mut t_col = authoring::apply(
                    &t0,
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                )
                .unwrap()
                .template;
                let new_edge = t_col.panels[1]
                    .polygon
                    .as_ref()
                    .unwrap()
                    .edges
                    .iter()
                    .find(|e| e.starts_with("edge_1_"))
                    .unwrap()
                    .clone();
                attach_seam(&mut t_col, "s_11a", "B", &new_edge, mode);
                check_outcome(
                    &t_col,
                    Command::RemovePoint {
                        panel: "B".into(),
                        point: 1,
                    },
                    &format!("11a RemovePoint collinear ({mname})"),
                    Some(true),
                );
                let mut t_corner = base_two_panel();
                attach_seam(&mut t_corner, "s_11b", "B", "edge_1", mode);
                check_outcome(
                    &t_corner,
                    Command::RemovePoint {
                        panel: "B".into(),
                        point: 0,
                    },
                    &format!("11b RemovePoint corner ({mname})"),
                    Some(false),
                );
            }

            // 12. Command::ReplaceOutline
            {
                let mut t = base_two_panel();
                t.panels[1]
                    .polygon
                    .as_mut()
                    .unwrap()
                    .lines
                    .push(InternalLine {
                        id: "shape_1".into(),
                        points: vec![
                            DVec2::new(0.04, 0.04),
                            DVec2::new(0.16, 0.04),
                            DVec2::new(0.16, 0.16),
                            DVec2::new(0.04, 0.16),
                        ],
                        tangents: vec![DVec2::ZERO; 4],
                        closed: true,
                        group: None,
                    });
                attach_seam(&mut t, "s_12", "B", "shape_1", mode);
                check_outcome(
                    &t,
                    Command::ReplaceOutline {
                        panel: "B".into(),
                        line: "shape_1".into(),
                    },
                    &format!("12 ReplaceOutline ({mname})"),
                    Some(false),
                );
            }

            // 13. Command::Boolean
            {
                let mut t = base_two_panel();
                let fabric = t.fabrics[0].id.clone();
                t.panels
                    .push(v2_rect("TOOL", DVec2::new(0.50, 0.05), 0.15, 0.15, &fabric));
                attach_seam(&mut t, "s_13", "B", "edge_1", mode);
                check_outcome(
                    &t,
                    Command::Boolean {
                        a: "B".into(),
                        b: "TOOL".into(),
                        op: BooleanOp::Union,
                        keep_tool: true,
                    },
                    &format!("13 Boolean ({mname})"),
                    None,
                );
            }

            // 14. Command::Unfold (fold edge refusal + non-fold preservation)
            {
                let mut t_fold = base_two_panel();
                attach_seam(&mut t_fold, "s_14a", "B", "edge_2", mode);
                check_outcome(
                    &t_fold,
                    Command::Unfold {
                        panel: "B".into(),
                        edge: "edge_2".into(),
                    },
                    &format!("14a Unfold sewn fold edge ({mname})"),
                    Some(false),
                );
                let mut t_keep = base_two_panel();
                attach_seam(&mut t_keep, "s_14b", "B", "edge_4", mode);
                check_outcome(
                    &t_keep,
                    Command::Unfold {
                        panel: "B".into(),
                        edge: "edge_2".into(),
                    },
                    &format!("14b Unfold non-fold edge ({mname})"),
                    Some(true),
                );
            }

            // 15. Command::DartCutSew
            {
                let mut t = base_two_panel();
                attach_seam(&mut t, "s_15", "B", "edge_1", mode);
                check_outcome(
                    &t,
                    Command::DartCutSew {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        left_t: 0.35,
                        right_t: 0.65,
                        apex: DVec2::new(0.10, 0.08),
                    },
                    &format!("15 DartCutSew ({mname})"),
                    None,
                );
            }

            // 16. Command::MergeAlongSeam (remapping !is_active seams on b_id outer/line/hole)
            {
                let mut t = base_two_panel();
                let fabric = t.fabrics[0].id.clone();
                let mut c = v2_rect("C", DVec2::new(0.70, 0.0), 0.20, 0.20, &fabric);
                c.polygon.as_mut().unwrap().lines.push(InternalLine {
                    id: "c_line".into(),
                    points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                });
                t.panels.push(c);
                t.seams.push(SeamSpec {
                    id: "s_merge".into(),
                    a: edge_ref("B", "edge_2", [0.0, 1.0]),
                    b: edge_ref("C", "edge_4", [0.0, 1.0]),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: true,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                });
                attach_seam(&mut t, "s_16", "C", "c_line", mode);
                check_outcome(
                    &t,
                    Command::MergeAlongSeam {
                        seam: "s_merge".into(),
                    },
                    &format!("16 MergeAlongSeam ({mname})"),
                    Some(true),
                );
            }

            // 17. Command::RemovePanels / RemovePanel
            {
                let mut t = base_two_panel();
                attach_seam(&mut t, "s_17", "B", "edge_1", mode);
                check_outcome(
                    &t,
                    Command::RemovePanels {
                        panels: vec!["B".into()],
                    },
                    &format!("17a RemovePanels ({mname})"),
                    Some(true),
                );
                check_outcome(
                    &t,
                    Command::RemovePanel { panel: "B".into() },
                    &format!("17b RemovePanel ({mname})"),
                    Some(true),
                );
            }

            // 18. Command::ArchivePanels & SplitBoundary
            {
                let mut t = base_two_panel();
                attach_seam(&mut t, "s_18", "B", "edge_1", mode);
                check_outcome(
                    &t,
                    Command::ArchivePanels {
                        panels: vec!["B".into()],
                    },
                    &format!("18a ArchivePanels ({mname})"),
                    Some(true),
                );
                check_outcome(
                    &t,
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                    &format!("18b SplitBoundary ({mname})"),
                    Some(true),
                );
            }

            // 19. Command::CutAndSew & Command::SlashSpread
            {
                let mut t = base_two_panel();
                let b_poly = t.panels[1].polygon.as_mut().unwrap();
                b_poly.lines.push(InternalLine {
                    id: "line_cut".into(),
                    points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                });
                b_poly.lines.push(InternalLine {
                    id: "line_sewn".into(),
                    points: vec![DVec2::new(0.04, 0.16), DVec2::new(0.16, 0.16)],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                });
                let mut t_cut_sewn = t.clone();
                attach_seam(&mut t_cut_sewn, "s_19a", "B", "line_cut", mode);
                check_outcome(
                    &t_cut_sewn,
                    Command::CutAndSew {
                        panel: "B".into(),
                        line: "line_cut".into(),
                    },
                    &format!("19a CutAndSew on sewn cut line ({mname})"),
                    Some(false),
                );
                check_outcome(
                    &t_cut_sewn,
                    Command::SlashSpread {
                        panel: "B".into(),
                        line: "line_cut".into(),
                        degrees: 15.0,
                        side: SpreadSide::Right,
                    },
                    &format!("19b SlashSpread on sewn cut line ({mname})"),
                    Some(false),
                );

                let mut t_b_line = t;
                attach_seam(&mut t_b_line, "s_19c", "B", "line_sewn", mode);
                check_outcome(
                    &t_b_line,
                    Command::CutAndSew {
                        panel: "B".into(),
                        line: "line_cut".into(),
                    },
                    &format!("19c CutAndSew remapping b_half line ({mname})"),
                    Some(true),
                );
                check_outcome(
                    &t_b_line,
                    Command::SlashSpread {
                        panel: "B".into(),
                        line: "line_cut".into(),
                        degrees: 15.0,
                        side: SpreadSide::Right,
                    },
                    &format!("19d SlashSpread preserving b_half line ({mname})"),
                    Some(true),
                );
            }
        }
    }
}
