use fashioncraft::{
    garment::spec_json_import::{self, ImportOptions, MAX_SPEC_BYTES},
    vbd::{VbdSettings, VbdSolver},
};
use glam::DVec3;
use std::{path::Path, sync::Arc};

#[test]
fn imports_all_curvature_types_winding_flip_right_wrong_ease_and_runs_vbd() {
    // Two facing panels plus a waistband:
    // - `front` has positive XY area (negative UV area -> triggers winding reversal),
    //   a >90° circular arc hem (split into 2 sub-edges, sewn to `back` hem), a legacy
    //   list-quadratic side, a dict-quadratic waist, and a cubic side.
    // - `back` has negative XY area (positive UV area -> unflipped), a straight hem,
    //   and slightly taller side edges (~46 cm vs ~42 cm -> triggers allow_ease).
    // - `waistband` has a matching top edge running in the same 3D direction as
    //   `front` edge 2, sewn with an explicit `"right_wrong"` tag (`reverse_b = false`).
    let spec = r#"{
        "pattern": {
            "panels": {
                "front": {
                    "translation": [0.0, 100.0, 6.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [
                        [-20.0, 0.0],
                        [20.0, 0.0],
                        [18.0, 42.0],
                        [-18.0, 42.0]
                    ],
                    "edges": [
                        {
                            "endpoints": [0, 1],
                            "curvature": {"type": "circle", "params": [22.0, 0, 1]}
                        },
                        {
                            "endpoints": [1, 2],
                            "curvature": [0.5, 0.05]
                        },
                        {
                            "endpoints": [2, 3],
                            "curvature": {"type": "quadratic", "params": [[0.5, 0.04]]}
                        },
                        {
                            "endpoints": [3, 0],
                            "curvature": {"type": "cubic", "params": [[0.33, 0.04], [0.66, 0.04]]}
                        }
                    ]
                },
                "back": {
                    "translation": [0.0, 100.0, -6.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [
                        [-20.0, 0.0],
                        [-18.0, 46.0],
                        [18.0, 46.0],
                        [20.0, 0.0]
                    ],
                    "edges": [
                        {"endpoints": [0, 1]},
                        {"endpoints": [1, 2]},
                        {"endpoints": [2, 3]},
                        {"endpoints": [3, 0]}
                    ]
                },
                "waistband": {
                    "translation": [0.0, 100.0, 8.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [
                        [18.0, 44.0],
                        [-18.0, 44.0],
                        [-18.0, 50.0],
                        [18.0, 50.0]
                    ],
                    "edges": [
                        {"endpoints": [0, 1]},
                        {"endpoints": [1, 2]},
                        {"endpoints": [2, 3]},
                        {"endpoints": [3, 0]}
                    ]
                }
            },
            "stitches": [
                [{"panel": "front", "edge": 1}, {"panel": "back", "edge": 2}],
                [{"panel": "front", "edge": 3}, {"panel": "back", "edge": 0}],
                [{"panel": "front", "edge": 0}, {"panel": "back", "edge": 3}],
                [{"panel": "front", "edge": 2}, {"panel": "waistband", "edge": 0}, "right_wrong"],
                [{"panel": "back", "edge": 2}, {"panel": "front", "edge": 1}]
            ]
        },
        "properties": {"units_in_meter": 100, "curvature_coords": "relative"},
        "parameters": {"ignored": 123}
    }"#;

    let template = spec_json_import::from_str(spec).expect("inline spec should import");
    assert_eq!(template.version, 2);
    assert_eq!(template.panels.len(), 3);
    // Duplicate symmetric stitch (5th entry) must be deduplicated cleanly.
    assert_eq!(template.seams.len(), 4);

    // Circular arc on `front` edge 0 has sweep > PI/2 (chord 40 cm, radius 22 cm -> ~131°),
    // so it must split into 2 cubic sub-edges (`edge_0_p0`, `edge_0_p1`), and its seam
    // must populate `a_tail` with the continuation sub-edge.
    let front = template.panels.iter().find(|p| p.id == "front").unwrap();
    let poly = front.polygon.as_ref().unwrap();
    assert!(poly.edges.iter().any(|e| e == "edge_0_p0"));
    assert!(poly.edges.iter().any(|e| e == "edge_0_p1"));
    assert_eq!(poly.curves.len(), 5);

    let arc_seam = template
        .seams
        .iter()
        .find(|s| s.a.panel == "front" && s.a.edge.as_deref() == Some("edge_0_p0"))
        .expect("split circular arc seam should exist");
    assert_eq!(arc_seam.a_tail.len(), 1);
    assert_eq!(arc_seam.a_tail[0].edge.as_deref(), Some("edge_0_p1"));
    assert!(arc_seam.a.reversed && arc_seam.a_tail[0].reversed);
    assert!(arc_seam.reverse_b);

    // Unequal side seams (~42 cm vs ~46 cm) must have allow_ease enabled.
    assert!(template.seams.iter().any(|s| s.allow_ease));
    // Explicit right_wrong stitch sets reverse_b = false.
    let wb_seam = template
        .seams
        .iter()
        .find(|s| s.a.panel == "front" && s.b.panel == "waistband")
        .expect("waistband seam should exist");
    assert!(!wb_seam.reverse_b);

    let compiled = Arc::new(template.compile().expect("compiled garment should build"));
    let initial_gap = compiled.max_seam_gap(&compiled.initial_state.x);
    assert!(initial_gap > 0.05, "panels start separated: {initial_gap}");

    let mut state = compiled.initial_state.clone();
    let mut solver = VbdSolver::new(compiled.clone(), None, &state).unwrap();
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        gravity: DVec3::ZERO,
        iterations: 10,
        ..Default::default()
    };
    for step in 0..20 {
        solver
            .step(&mut state, &settings, None)
            .unwrap_or_else(|e| panic!("VBD step {step} failed: {e}"));
    }
    assert!(state.x.iter().all(|p| p.is_finite()));
    assert!(state.v.iter().all(|v| v.is_finite()));
    let final_gap = compiled.max_seam_gap(&state.x);
    assert!(
        final_gap < 0.02,
        "seams should close after 20 VBD steps (initial {initial_gap:.4} m -> final {final_gap:.4} m)"
    );
}

#[test]
fn shifts_pelvis_centered_negative_y_panels_above_floor_clearance() {
    // Pelvis-centered GPG-style panel extending to y = -60 cm with non-sequential
    // closed loop endpoints [0, 3], [3, 2], [2, 1], [1, 0].
    let spec = r#"{
        "panels": {
            "skirt_front": {
                "translation": [0.0, -30.0, 15.0],
                "rotation": [0.0, 0.0, 0.0],
                "vertices": [
                    [-20.0, -30.0],
                    [-20.0, 30.0],
                    [20.0, 30.0],
                    [20.0, -30.0]
                ],
                "edges": [
                    {"endpoints": [0, 3]},
                    {"endpoints": [3, 2]},
                    {"endpoints": [2, 1]},
                    {"endpoints": [1, 0]}
                ]
            },
            "skirt_back": {
                "translation": [0.0, -30.0, -15.0],
                "rotation": [0.0, 0.0, 0.0],
                "vertices": [
                    [-20.0, -30.0],
                    [20.0, -30.0],
                    [20.0, 30.0],
                    [-20.0, 30.0]
                ],
                "edges": [
                    {"endpoints": [0, 1]},
                    {"endpoints": [1, 2]},
                    {"endpoints": [2, 3]},
                    {"endpoints": [3, 0]}
                ]
            }
        },
        "stitches": [
            [{"panel": "skirt_front", "edge": 1}, {"panel": "skirt_back", "edge": 1}]
        ]
    }"#;

    let template = spec_json_import::from_str(spec).expect("direct spec should import");
    let compiled = template.compile().unwrap();
    let min_y = compiled
        .initial_state
        .x
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    assert!(
        (min_y - 0.05).abs() < 1e-6,
        "expected uniform floor lift to y = 0.05 m, got {min_y}"
    );

    // Disabling shift_above_floor keeps the original negative world Y.
    let unshifted = spec_json_import::from_slice_with_options(
        spec.as_bytes(),
        &ImportOptions {
            shift_above_floor: false,
            ..Default::default()
        },
    )
    .unwrap();
    let unshifted_min_y = unshifted
        .compile()
        .unwrap()
        .initial_state
        .x
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    assert!(
        (unshifted_min_y - (-0.60)).abs() < 1e-6,
        "expected unshifted min_y = -0.60 m, got {unshifted_min_y}"
    );
}

