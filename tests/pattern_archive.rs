//! The pattern archive: pieces taken off the board and out of the simulation, kept in the
//! document with their seams, and brought back where they were.
use fashioncraft::{
    authoring::{self, Command},
    fitting::FittingProject,
    garment::{GarmentTemplate, presets::GarmentKind},
};

fn tshirt() -> GarmentTemplate {
    FittingProject::basic(
        GarmentKind::Tshirt,
        1,
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj"),
    )
    .template
}

fn run(t: &GarmentTemplate, command: Command) -> Result<GarmentTemplate, String> {
    authoring::apply(t, command).map(|edit| edit.template)
}

#[test]
fn archived_pieces_leave_the_board_and_come_back_where_they_were() {
    let original = tshirt();
    let front = original.panels[0].clone();
    let seams = original.seams.len();
    assert!(seams > 0 && original.panels.len() == 2);
    let archived = run(
        &original,
        Command::ArchivePanels {
            panels: vec![front.id.clone()],
        },
    )
    .unwrap();
    assert_eq!(archived.panels.len(), 1);
    // Every seam joined the front to the back: none is left on the board.
    assert!(archived.seams.is_empty());
    assert_eq!(archived.archive.len(), 1);
    assert_eq!(archived.archive[0].names, vec![front.name.clone()]);
    archived.compile().unwrap();

    let id = archived.archive[0].id.clone();
    let restored = run(&archived, Command::RestoreArchived { id }).unwrap();
    assert!(restored.archive.is_empty());
    assert_eq!(restored.panels.len(), 2);
    assert_eq!(restored.seams.len(), seams, "its seams are sewn again");
    let back = restored
        .panels
        .iter()
        .find(|p| p.id == front.id)
        .expect("the piece keeps its id");
    assert_eq!(back.name, front.name);
    assert_eq!(
        serde_json::to_value(&back.placement).unwrap(),
        serde_json::to_value(&front.placement).unwrap(),
        "same 3D arrangement"
    );
    let at = |t: &GarmentTemplate| {
        let i = t.panels.iter().position(|p| p.id == front.id).unwrap();
        authoring::layout(t, i)
    };
    assert!(at(&restored).distance(at(&original)) < 1e-9);
    restored.compile().unwrap();
}

#[test]
fn deleting_from_the_archive_keeps_the_drape_and_refusals_change_nothing() {
    let original = tshirt();
    let ids: Vec<String> = original.panels.iter().map(|p| p.id.clone()).collect();
    // Every piece can go to the archive, leaving an empty board.
    let all = run(
        &original,
        Command::ArchivePanels {
            panels: ids.clone(),
        },
    )
    .unwrap();
    assert!(all.panels.is_empty() && !all.archive.is_empty());
    assert!(
        run(
            &original,
            Command::ArchivePanels {
                panels: vec!["missing".into()]
            }
        )
        .is_err()
    );
    let archived = run(
        &original,
        Command::ArchivePanels {
            panels: vec![ids[1].clone()],
        },
    )
    .unwrap();
    let id = archived.archive[0].id.clone();
    let edit = authoring::apply(&archived, Command::DeleteArchived { id: id.clone() }).unwrap();
    assert!(edit.template.archive.is_empty());
    // Dropping archived pieces never touches the simulated garment.
    assert!(!edit.reset_simulation);
    assert!(run(&edit.template, Command::RestoreArchived { id }).is_err());
}

#[test]
fn the_archive_is_saved_with_the_document() {
    let original = tshirt();
    let archived = run(
        &original,
        Command::ArchivePanels {
            panels: vec![original.panels[0].id.clone()],
        },
    )
    .unwrap();
    let text = serde_json::to_string(&archived).unwrap();
    let back: GarmentTemplate = serde_json::from_str(&text).unwrap();
    assert_eq!(back.archive.len(), 1);
    assert!(
        !serde_json::to_string(&original)
            .unwrap()
            .contains("\"archive\"")
    );
}

