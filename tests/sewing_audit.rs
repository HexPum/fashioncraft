use fashioncraft::garment::{
    GarmentTemplate,
    seam::{BoundaryRef, Side, audit::report},
};

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-11, "{a} != {b}");
}

#[test]
fn valid_report_matches_compiler_without_mutating_input() {
    let t = GarmentTemplate::two_panel_demo();
    let before = serde_json::to_string(&t).unwrap();
    let a = report(&t).unwrap();
    assert!(a.valid);
    assert_eq!(
        a.seams[0].lengths_m.unwrap(),
        t.compile().unwrap().seams[0].lengths
    );
    close(a.seams[0].lengths_m.unwrap()[0], 0.6);
    assert_eq!(a.seams[0].intervals.len(), 2);
    assert!(a.seams[0].intervals.iter().all(|i| !i.requires_easing));
    assert_eq!(serde_json::to_string(&t).unwrap(), before);
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&report(&t).unwrap()).unwrap()
    );
    let mut moved = t.clone();
    moved.panels[1].placement.translation *= 5.;
    moved.panels[1].grain_degrees += 45.;
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&report(&moved).unwrap()).unwrap()
    );
}

#[test]
fn equal_total_lengths_can_require_local_easing() {
    let mut t = GarmentTemplate::two_panel_demo();
    t.seams[0].notches = vec![[0.25, 0.75]];
    let a = report(&t).unwrap();
    assert!(!a.valid);
    close(a.seams[0].difference_m.unwrap(), 0.);
    assert!(a.seams[0].intervals.iter().all(|i| i.requires_easing));
    close(a.seams[0].intervals[0].difference_m, 0.3);
    close(a.seams[0].intervals[1].difference_m, -0.3);
    assert!(t.compile().is_err());
    t.seams[0].allow_ease = true;
    assert!(report(&t).unwrap().valid);
    assert!(t.compile().is_ok());
}

#[test]
fn partial_chained_and_reversed_lengths_use_compiler_correspondence() {
    let mut t = GarmentTemplate::two_panel_demo();
    let s = &mut t.seams[0];
    s.a.range = [0., 0.25];
    s.a.reversed = true;
    let mut tail = s.a.clone();
    tail.range = [0.5, 0.75];
    s.a_tail.push(tail);
    s.b.range = [0.25, 0.75];
    s.b.reversed = true;
    s.reverse_b = true;
    s.notches = vec![[0.3, 0.4]];
    s.allow_ease = true;
    let a = report(&t).unwrap();
    assert!(a.valid);
    let compiled = t.compile().unwrap();
    assert_eq!(a.seams[0].lengths_m.unwrap(), compiled.seams[0].lengths);
    close(a.seams[0].a[0].length_m.unwrap(), 0.15);
    close(a.seams[0].a[1].length_m.unwrap(), 0.15);
    close(a.seams[0].intervals[0].lengths_m[0], 0.09);
    close(a.seams[0].intervals[0].lengths_m[1], 0.12);
}

#[test]
fn broken_seam_does_not_hide_other_seams_or_valid_side_lengths() {
    let mut t = GarmentTemplate::two_panel_demo();
    let mut broken = t.seams[0].clone();
    broken.id = "broken".into();
    broken.a.panel = "missing".into();
    broken.b.range = [0., 0.1];
    t.seams[0].a.range = [0.2, 1.];
    t.seams[0].b.range = [0.2, 1.];
    t.seams.push(broken);
    let a = report(&t).unwrap();
    assert!(!a.valid);
    assert!(a.seams[0].errors.is_empty());
    assert!(a.seams[1].lengths_m.is_none());
    assert_eq!(a.seams[1].a[0].errors[0].code, "invalid_reference");
    close(a.seams[1].b[0].length_m.unwrap(), 0.06);
}