#[test]
fn rejects_malformed_and_oversized_specifications() {
    // 1. Oversized input (> 8 MiB).
    let oversized = vec![b' '; MAX_SPEC_BYTES + 1];
    let err = spec_json_import::from_slice(&oversized).unwrap_err();
    assert!(err.contains("MiB"), "unexpected oversized error: {err}");

    // 2. Empty panels map.
    let err = spec_json_import::from_str(r#"{"panels": {}, "stitches": []}"#).unwrap_err();
    assert!(err.contains("no panels"), "unexpected empty error: {err}");

    // 3. Stitch referencing missing panel.
    let missing_panel = r#"{
        "panels": {
            "p": {
                "vertices": [[0, 0], [20, 0], [20, 20], [0, 20]],
                "edges": [
                    {"endpoints": [0, 1]},
                    {"endpoints": [1, 2]},
                    {"endpoints": [2, 3]},
                    {"endpoints": [3, 0]}
                ]
            }
        },
        "stitches": [[{"panel": "p", "edge": 0}, {"panel": "ghost", "edge": 0}]]
    }"#;
    let err = spec_json_import::from_str(missing_panel).unwrap_err();
    assert!(
        err.contains("unknown panel"),
        "unexpected missing-panel error: {err}"
    );

    // 4. Open edge loop (disconnected chain).
    let open_loop = r#"{
        "panels": {
            "p": {
                "vertices": [[0, 0], [20, 0], [20, 20], [0, 20]],
                "edges": [
                    {"endpoints": [0, 1]},
                    {"endpoints": [1, 2]},
                    {"endpoints": [2, 3]}
                ]
            }
        },
        "stitches": []
    }"#;
    let err = spec_json_import::from_str(open_loop).unwrap_err();
    assert!(err.contains("open"), "unexpected open-loop error: {err}");
}

#[test]
fn local_reference_catalog_batch_import_and_compile() {
    let catalog_dir =
        Path::new("/Users/ricochet/Developer/fashioncraft-patrones-referencia/specs-parametricos");
    if !catalog_dir.is_dir() {
        eprintln!(
            "Skipping local reference catalog test: {} not present",
            catalog_dir.display()
        );
        return;
    }

    let mut files: Vec<_> = std::fs::read_dir(catalog_dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            name.ends_with("_specification.json").then_some(path)
        })
        .collect();
    files.sort();
    assert!(
        !files.is_empty(),
        "expected *_specification.json files in {}",
        catalog_dir.display()
    );

    let core_garments = [
        "garmentcode_dress_pencil_specification.json",
        "garmentcode_gen_hoodie_specification.json",
        "garmentcode_gen_cuffed_pants_specification.json",
        "garmentcode_gen_jumpsuit_specification.json",
        "garmentcode_gen_circle_skirt_specification.json",
        "gpg_jacket_hood_specification.json",
        "gpg_skirt_4_panels_specification.json",
    ];

    let mut passed = 0usize;
    let mut failures = Vec::new();
    for path in &files {
        let fname = path.file_name().unwrap().to_string_lossy().into_owned();
        match spec_json_import::from_path(path).and_then(|t| t.compile().map(|_| t)) {
            Ok(_) => {
                passed += 1;
            }
            Err(err) => {
                println!("FAIL {fname}: {err}");
                failures.push((fname, err));
            }
        }
    }

    let total = files.len();
    println!("Reference catalog batch result: {passed} / {total} specs imported & compiled");

    for core in core_garments {
        if let Some((_, err)) = failures.iter().find(|(name, _)| name == core) {
            panic!("Core garment '{core}' failed import/compile: {err}");
        }
    }

    let pass_ratio = passed as f64 / total as f64;
    assert!(
        pass_ratio >= 0.90,
        "Catalog pass rate too low: {passed}/{total} ({:.1}%)",
        pass_ratio * 100.0
    );
}

// ============================================================================
// Step 3 — Coplanar Importer Stack Separation (Constructions 12–24a)
// ============================================================================

mod step3_coplanar_stacks {
    use super::*;
    use fashioncraft::garment::{
        GarmentTemplate,
        sdf_arrange::{ArrangeOptions, separate_for_ogc},
    };
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    fn raw_opts() -> ImportOptions {
        ImportOptions {
            separate_coplanar_stacks_m: 0.0,
            ..Default::default()
        }
    }

    fn rect_panel_json(
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        translation: [f64; 3],
        rotation: [f64; 3],
    ) -> Value {
        json!({
            "translation": translation,
            "rotation": rotation,
            "vertices": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            "edges": [
                {"endpoints": [0, 1]},
                {"endpoints": [1, 2]},
                {"endpoints": [2, 3]},
                {"endpoints": [3, 0]}
            ]
        })
    }

    fn split_top_panel_json(
        w: f64,
        h: f64,
        s_lo: f64,
        s_hi: f64,
        translation: [f64; 3],
        rotation: [f64; 3],
    ) -> Value {
        // 6-vertex rectangle with top edge y=h split into 3 collinear segments:
        // edge 2: (w,h)->(s_hi,h), edge 3: (s_hi,h)->(s_lo,h), edge 4: (s_lo,h)->(0,h).
        json!({
            "translation": translation,
            "rotation": rotation,
            "vertices": [[0.0, 0.0], [w, 0.0], [w, h], [s_hi, h], [s_lo, h], [0.0, h]],
            "edges": [
                {"endpoints": [0, 1]},
                {"endpoints": [1, 2]},
                {"endpoints": [2, 3]},
                {"endpoints": [3, 4]},
                {"endpoints": [4, 5]},
                {"endpoints": [5, 0]}
            ]
        })
    }