mod join_fix2_l1_new {
    use fashioncraft::{
        authoring::{self, Command, History},
        garment::{
            meshing::MeshingSettings,
            pins::{DeactivatedPanel, MaterialPinTarget, topology_fingerprint},
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side, audit},
            shapes::Primitive,
            template::{GarmentTemplate, Panel, Placement, SeamFold, SeamZipper},
        },
        model::Pattern,
    };
    use glam::{DVec2, DVec3};

    #[derive(Clone, Copy)]
    enum Mode {
        Active,
        InactiveSeam,
        DeactivatedPartner,
        ZipperZero,
    }

    impl Mode {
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
    }

    fn rect_panel(id: &str, origin: DVec2, fabric: &str) -> Panel {
        Panel {
            id: id.into(),
            name: id.into(),
            pattern: Pattern {
                width: 0.20,
                height: 0.20,
                nx: 4,
                ny: 4,
            },
            polygon: None,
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

    fn deactivate_panel(t: &mut GarmentTemplate, panel_id: &str) {
        let mut clean = t.clone();
        clean.seams.clear();
        clean.inactive_seams.clear();
        clean.seam_zippers.clear();
        clean.seam_tears.clear();
        clean.seam_folds.clear();
        clean.seam_strengths.clear();
        clean.deactivated_panels.clear();
        let g0 = clean.compile().unwrap();
        let pr = g0.panels.iter().find(|p| p.id == panel_id).unwrap();
        let targets = pr
            .vertices
            .clone()
            .map(|v| MaterialPinTarget {
                panel: panel_id.into(),
                uv: g0.mesh.uv[v],
                world: g0.initial_state.x[v],
            })
            .collect();
        t.deactivated_panels.push(DeactivatedPanel {
            panel: panel_id.into(),
            topology: topology_fingerprint(&g0, panel_id).unwrap(),
            targets,
            sewing: true,
        });
    }

    fn legacy_rect_template(mode: Mode, tail_case: bool) -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            rect_panel("P0", DVec2::new(0.0, 0.0), &fabric),
            rect_panel("panel_1", DVec2::new(0.40, 0.0), &fabric),
        ];
        t.seams.clear();
        t.inactive_seams.clear();
        t.deactivated_panels.clear();
        t.seam_zippers.clear();
        t.seam_tears.clear();
        t.seam_folds.clear();
        t.seam_strengths.clear();

        let rect_ref = |panel: &str, side: Side, range: [f64; 2]| BoundaryRef {
            panel: panel.into(),
            side,
            edge: None,
            range,
            reversed: false,
        };
        let seam = if tail_case {
            SeamSpec {
                id: "s_legacy_rect".into(),
                a: rect_ref("P0", Side::Right, [0.0, 1.0]),
                b: rect_ref("panel_1", Side::Left, [0.0, 0.5]),
                a_tail: vec![],
                b_tail: vec![rect_ref("panel_1", Side::Left, [0.5, 1.0])],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            }
        } else {
            SeamSpec {
                id: "s_legacy_rect".into(),
                a: rect_ref("P0", Side::Right, [0.0, 1.0]),
                b: rect_ref("panel_1", Side::Left, [0.0, 1.0]),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: true,
            }
        };
        t.seams.push(seam);
        t.seam_folds.insert(
            "s_legacy_rect".into(),
            SeamFold {
                angle: 30.0,
                strength: 1.0,
            },
        );
        t.seam_tears
            .insert("s_legacy_rect".into(), vec![[0.2, 0.4]]);
        t.seam_strengths.insert("s_legacy_rect".into(), 0.75);
        match mode {
            Mode::Active => {}
            Mode::InactiveSeam => {
                t.inactive_seams.insert("s_legacy_rect".into());
            }
            Mode::DeactivatedPartner => {
                deactivate_panel(&mut t, "panel_1");
            }
            Mode::ZipperZero => {
                t.seam_zippers.insert(
                    "s_legacy_rect".into(),
                    SeamZipper {
                        closed: 0.0,
                        width_m: 0.012,
                    },
                );
            }
        }
        assert!(
            t.compile().is_ok(),
            "initial rectangular fixture must compile"
        );
        let aud = audit::report(&t).unwrap();
        assert!(
            aud.valid && aud.warnings.is_empty(),
            "initial rectangular fixture must audit cleanly: {aud:?}"
        );
        t
    }

    #[test]
    fn l1_new_restore_archived_drops_legacy_none_edge_when_partner_reused_as_polygon() {
        for tail_case in [false, true] {
            for mode in Mode::ALL {
                let mname = mode.name();
                let base = legacy_rect_template(mode, tail_case);
                let archived = authoring::apply(
                    &base,
                    Command::ArchivePanels {
                        panels: vec!["P0".into()],
                    },
                )
                .unwrap()
                .template;

                // Positive control: (None, None) rectangular partner still restores cleanly.
                {
                    let aid = archived.archive[0].id.clone();
                    let restored =
                        authoring::apply(&archived, Command::RestoreArchived { id: aid })
                            .unwrap()
                            .template;
                    assert_eq!(
                        restored.seams.len(),
                        1,
                        "control (None, None) must restore seam ({mname}, tail={tail_case})"
                    );
                    assert_eq!(restored.seam_folds.len(), 1);
                    assert_eq!(restored.seam_tears.len(), 1);
                    assert_eq!(restored.seam_strengths.len(), 1);
                    if matches!(mode, Mode::InactiveSeam) {
                        assert!(restored.inactive_seams.contains("s_legacy_rect"));
                    }
                    if matches!(mode, Mode::ZipperZero) {
                        assert!(restored.seam_zippers.contains_key("s_legacy_rect"));
                    }
                    assert!(restored.compile().is_ok());
                    let aud = audit::report(&restored).unwrap();
                    assert!(
                        aud.valid && aud.warnings.is_empty(),
                        "control audit: {aud:?}"
                    );
                }

                // Legacy pre-fix2 document: partner "panel_1" was deleted and its ID reused by
                // a v2 polygon panel (panel.polygon == Some(_)), while archive holds edge == None.
                let mut legacy = authoring::apply(
                    &archived,
                    Command::RemovePanel {
                        panel: "panel_1".into(),
                    },
                )
                .unwrap()
                .template;
                let fabric = legacy.fabrics[0].id.clone();
                legacy = authoring::apply(
                    &legacy,
                    Command::Primitive {
                        kind: Primitive::Rectangle,
                        origin: DVec2::new(0.40, 0.0),
                        size: DVec2::new(0.20, 0.20),
                        sweep_degrees: 90.0,
                        meshing: MeshingSettings {
                            target_edge_m: 0.05,
                            ..Default::default()
                        },
                        fabric,
                        replace: false,
                    },
                )
                .unwrap()
                .template;
                legacy.panels.last_mut().unwrap().id = "panel_1".into();
                if matches!(mode, Mode::DeactivatedPartner) {
                    deactivate_panel(&mut legacy, "panel_1");
                }
                let loaded: GarmentTemplate =
                    serde_json::from_str(&serde_json::to_string(&legacy).unwrap()).unwrap();
                let aid = loaded.archive[0].id.clone();

                let mut hist = History::default();
                let ed = authoring::apply(&loaded, Command::RestoreArchived { id: aid })
                    .unwrap_or_else(|e| {
                        panic!("RestoreArchived must succeed ({mname}, tail={tail_case}): {e}")
                    });
                hist.record(loaded.clone());
                let restored = ed.template;

                assert!(restored.archive.is_empty());
                assert!(restored.panels.iter().any(|p| p.id == "P0"));
                assert!(
                    restored.seams.is_empty(),
                    "L-1-new: legacy (None, Some(_)) crossing seam must be dropped ({mname}, tail={tail_case}), got {:?}",
                    restored.seams
                );
                assert!(
                    restored.seam_folds.is_empty()
                        && restored.seam_zippers.is_empty()
                        && restored.seam_tears.is_empty()
                        && restored.seam_strengths.is_empty()
                        && restored.inactive_seams.is_empty(),
                    "L-1-new: all 5 seam maps for dropped seam must be cleared ({mname}, tail={tail_case})"
                );
                assert!(restored.compile().is_ok());
                let aud = audit::report(&restored).unwrap();
                assert!(
                    aud.valid && aud.warnings.is_empty(),
                    "L-1-new: restored template must audit valid with 0 warnings ({mname}, tail={tail_case}), got {aud:?}"
                );

                // Undo / Redo round-trip.
                let undone = hist.restore(&restored, false).unwrap().template;
                assert_eq!(
                    serde_json::to_string(&undone).unwrap(),
                    serde_json::to_string(&loaded).unwrap()
                );
                let redone = hist.restore(&undone, true).unwrap().template;
                assert_eq!(
                    serde_json::to_string(&redone).unwrap(),
                    serde_json::to_string(&restored).unwrap()
                );
            }
        }
    }
}