#[test]
fn invalid_ranges_notches_and_stiffness_are_reported() {
    for range in [[0.5, 0.5], [-0.1, 1.], [0., 1.1], [f64::NAN, 1.]] {
        let mut t = GarmentTemplate::two_panel_demo();
        t.seams[0].a.range = range;
        let a = report(&t).unwrap();
        assert!(!a.valid);
        assert!(!a.seams[0].a[0].errors.is_empty());
        assert!(serde_json::to_string(&a).is_ok());
    }
    for notches in [
        vec![[0., 0.1]],
        vec![[0.7, 0.7], [0.5, 0.5]],
        vec![[f64::NAN, 0.5]],
    ] {
        let mut t = GarmentTemplate::two_panel_demo();
        t.seams[0].notches = notches;
        let a = report(&t).unwrap();
        assert!(!a.valid);
        assert!(a.seams[0].intervals.is_empty());
    }
    for stiffness in [0., -1., f64::INFINITY, f64::NAN] {
        let mut t = GarmentTemplate::two_panel_demo();
        t.seams[0].stiffness = stiffness;
        assert!(!report(&t).unwrap().valid);
    }
}

#[test]
fn duplicate_ids_and_self_ownership_are_errors() {
    let mut t = GarmentTemplate::two_panel_demo();
    t.seams.push(t.seams[0].clone());
    let a = report(&t).unwrap();
    assert!(!a.valid);
    for s in a.seams {
        assert!(s.errors.iter().any(|e| e.code == "duplicate_id"));
        assert!(s.errors.iter().any(|e| e.code == "overlapping_ownership"));
    }
    t.seams.truncate(1);
    t.seams[0].b = t.seams[0].a.clone();
    assert!(!report(&t).unwrap().valid);
    t.seams[0].id = "invalid id".into();
    assert!(
        report(&t).unwrap().seams[0]
            .errors
            .iter()
            .any(|e| e.code == "invalid_id")
    );
}

#[test]
fn touching_ranges_are_junctions_but_not_overlapping_ownership() {
    let mut t = GarmentTemplate::two_panel_demo();
    t.seams[0].a.range = [0., 0.5];
    t.seams[0].b.range = [0., 0.5];
    let mut second = t.seams[0].clone();
    second.id = "second".into();
    second.a.range = [0.5, 1.];
    second.b.range = [0.5, 1.];
    second.a.reversed = true;
    t.seams.push(second);
    let a = report(&t).unwrap();
    assert!(a.valid);
    assert_eq!(a.junctions.len(), 2);
    assert!(a.junctions.iter().all(|j| j.degree == 2));
    assert!(
        a.junctions
            .iter()
            .flat_map(|j| &j.endpoints)
            .all(|e| e.boundary_parameter == 0.5)
    );
    t.seams[1].a.range[0] = 0.49;
    t.seams[1].allow_ease = true;
    assert!(!report(&t).unwrap().valid);
}

#[test]
fn different_edges_meet_at_material_corners_not_world_positions() {
    let mut t = GarmentTemplate::two_panel_demo();
    let mut second = t.seams[0].clone();
    second.id = "top".into();
    second.a.side = Side::Top;
    second.b.side = Side::Top;
    t.seams.push(second);
    let a = report(&t).unwrap();
    assert!(a.valid);
    assert_eq!(a.junctions.len(), 2);
    assert!(a.junctions.iter().all(|j| j.degree == 2));
}

#[test]
fn unsupported_geometry_and_excessive_counts_fail_explicitly() {
    let mut t = GarmentTemplate::two_panel_demo();
    t.panels[0].pattern.width = -1.;
    assert!(report(&t).is_err());
    let mut t = GarmentTemplate::two_panel_demo();
    t.seams = vec![t.seams[0].clone(); fashioncraft::garment::template::MAX_SEAMS + 1];
    assert!(report(&t).is_err());
    let mut t = GarmentTemplate::two_panel_demo();
    t.seams[0].a_tail = vec![t.seams[0].a.clone(); 128];
    assert!(!report(&t).unwrap().valid);
    let mut t = GarmentTemplate::two_panel_demo();
    t.seams.clear();
    assert!(report(&t).unwrap().valid);
}