    fn panel_by_id<'a>(
        t: &'a GarmentTemplate,
        id: &str,
    ) -> &'a fashioncraft::garment::template::Panel {
        t.panels
            .iter()
            .find(|p| p.id == id)
            .unwrap_or_else(|| panic!("panel '{id}' not found"))
    }

    fn assert_placements_bit_identical(tag: &str, a: &GarmentTemplate, b: &GarmentTemplate) {
        assert_eq!(
            a.panels.len(),
            b.panels.len(),
            "{tag}: panel count mismatch"
        );
        for pa in &a.panels {
            let pb = panel_by_id(b, &pa.id);
            assert_eq!(
                pa.placement.translation.to_array().map(f64::to_bits),
                pb.placement.translation.to_array().map(f64::to_bits),
                "{tag}: panel {} translation changed ({:?} vs {:?})",
                pa.id,
                pa.placement.translation,
                pb.placement.translation
            );
            assert_eq!(
                pa.placement.rotation_degrees.to_array().map(f64::to_bits),
                pb.placement.rotation_degrees.to_array().map(f64::to_bits),
                "{tag}: panel {} rotation changed",
                pa.id
            );
        }
    }

    fn assert_uvs_bit_identical(tag: &str, a: &GarmentTemplate, b: &GarmentTemplate) {
        let ca = a.compile().unwrap();
        let cb = b.compile().unwrap();
        assert_eq!(ca.mesh.uv.len(), cb.mesh.uv.len(), "{tag}: uv len mismatch");
        for (i, (ua, ub)) in ca.mesh.uv.iter().zip(&cb.mesh.uv).enumerate() {
            assert_eq!(
                [ua.x.to_bits(), ua.y.to_bits()],
                [ub.x.to_bits(), ub.y.to_bits()],
                "{tag}: Mesh.uv[{i}] changed"
            );
        }
    }

    fn k3_strip_spec(h_cm: f64, z_facing_cm: f64, z_loop_cm: f64) -> String {
        json!({
            "pattern": {
                "panels": {
                    "waistband": split_top_panel_json(30.0, h_cm, 4.0, 10.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "facing": split_top_panel_json(30.0, h_cm, 4.0, 10.0, [0.0, 100.0, z_facing_cm], [0.0, 0.0, 0.0]),
                    "belt_loop": rect_panel_json(4.0, 0.0, 10.0, h_cm, [0.0, 100.0, z_loop_cm], [0.0, 0.0, 0.0])
                },
                "stitches": [
                    [{"panel": "waistband", "edge": 2}, {"panel": "facing", "edge": 2}, "right_wrong"],
                    [{"panel": "waistband", "edge": 3}, {"panel": "facing", "edge": 3}, "right_wrong"],
                    [{"panel": "waistband", "edge": 4}, {"panel": "facing", "edge": 4}, "right_wrong"],
                    [{"panel": "waistband", "edge": 3}, {"panel": "belt_loop", "edge": 2}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string()
    }

    #[test]
    fn hostile_b12_zero_placement_delta_on_non_multilayer_and_unrelated_panels() {
        // 12a: coplanar 0-area edge-touching 2-layer panels sharing x=0.
        let spec_12a = json!({
            "pattern": {
                "panels": {
                    "left_panel": rect_panel_json(-20.0, 0.0, 0.0, 30.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "right_panel": rect_panel_json(0.0, 0.0, 20.0, 30.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0])
                },
                "stitches": [
                    [{"panel": "left_panel", "edge": 1}, {"panel": "right_panel", "edge": 3}]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();

        // 12b: coplanar positive-area overlapping 2-layer panels (450 cm^2) with NO multi-layer boundary.
        let spec_12b = json!({
            "pattern": {
                "panels": {
                    "panel_a": rect_panel_json(0.0, 0.0, 20.0, 30.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "panel_b": rect_panel_json(5.0, 0.0, 25.0, 30.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0])
                },
                "stitches": [
                    [{"panel": "panel_a", "edge": 2}, {"panel": "panel_b", "edge": 2}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();

        // 12c: curved 2-layer 3-panel garment (both separated and coplanar z=0).
        let spec_12c_coplanar = r#"{
            "pattern": {
                "panels": {
                    "front": {
                        "translation": [0.0, 100.0, 0.0],
                        "rotation": [0.0, 0.0, 0.0],
                        "vertices": [[-20.0, 0.0], [20.0, 0.0], [18.0, 42.0], [-18.0, 42.0]],
                        "edges": [
                            {"endpoints": [0, 1], "curvature": {"type": "circle", "params": [22.0, 0, 1]}},
                            {"endpoints": [1, 2], "curvature": [0.5, 0.05]},
                            {"endpoints": [2, 3], "curvature": {"type": "quadratic", "params": [[0.5, 0.04]]}},
                            {"endpoints": [3, 0], "curvature": {"type": "cubic", "params": [[0.33, 0.04], [0.66, 0.04]]}}
                        ]
                    },
                    "back": {
                        "translation": [0.0, 100.0, 0.0],
                        "rotation": [0.0, 0.0, 0.0],
                        "vertices": [[-20.0, 0.0], [-18.0, 46.0], [18.0, 46.0], [20.0, 0.0]],
                        "edges": [
                            {"endpoints": [0, 1]}, {"endpoints": [1, 2]},
                            {"endpoints": [2, 3]}, {"endpoints": [3, 0]}
                        ]
                    },
                    "waistband": {
                        "translation": [0.0, 100.0, 0.0],
                        "rotation": [0.0, 0.0, 0.0],
                        "vertices": [[18.0, 44.0], [-18.0, 44.0], [-18.0, 50.0], [18.0, 50.0]],
                        "edges": [
                            {"endpoints": [0, 1]}, {"endpoints": [1, 2]},
                            {"endpoints": [2, 3]}, {"endpoints": [3, 0]}
                        ]
                    }
                },
                "stitches": [
                    [{"panel": "front", "edge": 1}, {"panel": "back", "edge": 2}],
                    [{"panel": "front", "edge": 3}, {"panel": "back", "edge": 0}],
                    [{"panel": "front", "edge": 0}, {"panel": "back", "edge": 3}],
                    [{"panel": "front", "edge": 2}, {"panel": "waistband", "edge": 0}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100, "curvature_coords": "relative"}
        }"#;

        // Also check the exact non-multi-layer separated curved & pelvis-centered specs matching
        // the existing tests in this file.
        let spec_12c_separated = spec_12c_coplanar.replace(
            r#""translation": [0.0, 100.0, 0.0]"#,
            r#""translation": [0.0, 100.0, 6.0]"#,
        );
        let spec_12c_pelvis = r#"{
            "panels": {
                "skirt_front": {
                    "translation": [0.0, -30.0, 15.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [[-20.0, -30.0], [-20.0, 30.0], [20.0, 30.0], [20.0, -30.0]],
                    "edges": [{"endpoints": [0, 3]}, {"endpoints": [3, 2]}, {"endpoints": [2, 1]}, {"endpoints": [1, 0]}]
                },
                "skirt_back": {
                    "translation": [0.0, -30.0, -15.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [[-20.0, -30.0], [20.0, -30.0], [20.0, 30.0], [-20.0, 30.0]],
                    "edges": [{"endpoints": [0, 1]}, {"endpoints": [1, 2]}, {"endpoints": [2, 3]}, {"endpoints": [3, 0]}]
                }
            },
            "stitches": [[{"panel": "skirt_front", "edge": 1}, {"panel": "skirt_back", "edge": 1}]]
        }"#;

        for (tag, spec) in [
            ("12a_edge_touch", spec_12a.as_str()),
            ("12b_2layer_overlap", spec_12b.as_str()),
            ("12c_curved_coplanar", spec_12c_coplanar),
            ("12c_curved_separated", spec_12c_separated.as_str()),
            ("12c_pelvis", spec_12c_pelvis),
        ] {
            let t_def = spec_json_import::from_str(spec).unwrap();
            let t_raw =
                spec_json_import::from_slice_with_options(spec.as_bytes(), &raw_opts()).unwrap();
            assert_placements_bit_identical(tag, &t_def, &t_raw);
            assert_uvs_bit_identical(tag, &t_def, &t_raw);
        }

        // 12d: hybrid garment with active 3-layer stack + unrelated coplanar overlapping 2-layer pair + 0-area skirt_ext.
        let spec_12d = json!({
            "pattern": {
                "panels": {
                    "wb": rect_panel_json(0.0, 0.0, 30.0, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "facing": rect_panel_json(0.0, 0.0, 30.0, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "pleat": rect_panel_json(0.0, 0.0, 30.0, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "skirt_ext": rect_panel_json(0.0, -20.0, 30.0, 0.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "collar_a": rect_panel_json(0.0, 0.0, 20.0, 6.0, [0.0, 150.0, 0.0], [0.0, 0.0, 0.0]),
                    "collar_b": rect_panel_json(0.0, 0.0, 20.0, 6.0, [0.0, 150.0, 0.0], [0.0, 0.0, 0.0])
                },
                "stitches": [
                    [{"panel": "wb", "edge": 2}, {"panel": "facing", "edge": 2}, "right_wrong"],
                    [{"panel": "wb", "edge": 2}, {"panel": "pleat", "edge": 2}, "right_wrong"],
                    [{"panel": "pleat", "edge": 0}, {"panel": "skirt_ext", "edge": 2}, "right_wrong"],
                    [{"panel": "collar_a", "edge": 2}, {"panel": "collar_b", "edge": 2}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t_def = spec_json_import::from_str(&spec_12d).unwrap();
        let t_raw =
            spec_json_import::from_slice_with_options(spec_12d.as_bytes(), &raw_opts()).unwrap();
        for untouched in ["collar_a", "collar_b", "skirt_ext"] {
            let p_d = panel_by_id(&t_def, untouched);
            let p_r = panel_by_id(&t_raw, untouched);
            assert_eq!(
                p_d.placement.translation.to_array().map(f64::to_bits),
                p_r.placement.translation.to_array().map(f64::to_bits),
                "12d: unrelated panel '{untouched}' must not move"
            );
        }
        let mut stack_zs: Vec<f64> = ["wb", "facing", "pleat"]
            .iter()
            .map(|id| panel_by_id(&t_def, id).placement.translation.z)
            .collect();
        stack_zs.sort_by(f64::total_cmp);
        assert!((stack_zs[0] - 0.0).abs() < 1e-12);
        assert!((stack_zs[1] - 0.004).abs() < 1e-12);
        assert!((stack_zs[2] - 0.008).abs() < 1e-12);
    }

    #[test]
    fn hostile_b13_import_options_separate_coplanar_stacks_m_scales_and_disables() {
        assert_eq!(ImportOptions::default().separate_coplanar_stacks_m, 0.004);
        let spec = k3_strip_spec(3.0, 0.0, 0.0);

        // Negative and non-finite options are rejected cleanly.
        assert!(
            spec_json_import::from_slice_with_options(
                spec.as_bytes(),
                &ImportOptions {
                    separate_coplanar_stacks_m: -0.001,
                    ..Default::default()
                },
            )
            .is_err()
        );
        assert!(
            spec_json_import::from_slice_with_options(
                spec.as_bytes(),
                &ImportOptions {
                    separate_coplanar_stacks_m: f64::NAN,
                    ..Default::default()
                },
            )
            .is_err()
        );

        // 0.0 disables separation and triggers OGC rejection in VbdSolver::new.
        let t0 = spec_json_import::from_slice_with_options(spec.as_bytes(), &raw_opts()).unwrap();
        for id in ["waistband", "facing", "belt_loop"] {
            assert_eq!(panel_by_id(&t0, id).placement.translation.z, 0.0);
        }
        let c0 = Arc::new(t0.compile().unwrap());
        assert!(VbdSolver::new(c0.clone(), None, &c0.initial_state).is_err());

        // Default 0.004 -> 0, 4, 8 mm.
        let t4 = spec_json_import::from_str(&spec).unwrap();
        assert!((panel_by_id(&t4, "waistband").placement.translation.z - 0.0).abs() < 1e-12);
        assert!((panel_by_id(&t4, "facing").placement.translation.z - 0.004).abs() < 1e-12);
        assert!((panel_by_id(&t4, "belt_loop").placement.translation.z - 0.008).abs() < 1e-12);

        // Custom 0.006 -> 0, 6, 12 mm.
        let t6 = spec_json_import::from_slice_with_options(
            spec.as_bytes(),
            &ImportOptions {
                separate_coplanar_stacks_m: 0.006,
                ..Default::default()
            },
        )
        .unwrap();
        assert!((panel_by_id(&t6, "waistband").placement.translation.z - 0.0).abs() < 1e-12);
        assert!((panel_by_id(&t6, "facing").placement.translation.z - 0.006).abs() < 1e-12);
        assert!((panel_by_id(&t6, "belt_loop").placement.translation.z - 0.012).abs() < 1e-12);

        // 5.0 mm pre-separation: untouched at default 0.004 (5 >= 4), separated at custom 0.006 (5 < 6).
        let spec_5mm = k3_strip_spec(3.0, 0.5, 1.0);
        let t5_raw =
            spec_json_import::from_slice_with_options(spec_5mm.as_bytes(), &raw_opts()).unwrap();
        let t5_def = spec_json_import::from_str(&spec_5mm).unwrap();
        assert_placements_bit_identical("b13_5mm_default", &t5_def, &t5_raw);
        let t5_six = spec_json_import::from_slice_with_options(
            spec_5mm.as_bytes(),
            &ImportOptions {
                separate_coplanar_stacks_m: 0.006,
                ..Default::default()
            },
        )
        .unwrap();
        let d_facing = panel_by_id(&t5_six, "facing").placement.translation.z
            - panel_by_id(&t5_raw, "facing").placement.translation.z;
        assert!(
            (d_facing - 0.006).abs() < 1e-12,
            "expected +6 mm shift, got {d_facing}"
        );
    }

    #[test]
    fn hostile_b14_preseparated_untouched_vs_subthreshold_incremental_offset() {
        // 14a: 12 mm pre-separated waistband + skirt + pleat (Spec §8 Required Test 2).
        let spec_14a = json!({
            "pattern": {
                "panels": {
                    "waistband": rect_panel_json(0.0, 100.0, 30.0, 106.0, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
                    "skirt": rect_panel_json(0.0, 86.0, 30.0, 106.0, [0.0, 0.0, 1.2], [0.0, 0.0, 0.0]),
                    "pleat": rect_panel_json(0.0, 86.0, 30.0, 106.0, [0.0, 0.0, -1.2], [0.0, 0.0, 0.0])
                },
                "stitches": [
                    [{"panel": "waistband", "edge": 2}, {"panel": "skirt", "edge": 2}, "right_wrong"],
                    [{"panel": "waistband", "edge": 2}, {"panel": "pleat", "edge": 2}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t14a_def = spec_json_import::from_str(&spec_14a).unwrap();
        let t14a_raw =
            spec_json_import::from_slice_with_options(spec_14a.as_bytes(), &raw_opts()).unwrap();
        assert_placements_bit_identical("b14a_12mm", &t14a_def, &t14a_raw);
        let c14a = Arc::new(t14a_def.compile().unwrap());
        let mut st = c14a.initial_state.clone();
        let mut solver = VbdSolver::new(c14a.clone(), None, &st).unwrap();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 20,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        for _ in 0..60 {
            solver.step(&mut st, &settings, None).unwrap();
        }
        assert!(
            c14a.max_seam_gap(&st.x) < 0.003,
            "14a seams should close < 3 mm, got {}",
            c14a.max_seam_gap(&st.x)
        );

        // 14b: 4.05 mm just above 4.0 mm -> untouched.
        let spec_14b = k3_strip_spec(6.0, 0.405, 0.810);
        let t14b_def = spec_json_import::from_str(&spec_14b).unwrap();
        let t14b_raw =
            spec_json_import::from_slice_with_options(spec_14b.as_bytes(), &raw_opts()).unwrap();
        assert_placements_bit_identical("b14b_4.05mm", &t14b_def, &t14b_raw);

        // 14c: 1.5 mm sub-threshold pre-separation -> incremental `+=` yields 0.0, 5.5, 11.0 mm.
        let spec_14c = json!({
            "pattern": {
                "panels": {
                    "waistband": rect_panel_json(0.0, 0.0, 30.0, 6.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "facing": rect_panel_json(0.0, 0.0, 30.0, 6.0, [0.0, 100.0, 0.15], [0.0, 0.0, 0.0]),
                    "pleat": rect_panel_json(0.0, 0.0, 20.0, 6.0, [0.0, 100.0, 0.30], [0.0, 0.0, 0.0]),
                    "back": rect_panel_json(0.0, 0.0, 30.0, 6.0, [0.0, 100.0, -20.0], [0.0, 0.0, 0.0])
                },
                "stitches": [
                    [{"panel": "waistband", "edge": 2}, {"panel": "facing", "edge": 2}, "right_wrong"],
                    [{"panel": "waistband", "edge": 2}, {"panel": "pleat", "edge": 2}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t14c = spec_json_import::from_str(&spec_14c).unwrap();
        assert!((panel_by_id(&t14c, "waistband").placement.translation.z - 0.0).abs() < 1e-12);
        assert!((panel_by_id(&t14c, "facing").placement.translation.z - 0.0055).abs() < 1e-12);
        assert!((panel_by_id(&t14c, "pleat").placement.translation.z - 0.0110).abs() < 1e-12);
        let c14c = Arc::new(t14c.compile().unwrap());
        VbdSolver::new(c14c.clone(), None, &c14c.initial_state).unwrap();
    }

    #[test]
    fn hostile_b15_coplanar_1row_and_30mm_k3_strips_vbd_closure_and_roundtrip() {
        for h_cm in [1.0_f64, 3.0_f64] {
            let tag = format!("b15_h{h_cm}cm");
            let spec = k3_strip_spec(h_cm, 0.0, 0.0);
            let t_zero =
                spec_json_import::from_slice_with_options(spec.as_bytes(), &raw_opts()).unwrap();
            let c_zero = Arc::new(t_zero.compile().unwrap());
            assert!(
                VbdSolver::new(c_zero.clone(), None, &c_zero.initial_state).is_err(),
                "{tag}: step_m=0.0 coplanar fixture must fail OgcWorld::validate_start"
            );
            if (h_cm - 1.0).abs() < 1e-9 {
                // Verify true 1-row mesh (every vertex lies on y=0 or y=0.010) and prove R2-H2:
                // separate_for_ogc moves 1-row coplanar strips by 0.0 m and still fails VbdSolver::new.
                for uv in &c_zero.mesh.uv {
                    assert!(
                        uv.y.abs() < 1e-9 || (uv.y - 0.010).abs() < 1e-9,
                        "{tag}: expected strict 1-row mesh, found interior uv.y={}",
                        uv.y
                    );
                }
                let mut st_sep = c_zero.initial_state.clone();
                let _ = separate_for_ogc(
                    &t_zero,
                    &c_zero,
                    &mut st_sep,
                    None,
                    &[],
                    ArrangeOptions::default(),
                );
                let max_move = st_sep
                    .x
                    .iter()
                    .zip(&c_zero.initial_state.x)
                    .map(|(a, b)| a.distance(*b))
                    .fold(0.0_f64, f64::max);
                assert!(
                    max_move < 1e-12,
                    "{tag}: 1-row strip blind spot should leave separate_for_ogc move == 0, got {max_move}"
                );
                assert!(VbdSolver::new(c_zero.clone(), None, &st_sep).is_err());
            }

            let t_def = spec_json_import::from_str(&spec).unwrap();
            assert_uvs_bit_identical(&tag, &t_def, &t_zero);
            for (id, expected_z) in [("waistband", 0.0), ("facing", 0.004), ("belt_loop", 0.008)] {
                let p_d = panel_by_id(&t_def, id);
                let p_z = panel_by_id(&t_zero, id);
                let delta = p_d.placement.translation - p_z.placement.translation;
                assert!(
                    (delta - DVec3::new(0.0, 0.0, expected_z)).length() < 1e-12,
                    "{tag}: panel {id} delta={delta:?} expected z={expected_z}"
                );
                assert_eq!(
                    p_d.placement.rotation_degrees.to_array().map(f64::to_bits),
                    p_z.placement.rotation_degrees.to_array().map(f64::to_bits),
                );
            }

            let c_def = Arc::new(t_def.compile().unwrap());
            let mut state = c_def.initial_state.clone();
            let mut solver = VbdSolver::new(c_def.clone(), None, &state)
                .unwrap_or_else(|e| panic!("{tag}: direct VbdSolver::new failed: {e}"));
            let settings = VbdSettings {
                dt: 1.0 / 60.0,
                iterations: 20,
                damping: 2.0,
                gravity: DVec3::ZERO,
                ..Default::default()
            };
            let mut last_min_dist = 0.0;
            for step in 0..75 {
                let m = solver
                    .step(&mut state, &settings, None)
                    .unwrap_or_else(|e| panic!("{tag}: VBD step {step} failed: {e}"));
                last_min_dist = m.minimum_distance_m;
            }
            assert!(last_min_dist > 1e-10, "{tag}: min_dist={last_min_dist}");
            for seam in &c_def.seams {
                let gap = seam.max_gap(&state.x);
                assert!(
                    gap < 0.002,
                    "{tag}: seam {} failed to close (< 2 mm), got {gap:.6} m",
                    seam.id
                );
            }

            // serde_json save/reload persistence.
            let json_str = serde_json::to_string_pretty(&t_def).unwrap();
            let reloaded: GarmentTemplate = serde_json::from_str(&json_str).unwrap();
            for p_d in &t_def.panels {
                let p_r = panel_by_id(&reloaded, &p_d.id);
                assert!(
                    p_d.placement
                        .translation
                        .distance(p_r.placement.translation)
                        <= 1e-15
                );
            }
            assert_uvs_bit_identical(&format!("{tag}_reload"), &t_def, &reloaded);
            let c_rel = Arc::new(reloaded.compile().unwrap());
            VbdSolver::new(c_rel.clone(), None, &c_rel.initial_state).unwrap();
        }
    }

    #[test]
    fn hostile_b16_greedy_coloring_5_disjoint_pleats_and_mixed_3_color_lining() {
        // 16a: 5 disjoint coplanar pleats on one waistband -> all pleats at +4 mm (max 4 mm, not 20 mm).
        let mut panels_a = serde_json::Map::new();
        panels_a.insert(
            "waistband".into(),
            rect_panel_json(0.0, 0.0, 60.0, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
        );
        let mut stitches_a = Vec::new();
        for k in 0..5 {
            let x0 = 2.0 + 11.0 * k as f64;
            let name = format!("pleat_{k}");
            panels_a.insert(
                name.clone(),
                rect_panel_json(x0, 0.0, x0 + 8.0, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
            );
            stitches_a.push(json!([
                {"panel": "waistband", "edge": 2},
                {"panel": name, "edge": 2},
                "right_wrong"
            ]));
        }
        let spec_16a = json!({
            "pattern": {"panels": panels_a, "stitches": stitches_a},
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t16a = spec_json_import::from_str(&spec_16a).unwrap();
        assert!((panel_by_id(&t16a, "waistband").placement.translation.z - 0.0).abs() < 1e-12);
        for k in 0..5 {
            let z = panel_by_id(&t16a, &format!("pleat_{k}"))
                .placement
                .translation
                .z;
            assert!(
                (z - 0.004).abs() < 1e-12,
                "16a: pleat_{k} expected +4 mm, got {z}"
            );
        }

        // 16b: mixed 3-color graph — lining [0,24] overlaps pleat_0 [2,10] & pleat_1 [13,21],
        // disjoint from pleat_2 [25,33], pleat_3 [36,44], pleat_4 [47,55].
        let mut panels_b = serde_json::Map::new();
        panels_b.insert(
            "waistband".into(),
            rect_panel_json(0.0, 0.0, 60.0, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
        );
        panels_b.insert(
            "lining".into(),
            rect_panel_json(0.0, 0.0, 24.0, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
        );
        let mut stitches_b = vec![json!([
            {"panel": "waistband", "edge": 2},
            {"panel": "lining", "edge": 2},
            "right_wrong"
        ])];
        let pleat_xs = [
            (2.0, 10.0),
            (13.0, 21.0),
            (25.0, 33.0),
            (36.0, 44.0),
            (47.0, 55.0),
        ];
        for (k, (x0, x1)) in pleat_xs.into_iter().enumerate() {
            let name = format!("pleat_{k}");
            panels_b.insert(
                name.clone(),
                rect_panel_json(x0, 0.0, x1, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
            );
            stitches_b.push(json!([
                {"panel": "waistband", "edge": 2},
                {"panel": name, "edge": 2},
                "right_wrong"
            ]));
        }
        let spec_16b = json!({
            "pattern": {"panels": panels_b, "stitches": stitches_b},
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t16b = spec_json_import::from_str(&spec_16b).unwrap();
        assert!((panel_by_id(&t16b, "waistband").placement.translation.z - 0.0).abs() < 1e-12);
        assert!((panel_by_id(&t16b, "lining").placement.translation.z - 0.004).abs() < 1e-12);
        for (k, expected) in [(0, 0.008), (1, 0.008), (2, 0.004), (3, 0.004), (4, 0.004)] {
            let z = panel_by_id(&t16b, &format!("pleat_{k}"))
                .placement
                .translation
                .z;
            assert!(
                (z - expected).abs() < 1e-12,
                "16b: pleat_{k} expected {expected}, got {z}"
            );
        }
    }

    #[test]
    fn hostile_b17_side_seam_stack_on_x0_n_first_fallback_shifts_strictly_along_x() {
        for (tag, ry_deg, sign_x) in [
            ("17a_pos_x", 90.0_f64, 1.0_f64),
            ("17b_neg_x", -90.0_f64, -1.0_f64),
        ] {
            let spec = json!({
                "pattern": {
                    "panels": {
                        "left_wing": rect_panel_json(-5.0, -10.0, 5.0, 10.0, [-20.0, 100.0, 0.0], [0.0, 90.0, 0.0]),
                        "right_wing": rect_panel_json(-5.0, -10.0, 5.0, 10.0, [20.0, 100.0, 0.0], [0.0, 90.0, 0.0]),
                        "side_host": rect_panel_json(-10.0, -15.0, 10.0, 15.0, [0.0, 100.0, 0.0], [0.0, ry_deg, 0.0]),
                        "pocket_a": rect_panel_json(-10.0, -15.0, 10.0, 15.0, [0.0, 100.0, 0.0], [0.0, ry_deg, 0.0]),
                        "pocket_b": rect_panel_json(-6.0, -10.0, 6.0, 10.0, [0.0, 100.0, 0.0], [0.0, ry_deg, 0.0])
                    },
                    "stitches": [
                        [{"panel": "side_host", "edge": 2}, {"panel": "pocket_a", "edge": 2}, "right_wrong"],
                        [{"panel": "side_host", "edge": 2}, {"panel": "pocket_b", "edge": 2}, "right_wrong"]
                    ]
                },
                "properties": {"units_in_meter": 100}
            })
            .to_string();
            let t_def = spec_json_import::from_str(&spec).unwrap();
            let t_raw =
                spec_json_import::from_slice_with_options(spec.as_bytes(), &raw_opts()).unwrap();
            for (id, expected_x) in [
                ("side_host", 0.0),
                ("pocket_a", 0.004 * sign_x),
                ("pocket_b", 0.008 * sign_x),
            ] {
                let d = panel_by_id(&t_def, id).placement.translation
                    - panel_by_id(&t_raw, id).placement.translation;
                assert!(
                    (d.x - expected_x).abs() < 1e-12 && d.y.abs() < 1e-12 && d.z.abs() < 1e-12,
                    "{tag}: {id} delta={d:?}, expected ({expected_x}, 0, 0)"
                );
            }
            let c = Arc::new(t_def.compile().unwrap());
            VbdSolver::new(c.clone(), None, &c.initial_state).unwrap();
        }
    }

    #[test]
    fn hostile_b18_cluster_centered_on_garment_bbox_oblique_normal_no_nan() {
        let rot = [25.0, -40.0, 15.0];
        let spec = json!({
            "pattern": {
                "panels": {
                    "host": rect_panel_json(-15.0, -4.0, 15.0, 4.0, [0.0, 100.0, 0.0], rot),
                    "layer_a": rect_panel_json(-15.0, -4.0, 15.0, 4.0, [0.0, 100.0, 0.0], rot),
                    "layer_b": rect_panel_json(-15.0, -4.0, 15.0, 4.0, [0.0, 100.0, 0.0], rot)
                },
                "stitches": [
                    [{"panel": "host", "edge": 2}, {"panel": "layer_a", "edge": 2}, "right_wrong"],
                    [{"panel": "host", "edge": 2}, {"panel": "layer_b", "edge": 2}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t_def = spec_json_import::from_str(&spec).unwrap();
        let t_raw =
            spec_json_import::from_slice_with_options(spec.as_bytes(), &raw_opts()).unwrap();
        for p in &t_def.panels {
            assert!(p.placement.translation.is_finite());
            assert!(p.placement.rotation_degrees.is_finite());
        }
        let n_host = (panel_by_id(&t_def, "host").placement.rotation() * DVec3::Z).normalize();
        assert!(n_host.x.abs() > 0.2 && n_host.y.abs() > 0.2 && n_host.z.abs() > 0.2);
        for (id, mult) in [("host", 0.0), ("layer_a", 0.004), ("layer_b", 0.008)] {
            let d = panel_by_id(&t_def, id).placement.translation
                - panel_by_id(&t_raw, id).placement.translation;
            assert!((d - n_host * mult).length() < 1e-12, "{id}: delta={d:?}");
            assert!(d.cross(n_host).length() < 1e-12);
        }
        let c = Arc::new(t_def.compile().unwrap());
        VbdSolver::new(c.clone(), None, &c.initial_state).unwrap();
    }

    #[test]
    fn hostile_b19_oblique_rotated_panels_offcenter_centroids_outward_and_inward() {
        let rot = [35.0, 48.0, -27.0];
        // Discover exact `n_plane` from a raw import of the oblique stack first.
        let probe_spec = json!({
            "pattern": {
                "panels": {
                    "wb": split_top_panel_json(30.0, 6.0, 20.0, 28.0, [0.0, 120.0, 0.0], rot),
                    "facing": split_top_panel_json(30.0, 6.0, 20.0, 28.0, [0.0, 120.0, 0.0], rot),
                    "off_tab": rect_panel_json(20.0, 0.0, 28.0, 6.0, [0.0, 120.0, 0.0], rot)
                },
                "stitches": [
                    [{"panel": "wb", "edge": 2}, {"panel": "facing", "edge": 2}, "right_wrong"],
                    [{"panel": "wb", "edge": 3}, {"panel": "facing", "edge": 3}, "right_wrong"],
                    [{"panel": "wb", "edge": 4}, {"panel": "facing", "edge": 4}, "right_wrong"],
                    [{"panel": "wb", "edge": 3}, {"panel": "off_tab", "edge": 2}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t_probe =
            spec_json_import::from_slice_with_options(probe_spec.as_bytes(), &raw_opts()).unwrap();
        let n_plane = (panel_by_id(&t_probe, "wb").placement.rotation() * DVec3::Z).normalize();
        // Verify off-center centroid differs in world Z by > 30 mm while remaining coplanar.
        let wb_p = panel_by_id(&t_probe, "wb");
        let tab_p = panel_by_id(&t_probe, "off_tab");
        let c_wb = wb_p.placement.transform(DVec3::new(0.15, -0.03, 0.0));
        let c_tab = tab_p.placement.transform(DVec3::new(0.04, -0.03, 0.0));
        assert!((c_tab.z - c_wb.z).abs() > 0.03);
        assert!(n_plane.dot(c_tab - c_wb).abs() < 1e-13);

        for (tag, anchor_sign, expected_sign) in [
            ("19a_outward", -1.0_f64, 1.0_f64),
            ("19b_inward_flip", 1.0_f64, -1.0_f64),
        ] {
            let anchor_tr = DVec3::new(0.0, 1.20, 0.0) + n_plane * (anchor_sign * 0.40);
            let spec = json!({
                "pattern": {
                    "panels": {
                        "wb": split_top_panel_json(30.0, 6.0, 20.0, 28.0, [0.0, 120.0, 0.0], rot),
                        "facing": split_top_panel_json(30.0, 6.0, 20.0, 28.0, [0.0, 120.0, 0.0], rot),
                        "off_tab": rect_panel_json(20.0, 0.0, 28.0, 6.0, [0.0, 120.0, 0.0], rot),
                        "anchor_back": rect_panel_json(
                            -15.0, -15.0, 15.0, 15.0,
                            [anchor_tr.x * 100.0, anchor_tr.y * 100.0, anchor_tr.z * 100.0],
                            rot
                        )
                    },
                    "stitches": [
                        [{"panel": "wb", "edge": 2}, {"panel": "facing", "edge": 2}, "right_wrong"],
                        [{"panel": "wb", "edge": 3}, {"panel": "facing", "edge": 3}, "right_wrong"],
                        [{"panel": "wb", "edge": 4}, {"panel": "facing", "edge": 4}, "right_wrong"],
                        [{"panel": "wb", "edge": 3}, {"panel": "off_tab", "edge": 2}, "right_wrong"]
                    ]
                },
                "properties": {"units_in_meter": 100}
            })
            .to_string();
            let t_def = spec_json_import::from_str(&spec).unwrap();
            let t_raw =
                spec_json_import::from_slice_with_options(spec.as_bytes(), &raw_opts()).unwrap();
            assert_uvs_bit_identical(tag, &t_def, &t_raw);
            for (id, mult) in [("wb", 0.0), ("facing", 0.004), ("off_tab", 0.008)] {
                let d = panel_by_id(&t_def, id).placement.translation
                    - panel_by_id(&t_raw, id).placement.translation;
                let expected = n_plane * (expected_sign * mult);
                assert!(
                    (d - expected).length() < 1e-12,
                    "{tag}: {id} delta={d:?}, expected={expected:?}"
                );
                assert_eq!(
                    panel_by_id(&t_def, id)
                        .placement
                        .rotation_degrees
                        .to_array()
                        .map(f64::to_bits),
                    panel_by_id(&t_raw, id)
                        .placement
                        .rotation_degrees
                        .to_array()
                        .map(f64::to_bits),
                );
            }
            let c = Arc::new(t_def.compile().unwrap());
            VbdSolver::new(c.clone(), None, &c.initial_state).unwrap();
        }
    }

    #[test]
    fn hostile_b20_mirrored_2d_winding_build_seams_order_and_180_antiparallel_normal() {
        // 20a: 2D X-reflected panel + 3.0 cm short vertical stitch without right_wrong tag.
        // Running separate_coplanar_stacks AFTER build_seams preserves reverse_b == false.
        let spec_20a = json!({
            "pattern": {
                "panels": {
                    "host": {
                        "translation": [0.0, 100.0, 0.0],
                        "rotation": [0.0, 0.0, 0.0],
                        "vertices": [[0.0, 0.0], [0.0, 3.0], [20.0, 3.0], [20.0, 0.0]],
                        "edges": [
                            {"endpoints": [0, 1]}, {"endpoints": [1, 2]},
                            {"endpoints": [2, 3]}, {"endpoints": [3, 0]}
                        ]
                    },
                    "mirror_2d": {
                        "translation": [0.0, 100.0, 0.0],
                        "rotation": [0.0, 0.0, 0.0],
                        "vertices": [[20.0, 0.0], [0.0, 0.0], [0.0, 3.0], [20.0, 3.0]],
                        "edges": [
                            {"endpoints": [0, 1]}, {"endpoints": [1, 2]},
                            {"endpoints": [2, 3]}, {"endpoints": [3, 0]}
                        ]
                    },
                    "trim": {
                        "translation": [0.0, 100.0, 0.0],
                        "rotation": [0.0, 0.0, 0.0],
                        "vertices": [[0.0, 0.0], [0.0, 3.0], [20.0, 3.0], [20.0, 0.0]],
                        "edges": [
                            {"endpoints": [0, 1]}, {"endpoints": [1, 2]},
                            {"endpoints": [2, 3]}, {"endpoints": [3, 0]}
                        ]
                    }
                },
                "stitches": [
                    [{"panel": "host", "edge": 0}, {"panel": "mirror_2d", "edge": 1}],
                    [{"panel": "host", "edge": 0}, {"panel": "trim", "edge": 0}]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t20a_def = spec_json_import::from_str(&spec_20a).unwrap();
        let t20a_raw =
            spec_json_import::from_slice_with_options(spec_20a.as_bytes(), &raw_opts()).unwrap();
        assert_eq!(t20a_def.seams.len(), 2);
        for (sd, sr) in t20a_def.seams.iter().zip(&t20a_raw.seams) {
            assert!(
                !sd.reverse_b,
                "20a: reverse_b must remain false (after build_seams)"
            );
            assert_eq!(sd.reverse_b, sr.reverse_b);
        }
        assert!((panel_by_id(&t20a_def, "host").placement.translation.z - 0.0).abs() < 1e-12);
        assert!(
            (panel_by_id(&t20a_def, "mirror_2d").placement.translation.z - 0.004).abs() < 1e-12
        );
        assert!((panel_by_id(&t20a_def, "trim").placement.translation.z - 0.008).abs() < 1e-12);
        let c20a = Arc::new(t20a_def.compile().unwrap());
        let mut st = c20a.initial_state.clone();
        let mut solver = VbdSolver::new(c20a.clone(), None, &st).unwrap();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 16,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        for _ in 0..40 {
            solver.step(&mut st, &settings, None).unwrap();
        }

        // 20b: 3D 180-deg Y-rotated panel with anti-parallel normal n_q = -n_p and reversed 2D winding.
        let spec_20b = json!({
            "pattern": {
                "panels": {
                    "host": rect_panel_json(0.0, 0.0, 20.0, 8.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                    "turned_facing": rect_panel_json(-20.0, 0.0, 0.0, 8.0, [0.0, 100.0, 0.0], [0.0, 180.0, 0.0]),
                    "liner": rect_panel_json(0.0, 0.0, 20.0, 8.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0])
                },
                "stitches": [
                    [{"panel": "host", "edge": 2}, {"panel": "turned_facing", "edge": 2}],
                    [{"panel": "host", "edge": 2}, {"panel": "liner", "edge": 2}, "right_wrong"]
                ]
            },
            "properties": {"units_in_meter": 100}
        })
        .to_string();
        let t20b = spec_json_import::from_str(&spec_20b).unwrap();
        let n_h = panel_by_id(&t20b, "host").placement.rotation() * DVec3::Z;
        let n_f = panel_by_id(&t20b, "turned_facing").placement.rotation() * DVec3::Z;
        assert!((n_h.dot(n_f) + 1.0).abs() < 1e-12);
        let mut zs: Vec<f64> = ["host", "turned_facing", "liner"]
            .iter()
            .map(|id| panel_by_id(&t20b, id).placement.translation.z)
            .collect();
        zs.sort_by(f64::total_cmp);
        assert!((zs[0] - 0.0).abs() < 1e-12);
        assert!((zs[1] - 0.004).abs() < 1e-12);
        assert!((zs[2] - 0.008).abs() < 1e-12);
        let c20b = Arc::new(t20b.compile().unwrap());
        VbdSolver::new(c20b.clone(), None, &c20b.initial_state).unwrap();
    }

    #[test]
    fn hostile_b21_nonconvex_keyhole_bay_zero_shift_vs_solid_bar_overlap_shift() {
        let make_spec = |insert_y0: f64, insert_y1: f64| {
            json!({
                "pattern": {
                    "panels": {
                        "frame": {
                            "translation": [0.0, 100.0, 0.0],
                            "rotation": [0.0, 0.0, 0.0],
                            "vertices": [
                                [0.0, 0.0], [5.0, 0.0], [5.0, 24.0], [25.0, 24.0],
                                [25.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]
                            ],
                            "edges": [
                                {"endpoints": [0, 1]}, {"endpoints": [1, 2]},
                                {"endpoints": [2, 3]}, {"endpoints": [3, 4]},
                                {"endpoints": [4, 5]}, {"endpoints": [5, 6]},
                                {"endpoints": [6, 7]}, {"endpoints": [7, 0]}
                            ]
                        },
                        "backing": rect_panel_json(0.0, 0.0, 30.0, 30.0, [0.0, 100.0, 1.2], [0.0, 0.0, 0.0]),
                        "insert": rect_panel_json(8.0, insert_y0, 22.0, insert_y1, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0])
                    },
                    "stitches": [
                        [{"panel": "frame", "edge": 6}, {"panel": "backing", "edge": 2}, "right_wrong"],
                        [{"panel": "frame", "edge": 6}, {"panel": "insert", "edge": 2}, "right_wrong"]
                    ]
                },
                "properties": {"units_in_meter": 100}
            })
            .to_string()
        };

        // 21a: insert inside empty bay [8,22] x [4,18] -> 0.0 m^2 true polygon intersection -> zero shift.
        let spec_21a = make_spec(4.0, 18.0);
        let t21a_def = spec_json_import::from_str(&spec_21a).unwrap();
        let t21a_raw =
            spec_json_import::from_slice_with_options(spec_21a.as_bytes(), &raw_opts()).unwrap();
        assert_placements_bit_identical("b21a_empty_bay", &t21a_def, &t21a_raw);
        let c21a = Arc::new(t21a_def.compile().unwrap());
        VbdSolver::new(c21a.clone(), None, &c21a.initial_state).unwrap();

        // 21b: insert straddling solid top bar [8,22] x [16,30] -> 84 cm^2 overlap -> insert shifts 4 mm
        // strictly outward away from c_garment_bbox (since backing is at z = +12 mm, c_garment_bbox.z = +6 mm
        // and c_cluster.z = 0.0, so signed_dist = -0.006 < -1e-9 flips n_ref = -Z -> z = -0.004 m,
        // 4 mm clear of frame and 16 mm clear of backing).
        let spec_21b = make_spec(16.0, 30.0);
        let t21b = spec_json_import::from_str(&spec_21b).unwrap();
        assert!((panel_by_id(&t21b, "frame").placement.translation.z - 0.0).abs() < 1e-12);
        assert!((panel_by_id(&t21b, "backing").placement.translation.z - 0.012).abs() < 1e-12);
        assert!(
            (panel_by_id(&t21b, "insert").placement.translation.z - (-0.004)).abs() < 1e-12,
            "21b: expected outward -4 mm shift away from backing, got {}",
            panel_by_id(&t21b, "insert").placement.translation.z
        );
        let c21b = Arc::new(t21b.compile().unwrap());
        VbdSolver::new(c21b.clone(), None, &c21b.initial_state).unwrap();
    }

    #[test]
    fn hostile_b22_exact_1mm2_overlap_area_threshold_boundary() {
        let make_spec = |a_x1_mm: f64, b_x0_mm: f64| {
            json!({
                "pattern": {
                    "panels": {
                        "waistband": rect_panel_json(0.0, 40.0, 160.0, 70.0, [0.0, 1000.0, 0.0], [0.0, 0.0, 0.0]),
                        "pleat_a": rect_panel_json(0.0, 0.0, a_x1_mm, 40.0, [0.0, 1000.0, 0.0], [0.0, 0.0, 0.0]),
                        "pleat_b": rect_panel_json(b_x0_mm, 0.0, 160.0, 40.0, [0.0, 1000.0, 0.0], [0.0, 0.0, 0.0])
                    },
                    "stitches": [
                        [{"panel": "waistband", "edge": 0}, {"panel": "pleat_a", "edge": 2}],
                        [{"panel": "waistband", "edge": 0}, {"panel": "pleat_b", "edge": 2}]
                    ]
                },
                "properties": {"units_in_meter": 1000}
            })
            .to_string()
        };

        // 22a (0.00 mm^2) and 22b (0.90 mm^2 < 1.0 mm^2): zero shift on all three panels.
        for (tag, a_x1, b_x0) in [
            ("22a_0mm2", 80.0, 80.0),
            ("22b_0.90mm2", 80.01125, 79.98875),
        ] {
            let spec = make_spec(a_x1, b_x0);
            let t_def = spec_json_import::from_str(&spec).unwrap();
            let t_raw =
                spec_json_import::from_slice_with_options(spec.as_bytes(), &raw_opts()).unwrap();
            assert_placements_bit_identical(tag, &t_def, &t_raw);
        }

        // 22c (1.10 mm^2 > 1.0 mm^2): (pleat_a, pleat_b) forms a 2-panel component; waistband isolated.
        let spec_22c = make_spec(80.01375, 79.98625);
        let t_def = spec_json_import::from_str(&spec_22c).unwrap();
        let t_raw =
            spec_json_import::from_slice_with_options(spec_22c.as_bytes(), &raw_opts()).unwrap();
        assert_eq!(
            panel_by_id(&t_def, "waistband")
                .placement
                .translation
                .to_array()
                .map(f64::to_bits),
            panel_by_id(&t_raw, "waistband")
                .placement
                .translation
                .to_array()
                .map(f64::to_bits),
        );
        assert_eq!(
            panel_by_id(&t_def, "pleat_a")
                .placement
                .translation
                .to_array()
                .map(f64::to_bits),
            panel_by_id(&t_raw, "pleat_a")
                .placement
                .translation
                .to_array()
                .map(f64::to_bits),
        );
        let d_b = panel_by_id(&t_def, "pleat_b").placement.translation
            - panel_by_id(&t_raw, "pleat_b").placement.translation;
        assert!(
            (d_b - DVec3::new(0.0, 0.0, 0.004)).length() < 1e-12,
            "22c: d_b={d_b:?}"
        );
    }

    #[test]
    fn hostile_b23_near_parallel_normals_straddling_dot_tolerance() {
        for (tag, rot, should_shift) in [
            ("23a_0.70deg", [0.70, 0.0, 0.0], true),
            ("23b_179.30deg", [0.0, 179.30, 0.0], true),
            ("23c_0.95deg", [0.95, 0.0, 0.0], false),
            ("23d_179.05deg", [0.0, 179.05, 0.0], false),
        ] {
            let spec = json!({
                "pattern": {
                    "panels": {
                        "host": rect_panel_json(-10.0, -4.0, 10.0, 4.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]),
                        "back_ref": rect_panel_json(-10.0, -4.0, 10.0, 4.0, [0.0, 100.0, 1.2], [0.0, 0.0, 0.0]),
                        "probe": rect_panel_json(-10.0, -4.0, 10.0, 4.0, [0.0, 100.0, 0.0], rot),
                        "back": rect_panel_json(-10.0, -4.0, 10.0, 4.0, [0.0, 100.0, -25.0], [0.0, 0.0, 0.0])
                    },
                    "stitches": [
                        [{"panel": "host", "edge": 2}, {"panel": "back_ref", "edge": 2}, "right_wrong"],
                        [{"panel": "host", "edge": 2}, {"panel": "probe", "edge": 2}, "right_wrong"]
                    ]
                },
                "properties": {"units_in_meter": 100}
            })
            .to_string();
            let t_def = spec_json_import::from_str(&spec).unwrap();
            let t_raw =
                spec_json_import::from_slice_with_options(spec.as_bytes(), &raw_opts()).unwrap();
            if should_shift {
                assert_eq!(
                    panel_by_id(&t_def, "host")
                        .placement
                        .translation
                        .to_array()
                        .map(f64::to_bits),
                    panel_by_id(&t_raw, "host")
                        .placement
                        .translation
                        .to_array()
                        .map(f64::to_bits),
                );
                assert_eq!(
                    panel_by_id(&t_def, "back_ref")
                        .placement
                        .translation
                        .to_array()
                        .map(f64::to_bits),
                    panel_by_id(&t_raw, "back_ref")
                        .placement
                        .translation
                        .to_array()
                        .map(f64::to_bits),
                );
                let d_probe = panel_by_id(&t_def, "probe").placement.translation
                    - panel_by_id(&t_raw, "probe").placement.translation;
                assert!(
                    (d_probe - DVec3::new(0.0, 0.0, 0.004)).length() < 1e-12,
                    "{tag}: expected +4 mm along +Z, got {d_probe:?}"
                );
            } else {
                assert_placements_bit_identical(tag, &t_def, &t_raw);
            }
        }
    }

    #[test]
    fn hostile_b24a_json_key_stitch_and_side_permutation_determinism() {
        let panel_entries: Vec<(&str, String)> = vec![
            (
                "wb",
                json!({
                    "translation": [0.0, 100.0, 0.0],
                    "rotation": [0.0, 0.0, 0.0],
                    "vertices": [[0.0, 0.0], [40.0, 0.0], [40.0, 5.0], [0.0, 5.0]],
                    "edges": [
                        {"endpoints": [0, 1], "curvature": {"type": "quadratic", "params": [[0.5, -0.05]]}},
                        {"endpoints": [1, 2]},
                        {"endpoints": [2, 3]},
                        {"endpoints": [3, 0]}
                    ]
                })
                .to_string(),
            ),
            (
                "lining",
                rect_panel_json(0.0, 0.0, 40.0, 5.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]).to_string(),
            ),
            (
                "tab_alpha",
                rect_panel_json(0.0, 0.0, 18.0, 5.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]).to_string(),
            ),
            (
                "tab_beta",
                rect_panel_json(12.0, 0.0, 30.0, 5.0, [0.0, 100.0, 0.0], [0.0, 0.0, 0.0]).to_string(),
            ),
            (
                "back_anchor",
                rect_panel_json(0.0, 0.0, 40.0, 5.0, [0.0, 100.0, -20.0], [0.0, 0.0, 0.0]).to_string(),
            ),
        ];
        let base_stitches = [
            (
                r#"{"panel":"wb","edge":2}"#,
                r#"{"panel":"lining","edge":2}"#,
            ),
            (
                r#"{"panel":"wb","edge":2}"#,
                r#"{"panel":"tab_alpha","edge":2}"#,
            ),
            (
                r#"{"panel":"wb","edge":2}"#,
                r#"{"panel":"tab_beta","edge":2}"#,
            ),
        ];

        let build_json = |p_order: &[usize], s_order: &[usize], flip_sides: &[bool]| -> String {
            let panels_body: Vec<String> = p_order
                .iter()
                .map(|&i| format!("\"{}\": {}", panel_entries[i].0, panel_entries[i].1))
                .collect();
            let stitches_body: Vec<String> = s_order
                .iter()
                .enumerate()
                .map(|(k, &si)| {
                    let (a, b) = base_stitches[si];
                    if flip_sides[k] {
                        format!("[{b}, {a}, \"right_wrong\"]")
                    } else {
                        format!("[{a}, {b}, \"right_wrong\"]")
                    }
                })
                .collect();
            format!(
                r#"{{"pattern":{{"panels":{{{}}},"stitches":[{}]}},"properties":{{"units_in_meter":100}}}}"#,
                panels_body.join(","),
                stitches_body.join(",")
            )
        };

        let base_json = build_json(&[0, 1, 2, 3, 4], &[0, 1, 2], &[false, false, false]);
        let base_t = spec_json_import::from_str(&base_json).unwrap();
        let expected_z: BTreeMap<&str, f64> = [
            ("wb", 0.0),
            ("lining", 0.004),
            ("tab_alpha", 0.008),
            ("tab_beta", 0.012),
            ("back_anchor", -0.20),
        ]
        .into_iter()
        .collect();
        for (id, ez) in &expected_z {
            let z = panel_by_id(&base_t, id).placement.translation.z;
            assert!((z - ez).abs() < 1e-12, "base {id}: expected {ez}, got {z}");
        }

        let mut rng: u64 = 0x5EED_0029_A324;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for trial in 0..16 {
            let mut p_order = [0, 1, 2, 3, 4];
            for i in (1..5).rev() {
                let j = (next() as usize) % (i + 1);
                p_order.swap(i, j);
            }
            let mut s_order = [0, 1, 2];
            for i in (1..3).rev() {
                let j = (next() as usize) % (i + 1);
                s_order.swap(i, j);
            }
            let m = (next() as usize) & 7;
            let flips = [m & 1 != 0, m & 2 != 0, m & 4 != 0];
            let j_str = build_json(&p_order, &s_order, &flips);
            let t = spec_json_import::from_str(&j_str).unwrap();
            assert_placements_bit_identical(&format!("b24a_trial_{trial}"), &t, &base_t);
        }

        // serde_json round-trip persistence + direct VbdSolver::new.
        let serialized = serde_json::to_string(&base_t).unwrap();
        let reloaded: GarmentTemplate = serde_json::from_str(&serialized).unwrap();
        for p in &base_t.panels {
            let pr = panel_by_id(&reloaded, &p.id);
            assert!(p.placement.translation.distance(pr.placement.translation) <= 1e-15);
        }
        assert_uvs_bit_identical("b24a_roundtrip", &base_t, &reloaded);
        let c_rel = Arc::new(reloaded.compile().unwrap());
        VbdSolver::new(c_rel.clone(), None, &c_rel.initial_state).unwrap();
    }
}