#[test]
fn polygon_named_edges_and_missing_edges_are_resolved_like_compiler() {
    use fashioncraft::garment::{
        meshing::MeshingSettings,
        shapes::{self, Primitive},
    };
    use glam::DVec2;
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    for p in &mut t.panels {
        p.pins.clear();
        p.polygon = Some(
            shapes::primitive(
                Primitive::Rectangle,
                DVec2::new(0.4, 0.6),
                90.,
                MeshingSettings {
                    target_edge_m: 0.1,
                    ..Default::default()
                },
            )
            .unwrap(),
        );
    }
    t.seams[0].a.edge = Some(t.panels[0].polygon.as_ref().unwrap().edges[0].clone());
    t.seams[0].b.edge = Some(t.panels[1].polygon.as_ref().unwrap().edges[0].clone());
    let a = report(&t).unwrap();
    assert!(a.valid);
    assert_eq!(
        a.seams[0].lengths_m.unwrap(),
        t.compile().unwrap().seams[0].lengths
    );
    t.seams[0].b.edge = Some("absent".into());
    assert!(!report(&t).unwrap().valid);
    t.seams[0].b.edge = None;
    assert!(!report(&t).unwrap().valid);
}

#[test]
fn cli_emits_json_for_bad_sewing_and_exits_nonzero() {
    let t = GarmentTemplate::two_panel_demo();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("template with spaces.json");
    let invoke = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_cloth-template"))
            .args(["audit-sewing", file.to_str().unwrap()])
            .output()
            .unwrap()
    };
    std::fs::write(&file, serde_json::to_vec(&t).unwrap()).unwrap();
    let output = invoke();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut t = t;
    t.seams[0].a = BoundaryRef {
        panel: "absent".into(),
        ..t.seams[0].a.clone()
    };
    std::fs::write(&file, serde_json::to_vec(&t).unwrap()).unwrap();
    let output = invoke();
    assert!(!output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["valid"], false);
    assert_eq!(value["seams"][0]["a"][0]["panel_id"], "absent");
}

#[test]
fn dense_conflicts_report_every_affected_seam_without_pair_explosion() {
    let mut t = GarmentTemplate::two_panel_demo();
    let original = t.seams[0].clone();
    t.seams = (0..96)
        .map(|i| {
            let mut s = original.clone();
            s.id = format!("seam-{i}");
            s
        })
        .collect();
    let a = report(&t).unwrap();
    assert!(!a.valid);
    assert_eq!(a.seams.len(), 96);
    for s in &a.seams {
        assert_eq!(
            s.errors
                .iter()
                .filter(|e| e.code == "overlapping_ownership")
                .count(),
            2
        );
    }
    assert!(a.junctions.iter().all(|j| j.degree == 96));
}

#[test]
fn audit_validity_agrees_with_compiler_across_sewing_policies() {
    for range in [[0., 1.], [0.1, 0.6], [0.9, 0.2]] {
        for reverse in [false, true] {
            for ease in [false, true] {
                for knots in [vec![], vec![[0.2, 0.7]], vec![[0.8, 0.2], [0.4, 0.5]]] {
                    let mut t = GarmentTemplate::two_panel_demo();
                    t.seams[0].a.range = range;
                    t.seams[0].a.reversed = reverse;
                    t.seams[0].reverse_b = !reverse;
                    t.seams[0].allow_ease = ease;
                    t.seams[0].notches = knots;
                    assert_eq!(report(&t).unwrap().valid, t.compile().is_ok());
                }
            }
        }
    }
}

#[test]
fn curved_boundary_audit_matches_compiler_and_finds_local_mismatch() {
    use fashioncraft::garment::{
        meshing::MeshingSettings,
        shapes::{self, Primitive},
    };
    use glam::DVec2;
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    for p in &mut t.panels {
        p.pins.clear();
        p.polygon = Some(
            shapes::primitive(
                Primitive::Ellipse,
                DVec2::new(0.4, 0.6),
                90.,
                MeshingSettings {
                    target_edge_m: 0.08,
                    ..Default::default()
                },
            )
            .unwrap(),
        );
    }
    t.seams[0].a.edge = Some(t.panels[0].polygon.as_ref().unwrap().edges[0].clone());
    t.seams[0].b.edge = Some(t.panels[1].polygon.as_ref().unwrap().edges[0].clone());
    t.seams[0].a.range = [0.2, 0.8];
    t.seams[0].b.range = [0.2, 0.8];
    t.seams[0].b.reversed = true;
    let a = report(&t).unwrap();
    assert!(a.valid);
    assert_eq!(
        a.seams[0].lengths_m.unwrap(),
        t.compile().unwrap().seams[0].lengths
    );
    t.seams[0].notches = vec![[0.2, 0.8]];
    let a = report(&t).unwrap();
    assert!(!a.valid);
    assert!(a.seams[0].intervals.iter().all(|i| i.requires_easing));
}

#[test]
fn cli_project_mode_reads_rest_template_without_loading_avatar() {
    use fashioncraft::{fitting::FittingProject, garment::presets::GarmentKind};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Garment.fashioncraft");
    let mut p = FittingProject::basic(
        GarmentKind::Tshirt,
        0,
        dir.path().join("missing-avatar.obj"),
    );
    p.template = GarmentTemplate::two_panel_demo();
    let invoke = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_cloth-template"))
            .args(["audit-sewing", "--project", file.to_str().unwrap()])
            .output()
            .unwrap()
    };
    std::fs::write(&file, serde_json::to_vec(&p).unwrap()).unwrap();
    let output = invoke();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["valid"], true);
    assert_eq!(value["seams"][0]["seam_id"], "centre-seam");
    p.version = 999;
    std::fs::write(&file, serde_json::to_vec(&p).unwrap()).unwrap();
    let output = invoke();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn seam_settings_kept_by_id_do_not_break_the_report() {
    let mut t = GarmentTemplate::two_panel_demo();
    let id = t.seams[0].id.clone();
    t.seam_strengths.insert(id.clone(), 2.);
    t.seam_tears.insert(id.clone(), vec![[0.2, 0.3]]);
    t.inactive_seams.insert(id.clone());
    t.seam_folds.insert(id, Default::default());
    t.compile().unwrap();
    let a = report(&t).unwrap();
    assert!(a.valid);
    close(a.seams[0].lengths_m.unwrap()[0], 0.6);
}

#[test]
fn hostile_afix_h15_audit_inherited_exceptions_preserved_and_documented() {
    use fashioncraft::garment::{
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
        template::{SeamFold, SeamZipper},
    };
    use std::path::Path;

    let make_stack = |b_height: f64| -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        let mut h = t.panels[0].clone();
        h.id = "H".into();
        h.name = "H".into();
        h.pattern.width = 0.10;
        h.pattern.height = 0.10;
        h.pattern.nx = 1;
        h.pattern.ny = 1;
        let mut a = h.clone();
        a.id = "A".into();
        a.name = "A".into();
        a.placement.translation.z += 0.005;
        let mut b = h.clone();
        b.id = "B".into();
        b.name = "B".into();
        b.pattern.height = b_height;
        b.placement.translation.z += 0.010;
        t.panels = vec![h, a, b];
        let r = |panel: &str| BoundaryRef {
            panel: panel.into(),
            side: Side::Right,
            edge: None,
            range: [0.0, 1.0],
            reversed: false,
        };
        t.seams = vec![
            SeamSpec {
                id: "s_ha".into(),
                a: r("H"),
                b: r("A"),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
            SeamSpec {
                id: "s_hb".into(),
                a: r("H"),
                b: r("B"),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
        ];
        t
    };

    // 1(a) Suppressed via inactive_seams with unequal lengths (allow_ease: false):
    // audit.valid matches compile().is_ok() (true), with 0 fatal errors and 1 non-fatal
    // warning naming the seam and both lengths.
    let mut t1a = make_stack(0.08);
    t1a.inactive_seams.insert("s_hb".into());
    assert!(t1a.compile().is_ok());
    let r1a = report(&t1a).unwrap();
    assert!(r1a.valid);
    assert!(
        r1a.seams
            .iter()
            .find(|s| s.seam_id == "s_hb")
            .unwrap()
            .errors
            .is_empty()
    );
    let w1a: Vec<_> = r1a
        .warnings
        .iter()
        .filter(|w| w.code == "inactive_invalid_correspondence")
        .collect();
    assert_eq!(w1a.len(), 1, "expected 1 warning, got {:?}", r1a.warnings);
    assert!(
        w1a[0].message.contains("s_hb")
            && w1a[0].message.contains("0.100000")
            && w1a[0].message.contains("0.080000"),
        "warning must name seam and both lengths, got: {}",
        w1a[0].message
    );

    // 1(b) Suppressed via open zipper (closed: 0.0) with unequal lengths:
    // audit.valid matches compile().is_ok() (true), with 0 fatal errors and 1 non-fatal
    // warning naming the seam and both lengths.
    let mut t1b = make_stack(0.08);
    t1b.seam_zippers.insert(
        "s_hb".into(),
        SeamZipper {
            closed: 0.0,
            width_m: 0.012,
        },
    );
    assert!(t1b.compile().is_ok());
    let r1b = report(&t1b).unwrap();
    assert!(r1b.valid);
    assert!(
        r1b.seams
            .iter()
            .find(|s| s.seam_id == "s_hb")
            .unwrap()
            .errors
            .is_empty()
    );
    let w1b: Vec<_> = r1b
        .warnings
        .iter()
        .filter(|w| w.code == "inactive_invalid_correspondence")
        .collect();
    assert_eq!(w1b.len(), 1, "expected 1 warning, got {:?}", r1b.warnings);
    assert!(
        w1b[0].message.contains("s_hb")
            && w1b[0].message.contains("0.100000")
            && w1b[0].message.contains("0.080000"),
        "warning must name seam and both lengths, got: {}",
        w1b[0].message
    );

    // 2(c) Unknown seam ID in seam_zippers -> compile Err, audit valid
    let mut t2c = make_stack(0.10);
    t2c.seam_zippers.insert(
        "unknown_seam".into(),
        SeamZipper {
            closed: 0.5,
            width_m: 0.012,
        },
    );
    assert!(t2c.compile().is_err());
    assert!(report(&t2c).unwrap().valid);

    // 2(d) Out-of-range zipper / non-finite fold -> compile Err, audit valid
    let mut t2d = make_stack(0.10);
    t2d.seam_zippers.insert(
        "s_hb".into(),
        SeamZipper {
            closed: 1.5,
            width_m: 0.012,
        },
    );
    t2d.seam_folds.insert(
        "s_ha".into(),
        SeamFold {
            angle: f64::NAN,
            strength: 1.0,
        },
    );
    assert!(t2d.compile().is_err());
    assert!(report(&t2d).unwrap().valid);

    // 3. Documentation contract check in docs/sewing-audit.md
    let doc =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/sewing-audit.md"))
            .unwrap();
    assert!(
        !doc.contains("(keeping `valid == compile().is_ok()`)"),
        "docs/sewing-audit.md must not state unqualified valid == compile().is_ok()"
    );
    assert!(doc.contains("inactive_invalid_correspondence"));
    assert!(doc.contains("seam_zippers") && doc.contains("seam_folds"));
}

mod track_a_fix2_inactive_cycles {
    use fashioncraft::garment::{
        pins::{DeactivatedPanel, MaterialPinTarget, topology_fingerprint},
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side, audit::report},
        template::GarmentTemplate,
    };

    fn base(n: usize, nx: usize) -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        let p0 = t.panels[0].clone();
        t.seams.clear();
        t.panels = (0..n)
            .map(|i| {
                let mut p = p0.clone();
                p.id = format!("P{i}");
                p.name = p.id.clone();
                p.polygon = None;
                p.pattern.width = 0.1;
                p.pattern.height = 0.1;
                p.pattern.nx = nx;
                p.pattern.ny = 1;
                p.placement.translation.z = 0.01 * i as f64;
                p.pins.clear();
                p
            })
            .collect();
        t
    }

    fn r(p: usize) -> BoundaryRef {
        BoundaryRef {
            panel: format!("P{p}"),
            side: Side::Top,
            edge: None,
            range: [0.0, 1.0],
            reversed: false,
        }
    }

    fn seam(id: &str, a: usize, b: usize) -> SeamSpec {
        SeamSpec {
            id: id.into(),
            a: r(a),
            b: r(b),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        }
    }

    fn deactivate_panel(t: &mut GarmentTemplate, panel_id: &str) {
        let mut clean = t.clone();
        clean.seams.clear();
        clean.version = 2;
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
        t.version = 2;
        t.deactivated_panels.push(DeactivatedPanel {
            panel: panel_id.into(),
            topology: topology_fingerprint(&g0, panel_id).unwrap(),
            targets,
            sewing: true,
        });
    }

    #[test]
    fn fix2_h28_triangle_with_inactive_seam_or_deactivated_panel_not_active_cycle() {
        // H28a: s_ca in inactive_seams
        {
            let mut t = base(3, 2);
            t.seams = vec![seam("s_ab", 0, 1), seam("s_bc", 1, 2), seam("s_ca", 2, 0)];
            t.inactive_seams.insert("s_ca".into());
            let g = t.compile().unwrap();
            assert!(g.warnings.is_empty());
            let aud = report(&t).unwrap();
            assert!(aud.valid);
            assert!(
                !aud.warnings
                    .iter()
                    .any(|w| w.code == "redundant_seam_cycle"),
                "H28a must not emit active redundant_seam_cycle warning, got {:?}",
                aud.warnings
            );
            assert!(
                aud.warnings.iter().any(|w| {
                    w.code == "inactive_redundant_seam_cycle" && w.message.contains("s_ca")
                }),
                "H28a should label hypothetical cycle with inactive_redundant_seam_cycle naming s_ca, got {:?}",
                aud.warnings
            );
        }

        // H28b: P2 deactivated with sewing: true
        {
            let mut t = base(3, 2);
            t.seams = vec![seam("s_ab", 0, 1), seam("s_bc", 1, 2), seam("s_ca", 2, 0)];
            deactivate_panel(&mut t, "P2");
            let g = t.compile().unwrap();
            assert!(g.warnings.is_empty());
            let aud = report(&t).unwrap();
            assert!(aud.valid);
            assert!(
                !aud.warnings
                    .iter()
                    .any(|w| w.code == "redundant_seam_cycle"),
                "H28b must not emit active redundant_seam_cycle warning, got {:?}",
                aud.warnings
            );
            assert!(
                aud.warnings.iter().any(|w| {
                    w.code == "inactive_redundant_seam_cycle" && w.message.contains("P2")
                }),
                "H28b should label hypothetical cycle naming P2, got {:?}",
                aud.warnings
            );
        }
    }

    #[test]
    fn fix2_h29_four_panel_cycle_one_or_two_inactive_seams_or_deactivated_panel() {
        let make_4 = || {
            let mut t = base(4, 2);
            t.seams = vec![
                seam("s_ab", 0, 1),
                seam("s_bc", 1, 2),
                seam("s_cd", 2, 3),
                seam("s_da", 3, 0),
            ];
            t
        };

        // H29a: 1 inactive seam s_da
        {
            let mut t = make_4();
            t.inactive_seams.insert("s_da".into());
            assert!(t.compile().unwrap().warnings.is_empty());
            let aud = report(&t).unwrap();
            assert!(aud.valid);
            assert!(
                !aud.warnings
                    .iter()
                    .any(|w| w.code == "redundant_seam_cycle")
            );
            assert!(aud.warnings.iter().any(|w| {
                w.code == "inactive_redundant_seam_cycle" && w.message.contains("s_da")
            }));
        }

        // H29b: 2 inactive seams s_cd, s_da -> zero cycle warnings of any kind
        {
            let mut t = make_4();
            t.inactive_seams.insert("s_cd".into());
            t.inactive_seams.insert("s_da".into());
            assert!(t.compile().unwrap().warnings.is_empty());
            let aud = report(&t).unwrap();
            assert!(aud.valid);
            assert!(aud.warnings.is_empty(), "H29b must emit zero warnings");
        }

        // H29c: deactivated panel P3 { sewing: true }
        {
            let mut t = make_4();
            deactivate_panel(&mut t, "P3");
            assert!(t.compile().unwrap().warnings.is_empty());
            let aud = report(&t).unwrap();
            assert!(aud.valid);
            assert!(
                !aud.warnings
                    .iter()
                    .any(|w| w.code == "redundant_seam_cycle")
            );
            assert!(aud.warnings.iter().any(|w| {
                w.code == "inactive_redundant_seam_cycle" && w.message.contains("P3")
            }));
        }
    }

    #[test]
    fn fix2_h30_mixed_active_and_inactive_cycles_plus_pure_active_control() {
        // H30a: 1 active cycle (s_ab, s_ha, s_hb) + 2 inactive cycles (s_cd, s_ac)
        {
            let mut t = base(5, 2);
            t.seams = vec![
                seam("s_ha", 0, 1),
                seam("s_hb", 0, 2),
                seam("s_ab", 1, 2),
                seam("s_hc", 0, 3),
                seam("s_hd", 0, 4),
                seam("s_cd", 3, 4),
                seam("s_ac", 1, 3),
            ];
            t.inactive_seams.insert("s_cd".into());
            t.inactive_seams.insert("s_ac".into());
            let g = t.compile().unwrap();
            assert_eq!(g.warnings.len(), 1);
            let aud = report(&t).unwrap();
            assert!(aud.valid);
            let active_cycles: Vec<_> = aud
                .warnings
                .iter()
                .filter(|w| w.code == "redundant_seam_cycle")
                .collect();
            assert_eq!(
                active_cycles.len(),
                1,
                "H30a must emit exactly 1 active redundant_seam_cycle matching compile(), got {:?}",
                active_cycles
            );
            assert_eq!(active_cycles[0].message, g.warnings[0]);
            let inactive_cycles: Vec<_> = aud
                .warnings
                .iter()
                .filter(|w| w.code == "inactive_redundant_seam_cycle")
                .collect();
            assert_eq!(inactive_cycles.len(), 2);
            assert!(inactive_cycles.iter().any(|w| w.message.contains("s_cd")));
            assert!(inactive_cycles.iter().any(|w| w.message.contains("s_ac")));
        }

        // H30b: pure active cycle control
        {
            let mut t = base(3, 2);
            t.seams = vec![seam("s_ab", 0, 1), seam("s_bc", 1, 2), seam("s_ca", 2, 0)];
            let g = t.compile().unwrap();
            assert_eq!(g.warnings.len(), 1);
            let aud = report(&t).unwrap();
            assert!(aud.valid);
            let active_cycles: Vec<_> = aud
                .warnings
                .iter()
                .filter(|w| w.code == "redundant_seam_cycle")
                .collect();
            assert_eq!(active_cycles.len(), 1);
            assert_eq!(active_cycles[0].message, g.warnings[0]);
        }
    }
}

mod track_a_fix3_l1 {
    use super::*;
    use fashioncraft::garment::seam::SeamSpec;
    use fashioncraft::garment::seam::audit::report;
    use fashioncraft::garment::template::{Panel, Placement, SeamZipper};
    use fashioncraft::model::Pattern;

    fn rect_panel(id: &str, x: f64, fabric: &str) -> Panel {
        Panel {
            id: id.into(),
            name: id.into(),
            pattern: Pattern {
                width: 0.20,
                height: 0.20,
                nx: 1,
                ny: 1,
            },
            polygon: None,
            fabric: fabric.into(),
            grain_degrees: 90.0,
            placement: Placement {
                translation: glam::DVec3::new(x, 1.2, 0.35),
                ..Default::default()
            },
            pins: vec![],
            pin_points: vec![],
            cutting: Default::default(),
            layout_2d: Some(glam::DVec2::new(x, 0.0)),
            layout_rotation_degrees: 0.0,
        }
    }

    fn side_ref(panel: &str) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side: Side::Top,
            edge: None,
            range: [0.0, 1.0],
            reversed: false,
        }
    }

    fn five_panel_template() -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        let fabric = t.fabrics[0].id.clone();
        t.panels = (0..5)
            .map(|i| rect_panel(&format!("P{i}"), i as f64 * 0.30, &fabric))
            .collect();
        t.seams.clear();
        t.seam_zippers.clear();
        t.seam_tears.clear();
        t.inactive_seams.clear();
        t
    }

    fn notched_seam(id: &str, a: &str, b: &str, count: usize) -> SeamSpec {
        let denom = (count + 1) as f64;
        let notches: Vec<[f64; 2]> = (1..=count)
            .map(|i| {
                let v = i as f64 / denom;
                [v, v]
            })
            .collect();
        SeamSpec {
            id: id.into(),
            a: side_ref(a),
            b: side_ref(b),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches,
            stiffness: 1.0e4,
            allow_ease: false,
        }
    }

    #[test]
    fn fix3_l1_runtime_cut_overflow_reported_alongside_unrelated_boundary_conflict() {
        // 1. Active zipper runtime cut-overflow on (P0, P1, P2) + unrelated Rule 2 duplicate on (P3, P4).
        {
            let mut t = five_panel_template();
            t.seams = vec![
                notched_seam("ha", "P0", "P1", 4094),
                notched_seam("hb", "P0", "P2", 0),
                notched_seam("dup1", "P3", "P4", 0),
                notched_seam("dup2", "P3", "P4", 0),
            ];
            t.seam_zippers.insert(
                "hb".into(),
                SeamZipper {
                    closed: 0.5,
                    width_m: 0.008,
                },
            );

            let aud = report(&t).unwrap();
            assert!(!aud.valid);
            let errors_for = |id: &str| {
                aud.seams
                    .iter()
                    .find(|s| s.seam_id == id)
                    .expect("seam present")
                    .errors
                    .clone()
            };
            assert!(
                !errors_for("dup1").is_empty() && !errors_for("dup2").is_empty(),
                "dup1/dup2 must report Rule 2 boundary conflict"
            );
            let ha_errs = errors_for("ha");
            let hb_errs = errors_for("hb");
            assert!(
                !ha_errs.is_empty() && !hb_errs.is_empty(),
                "runtime cut-budget overflow on ha/hb must still be reported alongside unrelated dup1/dup2 conflict"
            );
            for err in ha_errs.iter().chain(&hb_errs) {
                assert_eq!(err.code, "overlapping_ownership");
                assert!(
                    err.message.contains("4096")
                        && err.message.contains("ha")
                        && err.message.contains("hb"),
                    "expected cut-overflow message naming 4096, ha, hb; got: {}",
                    err.message
                );
                assert!(
                    !err.message.contains("dup1") && !err.message.contains("dup2"),
                    "unrelated conflicting seams must not contaminate cut-overflow message: {}",
                    err.message
                );
            }
        }

        // 2. Active tear runtime cut-overflow on (P0, P1, P2) + unrelated Rule 2 duplicate on (P3, P4).
        {
            let mut t = five_panel_template();
            t.seams = vec![
                notched_seam("ha", "P0", "P1", 4094),
                notched_seam("hb", "P0", "P2", 0),
                notched_seam("dup1", "P3", "P4", 0),
                notched_seam("dup2", "P3", "P4", 0),
            ];
            t.seam_tears.insert("hb".into(), vec![[0.25, 0.50]]);

            let aud = report(&t).unwrap();
            assert!(!aud.valid);
            let ha = aud.seams.iter().find(|s| s.seam_id == "ha").unwrap();
            let hb = aud.seams.iter().find(|s| s.seam_id == "hb").unwrap();
            assert!(
                !ha.errors.is_empty() && !hb.errors.is_empty(),
                "tear-triggered runtime cut-budget overflow must be reported alongside unrelated dup1/dup2"
            );
            assert!(ha.errors.iter().any(|e| e.message.contains("4096")));
            assert!(hb.errors.iter().any(|e| e.message.contains("4096")));
        }

        // 3. Suppressed-seam reactivation trial with runtime zipper cut-overflow alongside unrelated dup1/dup2.
        {
            let mut t = five_panel_template();
            t.seams = vec![
                notched_seam("ha", "P0", "P1", 4094),
                notched_seam("hb", "P0", "P2", 0),
                notched_seam("dup1", "P3", "P4", 0),
                notched_seam("dup2", "P3", "P4", 0),
            ];
            t.seam_zippers.insert(
                "hb".into(),
                SeamZipper {
                    closed: 0.5,
                    width_m: 0.008,
                },
            );
            t.inactive_seams.insert("hb".into());

            let aud = report(&t).unwrap();
            assert!(!aud.valid);
            let hb_warn = aud
                .warnings
                .iter()
                .find(|w| w.code == "inactive_overlapping_ownership" && w.message.contains("hb"));
            assert!(
                hb_warn.is_some_and(|w| w.message.contains("4096")),
                "suppressed reactivation trial for hb must warn on runtime cut-budget overflow even with unrelated active dup1/dup2 conflict; warnings = {:?}",
                aud.warnings
            );
        }
    }
}
