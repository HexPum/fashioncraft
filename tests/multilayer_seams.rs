//! Multi-layer seams Step 0 tests:
//! - Hard-requirement regression `existing_garment_contact_exclusions_unchanged` proving
//!   `CompiledGarment::contact_exclusions()` matches the legacy exclusion loop identically
//!   on all existing templates, rewrite fixtures, built-in `garment_spec` presets, and
//!   synthetic v0.2.8 cases.
//! - End-to-end CPU VBD & OGC old-vs-new exclusion parity check across `VbdSolver::new`
//!   (new exclusions vs installed legacy-exclusion `OgcWorld`) and `body_comfort::contact_world`.

use fashioncraft::{
    authoring::{self, Command},
    avatar::SurfaceMesh,
    body_comfort, energy,
    garment::{
        CompiledGarment, GarmentTemplate,
        arrangement::load_sidecar,
        domain::InternalLine,
        meshing::{MeshingSettings, RefineZone},
        polygon::PolygonPattern,
        presets::{self, GarmentKind},
        sdf_arrange::{ArrangeOptions, separate_for_ogc},
        seam::{
            BoundaryRef, DEFAULT_SEAM_STIFFNESS, MAX_LAYERS_PER_POINT, SeamSpec, Side, StitchGuide,
            audit::report as audit_report,
        },
        template::{Corner, Panel, Placement, SeamFold, SeamZipper, Tack, TackPoint},
    },
    garment_spec::{self, Body, GarmentSpec},
    model::{Pattern, State},
    ogc::{OgcSettings, OgcWorld},
    solver::{ReferenceSolver, SolverSettings},
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DMat3, DQuat, DVec2, DVec3, EulerRot};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// Test-only copy of the legacy contact-exclusion loop previously duplicated in
/// `VbdSolver::new`, `sdf_arrange::ExcludedPairs::from_garment`, and
/// `body_comfort::contact_world`: union of opposite-sign `sample.point.terms` pairs
/// and `CompiledSeam::contact_exclusions()`.
fn legacy_contact_exclusions(garment: &CompiledGarment) -> BTreeSet<[usize; 2]> {
    let mut excluded = BTreeSet::new();
    for seam in &garment.seams {
        for sample in &seam.samples {
            for (a, wa) in &sample.point.terms {
                for (b, wb) in &sample.point.terms {
                    if wa * wb < 0.0 {
                        excluded.insert([(*a).min(*b), (*a).max(*b)]);
                    }
                }
            }
        }
    }
    excluded.extend(garment.seams.iter().flat_map(|s| s.contact_exclusions()));
    excluded
}

fn assert_exclusions_unchanged(label: &str, garment: &CompiledGarment) {
    assert!(
        garment.junction_vertices.is_empty(),
        "{label}: junction_vertices must be empty in Step 0"
    );
    assert!(
        garment.extra_seam_exclusions.is_empty(),
        "{label}: extra_seam_exclusions must be empty, got {:?}",
        garment.extra_seam_exclusions
    );

    let new_vec: Vec<[usize; 2]> = garment.contact_exclusions().collect();
    for pair in &new_vec {
        assert!(
            pair[0] < pair[1],
            "{label}: contact_exclusions pair not canonical: {pair:?}"
        );
    }
    for w in new_vec.windows(2) {
        assert!(
            w[0] < w[1],
            "{label}: contact_exclusions not strictly sorted/deduped: {:?} vs {:?}",
            w[0],
            w[1]
        );
    }

    let new_set: BTreeSet<[usize; 2]> = new_vec.into_iter().collect();
    let legacy_set = legacy_contact_exclusions(garment);
    let direct_set: BTreeSet<[usize; 2]> = garment
        .seams
        .iter()
        .flat_map(|s| s.contact_exclusions())
        .collect();

    assert_eq!(
        new_set, legacy_set,
        "{label}: CompiledGarment::contact_exclusions() differs from legacy loop"
    );
    assert_eq!(
        new_set, direct_set,
        "{label}: CompiledGarment::contact_exclusions() differs from direct CompiledSeam exclusions"
    );
}

fn load_mannequin() -> (SurfaceMesh, Body) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
    let joints: BTreeMap<String, DVec3> = load_sidecar(&path)
        .unwrap()
        .unwrap()
        .landmarks
        .into_iter()
        .map(|l| (l.id, l.position_m))
        .collect();
    let surface = SurfaceMesh::load_obj(&path).unwrap();
    let body = Body::measure(&surface, &joints).unwrap();
    (surface, body)
}

fn rect_panel(
    id: &str,
    fabric: &str,
    width: f64,
    height: f64,
    meshing: MeshingSettings,
    translation: DVec3,
    lines: Vec<InternalLine>,
) -> Panel {
    let poly = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(width, 0.0),
            DVec2::new(width, height),
            DVec2::new(0.0, height),
        ],
        edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
        subdivisions: 0,
        meshing: Some(meshing),
        curves: BTreeMap::new(),
        holes: vec![],
        lines,
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    Panel {
        id: id.into(),
        name: id.into(),
        pattern: Pattern {
            width,
            height,
            nx: 2,
            ny: 2,
        },
        polygon: Some(poly),
        fabric: fabric.into(),
        grain_degrees: 0.0,
        placement: Placement {
            translation,
            rotation_degrees: DVec3::ZERO,
        },
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points: vec![],
        cutting: Default::default(),
    }
}

fn edge_ref(panel: &str, edge: &str, range: [f64; 2]) -> BoundaryRef {
    BoundaryRef {
        reversed: false,
        panel: panel.into(),
        side: Side::Top,
        edge: Some(edge.into()),
        range,
    }
}

fn base_v2_template() -> GarmentTemplate {
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    t
}

#[test]
fn existing_garment_contact_exclusions_unchanged() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    // 1. Every fixture in examples/templates/*.json
    let examples_dir = manifest_dir.join("examples/templates");
    let mut example_paths: Vec<PathBuf> = fs::read_dir(&examples_dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    example_paths.sort();
    assert!(
        example_paths.len() >= 6,
        "expected >= 6 example templates, found {}",
        example_paths.len()
    );
    for path in &example_paths {
        let template = GarmentTemplate::load(path)
            .unwrap_or_else(|e| panic!("failed to load {}: {e}", path.display()));
        let compiled = template
            .compile()
            .unwrap_or_else(|e| panic!("failed to compile {}: {e}", path.display()));
        assert_exclusions_unchanged(&path.display().to_string(), &compiled);
    }

    // 2. Every valid fixture in tests/fixtures/rewrite/*.json
    let rewrite_dir = manifest_dir.join("tests/fixtures/rewrite");
    let mut rewrite_paths: Vec<PathBuf> = fs::read_dir(&rewrite_dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().and_then(|s| s.to_str()) == Some("json")
                && p.file_name().and_then(|s| s.to_str()) != Some("manifest.json")
        })
        .collect();
    rewrite_paths.sort();
    let mut valid_rewrite_count = 0usize;
    for path in &rewrite_paths {
        let raw = fs::read_to_string(path).unwrap();
        let Ok(template) = serde_json::from_str::<GarmentTemplate>(&raw) else {
            continue;
        };
        let Ok(compiled) = template.compile() else {
            continue;
        };
        valid_rewrite_count += 1;
        assert_exclusions_unchanged(&path.display().to_string(), &compiled);
    }
    assert!(
        valid_rewrite_count >= 7,
        "expected >= 7 valid rewrite fixtures, found {valid_rewrite_count}"
    );

    // 3. Built-in presets and two_panel_demo
    assert_exclusions_unchanged(
        "two_panel_demo",
        &GarmentTemplate::two_panel_demo().compile().unwrap(),
    );
    for kind in [GarmentKind::Tshirt, GarmentKind::Dress] {
        let compiled = presets::basic(kind, 1).compile().unwrap();
        assert_exclusions_unchanged(&format!("preset::{}", kind.name()), &compiled);
    }

    // 4. All built-in garment_spec presets (bench.json + every style word in resolve_style)
    let (surface, body) = load_mannequin();
    let bench_text = fs::read_to_string(manifest_dir.join("evals/garment-specs/bench.json"))
        .expect("read evals/garment-specs/bench.json");
    let bench_json: Value = serde_json::from_str(&bench_text).unwrap();
    let mut tested_specs = 0usize;
    for entry in bench_json["specs"].as_array().unwrap() {
        let id = entry["id"].as_str().unwrap();
        let spec: GarmentSpec = serde_json::from_value(entry["spec"].clone()).unwrap();
        let built = garment_spec::compile(&spec, &body, Some(&surface.vertices))
            .unwrap_or_else(|e| panic!("garment_spec bench {id} compile failed: {e}"));
        let compiled = built
            .template
            .compile()
            .unwrap_or_else(|e| panic!("garment_spec bench {id} template compile failed: {e}"));
        assert_exclusions_unchanged(&format!("garment_spec::bench::{id}"), &compiled);
        tested_specs += 1;
    }
    assert!(
        tested_specs >= 30,
        "expected >= 30 bench specs, found {tested_specs}"
    );

    let style_presets: &[(&str, Value)] = &[
        ("dress", json!({"kind": "dress"})),
        ("top", json!({"kind": "top"})),
        ("skirt", json!({"kind": "skirt"})),
        ("bodysuit", json!({"kind": "bodysuit"})),
        ("jacket", json!({"kind": "jacket"})),
        ("bomber", json!({"kind": "bomber"})),
        ("hoodie", json!({"kind": "hoodie"})),
        ("coat", json!({"kind": "coat"})),
        ("blazer", json!({"kind": "blazer"})),
        ("trench", json!({"kind": "trench"})),
        ("peacoat", json!({"kind": "peacoat"})),
        ("trousers", json!({"kind": "trousers"})),
        ("shorts", json!({"kind": "shorts"})),
        ("cargo", json!({"kind": "cargo"})),
        ("jumpsuit", json!({"kind": "jumpsuit"})),
        ("overalls", json!({"kind": "overalls"})),
        ("cape", json!({"kind": "cape"})),
        ("cloak", json!({"kind": "cloak"})),
        ("polo", json!({"kind": "polo"})),
        ("shirt", json!({"kind": "shirt"})),
        ("underwear", json!({"kind": "underwear"})),
        ("boxer_briefs", json!({"kind": "boxer_briefs"})),
        ("briefs", json!({"kind": "briefs"})),
        ("bralette", json!({"kind": "bralette"})),
        ("bikini", json!({"kind": "bikini"})),
    ];
    for (name, val) in style_presets {
        let spec: GarmentSpec = serde_json::from_value(val.clone()).unwrap();
        let built = garment_spec::compile(&spec, &body, Some(&surface.vertices))
            .unwrap_or_else(|e| panic!("garment_spec style {name} compile failed: {e}"));
        let compiled = built
            .template
            .compile()
            .unwrap_or_else(|e| panic!("garment_spec style {name} template compile failed: {e}"));
        assert_exclusions_unchanged(&format!("garment_spec::style::{name}"), &compiled);
    }

    // 5. Synthetic v0.2.8 cases:
    let fabric_id = GarmentTemplate::two_panel_demo().fabrics[0].id.clone();

    // 5a-i. Abutting partial seams meeting at a mesh vertex ([0, 0.5] and [0.5, 1.0])
    {
        let mut t = base_v2_template();
        let mesh_h = MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        };
        t.panels.push(rect_panel(
            "host",
            &fabric_id,
            0.40,
            0.20,
            mesh_h.clone(),
            DVec3::new(0.0, 1.0, 0.0),
            vec![],
        ));
        t.panels.push(rect_panel(
            "p1",
            &fabric_id,
            0.20,
            0.20,
            mesh_h.clone(),
            DVec3::new(0.0, 1.25, 0.02),
            vec![],
        ));
        t.panels.push(rect_panel(
            "p2",
            &fabric_id,
            0.20,
            0.20,
            mesh_h,
            DVec3::new(0.22, 1.25, 0.02),
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "abut_v_1".into(),
            a: edge_ref("host", "top", [0.0, 0.5]),
            b: edge_ref("p1", "bottom", [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: 50_000.0,
            allow_ease: false,
        });
        t.seams.push(SeamSpec {
            id: "abut_v_2".into(),
            a: edge_ref("host", "top", [0.5, 1.0]),
            b: edge_ref("p2", "bottom", [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: 50_000.0,
            allow_ease: false,
        });
        let compiled = t.compile().unwrap();
        assert_exclusions_unchanged("synthetic::abutting_partial_at_vertex", &compiled);
    }

    // 5a-ii. Abutting partial seams meeting strictly mid-edge on a short refined edge
    // with 0.5e-12 whole-boundary rounding ([0.07, 0.61] and [0.61 - 5e-13, 0.93]).
    {
        let mut t = base_v2_template();
        let host_mesh = MeshingSettings {
            target_edge_m: 0.05,
            refine: vec![RefineZone {
                triangles: vec![
                    [
                        DVec2::new(0.59, 0.0),
                        DVec2::new(0.63, 0.0),
                        DVec2::new(0.63, 0.03),
                    ],
                    [
                        DVec2::new(0.59, 0.0),
                        DVec2::new(0.63, 0.03),
                        DVec2::new(0.59, 0.03),
                    ],
                ],
                edge_m: 0.002,
            }],
            ..Default::default()
        };
        let partner_mesh = MeshingSettings {
            target_edge_m: 0.04,
            ..Default::default()
        };
        t.panels.push(rect_panel(
            "host",
            &fabric_id,
            1.00,
            0.20,
            host_mesh,
            DVec3::new(0.0, 1.0, 0.0),
            vec![],
        ));
        t.panels.push(rect_panel(
            "p1",
            &fabric_id,
            0.54,
            0.20,
            partner_mesh.clone(),
            DVec3::new(0.07, 1.25, 0.02),
            vec![],
        ));
        t.panels.push(rect_panel(
            "p2",
            &fabric_id,
            0.32,
            0.20,
            partner_mesh,
            DVec3::new(0.62, 1.25, 0.02),
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "abut_ref_1".into(),
            a: edge_ref("host", "top", [0.07, 0.61]),
            b: edge_ref("p1", "bottom", [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: 50_000.0,
            allow_ease: true,
        });
        t.seams.push(SeamSpec {
            id: "abut_ref_2".into(),
            a: edge_ref("host", "top", [0.61 - 5e-13, 0.93]),
            b: edge_ref("p2", "bottom", [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: 50_000.0,
            allow_ease: true,
        });
        let compiled = t.compile().unwrap();
        // Verify the top boundary really has a refined short edge near s = 0.61.
        let top_verts = &compiled.panels[0].boundaries["top"];
        let min_edge = top_verts
            .windows(2)
            .map(|w| compiled.mesh.uv[w[0]].distance(compiled.mesh.uv[w[1]]))
            .fold(f64::INFINITY, f64::min);
        assert!(
            min_edge <= 0.0025,
            "expected refined edge <= 2.5 mm near s=0.61, got {min_edge:.6} m"
        );
        assert_exclusions_unchanged("synthetic::abutting_partial_refined_midedge", &compiled);
    }

    // 5a-iii. Abutting 2-layer seams at the exact 71da698 1.0e-12 boundary-parameter slack
    // across Side::Bottom (nx=1, v0 > v1), Side::Top (nx=3, v0 < v1), same-partner, and
    // single-seam self-fold: all must compile, audit valid, and stay on the exact fast path.
    {
        for (tag, side, nx, hi1, lo2) in [
            (
                "case_a_bottom_nx1",
                Side::Bottom,
                1usize,
                0.30,
                0.30 - 1.0e-12,
            ),
            ("case_b_top_nx3", Side::Top, 3usize, 0.15 + 1.0e-12, 0.15),
        ] {
            let mut t = base_v2_template();
            t.panels = vec![
                make_placed_rect_panel(
                    "H",
                    &fabric_id,
                    0.20,
                    0.20,
                    nx,
                    1,
                    DVec3::new(0.0, 1.0, 0.0),
                    DVec3::ZERO,
                    vec![],
                ),
                make_placed_rect_panel(
                    "P1",
                    &fabric_id,
                    0.20,
                    0.20,
                    1,
                    1,
                    DVec3::new(0.0, 1.25, 0.02),
                    DVec3::ZERO,
                    vec![],
                ),
                make_placed_rect_panel(
                    "P2",
                    &fabric_id,
                    0.20,
                    0.20,
                    1,
                    1,
                    DVec3::new(0.0, 1.25, -0.02),
                    DVec3::ZERO,
                    vec![],
                ),
            ];
            t.seams = vec![
                make_seam(
                    "s1",
                    rect_ref("H", side, [0.0, hi1]),
                    rect_ref("P1", Side::Top, [0.0, 1.0]),
                    true,
                ),
                make_seam(
                    "s2",
                    rect_ref("H", side, [lo2, 1.0]),
                    rect_ref("P2", Side::Top, [0.0, 1.0]),
                    true,
                ),
            ];
            let compiled = t.compile().unwrap();
            assert!(audit_report(&t).unwrap().valid);
            assert_exclusions_unchanged(&format!("synthetic::abutting_1e12_{tag}"), &compiled);
            assert!(compiled.seams.iter().all(|s| s.weld_pairs.is_none()));
        }
        // Same-partner abutting at 1.0e-12
        {
            let mut t = base_v2_template();
            t.panels = vec![
                make_placed_rect_panel(
                    "H",
                    &fabric_id,
                    0.20,
                    0.20,
                    3,
                    1,
                    DVec3::new(0.0, 1.0, 0.0),
                    DVec3::ZERO,
                    vec![],
                ),
                make_placed_rect_panel(
                    "P",
                    &fabric_id,
                    0.20,
                    0.20,
                    2,
                    1,
                    DVec3::new(0.0, 1.25, 0.02),
                    DVec3::ZERO,
                    vec![],
                ),
            ];
            t.seams = vec![
                make_seam(
                    "s1",
                    rect_ref("H", Side::Top, [0.0, 0.15 + 1.0e-12]),
                    rect_ref("P", Side::Bottom, [0.0, 0.15]),
                    true,
                ),
                make_seam(
                    "s2",
                    rect_ref("H", Side::Top, [0.15, 1.0]),
                    rect_ref("P", Side::Bottom, [0.15, 1.0]),
                    true,
                ),
            ];
            let compiled = t.compile().unwrap();
            assert!(audit_report(&t).unwrap().valid);
            assert_exclusions_unchanged("synthetic::abutting_1e12_same_partner", &compiled);
            assert!(compiled.seams.iter().all(|s| s.weld_pairs.is_none()));
        }
        // Single-seam self-fold abutting at 1.0e-12
        {
            let mut t = base_v2_template();
            t.panels = vec![make_placed_rect_panel(
                "H",
                &fabric_id,
                0.20,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            )];
            let mut sf = make_seam(
                "s_fold",
                rect_ref("H", Side::Bottom, [0.0, 0.30]),
                rect_ref("H", Side::Bottom, [0.30 - 1.0e-12, 1.0]),
                true,
            );
            sf.reverse_b = true;
            t.seams = vec![sf];
            let compiled = t.compile().unwrap();
            assert!(audit_report(&t).unwrap().valid);
            assert_exclusions_unchanged("synthetic::abutting_1e12_self_fold", &compiled);
            assert!(compiled.seams.iter().all(|s| s.weld_pairs.is_none()));
        }
    }

    // 5b. Single-seam M:N chain across ordinary corners
    {
        let mut t = base_v2_template();
        let mesh_s = MeshingSettings {
            target_edge_m: 0.05,
            ..Default::default()
        };
        t.panels.push(rect_panel(
            "a1",
            &fabric_id,
            0.20,
            0.20,
            mesh_s.clone(),
            DVec3::new(0.0, 1.0, 0.0),
            vec![],
        ));
        t.panels.push(rect_panel(
            "a2",
            &fabric_id,
            0.20,
            0.20,
            mesh_s.clone(),
            DVec3::new(0.25, 1.0, 0.0),
            vec![],
        ));
        t.panels.push(rect_panel(
            "b1",
            &fabric_id,
            0.20,
            0.20,
            mesh_s.clone(),
            DVec3::new(0.0, 1.25, 0.03),
            vec![],
        ));
        t.panels.push(rect_panel(
            "b2",
            &fabric_id,
            0.20,
            0.20,
            mesh_s,
            DVec3::new(0.25, 1.25, 0.03),
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "mn_chain".into(),
            a: edge_ref("a1", "top", [0.0, 1.0]),
            a_tail: vec![edge_ref("a2", "top", [0.0, 1.0])],
            b: edge_ref("b1", "bottom", [0.0, 1.0]),
            b_tail: vec![edge_ref("b2", "bottom", [0.0, 1.0])],
            reverse_b: true,
            notches: vec![[0.5, 0.5]],
            stiffness: 50_000.0,
            allow_ease: false,
        });
        let compiled = t.compile().unwrap();
        assert_exclusions_unchanged("synthetic::mn_chain", &compiled);
    }

    // 5c. seam_tears
    {
        let mut t = GarmentTemplate::two_panel_demo();
        t.seam_tears
            .insert("centre-seam".into(), vec![[0.25, 0.65]]);
        let compiled = t.compile().unwrap();
        assert!(
            !compiled.seams[0].torn.is_empty(),
            "expected torn contact-exclusion points"
        );
        assert_exclusions_unchanged("synthetic::seam_tears", &compiled);
    }

    // 5d. Partial seam_zippers (closed = 0.5 and closed = 0.0)
    {
        let mut t = GarmentTemplate::two_panel_demo();
        t.seam_zippers.insert(
            "centre-seam".into(),
            SeamZipper {
                closed: 0.5,
                width_m: 0.012,
            },
        );
        let compiled = t.compile().unwrap();
        assert_exclusions_unchanged("synthetic::seam_zipper_half", &compiled);

        t.seam_zippers.get_mut("centre-seam").unwrap().closed = 0.0;
        let compiled_open = t.compile().unwrap();
        assert_exclusions_unchanged("synthetic::seam_zipper_open", &compiled_open);
    }

    // 5e. inactive_seams
    {
        let mut t = GarmentTemplate::two_panel_demo();
        t.inactive_seams.insert("centre-seam".into());
        let compiled = t.compile().unwrap();
        assert!(compiled.seams.is_empty());
        assert_exclusions_unchanged("synthetic::inactive_seams", &compiled);
    }

    // 5f. Unsewn internal line near an ordinary corner sewn on both incident outer edges
    {
        let mut t = base_v2_template();
        let mesh_s = MeshingSettings {
            target_edge_m: 0.04,
            ..Default::default()
        };
        let line = InternalLine {
            id: "unsewn_near_corner".into(),
            points: vec![DVec2::new(0.195, 0.005), DVec2::new(0.10, 0.10)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        };
        t.panels.push(rect_panel(
            "host",
            &fabric_id,
            0.20,
            0.20,
            mesh_s.clone(),
            DVec3::new(0.0, 1.0, 0.0),
            vec![line],
        ));
        t.panels.push(rect_panel(
            "top_partner",
            &fabric_id,
            0.20,
            0.20,
            mesh_s.clone(),
            DVec3::new(0.0, 1.25, 0.02),
            vec![],
        ));
        t.panels.push(rect_panel(
            "right_partner",
            &fabric_id,
            0.20,
            0.20,
            mesh_s,
            DVec3::new(0.25, 1.0, 0.02),
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s_top".into(),
            a: edge_ref("host", "top", [0.0, 1.0]),
            b: edge_ref("top_partner", "bottom", [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: 50_000.0,
            allow_ease: false,
        });
        t.seams.push(SeamSpec {
            id: "s_right".into(),
            a: edge_ref("host", "right", [0.0, 1.0]),
            b: edge_ref("right_partner", "left", [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: 50_000.0,
            allow_ease: false,
        });
        let compiled = t.compile().unwrap();
        assert_exclusions_unchanged("synthetic::unsewn_internal_line_near_corner", &compiled);
    }
}

#[test]
fn vbd_and_ogc_determinism_match_legacy_exclusions_on_existing_templates() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let template_paths = [
        manifest_dir.join("examples/templates/two-panel.json"),
        manifest_dir.join("examples/templates/partial-chain.json"),
    ];

    for path in &template_paths {
        let template = GarmentTemplate::load(path).unwrap();
        let garment = Arc::new(template.compile().unwrap());
        assert_exclusions_unchanged(&path.display().to_string(), &garment);

        // Prove exact equality of the exclusion sets fed to OgcWorld (new API vs legacy loop)
        // and verify bit-identical OgcWorld detection (contacts and movement bounds).
        let n = garment.mesh.uv.len();
        let faces: Vec<[usize; 3]> = garment.mesh.triangles.iter().map(|t| t.vertices).collect();
        let legacy_excluded = legacy_contact_exclusions(&garment);
        let new_excluded: BTreeSet<[usize; 2]> = garment.contact_exclusions().collect();
        assert_eq!(new_excluded, legacy_excluded);

        let mut world_old = OgcWorld::new(
            &garment.initial_state.x,
            faces.clone(),
            n,
            legacy_excluded.clone(),
        )
        .unwrap();
        let mut world_new = OgcWorld::new(
            &garment.initial_state.x,
            faces.clone(),
            n,
            new_excluded.clone(),
        )
        .unwrap();
        world_old.set_inert(garment.inert.clone()).unwrap();
        world_new.set_inert(garment.inert.clone()).unwrap();

        let ogc_settings = OgcSettings::default();
        let query_radius = ogc_settings.radius * 2.0;
        let det_old = world_old
            .detect(&garment.initial_state.x, query_radius, &ogc_settings)
            .unwrap();
        let det_new = world_new
            .detect(&garment.initial_state.x, query_radius, &ogc_settings)
            .unwrap();
        assert_eq!(det_old.radii, det_new.radii);
        assert_eq!(det_old.contacts.len(), det_new.contacts.len());
        for (a, b) in det_old.contacts.iter().zip(&det_new.contacts) {
            assert_eq!(a.vertices, b.vertices);
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.count, b.count);
            assert_eq!(a.mollifier_epsilon.to_bits(), b.mollifier_epsilon.to_bits());
        }

        // Build one VbdSolver normally (using `CompiledGarment::contact_exclusions()`) and
        // install a legacy-exclusion OgcWorld (constructed from `legacy_contact_exclusions`
        // with the exact same `set_inert`, `validate_start`, and `directional_bounds` settings
        // as `VbdSolver::new`) into the second solver, then run 5 CPU steps and assert
        // bit-identical positions and velocities (and re-check OgcWorld parity on the stepped state).
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 8,
            max_substeps: 1,
            ..Default::default()
        };
        let mut solver_new = VbdSolver::new(Arc::clone(&garment), None, &garment.initial_state)
            .expect("VbdSolver::new (new exclusions)");
        let mut solver_legacy = VbdSolver::new(Arc::clone(&garment), None, &garment.initial_state)
            .expect("VbdSolver::new (legacy exclusions)");
        let mut legacy_solver_world = OgcWorld::new(
            &garment.initial_state.x,
            faces.clone(),
            n,
            legacy_excluded.clone(),
        )
        .unwrap();
        legacy_solver_world
            .set_inert(garment.inert.clone())
            .unwrap();
        legacy_solver_world
            .validate_start(&garment.initial_state.x)
            .unwrap();
        legacy_solver_world.directional_bounds = solver_new.world.directional_bounds;
        assert!(legacy_solver_world.directional_bounds);
        solver_legacy.world = legacy_solver_world;
        let mut state_new = garment.initial_state.clone();
        let mut state_legacy = garment.initial_state.clone();
        for step in 0..5 {
            solver_new
                .step(&mut state_new, &settings, None)
                .unwrap_or_else(|e| panic!("{} step {step} new failed: {e}", path.display()));
            solver_legacy
                .step(&mut state_legacy, &settings, None)
                .unwrap_or_else(|e| panic!("{} step {step} legacy failed: {e}", path.display()));
        }
        for (i, (pa, pb)) in state_new.x.iter().zip(&state_legacy.x).enumerate() {
            assert_eq!(
                pa.to_array().map(f64::to_bits),
                pb.to_array().map(f64::to_bits),
                "{}: vertex {i} position mismatch",
                path.display()
            );
        }
        for (i, (va, vb)) in state_new.v.iter().zip(&state_legacy.v).enumerate() {
            assert_eq!(
                va.to_array().map(f64::to_bits),
                vb.to_array().map(f64::to_bits),
                "{}: vertex {i} velocity mismatch",
                path.display()
            );
        }

        let det_step_old = world_old
            .detect(&state_new.x, query_radius, &ogc_settings)
            .unwrap();
        let det_step_new = world_new
            .detect(&state_new.x, query_radius, &ogc_settings)
            .unwrap();
        assert_eq!(det_step_old.radii, det_step_new.radii);
        assert_eq!(det_step_old.contacts.len(), det_step_new.contacts.len());
    }

    // Also verify body_comfort::contact_world matches legacy OgcWorld bit-for-bit.
    let (surface, _) = load_mannequin();
    let tshirt = GarmentTemplate::load(Path::new(&format!(
        "{}/examples/templates/tshirt.json",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap()
    .compile()
    .unwrap();
    let mut comfort_world =
        body_comfort::contact_world(&tshirt, &tshirt.initial_state.x, &surface).unwrap();
    let n = tshirt.mesh.uv.len();
    let mut x_all = tshirt.initial_state.x.clone();
    x_all.extend_from_slice(&surface.vertices);
    let mut faces_all: Vec<[usize; 3]> = tshirt.mesh.triangles.iter().map(|t| t.vertices).collect();
    faces_all.extend(surface.triangles.iter().map(|t| t.map(|i| i + n)));
    let mut legacy_world =
        OgcWorld::new(&x_all, faces_all, n, legacy_contact_exclusions(&tshirt)).unwrap();
    legacy_world.set_inert(tshirt.inert.clone()).unwrap();
    let ogc_settings = OgcSettings::default();
    let query_radius = ogc_settings.radius * 2.0;
    let det_comfort = comfort_world
        .detect(&x_all, query_radius, &ogc_settings)
        .unwrap();
    let det_legacy = legacy_world
        .detect(&x_all, query_radius, &ogc_settings)
        .unwrap();
    assert_eq!(det_comfort.radii, det_legacy.radii);
    assert_eq!(det_comfort.contacts.len(), det_legacy.contacts.len());
}

// ---------------------------------------------------------------------------
// Step 1: Structural ownership validation (Rules 1–4) & sewing audit parity
// ---------------------------------------------------------------------------

fn multi_rect_template(names: &[(&str, f64, f64, usize, usize)]) -> GarmentTemplate {
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.seams.clear();
    t.panels.clear();
    let fabric = t.fabrics[0].id.clone();
    for (idx, &(id, w, h, nx, ny)) in names.iter().enumerate() {
        let mut p = Panel {
            id: id.into(),
            name: id.into(),
            fabric: fabric.clone(),
            pattern: Pattern {
                width: w,
                height: h,
                nx,
                ny,
            },
            polygon: None,
            grain_degrees: 0.0,
            placement: Placement {
                translation: DVec3::new(0.0, 1.0, idx as f64 * 0.02),
                rotation_degrees: DVec3::ZERO,
            },
            layout_2d: None,
            layout_rotation_degrees: 0.0,
            pins: vec![],
            pin_points: vec![],
            cutting: Default::default(),
        };
        // Keep v2 polygon=None (legacy rectangles are valid in v2 templates).
        p.layout_2d = Some(DVec2::new(idx as f64 * 0.5, 0.0));
        t.panels.push(p);
    }
    t
}

fn rect_ref(panel: &str, side: Side, range: [f64; 2]) -> BoundaryRef {
    BoundaryRef {
        reversed: false,
        panel: panel.into(),
        side,
        edge: None,
        range,
    }
}

fn make_seam(id: &str, a: BoundaryRef, b: BoundaryRef, allow_ease: bool) -> SeamSpec {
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

#[test]
fn ownership_valid_three_layer_star_and_partial_overlaps() {
    // 1. Full 3-layer star with nonmatching mesh densities and an eased 3rd layer.
    let mut t = multi_rect_template(&[
        ("host", 0.30, 0.40, 3, 4),
        ("lining", 0.30, 0.40, 3, 5),
        ("pleat", 0.30, 0.60, 3, 7),
    ]);
    t.seams.push(make_seam(
        "host-lining",
        rect_ref("host", Side::Right, [0.0, 1.0]),
        rect_ref("lining", Side::Left, [0.0, 1.0]),
        false,
    ));
    t.seams.push(make_seam(
        "host-pleat",
        rect_ref("host", Side::Right, [0.0, 1.0]),
        rect_ref("pleat", Side::Left, [0.0, 1.0]),
        true,
    ));
    // Independent per-seam folds on both seams of the stack remain allowed.
    t.seam_folds
        .insert("host-lining".into(), SeamFold::default());
    t.seam_folds
        .insert("host-pleat".into(), SeamFold::default());

    let compiled = t.compile().expect("3-layer star must compile");
    assert_eq!(compiled.seams.len(), 2);
    let audit = audit_report(&t).unwrap();
    assert!(audit.valid, "3-layer star must pass audit: {audit:?}");
    assert!(audit.warnings.is_empty());
    let json = serde_json::to_value(&audit).unwrap();
    assert!(
        json.get("warnings").is_none(),
        "empty warnings must be omitted from SewingAudit JSON"
    );

    // 2. Staggered partial overlaps on a 4-panel stack.
    let mut partial = multi_rect_template(&[
        ("host", 0.30, 0.50, 3, 5),
        ("skirt", 0.30, 0.35, 3, 4),
        ("pocket", 0.30, 0.35, 3, 6),
        ("loop", 0.30, 0.10, 2, 2),
    ]);
    partial.seams.push(make_seam(
        "host-skirt",
        rect_ref("host", Side::Right, [0.0, 0.7]),
        rect_ref("skirt", Side::Left, [0.0, 1.0]),
        false,
    ));
    partial.seams.push(make_seam(
        "host-pocket",
        rect_ref("host", Side::Right, [0.3, 1.0]),
        rect_ref("pocket", Side::Left, [0.0, 1.0]),
        false,
    ));
    partial.seams.push(make_seam(
        "host-loop",
        rect_ref("host", Side::Right, [0.4, 0.6]),
        rect_ref("loop", Side::Left, [0.0, 1.0]),
        false,
    ));
    let compiled = partial
        .compile()
        .expect("staggered partial stack must compile");
    assert_eq!(compiled.seams.len(), 3);
    assert!(compiled.warnings.is_empty());
    let audit = audit_report(&partial).unwrap();
    assert!(audit.valid);
    assert!(audit.warnings.is_empty());

    // 3. Polygon v2 panels with named edges.
    let mut poly = GarmentTemplate::two_panel_demo();
    poly.version = 2;
    poly.seams.clear();
    poly.panels.clear();
    let fab = poly.fabrics[0].id.clone();
    let meshing = MeshingSettings {
        target_edge_m: 0.06,
        ..Default::default()
    };
    poly.panels.push(rect_panel(
        "host",
        &fab,
        0.30,
        0.30,
        meshing.clone(),
        DVec3::new(0.0, 0.0, 0.0),
        vec![],
    ));
    poly.panels.push(rect_panel(
        "p1",
        &fab,
        0.30,
        0.30,
        meshing.clone(),
        DVec3::new(0.0, 0.0, 0.02),
        vec![],
    ));
    poly.panels.push(rect_panel(
        "p2",
        &fab,
        0.30,
        0.30,
        meshing,
        DVec3::new(0.0, 0.0, 0.04),
        vec![],
    ));
    let named = |panel: &str, edge: &str| BoundaryRef {
        reversed: false,
        panel: panel.into(),
        side: Side::Top,
        edge: Some(edge.into()),
        range: [0.0, 1.0],
    };
    poly.seams.push(make_seam(
        "s1",
        named("host", "top"),
        named("p1", "top"),
        false,
    ));
    poly.seams.push(make_seam(
        "s2",
        named("host", "top"),
        named("p2", "top"),
        false,
    ));
    assert!(poly.compile().is_ok());
    let audit = audit_report(&poly).unwrap();
    assert!(audit.valid);
    assert!(audit.warnings.is_empty());
}

#[test]
fn ownership_mn_chain_exact_corresponding_stretches() {
    // 2:2 chain: [front.Right, back.Right] <-> [left_skirt.Left, right_skirt.Left].
    // Exact leaf-pair correspondence pairs (front, left_skirt) and (back, right_skirt),
    // NOT the Cartesian product, so adding (front, right_skirt) is valid!
    let base = || {
        let mut t = multi_rect_template(&[
            ("front", 0.30, 0.30, 2, 3),
            ("back", 0.30, 0.30, 2, 3),
            ("left_skirt", 0.30, 0.30, 2, 3),
            ("right_skirt", 0.30, 0.30, 2, 3),
        ]);
        let mut chain = make_seam(
            "waist-chain",
            rect_ref("front", Side::Right, [0.0, 1.0]),
            rect_ref("left_skirt", Side::Left, [0.0, 1.0]),
            false,
        );
        chain.a_tail.push(rect_ref("back", Side::Right, [0.0, 1.0]));
        chain
            .b_tail
            .push(rect_ref("right_skirt", Side::Left, [0.0, 1.0]));
        t.seams.push(chain);
        t
    };

    // Valid cross-seam: front <-> right_skirt (distinct pair from both chain stretches).
    let mut valid_cross = base();
    valid_cross.seams.push(make_seam(
        "cross-ok",
        rect_ref("front", Side::Right, [0.0, 1.0]),
        rect_ref("right_skirt", Side::Left, [0.0, 1.0]),
        false,
    ));
    assert!(valid_cross.compile().is_ok());
    let audit = audit_report(&valid_cross).unwrap();
    assert!(
        audit.valid,
        "2:2 chain + cross-seam must be valid: {audit:?}"
    );
    assert!(audit.warnings.is_empty());

    // Invalid duplicate-pair seam: front <-> left_skirt overlaps stretch 0 of the chain.
    let mut bad_same_pair = base();
    bad_same_pair.seams.push(make_seam(
        "dup-pair",
        rect_ref("front", Side::Right, [0.0, 1.0]),
        rect_ref("left_skirt", Side::Left, [0.0, 1.0]),
        false,
    ));
    assert!(bad_same_pair.compile().is_err());
    let audit = audit_report(&bad_same_pair).unwrap();
    assert!(!audit.valid);
    assert!(
        audit.seams[1]
            .errors
            .iter()
            .any(|e| e.code == "overlapping_ownership")
    );

    // With reverse_b = true on the 2:2 chain, side B reverses to [right_skirt, left_skirt],
    // so front pairs with right_skirt and back pairs with left_skirt!
    let mut rev_ok = base();
    rev_ok.seams[0].reverse_b = true;
    rev_ok.seams.push(make_seam(
        "cross-rev-ok",
        rect_ref("front", Side::Right, [0.0, 1.0]),
        rect_ref("left_skirt", Side::Left, [0.0, 1.0]),
        false,
    ));
    assert!(rev_ok.compile().is_ok());
    assert!(audit_report(&rev_ok).unwrap().valid);

    let mut rev_bad = base();
    rev_bad.seams[0].reverse_b = true;
    rev_bad.seams.push(make_seam(
        "dup-rev-bad",
        rect_ref("front", Side::Right, [0.0, 1.0]),
        rect_ref("right_skirt", Side::Left, [0.0, 1.0]),
        false,
    ));
    assert!(rev_bad.compile().is_err());
    assert!(!audit_report(&rev_bad).unwrap().valid);
}

#[test]
fn ownership_invalid_self_overlap_and_same_pair_either_side() {
    // 1. Intra-seam self-overlap: A vs B on the same boundary.
    let mut self_ab = multi_rect_template(&[("p0", 0.30, 0.40, 2, 3)]);
    self_ab.seams.push(make_seam(
        "self-ab",
        rect_ref("p0", Side::Right, [0.0, 0.6]),
        rect_ref("p0", Side::Right, [0.4, 1.0]),
        false,
    ));
    assert!(self_ab.compile().is_err());
    let audit = audit_report(&self_ab).unwrap();
    assert!(!audit.valid);
    assert_eq!(
        audit.seams[0]
            .errors
            .iter()
            .filter(|e| e.code == "overlapping_ownership")
            .count(),
        1
    );

    // 2. Intra-seam self-overlap within side A chain (a vs a_tail).
    let mut self_tail = multi_rect_template(&[("p0", 0.30, 0.40, 2, 3), ("p1", 0.30, 0.40, 2, 3)]);
    let mut s = make_seam(
        "self-tail",
        rect_ref("p0", Side::Right, [0.0, 0.6]),
        rect_ref("p1", Side::Left, [0.0, 1.0]),
        true,
    );
    s.a_tail.push(rect_ref("p0", Side::Right, [0.4, 1.0]));
    self_tail.seams.push(s);
    assert!(self_tail.compile().is_err());
    assert!(!audit_report(&self_tail).unwrap().valid);

    // 3. Same-pair overlap on side A only while side B touches.
    let mut same_pair_a =
        multi_rect_template(&[("p0", 0.30, 0.40, 2, 4), ("p1", 0.30, 0.40, 2, 4)]);
    same_pair_a.seams.push(make_seam(
        "s0",
        rect_ref("p0", Side::Right, [0.0, 0.5]),
        rect_ref("p1", Side::Left, [0.0, 0.5]),
        true,
    ));
    same_pair_a.seams.push(make_seam(
        "s1",
        rect_ref("p0", Side::Right, [0.49, 1.0]),
        rect_ref("p1", Side::Left, [0.5, 1.0]),
        true,
    ));
    assert!(same_pair_a.compile().is_err());
    let audit_a = audit_report(&same_pair_a).unwrap();
    assert!(!audit_a.valid);
    assert!(
        audit_a
            .seams
            .iter()
            .all(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership"))
    );

    // 4. Same-pair overlap on side B only while side A touches.
    let mut same_pair_b =
        multi_rect_template(&[("p0", 0.30, 0.40, 2, 4), ("p1", 0.30, 0.40, 2, 4)]);
    same_pair_b.seams.push(make_seam(
        "s0",
        rect_ref("p0", Side::Right, [0.0, 0.5]),
        rect_ref("p1", Side::Left, [0.0, 0.5]),
        true,
    ));
    same_pair_b.seams.push(make_seam(
        "s1",
        rect_ref("p0", Side::Right, [0.5, 1.0]),
        rect_ref("p1", Side::Left, [0.49, 1.0]),
        true,
    ));
    assert!(same_pair_b.compile().is_err());
    let audit_b = audit_report(&same_pair_b).unwrap();
    assert!(!audit_b.valid);
    assert!(
        audit_b
            .seams
            .iter()
            .all(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership"))
    );

    // 5. Touching on BOTH sides remains valid.
    same_pair_b.seams[1].b.range[0] = 0.5;
    assert!(same_pair_b.compile().is_ok());
    assert!(audit_report(&same_pair_b).unwrap().valid);
}

#[test]
fn ownership_layer_cap_eight_allowed_nine_rejected_star_and_chain() {
    assert_eq!(MAX_LAYERS_PER_POINT, 8);

    // Star builder: 1 host + `partners` partner panels (= partners + 1 layers).
    let build_star = |layers: usize| {
        let names: Vec<String> = (0..layers).map(|i| format!("p{i}")).collect();
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .map(|id| (id.as_str(), 0.25, 0.30, 2, 3))
            .collect();
        let mut t = multi_rect_template(&specs);
        for i in 1..layers {
            t.seams.push(make_seam(
                &format!("star-{i}"),
                rect_ref("p0", Side::Right, [0.0, 1.0]),
                rect_ref(&format!("p{i}"), Side::Left, [0.0, 1.0]),
                false,
            ));
        }
        t
    };

    // 8-layer star (7 seams on host): valid.
    let star8 = build_star(8);
    assert!(star8.compile().is_ok());
    let audit8 = audit_report(&star8).unwrap();
    assert!(audit8.valid);
    assert!(audit8.warnings.is_empty());

    // 9-layer star (8 seams on host -> global 1D transitive cap) & 10-layer star (9 seams -> local cap).
    for layers in [9, 10] {
        let star = build_star(layers);
        assert!(
            star.compile().is_err(),
            "{layers}-layer star must fail compile"
        );
        let audit = audit_report(&star).unwrap();
        assert!(!audit.valid, "{layers}-layer star must fail audit");
        for s in &audit.seams {
            let count = s
                .errors
                .iter()
                .filter(|e| e.code == "overlapping_ownership")
                .count();
            assert!(
                (1..=2).contains(&count),
                "{layers}-layer star seam {} expected 1..=2 overlapping_ownership diagnostics, got {count}",
                s.seam_id
            );
        }
    }

    // Chain builder: L0 -- L1 -- ... -- L_{layers-1}.
    let build_chain = |layers: usize| {
        let names: Vec<String> = (0..layers).map(|i| format!("l{i}")).collect();
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .map(|id| (id.as_str(), 0.25, 0.30, 2, 3))
            .collect();
        let mut t = multi_rect_template(&specs);
        for i in 0..layers - 1 {
            t.seams.push(make_seam(
                &format!("link-{i}"),
                rect_ref(&format!("l{i}"), Side::Right, [0.0, 1.0]),
                rect_ref(&format!("l{}", i + 1), Side::Right, [0.0, 1.0]),
                false,
            ));
        }
        t
    };

    // 8-layer chain: valid.
    let chain8 = build_chain(8);
    assert!(chain8.compile().is_ok());
    let audit_c8 = audit_report(&chain8).unwrap();
    assert!(audit_c8.valid);
    assert!(audit_c8.warnings.is_empty());

    // 9-layer and 10-layer chains: rejected by global 1D transitive cap.
    for layers in [9, 10] {
        let chain = build_chain(layers);
        let err = chain
            .compile()
            .expect_err(&format!("{layers}-layer chain must fail compile"));
        assert!(
            err.contains("More than 8 layers"),
            "unexpected error for {layers}-layer chain: {err}"
        );
        let audit = audit_report(&chain).unwrap();
        assert!(!audit.valid);
        assert!(
            audit
                .seams
                .iter()
                .all(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership"))
        );
    }
}

#[test]
fn ownership_shifted_self_cycle_and_cut_overflow_audit_parity() {
    // 1. Non-contractive shifted self-cycle:
    //    E0[0.0, 0.9] <-> E1[0.1, 1.0] <-> E2[0.1, 1.0] <-> E0[0.1, 1.0].
    let mut shifted = multi_rect_template(&[
        ("e0", 0.25, 0.40, 2, 2),
        ("e1", 0.25, 0.40, 2, 2),
        ("e2", 0.25, 0.40, 2, 2),
    ]);
    shifted.seams.push(make_seam(
        "s01",
        rect_ref("e0", Side::Right, [0.0, 0.9]),
        rect_ref("e1", Side::Right, [0.1, 1.0]),
        false,
    ));
    shifted.seams.push(make_seam(
        "s12",
        rect_ref("e1", Side::Right, [0.1, 1.0]),
        rect_ref("e2", Side::Right, [0.1, 1.0]),
        false,
    ));
    shifted.seams.push(make_seam(
        "s20",
        rect_ref("e2", Side::Right, [0.1, 1.0]),
        rect_ref("e0", Side::Right, [0.1, 1.0]),
        false,
    ));
    let compile_err = shifted
        .compile()
        .expect_err("shifted self-cycle must fail compile");
    assert!(
        compile_err.contains("shifts a boundary onto itself"),
        "unexpected shifted self-cycle error: {compile_err}"
    );
    let audit = audit_report(&shifted).expect("shifted self-cycle audit must return Ok, not Err");
    assert!(!audit.valid);
    assert!(
        audit
            .seams
            .iter()
            .all(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership"))
    );

    // 2. Contractive shifted self-cycle hitting MAX_CUTS_PER_EDGE = 4096 before the 10 um
    //    co-refinement snap applies:
    //    E0[0, 1] <-> E1[0, 1] <-> E2[0, 1] <-> E0[0, 0.9995] on L = 0.40 m (x -> 0.9995 * x).
    //    Step k spacing is L * (1 - r) * r^k = 0.40 * 0.0005 * 0.9995^k = 200 * 0.9995^k um.
    //    At k = 4096, spacing is 200 * 0.9995^4096 ≈ 25.8 um > 10 um (reaching 10 um would
    //    take ln(0.05)/ln(0.9995) ≈ 5990 > 4096 cuts), so co-refinement overflows the budget.
    let mut contractive_overflow = multi_rect_template(&[
        ("e0", 0.25, 0.40, 1, 1),
        ("e1", 0.25, 0.40, 1, 1),
        ("e2", 0.25, 0.40, 1, 1),
    ]);
    contractive_overflow.seams.push(make_seam(
        "c01",
        rect_ref("e0", Side::Right, [0.0, 1.0]),
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        true,
    ));
    contractive_overflow.seams.push(make_seam(
        "c12",
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        true,
    ));
    contractive_overflow.seams.push(make_seam(
        "c20",
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        rect_ref("e0", Side::Right, [0.0, 0.9995]),
        true,
    ));
    let overflow_err = contractive_overflow
        .compile()
        .expect_err("contractive self-cycle exceeding MAX_CUTS_PER_EDGE must fail compile");
    assert!(
        overflow_err.contains("unbounded refinement"),
        "unexpected cut-overflow error: {overflow_err}"
    );
    let overflow_audit = audit_report(&contractive_overflow).expect(
        "MAX_CUTS_PER_EDGE overflow in audit::report must return Ok(valid=false), NEVER Err",
    );
    assert!(!overflow_audit.valid);
    assert!(
        overflow_audit
            .seams
            .iter()
            .all(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership"))
    );

    // 3. Ratio 0.999 on L = 0.40 m:
    //    Step k spacing is 0.40 * 0.001 * 0.999^k = 400 * 0.999^k um, which reaches the 10 um
    //    co-refinement snap at k = ln(0.025)/ln(0.999) ≈ 3687 < 4096 cuts. Co-refinement
    //    terminates within budget, and Rule 4 still rejects the cycle as shifted onto itself.
    let mut contractive_snapped = multi_rect_template(&[
        ("e0", 0.25, 0.40, 1, 1),
        ("e1", 0.25, 0.40, 1, 1),
        ("e2", 0.25, 0.40, 1, 1),
    ]);
    contractive_snapped.seams.push(make_seam(
        "c01",
        rect_ref("e0", Side::Right, [0.0, 1.0]),
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        true,
    ));
    contractive_snapped.seams.push(make_seam(
        "c12",
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        true,
    ));
    contractive_snapped.seams.push(make_seam(
        "c20",
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        rect_ref("e0", Side::Right, [0.0, 0.999]),
        true,
    ));
    let snapped_err = contractive_snapped
        .compile()
        .expect_err("0.999 contractive self-cycle on 0.40 m must still fail compile");
    assert!(
        snapped_err.contains("Transitive seam cycle shifts a boundary onto itself"),
        "unexpected 0.999 contractive self-cycle error: {snapped_err}"
    );
    let snapped_audit = audit_report(&contractive_snapped).unwrap();
    assert!(!snapped_audit.valid);
    assert!(
        snapped_audit
            .seams
            .iter()
            .all(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership"))
    );
}

#[test]
fn ownership_inactive_deactivated_and_unzipped_tail_compile_audit_parity() {
    // Helper: assert compile() fails AND audit::report() returns Ok(valid=false).
    let assert_both_reject = |label: &str, t: &GarmentTemplate| {
        assert!(
            t.compile().is_err(),
            "{label}: compile() must reject conflict even when unzipped"
        );
        let audit = audit_report(t).expect("audit::report must return Ok");
        assert!(
            !audit.valid,
            "{label}: audit::report() must report valid=false"
        );
        assert!(
            audit
                .seams
                .iter()
                .any(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership")),
            "{label}: audit must emit overlapping_ownership"
        );
    };

    // Helper: assert compile() succeeds AND audit::report() returns Ok(valid=true) with
    // non-fatal `inactive_overlapping_ownership` warnings naming each expected suppressed seam.
    let assert_suppressed_warns = |label: &str, t: &GarmentTemplate, expected_seams: &[&str]| {
        t.compile().unwrap_or_else(|e| {
            panic!("{label}: suppressed conflict must keep opening/compiling: {e}")
        });
        let audit = audit_report(t).expect("audit::report must return Ok");
        assert!(
            audit.valid,
            "{label}: audit::report() must report valid=true (parity with compile())"
        );
        let warnings: Vec<_> = audit
            .warnings
            .iter()
            .filter(|w| w.code == "inactive_overlapping_ownership")
            .collect();
        assert_eq!(
            warnings.len(),
            expected_seams.len(),
            "{label}: expected {} inactive_overlapping_ownership warning(s), got {:?}",
            expected_seams.len(),
            warnings
        );
        for seam_id in expected_seams {
            assert!(
                warnings.iter().any(|w| w.message.contains(seam_id)),
                "{label}: expected warning naming {seam_id}, got {:?}",
                warnings
            );
        }
    };

    // Case A: Same-pair conflict on an inactive seam, deactivated panel (sewing: true),
    // fully open zipper (closed = 0.0), and unzipped tail (closed = 0.5, conflict on [0.6, 1.0]).
    let base_dup = || {
        let mut t =
            multi_rect_template(&[("host", 0.30, 0.40, 2, 4), ("partner", 0.30, 0.40, 2, 4)]);
        t.seams.push(make_seam(
            "s0",
            rect_ref("host", Side::Right, [0.0, 1.0]),
            rect_ref("partner", Side::Left, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s1",
            rect_ref("host", Side::Right, [0.6, 1.0]),
            rect_ref("partner", Side::Left, [0.6, 1.0]),
            false,
        ));
        t
    };

    let mut dup_inactive = base_dup();
    dup_inactive.inactive_seams.insert("s1".into());
    assert_suppressed_warns("dup_inactive", &dup_inactive, &["s1"]);

    // When both duplicate seams are inactive and no conflicting seam is active, reactivating
    // either seam alone succeeds (so neither gets a false-positive single-seam warning), while
    // reactivating both together still fails transactionally.
    let mut dup_both_inactive = base_dup();
    dup_both_inactive.inactive_seams.insert("s0".into());
    dup_both_inactive.inactive_seams.insert("s1".into());
    assert_suppressed_warns("dup_both_inactive", &dup_both_inactive, &[]);
    assert!(
        authoring::apply(
            &dup_both_inactive,
            Command::SetSeamsActive {
                seams: vec!["s0".into()],
                active: true,
            },
        )
        .is_ok()
    );
    assert!(
        authoring::apply(
            &dup_both_inactive,
            Command::SetSeamsActive {
                seams: vec!["s1".into()],
                active: true,
            },
        )
        .is_ok()
    );
    assert!(
        authoring::apply(
            &dup_both_inactive,
            Command::SetSeamsActive {
                seams: vec!["s0".into(), "s1".into()],
                active: true,
            },
        )
        .is_err()
    );

    let deactivate_panel = |t: &GarmentTemplate, panel_id: &str| -> GarmentTemplate {
        let mut geom = t.clone();
        geom.seams.clear();
        let compiled = geom.compile().unwrap();
        let (deact, _) = authoring::prepare_deactivate_edit(
            &geom,
            &compiled,
            &compiled.initial_state,
            &[panel_id.to_string()],
            true,
            true,
        )
        .unwrap();
        let mut out = t.clone();
        out.deactivated_panels = deact.template.deactivated_panels;
        out
    };

    // Deactivating `partner` (sewing: true) suppresses both s0 and s1: reactivating either
    // seam alone would succeed (0 per-seam warnings), while reactivating `partner` alone
    // activates both together and conflicts -> 1 deactivated-panel warning naming `partner`.
    let dup_deactivated = deactivate_panel(&base_dup(), "partner");
    assert_suppressed_warns("dup_deactivated", &dup_deactivated, &["partner"]);

    let mut dup_zipper_open = base_dup();
    dup_zipper_open.seam_zippers.insert(
        "s1".into(),
        SeamZipper {
            closed: 0.0,
            ..Default::default()
        },
    );
    assert_both_reject("dup_zipper_open", &dup_zipper_open);

    // Conflict strictly in the unzipped tail (0.5, 1.0] of s0.
    let mut dup_zipper_tail = base_dup();
    dup_zipper_tail.seam_zippers.insert(
        "s0".into(),
        SeamZipper {
            closed: 0.5,
            ..Default::default()
        },
    );
    assert_both_reject("dup_zipper_tail", &dup_zipper_tail);

    // Case B: 9-layer chain where the 8th seam is inactive, deactivated, or unzipped.
    let build_chain9 = || {
        let names: Vec<String> = (0..9).map(|i| format!("c{i}")).collect();
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .map(|id| (id.as_str(), 0.25, 0.30, 2, 2))
            .collect();
        let mut t = multi_rect_template(&specs);
        for i in 0..8 {
            t.seams.push(make_seam(
                &format!("ch-{i}"),
                rect_ref(&format!("c{i}"), Side::Right, [0.0, 1.0]),
                rect_ref(&format!("c{}", i + 1), Side::Right, [0.0, 1.0]),
                false,
            ));
        }
        t
    };

    let mut chain9_inactive = build_chain9();
    chain9_inactive.inactive_seams.insert("ch-7".into());
    assert_suppressed_warns("chain9_inactive", &chain9_inactive, &["ch-7"]);

    // Deactivating `c8` (sewing: true) suppresses `ch-7`: both the single-seam trial
    // (active + ch-7) and the single-piece trial (reactivating c8 activates ch-7) fail,
    // emitting one warning naming seam `ch-7` and one warning naming panel `c8`.
    let chain9_deactivated = deactivate_panel(&build_chain9(), "c8");
    assert_suppressed_warns("chain9_deactivated", &chain9_deactivated, &["ch-7", "c8"]);

    let mut chain9_zipper = build_chain9();
    chain9_zipper.seam_zippers.insert(
        "ch-7".into(),
        SeamZipper {
            closed: 0.0,
            ..Default::default()
        },
    );
    assert_both_reject("chain9_zipper", &chain9_zipper);

    // Case C: Shifted self-cycle with one seam inactive / deactivated / unzipped.
    let build_shifted = || {
        let mut t = multi_rect_template(&[
            ("e0", 0.25, 0.40, 2, 2),
            ("e1", 0.25, 0.40, 2, 2),
            ("e2", 0.25, 0.40, 2, 2),
        ]);
        t.seams.push(make_seam(
            "sh0",
            rect_ref("e0", Side::Right, [0.0, 0.9]),
            rect_ref("e1", Side::Right, [0.1, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "sh1",
            rect_ref("e1", Side::Right, [0.1, 1.0]),
            rect_ref("e2", Side::Right, [0.1, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "sh2",
            rect_ref("e2", Side::Right, [0.1, 1.0]),
            rect_ref("e0", Side::Right, [0.1, 1.0]),
            false,
        ));
        t
    };

    let mut sh_inactive = build_shifted();
    sh_inactive.inactive_seams.insert("sh2".into());
    assert_suppressed_warns("shifted_inactive", &sh_inactive, &["sh2"]);

    let mut sh_zipper = build_shifted();
    sh_zipper.seam_zippers.insert(
        "sh2".into(),
        SeamZipper {
            closed: 0.0,
            ..Default::default()
        },
    );
    assert_both_reject("shifted_zipper", &sh_zipper);

    // Case D: Valid 3-layer stack survives SetSeamsActive off -> on round-trip.
    let mut valid_star = multi_rect_template(&[
        ("h", 0.25, 0.30, 2, 3),
        ("a", 0.25, 0.30, 2, 3),
        ("b", 0.25, 0.30, 2, 3),
    ]);
    valid_star.seams.push(make_seam(
        "ha",
        rect_ref("h", Side::Right, [0.0, 1.0]),
        rect_ref("a", Side::Left, [0.0, 1.0]),
        false,
    ));
    valid_star.seams.push(make_seam(
        "hb",
        rect_ref("h", Side::Right, [0.0, 1.0]),
        rect_ref("b", Side::Left, [0.0, 1.0]),
        false,
    ));
    let off = authoring::apply(
        &valid_star,
        Command::SetSeamsActive {
            seams: vec!["hb".into()],
            active: false,
        },
    )
    .unwrap();
    assert_eq!(off.garment.seams.len(), 1);
    let back_on = authoring::apply(
        &off.template,
        Command::SetSeamsActive {
            seams: vec!["hb".into()],
            active: true,
        },
    )
    .unwrap();
    assert_eq!(back_on.garment.seams.len(), 2);
}

#[test]
fn ownership_redundant_unshifted_cycle_warning_dedup_and_torn_handling() {
    // 3-cycle over 20 mesh edges per panel: must emit EXACTLY ONE deduplicated warning
    // (never once per sub-interval!), with SewingAudit.valid == true.
    let mut t = multi_rect_template(&[
        ("h", 0.30, 0.40, 2, 20),
        ("a", 0.30, 0.40, 2, 20),
        ("b", 0.30, 0.40, 2, 20),
    ]);
    t.seams.push(make_seam(
        "ha",
        rect_ref("h", Side::Right, [0.0, 1.0]),
        rect_ref("a", Side::Left, [0.0, 1.0]),
        false,
    ));
    t.seams.push(make_seam(
        "hb",
        rect_ref("h", Side::Right, [0.0, 1.0]),
        rect_ref("b", Side::Left, [0.0, 1.0]),
        false,
    ));
    t.seams.push(make_seam(
        "ab",
        rect_ref("a", Side::Left, [0.0, 1.0]),
        rect_ref("b", Side::Left, [0.0, 1.0]),
        false,
    ));

    let expected_msg =
        "Redundant seam cycle (ab, ha, hb) adds stiffness; star topology is recommended";

    let compiled = t.compile().expect("unshifted 3-cycle must compile");
    assert_eq!(compiled.warnings, vec![expected_msg.to_string()]);

    let audit = audit_report(&t).unwrap();
    assert!(audit.valid, "redundant cycle warning must not flip valid");
    assert_eq!(audit.warnings.len(), 1);
    assert_eq!(audit.warnings[0].code, "redundant_seam_cycle");
    assert_eq!(audit.warnings[0].message, expected_msg);
    let json = serde_json::to_value(&audit).unwrap();
    assert_eq!(json["warnings"].as_array().unwrap().len(), 1);

    // Adding a partial 4th-layer belt loop onto the host must still emit ONLY the 1 cycle warning.
    let mut with_belt_loop = t.clone();
    let mut c = with_belt_loop.panels[0].clone();
    c.id = "loop".into();
    c.pattern.height = 0.08;
    c.pattern.ny = 4;
    c.placement.translation.z = 0.06;
    with_belt_loop.panels.push(c);
    with_belt_loop.seams.push(make_seam(
        "h-loop",
        rect_ref("h", Side::Right, [0.4, 0.6]),
        rect_ref("loop", Side::Left, [0.0, 1.0]),
        false,
    ));
    let compiled_loop = with_belt_loop.compile().unwrap();
    assert_eq!(compiled_loop.warnings, vec![expected_msg.to_string()]);
    let audit_loop = audit_report(&with_belt_loop).unwrap();
    assert!(audit_loop.valid);
    assert_eq!(audit_loop.warnings.len(), 1);
    assert_eq!(audit_loop.warnings[0].message, expected_msg);

    // Tearing `ab` along [0, 1] drops compile()'s redundant-cycle warning to 0 while
    // audit::report() (which clears runtime seam_tears) keeps the 1 static advisory.
    let mut torn = t.clone();
    torn.seam_tears.insert("ab".into(), vec![[0.0, 1.0]]);
    let compiled_torn = torn.compile().unwrap();
    assert!(
        compiled_torn.warnings.is_empty(),
        "torn seam must not count toward closed cycle warnings in compile(): {:?}",
        compiled_torn.warnings
    );
    let audit_torn = audit_report(&torn).unwrap();
    assert!(audit_torn.valid);
    assert_eq!(audit_torn.warnings.len(), 1);

    // Partially tearing `ab` on [0, 0.5] leaves [0.5, 1.0] closed -> 1 warning in compile().
    let mut partial_torn = t.clone();
    partial_torn
        .seam_tears
        .insert("ab".into(), vec![[0.0, 0.5]]);
    let compiled_pt = partial_torn.compile().unwrap();
    assert_eq!(compiled_pt.warnings, vec![expected_msg.to_string()]);

    // Making `ab` inactive also drops compile()'s cycle warning to 0.
    let mut inactive = t.clone();
    inactive.inactive_seams.insert("ab".into());
    let compiled_in = inactive.compile().unwrap();
    assert!(compiled_in.warnings.is_empty());
    let audit_in = audit_report(&inactive).unwrap();
    assert!(audit_in.valid);
    assert_eq!(audit_in.warnings.len(), 1);
}

#[test]
fn co_refinement_alternating_zipper_sub_micrometre_rounding_passes_at_two_mesh_sizes() {
    // Shell S (120 mm) sewn to facing F (125 mm, ease allowed). Zipper tape Z (120 mm) is sewn
    // in consecutive intervals alternating between S and F, with 0.25 um of rounding mismatch
    // at each transition so S's cut mapped through S-F lands 0.25 um past F's cut.
    let l_s = 0.120;
    let l_f = 0.125;
    let mismatch_m = 0.25e-6;
    let df = mismatch_m / l_f;
    let z1 = 1.0 / 3.0;
    let z2 = 2.0 / 3.0;

    for ny in [2usize, 25usize] {
        let mut t = multi_rect_template(&[
            ("shell", 0.10, l_s, 2, ny),
            ("facing", 0.10, l_f, 2, ny),
            ("zipper", 0.04, l_s, 1, ny),
        ]);
        t.seams.push(make_seam(
            "shell-facing",
            rect_ref("shell", Side::Right, [0.0, 1.0]),
            rect_ref("facing", Side::Left, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-0",
            rect_ref("zipper", Side::Right, [0.0, z1]),
            rect_ref("shell", Side::Right, [0.0, z1]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-1",
            rect_ref("zipper", Side::Right, [z1, z2]),
            rect_ref("facing", Side::Left, [z1 - df, z2 + df]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-2",
            rect_ref("zipper", Side::Right, [z2, 1.0]),
            rect_ref("shell", Side::Right, [z2, 1.0]),
            true,
        ));

        let compiled = t.compile().unwrap_or_else(|e| {
            panic!("alternating zipper with 0.25 um rounding must compile at ny={ny}: {e}")
        });
        assert_eq!(compiled.seams.len(), 4);
        assert!(
            !compiled
                .warnings
                .iter()
                .any(|w| w.contains("Redundant seam cycle")),
            "alternating zipper is not a cycle (ny={ny}): {:?}",
            compiled.warnings
        );

        let audit = audit_report(&t).unwrap();
        assert!(
            audit.valid,
            "alternating zipper with 0.25 um rounding must audit valid at ny={ny}: {:?}",
            audit.seams
        );
        assert!(
            audit.warnings.is_empty(),
            "unexpected audit warnings at ny={ny}: {:?}",
            audit.warnings
        );
    }
}

#[test]
fn co_refinement_closed_three_edge_cycle_sub_micrometre_mismatch_compiles_with_one_warning() {
    // Three 0.40 m edges sewn in a closed cycle over their full length with 0.25 um mismatch on
    // the closing seam: must snap cleanly (not hit MAX_CUTS_PER_EDGE) and compile as a redundant
    // unshifted cycle with its single deduplicated warning.
    let len = 0.40;
    let mismatch = 0.25e-6 / len;
    let expected_msg =
        "Redundant seam cycle (c01, c12, c20) adds stiffness; star topology is recommended";

    for (label, subdivisions) in [("coarse-1", [1usize, 1, 1]), ("mixed-3-4-5", [3, 4, 5])] {
        let mut t = multi_rect_template(&[
            ("e0", 0.25, len, 1, subdivisions[0]),
            ("e1", 0.25, len, 1, subdivisions[1]),
            ("e2", 0.25, len, 1, subdivisions[2]),
        ]);
        t.seams.push(make_seam(
            "c01",
            rect_ref("e0", Side::Right, [0.0, 1.0]),
            rect_ref("e1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c12",
            rect_ref("e1", Side::Right, [0.0, 1.0]),
            rect_ref("e2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c20",
            rect_ref("e2", Side::Right, [0.0, 1.0]),
            rect_ref("e0", Side::Right, [0.0, 1.0 - mismatch]),
            true,
        ));

        let compiled = t.compile().unwrap_or_else(|e| {
            panic!("{label}: 3-edge cycle with 0.25 um mismatch must compile: {e}")
        });
        assert!(
            compiled.warnings.iter().any(|w| w == expected_msg),
            "{label}: expected single redundant-cycle warning, got {:?}",
            compiled.warnings
        );
        assert_eq!(
            compiled
                .warnings
                .iter()
                .filter(|w| w.contains("Redundant seam cycle"))
                .count(),
            1,
            "{label}: redundant-cycle warning must be deduplicated"
        );

        let audit = audit_report(&t).unwrap();
        assert!(audit.valid, "{label}: audit must be valid");
        assert_eq!(audit.warnings.len(), 1, "{label}: {:?}", audit.warnings);
        assert_eq!(audit.warnings[0].code, "redundant_seam_cycle");
        assert_eq!(audit.warnings[0].message, expected_msg);
    }
}

#[test]
fn co_refinement_shifts_between_10um_and_1mm_and_above_1mm_are_rejected() {
    // 1. Real shift of 1 mm on a 0.40 m 3-edge cycle: still rejected as a shifted self-cycle.
    let len = 0.40;
    let shift_1mm = 1e-3 / len;
    let mut cycle_1mm = multi_rect_template(&[
        ("e0", 0.25, len, 1, 2),
        ("e1", 0.25, len, 1, 2),
        ("e2", 0.25, len, 1, 2),
    ]);
    cycle_1mm.seams.push(make_seam(
        "s01",
        rect_ref("e0", Side::Right, [0.0, 1.0 - shift_1mm]),
        rect_ref("e1", Side::Right, [shift_1mm, 1.0]),
        true,
    ));
    cycle_1mm.seams.push(make_seam(
        "s12",
        rect_ref("e1", Side::Right, [shift_1mm, 1.0]),
        rect_ref("e2", Side::Right, [shift_1mm, 1.0]),
        true,
    ));
    cycle_1mm.seams.push(make_seam(
        "s20",
        rect_ref("e2", Side::Right, [shift_1mm, 1.0]),
        rect_ref("e0", Side::Right, [shift_1mm, 1.0]),
        true,
    ));
    let err_1mm = cycle_1mm
        .compile()
        .expect_err("1 mm shifted self-cycle must be rejected");
    assert!(
        err_1mm.contains("shifts a boundary onto itself"),
        "unexpected 1 mm shift error: {err_1mm}"
    );
    let audit_1mm = audit_report(&cycle_1mm).unwrap();
    assert!(!audit_1mm.valid);

    // 2. Intermediate shift strictly above 10 um (50 um) — does NOT snap:
    //    (a) Alternating zipper with 50 um overlap -> rejected as shifted self-cycle.
    let l_s = 0.120;
    let l_f = 0.125;
    let df_50um = 50e-6 / l_f;
    let mut zip_50um = multi_rect_template(&[
        ("shell", 0.10, l_s, 2, 5),
        ("facing", 0.10, l_f, 2, 5),
        ("zipper", 0.04, l_s, 1, 5),
    ]);
    zip_50um.seams.push(make_seam(
        "shell-facing",
        rect_ref("shell", Side::Right, [0.0, 1.0]),
        rect_ref("facing", Side::Left, [0.0, 1.0]),
        true,
    ));
    zip_50um.seams.push(make_seam(
        "zip-0",
        rect_ref("zipper", Side::Right, [0.0, 0.5]),
        rect_ref("shell", Side::Right, [0.0, 0.5]),
        true,
    ));
    zip_50um.seams.push(make_seam(
        "zip-1",
        rect_ref("zipper", Side::Right, [0.5, 1.0]),
        rect_ref("facing", Side::Left, [0.5 - df_50um, 1.0]),
        true,
    ));
    let err_zip_50 = zip_50um
        .compile()
        .expect_err("50 um zipper overlap must be rejected (exceeds 10 um snap)");
    assert!(
        err_zip_50.contains("shifts a boundary onto itself"),
        "unexpected 50 um zipper error: {err_zip_50}"
    );
    assert!(!audit_report(&zip_50um).unwrap().valid);

    //    (b) Non-contractive 50 um shift on a 0.10 m edge (0.10 / 50e-6 = 2000 < 4096 cuts) ->
    //        converges within budget and is rejected as a shifted self-cycle.
    let shift_50um = 50e-6 / 0.10;
    let mut trans_50um = multi_rect_template(&[
        ("e0", 0.10, 0.10, 1, 1),
        ("e1", 0.10, 0.10, 1, 1),
        ("e2", 0.10, 0.10, 1, 1),
    ]);
    trans_50um.seams.push(make_seam(
        "t01",
        rect_ref("e0", Side::Right, [0.0, 1.0 - shift_50um]),
        rect_ref("e1", Side::Right, [shift_50um, 1.0]),
        true,
    ));
    trans_50um.seams.push(make_seam(
        "t12",
        rect_ref("e1", Side::Right, [shift_50um, 1.0]),
        rect_ref("e2", Side::Right, [shift_50um, 1.0]),
        true,
    ));
    trans_50um.seams.push(make_seam(
        "t20",
        rect_ref("e2", Side::Right, [shift_50um, 1.0]),
        rect_ref("e0", Side::Right, [shift_50um, 1.0]),
        true,
    ));
    let err_trans_50 = trans_50um
        .compile()
        .expect_err("50 um translation cycle on 0.10 m edge must be rejected");
    assert!(
        err_trans_50.contains("shifts a boundary onto itself"),
        "unexpected 50 um translation error: {err_trans_50}"
    );
    assert!(!audit_report(&trans_50um).unwrap().valid);

    //    (c) Contractive 50 um mismatch on a 0.40 m edge (r = 0.999875; decay from 50 um to
    //        10 um takes ln(0.2)/ln(0.999875) ≈ 12,875 > 4,096 cuts) -> rejected as unbounded
    //        refinement with compile/audit parity.
    let mut contr_50um = multi_rect_template(&[
        ("e0", 0.25, 0.40, 1, 1),
        ("e1", 0.25, 0.40, 1, 1),
        ("e2", 0.25, 0.40, 1, 1),
    ]);
    contr_50um.seams.push(make_seam(
        "c01",
        rect_ref("e0", Side::Right, [0.0, 1.0]),
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        true,
    ));
    contr_50um.seams.push(make_seam(
        "c12",
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        true,
    ));
    contr_50um.seams.push(make_seam(
        "c20",
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        rect_ref("e0", Side::Right, [0.0, 1.0 - 50e-6 / 0.40]),
        true,
    ));
    let err_contr_50 = contr_50um
        .compile()
        .expect_err("50 um contractive cycle on 0.40 m edge must exceed cut budget");
    assert!(
        err_contr_50.contains("unbounded refinement"),
        "unexpected 50 um contractive error: {err_contr_50}"
    );
    assert!(!audit_report(&contr_50um).unwrap().valid);
}

#[test]
fn inactive_and_deactivated_duplicate_seams_routes_a_and_b_open_and_block_reactivation() {
    // Route A: two panels A, B; s1 (A.top<->B.top), s2 (A.bottom<->B.bottom);
    // SetSeamsActive s1 false; SewChain seam Some("s1") onto A.bottom<->B.bottom
    // (once full [0, 1], once partial [0.6, 1.0]).
    for range in [[0.0, 1.0], [0.6, 1.0]] {
        let mut base = multi_rect_template(&[("A", 0.30, 0.40, 2, 2), ("B", 0.30, 0.40, 2, 2)]);
        base.seams.push(make_seam(
            "s1",
            rect_ref("A", Side::Top, [0.0, 1.0]),
            rect_ref("B", Side::Top, [0.0, 1.0]),
            false,
        ));
        base.seams.push(make_seam(
            "s2",
            rect_ref("A", Side::Bottom, [0.0, 1.0]),
            rect_ref("B", Side::Bottom, [0.0, 1.0]),
            false,
        ));

        let off = authoring::apply(
            &base,
            Command::SetSeamsActive {
                seams: vec!["s1".into()],
                active: false,
            },
        )
        .expect("deactivating s1 must succeed");

        let edited = authoring::apply(
            &off.template,
            Command::SewChain {
                seam: Some("s1".into()),
                a: vec![rect_ref("A", Side::Bottom, range)],
                b: vec![rect_ref("B", Side::Bottom, range)],
                reverse: false,
                ease: true,
            },
        )
        .unwrap_or_else(|e| {
            panic!("Route A (range={range:?}): editing inactive s1 onto s2 must succeed: {e}")
        });

        let saved_json = serde_json::to_string(&edited.template).unwrap();
        let reloaded: GarmentTemplate = serde_json::from_str(&saved_json).unwrap();
        let compiled = reloaded.compile().unwrap_or_else(|e| {
            panic!("Route A (range={range:?}): reloaded template must compile: {e}")
        });
        assert_eq!(compiled.seams.len(), 1);
        assert_eq!(compiled.seams[0].id, "s2");

        let audit = audit_report(&reloaded).unwrap();
        assert!(
            audit.valid,
            "Route A (range={range:?}): audit must be valid"
        );
        assert_eq!(
            audit.warnings.len(),
            1,
            "Route A (range={range:?}): expected exactly one warning for s1, got {:?}",
            audit.warnings
        );
        assert_eq!(audit.warnings[0].code, "inactive_overlapping_ownership");
        assert!(
            audit.warnings[0].message.contains("s1"),
            "Route A (range={range:?}): warning must name s1: {}",
            audit.warnings[0].message
        );

        let before_reactivate_json = serde_json::to_string(&reloaded).unwrap();
        let err = authoring::apply(
            &reloaded,
            Command::SetSeamsActive {
                seams: vec!["s1".into()],
                active: true,
            },
        )
        .err()
        .expect("Route A: reactivating duplicate s1 must fail");
        assert!(
            err.contains("Overlapping seam ownership"),
            "Route A (range={range:?}): unexpected reactivation error: {err}"
        );
        assert_eq!(
            serde_json::to_string(&reloaded).unwrap(),
            before_reactivate_json,
            "Route A (range={range:?}): failed reactivation must leave template unchanged"
        );
    }

    // Route B: A, B sewn by s1 (A.right<->B.left); prepare_deactivate_edit(B, sewing: true);
    // Sew A.right<->B.left (full [0, 1] and partial [0.6, 1.0]).
    for range in [[0.0, 1.0], [0.6, 1.0]] {
        let mut base = multi_rect_template(&[("A", 0.30, 0.40, 2, 2), ("B", 0.30, 0.40, 2, 2)]);
        base.seams.push(make_seam(
            "s1",
            rect_ref("A", Side::Right, [0.0, 1.0]),
            rect_ref("B", Side::Left, [0.0, 1.0]),
            false,
        ));
        let base_compiled = base.compile().unwrap();
        let (deact, _) = authoring::prepare_deactivate_edit(
            &base,
            &base_compiled,
            &base_compiled.initial_state,
            &["B".to_string()],
            true,
            true,
        )
        .expect("deactivating B with sewing must succeed");

        let sewn = authoring::apply(
            &deact.template,
            Command::Sew {
                a: rect_ref("A", Side::Right, range),
                b: rect_ref("B", Side::Left, range),
                reverse: false,
                ease: true,
            },
        )
        .unwrap_or_else(|e| {
            panic!("Route B (range={range:?}): sewing onto deactivated B must succeed: {e}")
        });

        let saved_json = serde_json::to_string(&sewn.template).unwrap();
        let reloaded: GarmentTemplate = serde_json::from_str(&saved_json).unwrap();
        let compiled = reloaded.compile().unwrap_or_else(|e| {
            panic!("Route B (range={range:?}): reloaded template must compile: {e}")
        });
        assert!(compiled.seams.is_empty());

        let audit = audit_report(&reloaded).unwrap();
        assert!(
            audit.valid,
            "Route B (range={range:?}): audit must be valid"
        );
        assert_eq!(
            audit.warnings.len(),
            1,
            "Route B (range={range:?}): expected one deactivated-panel warning naming B, got {:?}",
            audit.warnings
        );
        assert_eq!(audit.warnings[0].code, "inactive_overlapping_ownership");
        assert!(
            audit.warnings[0].message.contains("panel B"),
            "Route B (range={range:?}): expected warning naming panel B, got {:?}",
            audit.warnings
        );

        let before_reactivate_json = serde_json::to_string(&reloaded).unwrap();
        let err = authoring::prepare_deactivate_edit(
            &reloaded,
            &compiled,
            &compiled.initial_state,
            &["B".to_string()],
            false,
            false,
        )
        .err()
        .expect("Route B: reactivating panel B with duplicate seams must fail");
        assert!(
            err.contains("Overlapping seam ownership"),
            "Route B (range={range:?}): unexpected reactivation error: {err}"
        );
        assert_eq!(
            serde_json::to_string(&reloaded).unwrap(),
            before_reactivate_json,
            "Route B (range={range:?}): failed reactivation must leave template unchanged"
        );
    }
}

fn flip_seam_sides(spec: &mut SeamSpec) {
    assert!(
        spec.a_tail.is_empty() && spec.b_tail.is_empty() && spec.notches.is_empty(),
        "flip_seam_sides expects single-segment linear seams"
    );
    std::mem::swap(&mut spec.a, &mut spec.b);
}

#[derive(Debug, PartialEq, Eq)]
enum CompileOutcomeKind {
    Ok,
    ShiftedSelfCycle,
    UnboundedRefinement,
    MoreThanMaxLayers,
    OverlappingOwnership,
    Other(String),
}

fn classify_compile(res: Result<CompiledGarment, String>) -> CompileOutcomeKind {
    match res {
        Ok(_) => CompileOutcomeKind::Ok,
        Err(msg) if msg.contains("shifts a boundary onto itself") => {
            CompileOutcomeKind::ShiftedSelfCycle
        }
        Err(msg) if msg.contains("unbounded refinement") => CompileOutcomeKind::UnboundedRefinement,
        Err(msg) if msg.contains("More than") => CompileOutcomeKind::MoreThanMaxLayers,
        Err(msg) if msg.contains("Overlapping seam ownership") => {
            CompileOutcomeKind::OverlappingOwnership
        }
        Err(msg) => CompileOutcomeKind::Other(msg),
    }
}

fn build_b1_1a(swap_shell_facing: bool, swap_zip1: bool) -> GarmentTemplate {
    let l_s = 0.120;
    let l_f = 0.125;
    let z1 = 0.5 + 9.9e-6 / l_s;
    let mut t = multi_rect_template(&[
        ("shell", 0.10, l_s, 2, 2),
        ("facing", 0.10, l_f, 2, 3),
        ("zipper", 0.04, l_s, 1, 3),
    ]);
    let mut sf = make_seam(
        "shell-facing",
        rect_ref("shell", Side::Right, [0.0, 1.0]),
        rect_ref("facing", Side::Left, [0.0, 1.0]),
        true,
    );
    if swap_shell_facing {
        flip_seam_sides(&mut sf);
    }
    t.seams.push(sf);
    t.seams.push(make_seam(
        "zip-0",
        rect_ref("zipper", Side::Right, [0.0, z1]),
        rect_ref("shell", Side::Right, [0.0, z1]),
        true,
    ));
    let mut z1_seam = make_seam(
        "zip-1",
        rect_ref("zipper", Side::Right, [z1, 1.0]),
        rect_ref("facing", Side::Left, [z1, 1.0]),
        true,
    );
    if swap_zip1 {
        flip_seam_sides(&mut z1_seam);
    }
    t.seams.push(z1_seam);
    t
}

fn build_b1_1b(swap_shell_facing: bool, swap_zip1: bool) -> GarmentTemplate {
    let l_s = 0.130;
    let l_f = 0.125;
    let z1 = 0.5 + 9.9e-6 / l_f;
    let mut t = multi_rect_template(&[
        ("shell", 0.10, l_s, 2, 3),
        ("facing", 0.10, l_f, 2, 2),
        ("zipper", 0.04, l_s, 1, 3),
    ]);
    let mut sf = make_seam(
        "shell-facing",
        rect_ref("shell", Side::Right, [0.0, 1.0]),
        rect_ref("facing", Side::Left, [0.0, 1.0]),
        true,
    );
    if swap_shell_facing {
        flip_seam_sides(&mut sf);
    }
    t.seams.push(sf);
    t.seams.push(make_seam(
        "zip-0",
        rect_ref("zipper", Side::Right, [0.0, z1]),
        rect_ref("shell", Side::Right, [0.0, z1]),
        true,
    ));
    let mut z1_seam = make_seam(
        "zip-1",
        rect_ref("zipper", Side::Right, [z1, 1.0]),
        rect_ref("facing", Side::Left, [z1, 1.0]),
        true,
    );
    if swap_zip1 {
        flip_seam_sides(&mut z1_seam);
    }
    t.seams.push(z1_seam);
    t
}

fn build_b1_2(swap_zip1: bool) -> GarmentTemplate {
    let len = 0.120;
    let z1_s = 0.5 + 10.1e-6 / len;
    let z1_f = 0.5 + 9.9e-6 / len;
    let mut t = multi_rect_template(&[
        ("shell", 0.10, len, 2, 3),
        ("facing", 0.10, len, 2, 2),
        ("zipper", 0.04, len, 1, 3),
    ]);
    t.seams.push(make_seam(
        "shell-facing",
        rect_ref("shell", Side::Right, [0.0, 1.0]),
        rect_ref("facing", Side::Left, [0.0, 1.0]),
        true,
    ));
    t.seams.push(make_seam(
        "zip-0",
        rect_ref("zipper", Side::Right, [0.0, z1_s]),
        rect_ref("shell", Side::Right, [0.0, z1_s]),
        true,
    ));
    let mut z1_seam = make_seam(
        "zip-1",
        rect_ref("zipper", Side::Right, [z1_s, 1.0]),
        rect_ref("facing", Side::Left, [z1_f, 1.0]),
        true,
    );
    if swap_zip1 {
        flip_seam_sides(&mut z1_seam);
    }
    t.seams.push(z1_seam);
    t
}

fn build_b2_1a() -> GarmentTemplate {
    let r_10mm = 1.0 - 9.9e-6 / 0.01;
    let mut t = multi_rect_template(&[
        ("e0", 0.25, 1.00, 1, 1),
        ("e1", 0.02, 0.01, 1, 1),
        ("e2", 0.02, 0.01, 1, 1),
    ]);
    t.seams.push(make_seam(
        "s01",
        rect_ref("e0", Side::Right, [0.0, 1.0]),
        rect_ref("e1", Side::Right, [0.0, r_10mm]),
        true,
    ));
    t.seams.push(make_seam(
        "s12",
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        rect_ref("e2", Side::Right, [0.0, r_10mm]),
        true,
    ));
    t.seams.push(make_seam(
        "s20",
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        rect_ref("e0", Side::Right, [0.0, 1.0]),
        true,
    ));
    t
}

fn build_b2_1b() -> GarmentTemplate {
    let hi = 0.2 - 9.9e-6 / 0.02;
    let mut t = multi_rect_template(&[
        ("e0", 0.25, 0.40, 1, 1),
        ("e1", 0.02, 0.02, 1, 5),
        ("e2", 0.02, 0.02, 1, 5),
    ]);
    t.seams.push(make_seam(
        "s01",
        rect_ref("e0", Side::Right, [0.0, 1.0]),
        rect_ref("e1", Side::Right, [0.0, hi]),
        true,
    ));
    t.seams.push(make_seam(
        "s12",
        rect_ref("e1", Side::Right, [0.0, 0.2]),
        rect_ref("e2", Side::Right, [0.0, hi]),
        true,
    ));
    t.seams.push(make_seam(
        "s20",
        rect_ref("e2", Side::Right, [0.0, 0.2]),
        rect_ref("e0", Side::Right, [0.0, 1.0]),
        true,
    ));
    t
}

fn build_b2_2(lo: f64, hi: f64, hop_shift_m: f64) -> GarmentTemplate {
    let len = 0.10;
    let s = hop_shift_m / len;
    let names: Vec<String> = (0..7).map(|i| format!("e{i}")).collect();
    let specs: Vec<(&str, f64, f64, usize, usize)> = names
        .iter()
        .map(|id| (id.as_str(), 0.10, len, 1, 1))
        .collect();
    let mut t = multi_rect_template(&specs);
    for i in 0..7 {
        t.seams.push(make_seam(
            &format!("s{i}"),
            rect_ref(&format!("e{i}"), Side::Right, [lo, hi]),
            rect_ref(&format!("e{}", (i + 1) % 7), Side::Right, [lo + s, hi + s]),
            true,
        ));
    }
    t
}

fn build_b3(panel_order: &[&str]) -> GarmentTemplate {
    let len = 0.10;
    let specs: Vec<(&str, f64, f64, usize, usize)> = panel_order
        .iter()
        .map(|&id| (id, 0.10, len, 1, 1))
        .collect();
    let mut t = multi_rect_template(&specs);
    for partner in ["A", "B", "C"] {
        t.seams.push(make_seam(
            &format!("H-{partner}"),
            rect_ref("H", Side::Right, [0.0, 1.0]),
            rect_ref(partner, Side::Left, [0.0, 1.0]),
            true,
        ));
    }
    t.seams.push(make_seam(
        "Z-A",
        rect_ref("Z", Side::Right, [0.0, 0.5]),
        rect_ref("A", Side::Left, [0.0, 0.5]),
        true,
    ));
    t.seams.push(make_seam(
        "Z-C",
        rect_ref("Z", Side::Right, [0.5, 1.0]),
        rect_ref("C", Side::Left, [0.5 - 16e-6 / len, 1.0]),
        true,
    ));
    t.seams.push(make_seam(
        "T-B",
        rect_ref("T", Side::Right, [0.0, 1.0]),
        rect_ref("B", Side::Left, [0.0, 0.5 - 8e-6 / len]),
        true,
    ));
    t
}

#[test]
fn co_refinement_b1_near_mesh_vertex_and_ease_passes_in_both_orientations() {
    // B1.1a: zero-mismatch eased zipper (120 mm shell ny=2, 125 mm facing ny=3, 120 mm zipper ny=3).
    for swap_sf in [false, true] {
        for swap_z1 in [false, true] {
            let t = build_b1_1a(swap_sf, swap_z1);
            t.compile().unwrap_or_else(|e| {
                panic!("B1.1a (swap_sf={swap_sf}, swap_z1={swap_z1}) must compile: {e}")
            });
            let audit = audit_report(&t).unwrap();
            assert!(
                audit.valid,
                "B1.1a (swap_sf={swap_sf}, swap_z1={swap_z1}) must audit valid: {:?}",
                audit.seams
            );
            assert!(audit.warnings.is_empty());
        }
    }

    // B1.1b: zero-mismatch eased zipper (130 mm shell ny=3, 125 mm facing ny=2, 130 mm zipper ny=3).
    for swap_sf in [false, true] {
        for swap_z1 in [false, true] {
            let t = build_b1_1b(swap_sf, swap_z1);
            t.compile().unwrap_or_else(|e| {
                panic!("B1.1b (swap_sf={swap_sf}, swap_z1={swap_z1}) must compile: {e}")
            });
            let audit = audit_report(&t).unwrap();
            assert!(
                audit.valid,
                "B1.1b (swap_sf={swap_sf}, swap_z1={swap_z1}) must audit valid: {:?}",
                audit.seams
            );
            assert!(audit.warnings.is_empty());
        }
    }

    // B1.2: zero-ease 0.20 um rounding mismatch straddling the 10 um mark from facing's midpoint.
    for swap_z1 in [false, true] {
        let t = build_b1_2(swap_z1);
        t.compile()
            .unwrap_or_else(|e| panic!("B1.2 (swap_z1={swap_z1}) must compile: {e}"));
        let audit = audit_report(&t).unwrap();
        assert!(
            audit.valid,
            "B1.2 (swap_z1={swap_z1}) must audit valid: {:?}",
            audit.seams
        );
        assert!(audit.warnings.is_empty());
    }

    // B1.3: 5.2 um mismatch straddling 10 um from facing's midpoint (4.9 um vs 10.1 um).
    let len = 0.120;
    for swap_z1 in [false, true] {
        let mut t = build_b1_2(swap_z1);
        let z1_f = 0.5 + 4.9e-6 / len;
        let seam = t.seams.iter_mut().find(|s| s.id == "zip-1").unwrap();
        if swap_z1 {
            seam.a.range = [z1_f, 1.0];
        } else {
            seam.b.range = [z1_f, 1.0];
        }
        t.compile()
            .unwrap_or_else(|e| panic!("B1.3 (swap_z1={swap_z1}) must compile: {e}"));
        let audit = audit_report(&t).unwrap();
        assert!(audit.valid, "B1.3 (swap_z1={swap_z1}) must audit valid");
    }
}

#[test]
fn co_refinement_b2_cumulative_round_trip_exceeding_10um_is_rejected() {
    // B2.1a: 1.98 mm contractive 3-panel cycle through 10 mm eased intermediates.
    let b2_1a = build_b2_1a();
    let err_1a = b2_1a
        .compile()
        .expect_err("B2.1a 1.98 mm eased cycle must be rejected");
    assert!(
        err_1a.contains("shifts a boundary onto itself") || err_1a.contains("unbounded refinement"),
        "B2.1a unexpected error: {err_1a}"
    );
    assert!(!audit_report(&b2_1a).unwrap().valid);

    // B2.1b: 1.978 mm contractive 3-panel cycle on 0.40 m with ny=5 20 mm intermediates.
    let b2_1b = build_b2_1b();
    let err_1b = b2_1b
        .compile()
        .expect_err("B2.1b 1.978 mm eased cycle must be rejected");
    assert!(
        err_1b.contains("shifts a boundary onto itself") || err_1b.contains("unbounded refinement"),
        "B2.1b unexpected error: {err_1b}"
    );
    assert!(!audit_report(&b2_1b).unwrap().valid);

    // B2.2a: 63 um zero-ease 7-panel translation cycle (7 hops x 9 um on [0.2, 0.8]).
    let b2_2a = build_b2_2(0.2, 0.8, 9e-6);
    let err_2a = b2_2a
        .compile()
        .expect_err("B2.2a 63 um 7-panel translation cycle must be rejected");
    assert!(
        err_2a.contains("shifts a boundary onto itself") || err_2a.contains("unbounded refinement"),
        "B2.2a unexpected error: {err_2a}"
    );
    assert!(!audit_report(&b2_2a).unwrap().valid);

    // B2.2b: shorter-domain 63 um 7-panel translation cycle ([0.45, 0.55], converges within budget).
    let b2_2b = build_b2_2(0.45, 0.55, 9e-6);
    let err_2b = b2_2b
        .compile()
        .expect_err("B2.2b 63 um 7-panel translation cycle must be rejected");
    assert!(
        err_2b.contains("shifts a boundary onto itself"),
        "B2.2b unexpected error: {err_2b}"
    );
    assert!(!audit_report(&b2_2b).unwrap().valid);

    // Positive control: 7-panel cycle with 1 um per hop (7 um total <= 10 um) is accepted.
    let b2_ok = build_b2_2(0.2, 0.8, 1e-6);
    let compiled_ok = b2_ok
        .compile()
        .expect("7 um total round-trip cycle (<= 10 um) must compile");
    assert_eq!(compiled_ok.warnings.len(), 1);
    let audit_ok = audit_report(&b2_ok).unwrap();
    assert!(audit_ok.valid);
    assert_eq!(audit_ok.warnings.len(), 1);
    assert_eq!(audit_ok.warnings[0].code, "redundant_seam_cycle");
}

#[test]
fn co_refinement_b3_no_transitive_chaining_independent_of_panel_order() {
    for order in [
        ["A", "B", "C", "H", "Z", "T"],
        ["B", "A", "C", "H", "Z", "T"],
        ["C", "B", "A", "T", "Z", "H"],
        ["H", "Z", "T", "B", "C", "A"],
    ] {
        let t = build_b3(&order);
        let err = t.compile().expect_err(&format!(
            "B3 order {order:?}: 16 um overlap must be rejected"
        ));
        assert!(
            err.contains("shifts a boundary onto itself"),
            "B3 order {order:?}: unexpected error: {err}"
        );
        let audit = audit_report(&t).unwrap();
        assert!(
            !audit.valid,
            "B3 order {order:?}: audit must report valid=false"
        );
    }
}

fn permute_template(
    base: &GarmentTemplate,
    reverse_panels: bool,
    rotate_panels: usize,
    reverse_seams: bool,
    rotate_seams: usize,
    flip_mask: usize,
) -> GarmentTemplate {
    let mut t = base.clone();
    if reverse_panels {
        t.panels.reverse();
    }
    if !t.panels.is_empty() {
        let k = rotate_panels % t.panels.len();
        t.panels.rotate_left(k);
    }
    if reverse_seams {
        t.seams.reverse();
    }
    if !t.seams.is_empty() {
        let k = rotate_seams % t.seams.len();
        t.seams.rotate_left(k);
    }
    for (i, seam) in t.seams.iter_mut().enumerate() {
        if (flip_mask & (1usize << (i % 16))) != 0
            && seam.a_tail.is_empty()
            && seam.b_tail.is_empty()
            && seam.notches.is_empty()
            && !t.seam_zippers.contains_key(&seam.id)
            && !t.seam_tears.contains_key(&seam.id)
        {
            flip_seam_sides(seam);
        }
    }
    t
}

#[test]
fn co_refinement_order_independence_across_panel_seam_and_side_permutations() {
    // Build a comprehensive suite covering every review reproducer and existing multilayer tests.
    let mut cases: Vec<(&str, GarmentTemplate)> = vec![
        ("B1.1a", build_b1_1a(false, false)),
        ("B1.1b", build_b1_1b(false, false)),
        ("B1.2", build_b1_2(false)),
        ("B2.1a", build_b2_1a()),
        ("B2.1b", build_b2_1b()),
        ("B2.2a", build_b2_2(0.2, 0.8, 9e-6)),
        ("B2.2b", build_b2_2(0.45, 0.55, 9e-6)),
        ("B2.3_ok_7um", build_b2_2(0.2, 0.8, 1e-6)),
        ("B3", build_b3(&["A", "B", "C", "H", "Z", "T"])),
    ];

    // Existing 0.25 um alternating zipper (ny=2).
    {
        let l_s = 0.120;
        let l_f = 0.125;
        let df = 0.25e-6 / l_f;
        let z1 = 1.0 / 3.0;
        let z2 = 2.0 / 3.0;
        let mut t = multi_rect_template(&[
            ("shell", 0.10, l_s, 2, 2),
            ("facing", 0.10, l_f, 2, 2),
            ("zipper", 0.04, l_s, 1, 2),
        ]);
        t.seams.push(make_seam(
            "shell-facing",
            rect_ref("shell", Side::Right, [0.0, 1.0]),
            rect_ref("facing", Side::Left, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-0",
            rect_ref("zipper", Side::Right, [0.0, z1]),
            rect_ref("shell", Side::Right, [0.0, z1]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-1",
            rect_ref("zipper", Side::Right, [z1, z2]),
            rect_ref("facing", Side::Left, [z1 - df, z2 + df]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-2",
            rect_ref("zipper", Side::Right, [z2, 1.0]),
            rect_ref("shell", Side::Right, [z2, 1.0]),
            true,
        ));
        cases.push(("existing_zipper_0.25um_ny2", t));
    }

    // Existing 0.25 um closed 3-edge cycle ([3, 4, 5]).
    {
        let len = 0.40;
        let mismatch = 0.25e-6 / len;
        let mut t = multi_rect_template(&[
            ("e0", 0.25, len, 1, 3),
            ("e1", 0.25, len, 1, 4),
            ("e2", 0.25, len, 1, 5),
        ]);
        t.seams.push(make_seam(
            "c01",
            rect_ref("e0", Side::Right, [0.0, 1.0]),
            rect_ref("e1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c12",
            rect_ref("e1", Side::Right, [0.0, 1.0]),
            rect_ref("e2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c20",
            rect_ref("e2", Side::Right, [0.0, 1.0]),
            rect_ref("e0", Side::Right, [0.0, 1.0 - mismatch]),
            true,
        ));
        cases.push(("existing_cycle_0.25um_3_4_5", t));
    }

    // Existing 50 um alternating zipper rejection.
    {
        let l_s = 0.120;
        let l_f = 0.125;
        let df = 50e-6 / l_f;
        let mut t = multi_rect_template(&[
            ("shell", 0.10, l_s, 2, 5),
            ("facing", 0.10, l_f, 2, 5),
            ("zipper", 0.04, l_s, 1, 5),
        ]);
        t.seams.push(make_seam(
            "shell-facing",
            rect_ref("shell", Side::Right, [0.0, 1.0]),
            rect_ref("facing", Side::Left, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-0",
            rect_ref("zipper", Side::Right, [0.0, 0.5]),
            rect_ref("shell", Side::Right, [0.0, 0.5]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-1",
            rect_ref("zipper", Side::Right, [0.5, 1.0]),
            rect_ref("facing", Side::Left, [0.5 - df, 1.0]),
            true,
        ));
        cases.push(("existing_zipper_50um", t));
    }

    // Existing 0.999 and 0.9995 contractive cycles on 0.40 m.
    for (name, r) in [("existing_0.999", 0.999), ("existing_0.9995", 0.9995)] {
        let mut t = multi_rect_template(&[
            ("e0", 0.25, 0.40, 1, 1),
            ("e1", 0.25, 0.40, 1, 1),
            ("e2", 0.25, 0.40, 1, 1),
        ]);
        t.seams.push(make_seam(
            "c01",
            rect_ref("e0", Side::Right, [0.0, 1.0]),
            rect_ref("e1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c12",
            rect_ref("e1", Side::Right, [0.0, 1.0]),
            rect_ref("e2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c20",
            rect_ref("e2", Side::Right, [0.0, 1.0]),
            rect_ref("e0", Side::Right, [0.0, r]),
            true,
        ));
        cases.push((name, t));
    }

    // Existing 8-layer valid star and 9-layer invalid chain.
    for (name, count) in [
        ("existing_8layer_chain", 8usize),
        ("existing_9layer_chain", 9),
    ] {
        let names: Vec<String> = (0..count).map(|i| format!("c{i}")).collect();
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .map(|id| (id.as_str(), 0.25, 0.30, 1, 2))
            .collect();
        let mut t = multi_rect_template(&specs);
        for i in 0..count - 1 {
            t.seams.push(make_seam(
                &format!("ch-{i}"),
                rect_ref(&format!("c{i}"), Side::Right, [0.0, 1.0]),
                rect_ref(&format!("c{}", i + 1), Side::Right, [0.0, 1.0]),
                false,
            ));
        }
        cases.push((name, t));
    }

    let permutations = [
        (false, 0, false, 0, 0usize),
        (true, 0, false, 0, 0),
        (false, 1, true, 1, 0b0101),
        (true, 2, true, 2, 0b1010),
        (false, 3, false, 1, 0b1111),
        (true, 1, false, 3, 0b0011),
    ];

    for (label, base) in &cases {
        let expected_compile = classify_compile(base.compile());
        let expected_audit = audit_report(base).unwrap();
        let expected_valid = expected_audit.valid;
        assert_eq!(
            expected_compile == CompileOutcomeKind::Ok,
            expected_valid,
            "{label}: base compile/audit parity mismatch"
        );

        for &(rev_p, rot_p, rev_s, rot_s, flip) in &permutations[1..] {
            let perm = permute_template(base, rev_p, rot_p, rev_s, rot_s, flip);
            let got_compile = classify_compile(perm.compile());
            let got_audit = audit_report(&perm).unwrap();
            assert_eq!(
                got_compile, expected_compile,
                "{label}: compile outcome changed under perm (rev_p={rev_p}, rot_p={rot_p}, rev_s={rev_s}, rot_s={rot_s}, flip={flip:#b})"
            );
            assert_eq!(
                got_audit.valid, expected_valid,
                "{label}: audit.valid changed under perm (rev_p={rev_p}, rot_p={rot_p}, rev_s={rev_s}, rot_s={rot_s}, flip={flip:#b})"
            );
            assert_eq!(
                got_audit.warnings.len(),
                expected_audit.warnings.len(),
                "{label}: audit warning count changed under perm (rev_p={rev_p}, rot_p={rot_p}, rev_s={rev_s}, rot_s={rot_s}, flip={flip:#b})"
            );
        }
    }
}

#[test]
fn audit_m1_per_suppressed_seam_warnings_do_not_blame_innocent_inactive_seam() {
    // Review M1 reproducer:
    // 4 panels A, B, C (0.40 m), D (0.08 m); active s0 (A<->B), s1 (A<->C);
    // inactive s2_bad (B[0,1]<->C[0,0.999], shifted self-cycle) and inactive s3_ok
    // (A[0.2,0.4]<->D[0,1], completely valid).
    // Tested at both ny=1 (s2_bad converges and hits Rule 4 shifted self-cycle) and
    // ny=2 (s2_bad overflows MAX_CUTS_PER_EDGE): in both cases, s3_ok must NOT be blamed.
    for ny in [1usize, 2usize] {
        let mut t = multi_rect_template(&[
            ("A", 0.25, 0.40, 2, ny),
            ("B", 0.25, 0.40, 2, ny),
            ("C", 0.25, 0.40, 2, ny),
            ("D", 0.15, 0.08, 1, 1),
        ]);
        t.seams.push(make_seam(
            "s0",
            rect_ref("A", Side::Right, [0.0, 1.0]),
            rect_ref("B", Side::Left, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s1",
            rect_ref("A", Side::Right, [0.0, 1.0]),
            rect_ref("C", Side::Left, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s2_bad",
            rect_ref("B", Side::Left, [0.0, 1.0]),
            rect_ref("C", Side::Left, [0.0, 0.999]),
            true,
        ));
        t.seams.push(make_seam(
            "s3_ok",
            rect_ref("A", Side::Right, [0.2, 0.4]),
            rect_ref("D", Side::Left, [0.0, 1.0]),
            true,
        ));
        t.inactive_seams.insert("s2_bad".into());
        t.inactive_seams.insert("s3_ok".into());

        // Document compiles cleanly.
        t.compile()
            .unwrap_or_else(|e| panic!("M1 (ny={ny}) reproducer must compile: {e}"));

        // audit::report emits valid=true and warns ONLY on s2_bad (never s3_ok).
        let audit = audit_report(&t).unwrap();
        assert!(audit.valid, "M1 (ny={ny}) audit must report valid=true");
        let inactive_warnings: Vec<_> = audit
            .warnings
            .iter()
            .filter(|w| w.code == "inactive_overlapping_ownership")
            .collect();
        assert_eq!(
            inactive_warnings.len(),
            1,
            "M1 (ny={ny}) must emit exactly 1 inactive_overlapping_ownership warning (for s2_bad only), got {:?}",
            inactive_warnings
        );
        assert!(
            inactive_warnings[0].message.contains("s2_bad"),
            "M1 (ny={ny}) warning must name s2_bad, got {:?}",
            inactive_warnings[0]
        );
        assert!(
            !inactive_warnings[0].message.contains("s3_ok"),
            "M1 (ny={ny}) warning must not blame innocent s3_ok, got {:?}",
            inactive_warnings[0]
        );

        // Reactivating s3_ok alone succeeds; reactivating s2_bad fails.
        let reactivated_ok = authoring::apply(
            &t,
            Command::SetSeamsActive {
                seams: vec!["s3_ok".into()],
                active: true,
            },
        )
        .unwrap_or_else(|e| {
            panic!("M1 (ny={ny}): reactivating innocent s3_ok alone must succeed: {e}")
        });
        assert_eq!(reactivated_ok.garment.seams.len(), 3);

        let err_bad = authoring::apply(
            &t,
            Command::SetSeamsActive {
                seams: vec!["s2_bad".into()],
                active: true,
            },
        )
        .err()
        .expect("reactivating shifted-cycle s2_bad must fail");
        if ny == 1 {
            assert!(
                err_bad.contains("shifts a boundary onto itself"),
                "M1 (ny=1): unexpected error reactivating s2_bad: {err_bad}"
            );
        } else {
            assert!(
                err_bad.contains("shifts a boundary onto itself")
                    || err_bad.contains("unbounded refinement"),
                "M1 (ny=2): unexpected error reactivating s2_bad: {err_bad}"
            );
        }
    }
}

#[test]
fn co_refinement_eight_layer_sub_micrometre_cycle_with_mesh_vertices_passes_and_nine_fails() {
    // 8-panel closed cycle with ny=2 and 0.25 um mismatch on the closing seam:
    // the 0.125 um sliver straddling vertex 0.5 must NOT falsely trigger Rule 3 (> 8 layers).
    // Adding a 9th panel to the cycle must still be rejected by Rule 3.
    let len = 0.40;
    let mismatch = 0.25e-6 / len;
    let build_cycle = |count: usize| {
        let names: Vec<String> = (0..count).map(|i| format!("p{i}")).collect();
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .map(|id| (id.as_str(), 0.20, len, 1, 2))
            .collect();
        let mut t = multi_rect_template(&specs);
        for i in 0..count {
            let next = (i + 1) % count;
            let hi = if i + 1 == count { 1.0 - mismatch } else { 1.0 };
            t.seams.push(make_seam(
                &format!("c{i}"),
                rect_ref(&format!("p{i}"), Side::Right, [0.0, 1.0]),
                rect_ref(&format!("p{next}"), Side::Right, [0.0, hi]),
                true,
            ));
        }
        t
    };

    let cycle8 = build_cycle(8);
    let compiled8 = cycle8
        .compile()
        .expect("8-layer closed cycle with ny=2 and 0.25 um mismatch must compile");
    assert_eq!(
        compiled8
            .warnings
            .iter()
            .filter(|w| w.contains("Redundant seam cycle"))
            .count(),
        1,
        "expected single deduplicated redundant-cycle warning: {:?}",
        compiled8.warnings
    );
    let audit8 = audit_report(&cycle8).unwrap();
    assert!(audit8.valid);
    assert_eq!(audit8.warnings.len(), 1);
    assert_eq!(audit8.warnings[0].code, "redundant_seam_cycle");

    let cycle9 = build_cycle(9);
    let err9 = cycle9
        .compile()
        .expect_err("9-layer closed cycle must fail Rule 3");
    assert!(
        err9.contains("More than 8 layers"),
        "unexpected 9-layer cycle error: {err9}"
    );
    assert!(!audit_report(&cycle9).unwrap().valid);
}

#[test]
fn deactivated_panel_with_sewing_false_does_not_suppress_ownership_conflict() {
    // L2: a panel deactivated with sewing: false must NOT suppress fatal seam ownership conflicts
    // in either compile() or audit::report().
    let mut t = multi_rect_template(&[("host", 0.30, 0.40, 2, 4), ("partner", 0.30, 0.40, 2, 4)]);
    t.seams.push(make_seam(
        "s0",
        rect_ref("host", Side::Right, [0.0, 1.0]),
        rect_ref("partner", Side::Left, [0.0, 1.0]),
        false,
    ));
    t.seams.push(make_seam(
        "s1",
        rect_ref("host", Side::Right, [0.6, 1.0]),
        rect_ref("partner", Side::Left, [0.6, 1.0]),
        false,
    ));

    // Deactivate `partner` with sewing: false.
    let mut geom = t.clone();
    geom.seams.clear();
    let compiled = geom.compile().unwrap();
    let (deact, _) = authoring::prepare_deactivate_edit(
        &geom,
        &compiled,
        &compiled.initial_state,
        &["partner".to_string()],
        true,
        false,
    )
    .unwrap();
    assert_eq!(deact.template.deactivated_panels.len(), 1);
    assert!(!deact.template.deactivated_panels[0].sewing);
    t.deactivated_panels = deact.template.deactivated_panels;

    let err = t
        .compile()
        .expect_err("panel deactivated with sewing: false must NOT suppress ownership conflict");
    assert!(
        err.contains("Overlapping seam ownership"),
        "unexpected error for sewing: false panel: {err}"
    );

    let audit = audit_report(&t).unwrap();
    assert!(
        !audit.valid,
        "audit must remain valid=false when panel is deactivated with sewing: false"
    );
    assert!(
        audit
            .seams
            .iter()
            .all(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership")),
        "both conflicting seams must carry overlapping_ownership errors: {:?}",
        audit.seams
    );
    assert!(
        !audit
            .warnings
            .iter()
            .any(|w| w.code == "inactive_overlapping_ownership"),
        "sewing: false must not emit inactive_overlapping_ownership warning: {:?}",
        audit.warnings
    );
}

#[test]
fn co_refinement_multi_cycle_order_independence_by_construction() {
    // Verify order independence across ALL A/B side swap combinations plus 24 deterministic
    // random mixed permutations (panel order + seam order + A/B side flips) on the multi-cycle
    // constructions: Figure-8 (16 um), shared-loop with ease (0.90 mm, both spanning-tree and
    // already_present variants), and 3-loop hub (24 um). Every permutation must yield ONE
    // identical compile/audit outcome with exact compile/audit parity.
    let build_figure_8 = || {
        let mut t = multi_rect_template(&[
            ("H", 0.10, 0.10, 1, 1),
            ("A1", 0.10, 0.10, 1, 1),
            ("B1", 0.10, 0.10, 1, 1),
            ("A2", 0.10, 0.10, 1, 1),
            ("B2", 0.10, 0.10, 1, 1),
        ]);
        t.seams.push(make_seam(
            "s1",
            rect_ref("H", Side::Right, [0.0, 1.0]),
            rect_ref("A1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s2",
            rect_ref("A1", Side::Right, [0.0, 1.0]),
            rect_ref("B1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s3",
            rect_ref("B1", Side::Right, [0.0, 1.0 - 8e-5]),
            rect_ref("H", Side::Right, [8e-5, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s4",
            rect_ref("H", Side::Right, [0.0, 1.0]),
            rect_ref("A2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s5",
            rect_ref("A2", Side::Right, [0.0, 1.0]),
            rect_ref("B2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s6",
            rect_ref("B2", Side::Right, [8e-5, 1.0]),
            rect_ref("H", Side::Right, [0.0, 1.0 - 8e-5]),
            true,
        ));
        t
    };

    let build_shared_loop_900um = || {
        let mut t = multi_rect_template(&[
            ("E0", 0.02, 0.01, 1, 1),
            ("E1", 0.02, 0.01, 1, 1),
            ("E2", 0.02, 0.01, 1, 1),
            ("L1", 0.10, 1.00, 1, 1),
            ("L2", 0.10, 1.00, 1, 1),
        ]);
        t.seams.push(make_seam(
            "c01",
            rect_ref("E0", Side::Right, [0.0, 1.0]),
            rect_ref("E1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c12",
            rect_ref("E1", Side::Right, [0.0, 1.0]),
            rect_ref("E2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c20",
            rect_ref("E2", Side::Right, [0.0, 1.0 - 0.0009]),
            rect_ref("E0", Side::Right, [0.0009, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s_e0_l1",
            rect_ref("E0", Side::Right, [0.0, 1.0]),
            rect_ref("L1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s_l1_l2",
            rect_ref("L1", Side::Right, [0.0, 1.0]),
            rect_ref("L2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s_l2_e1",
            rect_ref("L2", Side::Right, [0.0, 1.0]),
            rect_ref("E1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t
    };

    let build_shared_loop_already_present = || {
        let mut t = multi_rect_template(&[
            ("E0", 0.02, 0.01, 1, 1),
            ("M", 0.02, 0.01, 1, 1),
            ("E1", 0.02, 0.01, 1, 1),
            ("E2", 0.02, 0.01, 1, 1),
            ("L1", 0.10, 1.00, 1, 1),
        ]);
        t.seams.push(make_seam(
            "s_e0_m",
            rect_ref("E0", Side::Right, [0.0, 1.0]),
            rect_ref("M", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s_m_e1",
            rect_ref("M", Side::Right, [0.0, 1.0]),
            rect_ref("E1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s_e0_l1",
            rect_ref("E0", Side::Right, [0.0, 1.0]),
            rect_ref("L1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s_l1_e1",
            rect_ref("L1", Side::Right, [0.0, 1.0]),
            rect_ref("E1", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c12",
            rect_ref("E1", Side::Right, [0.0, 1.0]),
            rect_ref("E2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "c20",
            rect_ref("E2", Side::Right, [0.0, 1.0 - 0.0009]),
            rect_ref("E0", Side::Right, [0.0009, 1.0]),
            true,
        ));
        t
    };

    let build_three_loop_24um = || {
        let mut t = multi_rect_template(&[
            ("H", 0.10, 0.10, 1, 1),
            ("A1", 0.10, 0.10, 1, 1),
            ("B1", 0.10, 0.10, 1, 1),
            ("A2", 0.10, 0.10, 1, 1),
            ("B2", 0.10, 0.10, 1, 1),
            ("A3", 0.10, 0.10, 1, 1),
            ("B3", 0.10, 0.10, 1, 1),
        ]);
        for i in 1..=3 {
            let a = format!("A{i}");
            let b = format!("B{i}");
            t.seams.push(make_seam(
                &format!("l{i}_1"),
                rect_ref("H", Side::Right, [0.0, 1.0]),
                rect_ref(&a, Side::Right, [0.0, 1.0]),
                true,
            ));
            t.seams.push(make_seam(
                &format!("l{i}_2"),
                rect_ref(&a, Side::Right, [0.0, 1.0]),
                rect_ref(&b, Side::Right, [0.0, 1.0]),
                true,
            ));
            t.seams.push(make_seam(
                &format!("l{i}_3"),
                rect_ref(&b, Side::Right, [0.0, 1.0 - 8e-5]),
                rect_ref("H", Side::Right, [8e-5, 1.0]),
                true,
            ));
        }
        t
    };

    let mut rng: u64 = 0x5EED_C0DE_A201_7777;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    let cases: [(&str, GarmentTemplate); 4] = [
        ("figure8_16um", build_figure_8()),
        ("shared_loop_900um", build_shared_loop_900um()),
        (
            "shared_loop_900um_already_present",
            build_shared_loop_already_present(),
        ),
        ("three_loop_24um", build_three_loop_24um()),
    ];

    for (name, base) in &cases {
        let base_kind = classify_compile(base.compile());
        let base_audit = audit_report(base).unwrap();
        assert_eq!(
            base_kind == CompileOutcomeKind::Ok,
            base_audit.valid,
            "{name}: baseline compile/audit parity violated"
        );

        // 1. Exhaustive A/B side swap combinations (all 2^|seams| masks).
        let n_seams = base.seams.len();
        let total_masks = 1usize << n_seams;
        for mask in 0..total_masks {
            let mut variant = base.clone();
            for (idx, seam) in variant.seams.iter_mut().enumerate() {
                if (mask & (1usize << idx)) != 0 {
                    flip_seam_sides(seam);
                }
            }
            let kind = classify_compile(variant.compile());
            assert_eq!(
                kind, base_kind,
                "{name} (A/B mask {mask:#b}): outcome flipped from {base_kind:?} to {kind:?}"
            );
            let audit = audit_report(&variant).unwrap();
            assert_eq!(
                audit.valid, base_audit.valid,
                "{name} (A/B mask {mask:#b}): audit.valid flipped"
            );
        }

        // 2. 24 deterministic random mixed permutations of panels, seams, and A/B sides.
        for trial in 0..24 {
            let mut variant = base.clone();
            for i in (1..variant.panels.len()).rev() {
                let j = (next_u64() as usize) % (i + 1);
                variant.panels.swap(i, j);
            }
            for i in (1..variant.seams.len()).rev() {
                let j = (next_u64() as usize) % (i + 1);
                variant.seams.swap(i, j);
            }
            for seam in &mut variant.seams {
                if (next_u64() & 1) == 1 {
                    flip_seam_sides(seam);
                }
            }
            let kind = classify_compile(variant.compile());
            assert_eq!(
                kind, base_kind,
                "{name} (mixed trial {trial}): outcome flipped from {base_kind:?} to {kind:?}"
            );
            let audit = audit_report(&variant).unwrap();
            assert_eq!(
                audit.valid, base_audit.valid,
                "{name} (mixed trial {trial}): audit.valid flipped"
            );
        }
    }
}

#[test]
fn alternating_zipper_sub_micrometre_overlap_emits_zero_redundant_cycle_warnings() {
    // M1: alternating zipper with 0.20 um rounding overlap at the switch point must compile
    // cleanly and emit ZERO redundant_seam_cycle warnings in both compile() and audit::report(),
    // while a real redundant 3-seam cycle still emits exactly one warning.
    for (label, l_facing) in [("eased_125mm", 0.125), ("equal_120mm", 0.120)] {
        let l_shell = 0.120;
        let z1 = 0.5;
        let half_overlap = 0.10e-6 / l_shell;
        let mut t = multi_rect_template(&[
            ("shell", 0.10, l_shell, 2, 2),
            ("facing", 0.10, l_facing, 2, 2),
            ("zipper", 0.04, l_shell, 1, 2),
        ]);
        t.seams.push(make_seam(
            "shell-facing",
            rect_ref("shell", Side::Right, [0.0, 1.0]),
            rect_ref("facing", Side::Left, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-0",
            rect_ref("zipper", Side::Right, [0.0, z1 + half_overlap]),
            rect_ref("shell", Side::Right, [0.0, z1 + half_overlap]),
            true,
        ));
        t.seams.push(make_seam(
            "zip-1",
            rect_ref("zipper", Side::Right, [z1 - half_overlap, 1.0]),
            rect_ref("facing", Side::Left, [z1 - half_overlap, 1.0]),
            true,
        ));

        let compiled = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: alternating zipper must compile: {e}"));
        let cycle_warnings: Vec<_> = compiled
            .warnings
            .iter()
            .filter(|w| w.contains("Redundant seam cycle"))
            .collect();
        assert!(
            cycle_warnings.is_empty(),
            "{label}: 0.20 um switch-point overlap must emit zero redundant-cycle warnings, got {cycle_warnings:?}"
        );
        if (l_facing - l_shell).abs() < 1e-12 {
            assert!(
                compiled.warnings.is_empty(),
                "{label}: equal-length alternating zipper must emit zero warnings, got {:?}",
                compiled.warnings
            );
        }

        let audit = audit_report(&t).unwrap();
        assert!(audit.valid, "{label}: audit must be valid");
        assert!(
            audit.warnings.is_empty(),
            "{label}: audit must emit zero warnings on 0.20 um switch-point overlap, got {:?}",
            audit.warnings
        );
    }

    // Control: a genuine redundant 3-seam cycle still emits exactly ONE warning in both.
    let mut cycle = multi_rect_template(&[
        ("H", 0.10, 0.20, 2, 2),
        ("A", 0.10, 0.20, 2, 2),
        ("B", 0.10, 0.20, 2, 2),
    ]);
    cycle.seams.push(make_seam(
        "s_ha",
        rect_ref("H", Side::Right, [0.0, 1.0]),
        rect_ref("A", Side::Left, [0.0, 1.0]),
        false,
    ));
    cycle.seams.push(make_seam(
        "s_hb",
        rect_ref("H", Side::Right, [0.0, 1.0]),
        rect_ref("B", Side::Left, [0.0, 1.0]),
        false,
    ));
    cycle.seams.push(make_seam(
        "s_ab",
        rect_ref("A", Side::Left, [0.0, 1.0]),
        rect_ref("B", Side::Left, [0.0, 1.0]),
        false,
    ));
    let compiled_cycle = cycle.compile().expect("real 3-seam cycle must compile");
    assert_eq!(
        compiled_cycle
            .warnings
            .iter()
            .filter(|w| w.contains("Redundant seam cycle"))
            .count(),
        1
    );
    let audit_cycle = audit_report(&cycle).unwrap();
    assert!(audit_cycle.valid);
    assert_eq!(audit_cycle.warnings.len(), 1);
    assert_eq!(audit_cycle.warnings[0].code, "redundant_seam_cycle");
}

#[test]
fn audit_m2_suppression_warnings_per_seam_and_per_deactivated_piece() {
    let deactivate_panels = |t: &GarmentTemplate, panels: &[&str]| -> GarmentTemplate {
        let mut geom = t.clone();
        geom.seams.clear();
        geom.inactive_seams.clear();
        let compiled = geom.compile().unwrap();
        let ids: Vec<String> = panels.iter().map(|s| (*s).to_string()).collect();
        let (deact, _) = authoring::prepare_deactivate_edit(
            &geom,
            &compiled,
            &compiled.initial_state,
            &ids,
            true,
            true,
        )
        .unwrap();
        let mut out = t.clone();
        out.deactivated_panels = deact.template.deactivated_panels;
        out
    };

    // Case 1: `s_self` is BOTH in `inactive_seams` AND on a deactivated piece `partner`
    // (`sewing: true`), with an intra-seam self-overlap (or conflicting if activated).
    // Approved meaning: per-seam trial validates `active + s_self` -> warns `s_self`;
    // reactivating `partner` alone does NOT activate `s_self` -> no panel warning for `partner`.
    {
        let mut t =
            multi_rect_template(&[("host", 0.20, 0.30, 2, 2), ("partner", 0.20, 0.30, 2, 2)]);
        let mut s_self = make_seam(
            "s_self",
            rect_ref("host", Side::Right, [0.0, 1.0]),
            rect_ref("partner", Side::Left, [0.0, 0.6]),
            true,
        );
        s_self
            .b_tail
            .push(rect_ref("partner", Side::Left, [0.4, 1.0]));
        t.seams.push(s_self);
        t.inactive_seams.insert("s_self".into());
        let t = deactivate_panels(&t, &["partner"]);

        t.compile().expect("suppressed s_self must compile");
        let audit = audit_report(&t).unwrap();
        assert!(audit.valid);
        let warns: Vec<_> = audit
            .warnings
            .iter()
            .filter(|w| w.code == "inactive_overlapping_ownership")
            .collect();
        assert_eq!(
            warns.len(),
            1,
            "s_self must get exactly 1 per-seam warning (and no piece warning), got {warns:?}"
        );
        assert!(warns[0].message.contains("s_self"));
    }

    // Case 2: `s_two` spans TWO deactivated pieces `P1` and `P2` (`sewing: true`) and conflicts
    // if it became active (self-overlapping on P1). Per-seam trial warns `s_two`; neither P1 nor
    // P2 gets a single-piece warning because reactivating either alone leaves `s_two` suppressed.
    {
        let mut t = multi_rect_template(&[("P1", 0.20, 0.30, 2, 2), ("P2", 0.20, 0.30, 2, 2)]);
        let mut s_two = make_seam(
            "s_two",
            rect_ref("P1", Side::Right, [0.0, 0.7]),
            rect_ref("P2", Side::Left, [0.0, 1.0]),
            true,
        );
        s_two.a_tail.push(rect_ref("P1", Side::Right, [0.3, 1.0]));
        t.seams.push(s_two);
        let t = deactivate_panels(&t, &["P1", "P2"]);

        t.compile().expect("suppressed s_two must compile");
        let audit = audit_report(&t).unwrap();
        assert!(audit.valid);
        let warns: Vec<_> = audit
            .warnings
            .iter()
            .filter(|w| w.code == "inactive_overlapping_ownership")
            .collect();
        assert_eq!(
            warns.len(),
            1,
            "s_two must get exactly 1 per-seam warning (and no piece warnings), got {warns:?}"
        );
        assert!(warns[0].message.contains("s_two"));
    }

    // Case 3: Deactivated piece `C` (`sewing: true`) holds a shifted cycle (`s1` + `s2_bad`)
    // AND an innocent valid seam `s3_ok: C[0.2, 0.4] <-> D[0, 1]` sharing the same component.
    // `s3_ok` must NOT get a per-seam warning; the single deactivated-piece warning must name `C`.
    {
        let mut t = multi_rect_template(&[
            ("A", 0.20, 0.30, 1, 1),
            ("B", 0.20, 0.30, 1, 1),
            ("C", 0.20, 0.30, 1, 1),
            ("D", 0.20, 0.30, 1, 1),
        ]);
        t.seams.push(make_seam(
            "s_ab",
            rect_ref("A", Side::Right, [0.0, 1.0]),
            rect_ref("B", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s1",
            rect_ref("B", Side::Right, [0.0, 1.0]),
            rect_ref("C", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s2_bad",
            rect_ref("C", Side::Right, [0.0, 0.9]),
            rect_ref("A", Side::Right, [0.1, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "s3_ok",
            rect_ref("C", Side::Right, [0.2, 0.4]),
            rect_ref("D", Side::Left, [0.0, 1.0]),
            true,
        ));
        let t = deactivate_panels(&t, &["C"]);

        let compiled = t.compile().expect("deactivated C must compile");
        let audit = audit_report(&t).unwrap();
        assert!(audit.valid);
        let warns: Vec<_> = audit
            .warnings
            .iter()
            .filter(|w| w.code == "inactive_overlapping_ownership")
            .collect();
        assert!(
            !warns.iter().any(|w| w.message.contains("s3_ok")),
            "innocent seam s3_ok must never receive a per-seam warning: {warns:?}"
        );
        assert!(
            !warns.iter().any(|w| w.message.contains("s1")),
            "s1 alone does not conflict and must not receive a per-seam warning: {warns:?}"
        );
        assert!(
            !warns.iter().any(|w| w.message.contains("s2_bad")),
            "s2_bad alone does not conflict and must not receive a per-seam warning: {warns:?}"
        );
        assert_eq!(
            warns.len(),
            1,
            "expected exactly 1 deactivated-panel warning naming C, got {warns:?}"
        );
        assert!(
            warns[0].message.contains("panel C"),
            "deactivated-panel warning must name panel C, got {:?}",
            warns[0]
        );
        assert!(
            authoring::prepare_deactivate_edit(
                &t,
                &compiled,
                &compiled.initial_state,
                &["C".to_string()],
                false,
                false,
            )
            .is_err(),
            "reactivating C must still fail transactionally"
        );
    }

    // Case 4: Two pieces `host` and `partner` deactivated together (`sewing: true`) with
    // duplicate seams `s0, s1: host <-> partner`. Documented limit: neither single-seam nor
    // single-piece reactivation fails, so 0 warnings are emitted, while reactivating both
    // pieces together still fails transactionally.
    {
        let mut t =
            multi_rect_template(&[("host", 0.30, 0.40, 2, 2), ("partner", 0.30, 0.40, 2, 2)]);
        t.seams.push(make_seam(
            "s0",
            rect_ref("host", Side::Right, [0.0, 1.0]),
            rect_ref("partner", Side::Left, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s1",
            rect_ref("host", Side::Right, [0.6, 1.0]),
            rect_ref("partner", Side::Left, [0.6, 1.0]),
            false,
        ));
        let t = deactivate_panels(&t, &["host", "partner"]);

        let compiled = t.compile().expect("doubly deactivated pair must compile");
        let audit = audit_report(&t).unwrap();
        assert!(audit.valid);
        assert!(
            audit.warnings.is_empty(),
            "two pieces deactivated together is a documented limit (0 warnings), got {:?}",
            audit.warnings
        );
        assert!(
            authoring::prepare_deactivate_edit(
                &t,
                &compiled,
                &compiled.initial_state,
                &["host".to_string(), "partner".to_string()],
                false,
                false,
            )
            .is_err(),
            "reactivating both host and partner together must fail transactionally"
        );
    }
}

// ---------------------------------------------------------------------------
// Step 2: Part (b) 1D exclusions, unified 0D+1D PointKey UF, weld_pairs,
// physics suite (§5.1–§5.5), and hostile constructions (hostile-v029-a2.md)
// ---------------------------------------------------------------------------

type SemanticVertex = (String, usize);

fn semantic_vertex(garment: &CompiledGarment, v: usize) -> SemanticVertex {
    for p in &garment.panels {
        if p.vertices.contains(&v) {
            return (p.id.clone(), v - p.vertices.start);
        }
    }
    panic!("vertex {v} does not belong to any panel");
}

fn semantic_pairs(
    garment: &CompiledGarment,
    pairs: impl IntoIterator<Item = [usize; 2]>,
) -> BTreeSet<[SemanticVertex; 2]> {
    pairs
        .into_iter()
        .map(|[u, w]| {
            let su = semantic_vertex(garment, u);
            let sw = semantic_vertex(garment, w);
            if su <= sw { [su, sw] } else { [sw, su] }
        })
        .collect()
}

fn assert_global_exclusion_invariants(label: &str, garment: &CompiledGarment) {
    let n = garment.mesh.uv.len();
    let mut tri_edges: BTreeSet<[usize; 2]> = BTreeSet::new();
    for t in &garment.mesh.triangles {
        let [a, b, c] = t.vertices;
        tri_edges.insert([a.min(b), a.max(b)]);
        tri_edges.insert([b.min(c), b.max(c)]);
        tri_edges.insert([a.min(c), a.max(c)]);
    }
    for &[u, w] in &garment.extra_seam_exclusions {
        assert!(
            u < w && w < n,
            "{label}: invalid extra pair [{u}, {w}] (n={n})"
        );
        assert!(
            !tri_edges.contains(&[u, w]),
            "{label}: same-triangle edge [{u}, {w}] leaked into extra_seam_exclusions"
        );
    }
    for w in garment.extra_seam_exclusions.windows(2) {
        assert!(
            w[0] < w[1],
            "{label}: extra_seam_exclusions not strictly ascending: {:?} vs {:?}",
            w[0],
            w[1]
        );
    }
    let all: Vec<[usize; 2]> = garment.contact_exclusions().collect();
    for &[u, w] in &all {
        assert!(
            u < w && w < n,
            "{label}: invalid contact pair [{u}, {w}] (n={n})"
        );
    }
    for w in all.windows(2) {
        assert!(
            w[0] < w[1],
            "{label}: contact_exclusions not strictly ascending: {:?} vs {:?}",
            w[0],
            w[1]
        );
    }
}

fn flip_seam_sides_with_notches(spec: &mut SeamSpec) {
    std::mem::swap(&mut spec.a, &mut spec.b);
    std::mem::swap(&mut spec.a_tail, &mut spec.b_tail);
    if !spec.notches.is_empty() {
        if spec.reverse_b {
            spec.notches = spec
                .notches
                .iter()
                .rev()
                .map(|&[s, t]| [1.0 - t, 1.0 - s])
                .collect();
        } else {
            spec.notches = spec.notches.iter().map(|&[s, t]| [t, s]).collect();
        }
    }
}

fn eval_guide_side(garment: &CompiledGarment, side: [(usize, f64); 2]) -> (String, DVec2) {
    let p_id = semantic_vertex(garment, side[0].0).0;
    let uv = garment.mesh.uv[side[0].0] * side[0].1 + garment.mesh.uv[side[1].0] * side[1].1;
    (p_id, uv)
}

fn semantic_weld_points(
    garment: &CompiledGarment,
    guides: &[StitchGuide],
) -> Vec<[(String, DVec2); 2]> {
    let mut out: Vec<[(String, DVec2); 2]> = guides
        .iter()
        .map(|g| {
            let p0 = eval_guide_side(garment, g[0]);
            let p1 = eval_guide_side(garment, g[1]);
            if (p0.0.as_str(), p0.1.x.to_bits(), p0.1.y.to_bits())
                <= (p1.0.as_str(), p1.1.x.to_bits(), p1.1.y.to_bits())
            {
                [p0, p1]
            } else {
                [p1, p0]
            }
        })
        .collect();
    out.sort_by(|a, b| {
        a[0].0
            .cmp(&b[0].0)
            .then_with(|| a[0].1.x.total_cmp(&b[0].1.x))
            .then_with(|| a[0].1.y.total_cmp(&b[0].1.y))
            .then_with(|| a[1].0.cmp(&b[1].0))
            .then_with(|| a[1].1.x.total_cmp(&b[1].1.x))
            .then_with(|| a[1].1.y.total_cmp(&b[1].1.y))
    });
    out
}

fn assert_semantic_weld_equal(
    label: &str,
    a: &[[(String, DVec2); 2]],
    b: &[[(String, DVec2); 2]],
    tol: f64,
) {
    assert_eq!(a.len(), b.len(), "{label}: weld_pairs count mismatch");
    for (idx, (pa, pb)) in a.iter().zip(b).enumerate() {
        for side in 0..2 {
            assert_eq!(
                pa[side].0, pb[side].0,
                "{label}: weld_pairs[{idx}][{side}] panel mismatch"
            );
            assert!(
                pa[side].1.distance(pb[side].1) <= tol,
                "{label}: weld_pairs[{idx}][{side}] uv mismatch: {:?} vs {:?}",
                pa[side].1,
                pb[side].1
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn make_placed_rect_panel(
    id: &str,
    fabric: &str,
    width: f64,
    height: f64,
    nx: usize,
    ny: usize,
    translation: DVec3,
    rotation_degrees: DVec3,
    pins: Vec<Corner>,
) -> Panel {
    Panel {
        id: id.into(),
        name: id.into(),
        fabric: fabric.into(),
        pattern: Pattern {
            width,
            height,
            nx,
            ny,
        },
        polygon: None,
        grain_degrees: 0.0,
        placement: Placement {
            translation,
            rotation_degrees,
        },
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins,
        pin_points: vec![],
        cutting: Default::default(),
    }
}

fn panel_range(garment: &CompiledGarment, id: &str) -> std::ops::Range<usize> {
    garment
        .panels
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("missing panel {id}"))
        .vertices
        .clone()
}

fn install_legacy_world(garment: &CompiledGarment, solver: &mut VbdSolver, x: &[DVec3]) {
    let n = garment.mesh.uv.len();
    let faces: Vec<[usize; 3]> = garment.mesh.triangles.iter().map(|t| t.vertices).collect();
    let legacy = legacy_contact_exclusions(garment);
    let mut world = OgcWorld::new(x, faces, n, legacy).unwrap();
    world.set_inert(garment.inert.clone()).unwrap();
    world.directional_bounds = solver.world.directional_bounds;
    solver.world = world;
}

fn has_exact_vertex_pair(guides: &[StitchGuide], va: usize, vb: usize) -> bool {
    let eval_vertex = |side: [(usize, f64); 2]| -> Option<usize> {
        if (side[0].1 - 1.0).abs() <= 1e-12 && side[1].1.abs() <= 1e-12 {
            Some(side[0].0)
        } else if (side[1].1 - 1.0).abs() <= 1e-12 && side[0].1.abs() <= 1e-12 {
            Some(side[1].0)
        } else {
            None
        }
    };
    guides
        .iter()
        .any(|g| eval_vertex(g[0]) == Some(va) && eval_vertex(g[1]) == Some(vb))
}

#[test]
fn hostile_01_full_permutation_invariance_asymmetric_4_panel_stack() {
    // Hostile Construction 1: asymmetric 4-panel eased partial stack across all 8 A/B swaps
    // plus 24 deterministic mixed (panels, seams, A/B) permutations.
    let mut base = base_v2_template();
    let fabric = base.fabrics[0].id.clone();
    base.panels = vec![
        make_placed_rect_panel(
            "H",
            &fabric,
            0.20,
            0.30,
            2,
            5,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "A",
            &fabric,
            0.20,
            0.36,
            2,
            6,
            DVec3::new(0.0, 1.0, 0.004),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "B",
            &fabric,
            0.20,
            0.21,
            2,
            4,
            DVec3::new(0.0, 0.955, -0.004),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "C",
            &fabric,
            0.20,
            0.105,
            2,
            3,
            DVec3::new(0.0, 0.9025, -0.008),
            DVec3::ZERO,
            vec![],
        ),
    ];
    base.seams = vec![
        SeamSpec {
            id: "s_ha".into(),
            a: rect_ref("H", Side::Right, [0.0, 1.0]),
            b: rect_ref("A", Side::Left, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![[0.4, 0.5]],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        },
        SeamSpec {
            id: "s_hb".into(),
            a: rect_ref("H", Side::Right, [0.15, 0.85]),
            b: rect_ref("B", Side::Left, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        },
        SeamSpec {
            id: "s_bc".into(),
            a: rect_ref("B", Side::Left, [0.25, 0.75]),
            b: rect_ref("C", Side::Left, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        },
    ];

    let base_compiled = base
        .compile()
        .expect("Construction 1 baseline must compile");
    assert_global_exclusion_invariants("hostile_01_base", &base_compiled);
    let base_audit = audit_report(&base).unwrap();
    assert!(base_audit.valid);
    assert!(base_audit.warnings.is_empty());
    assert!(
        base_compiled
            .warnings
            .iter()
            .all(|w| w.contains("unequal total or notch-interval lengths")),
        "acyclic stack must emit only expected ease warnings: {:?}",
        base_compiled.warnings
    );

    let base_contact = semantic_pairs(&base_compiled, base_compiled.contact_exclusions());
    let base_extra = semantic_pairs(
        &base_compiled,
        base_compiled.extra_seam_exclusions.iter().copied(),
    );

    // Depth-3 (A.Left, C.Left) pairs present on 4-layer overlap H.Right[0.325, 0.675],
    // and zero (A.Left, C.Left) pairs outside H.Right[0.15, 0.85] (A.Left top/bottom corners).
    let a_range = panel_range(&base_compiled, "A");
    let c_range = panel_range(&base_compiled, "C");
    let ac_pairs: Vec<[usize; 2]> = base_compiled
        .extra_seam_exclusions
        .iter()
        .copied()
        .filter(|&[u, w]| {
            (a_range.contains(&u) && c_range.contains(&w))
                || (c_range.contains(&u) && a_range.contains(&w))
        })
        .collect();
    assert!(
        !ac_pairs.is_empty(),
        "expected depth-3 (A.Left, C.Left) pairs in extra_seam_exclusions"
    );
    for [u, w] in &ac_pairs {
        let a_v = if a_range.contains(u) { *u } else { *w };
        let a_y = base_compiled.mesh.uv[a_v].y;
        // A.Left runs y=0.36 -> 0 (reversed by reverse_b), so y=0 corresponds to H=0, y=0.36 to H=1.
        // Outside H[0.15, 0.85]: A's endpoints y=0.0 and y=0.36 must not pair with C.
        assert!(
            a_y > 1e-6 && a_y < 0.36 - 1e-6,
            "A endpoint uv.y={a_y} outside [0.15, 0.85] must not pair with C"
        );
    }

    // Check baseline weld_pairs structure.
    let mut base_weld: BTreeMap<String, Vec<[(String, DVec2); 2]>> = BTreeMap::new();
    for s in &base_compiled.seams {
        assert!(
            s.weld_pairs.is_some(),
            "seam {} must have weld_pairs == Some(...)",
            s.id
        );
        if s.id == "s_hb" || s.id == "s_bc" {
            assert!(
                s.weld_pairs().is_empty(),
                "seam {} must have empty weld_pairs",
                s.id
            );
        } else if s.id == "s_ha" {
            assert!(
                !s.weld_pairs().is_empty(),
                "s_ha must weld [0, 0.15] and [0.85, 1.0]"
            );
            // Every welded point on H.Right must lie in [0, 0.15] or [0.85, 1.0] (y in [0, 0.045] or [0.255, 0.30]).
            for g in s.weld_pairs() {
                let (pid, uv) = eval_guide_side(&base_compiled, g[0]);
                assert_eq!(pid, "H");
                let frac = uv.y / 0.30;
                assert!(
                    frac <= 0.15 + 1e-9 || frac >= 0.85 - 1e-9,
                    "s_ha weld_pairs leaked into 3-layer (0.15, 0.85) at frac={frac}"
                );
            }
        }
        base_weld.insert(
            s.id.clone(),
            semantic_weld_points(&base_compiled, s.weld_pairs()),
        );
    }

    let check_variant = |label: &str, t: &GarmentTemplate| {
        let comp = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}"));
        assert_global_exclusion_invariants(label, &comp);
        let aud = audit_report(t).unwrap();
        assert!(aud.valid, "{label}: audit invalid");
        assert!(
            aud.warnings.is_empty(),
            "{label}: unexpected audit warnings"
        );
        assert!(
            !comp
                .warnings
                .iter()
                .any(|w| w.contains("Redundant seam cycle")),
            "{label}: unexpected redundant-cycle warning"
        );
        assert_eq!(
            semantic_pairs(&comp, comp.contact_exclusions()),
            base_contact,
            "{label}: contact_exclusions changed under permutation"
        );
        assert_eq!(
            semantic_pairs(&comp, comp.extra_seam_exclusions.iter().copied()),
            base_extra,
            "{label}: extra_seam_exclusions changed under permutation"
        );
        for s in &comp.seams {
            assert!(s.weld_pairs.is_some(), "{label}: {} weld_pairs None", s.id);
            let got = semantic_weld_points(&comp, s.weld_pairs());
            assert_semantic_weld_equal(
                &format!("{label}::{}", s.id),
                &base_weld[&s.id],
                &got,
                1e-12,
            );
        }
    };

    // All 2^3 = 8 A/B side-swap combinations.
    for mask in 0..(1usize << 3) {
        let mut t = base.clone();
        for (idx, s) in t.seams.iter_mut().enumerate() {
            if (mask & (1usize << idx)) != 0 {
                flip_seam_sides_with_notches(s);
            }
        }
        check_variant(&format!("ab_mask_{mask}"), &t);
    }

    // 24 deterministic mixed permutations.
    let mut rng: u64 = 0x5EED_0029_A201;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for trial in 0..24 {
        let mut t = base.clone();
        for i in (1..t.panels.len()).rev() {
            let j = (next_u64() as usize) % (i + 1);
            t.panels.swap(i, j);
        }
        for i in (1..t.seams.len()).rev() {
            let j = (next_u64() as usize) % (i + 1);
            t.seams.swap(i, j);
        }
        for s in &mut t.seams {
            if (next_u64() & 1) == 1 {
                flip_seam_sides_with_notches(s);
            }
        }
        check_variant(&format!("mixed_{trial}"), &t);
    }
}

#[test]
fn hostile_02_03_multi_cycle_full_output_invariance_and_single_cycle_controls() {
    // Hostile Constructions 2 & 3: verify that when multi-cycle variants compile Ok,
    // semantic contact_exclusions(), weld_pairs(), and warnings are ALSO 100% invariant
    // across permutations, and verify 50 um / 1.0 mm single-cycle controls unconditionally fail.
    let build_2a = || {
        let mut t = multi_rect_template(&[
            ("E0", 0.02, 0.01, 1, 1),
            ("E1", 0.02, 0.01, 1, 1),
            ("E2", 0.02, 0.01, 1, 1),
            ("L1", 0.10, 1.00, 1, 1),
            ("L2", 0.10, 1.00, 1, 1),
        ]);
        for (id, a, b, ra, rb) in [
            ("c01", "E0", "E1", [0.0, 1.0], [0.0, 1.0]),
            ("c12", "E1", "E2", [0.0, 1.0], [0.0, 1.0]),
            ("c20", "E2", "E0", [0.0, 0.9991], [0.0009, 1.0]),
            ("s_e0_l1", "E0", "L1", [0.0, 1.0], [0.0, 1.0]),
            ("s_l1_l2", "L1", "L2", [0.0, 1.0], [0.0, 1.0]),
            ("s_l2_e1", "L2", "E1", [0.0, 1.0], [0.0, 1.0]),
        ] {
            t.seams.push(make_seam(
                id,
                rect_ref(a, Side::Right, ra),
                rect_ref(b, Side::Right, rb),
                true,
            ));
        }
        t
    };

    let build_3a = || {
        let mut t = multi_rect_template(&[
            ("H", 0.10, 0.10, 1, 1),
            ("A1", 0.10, 0.10, 1, 1),
            ("B1", 0.10, 0.10, 1, 1),
            ("A2", 0.10, 0.10, 1, 1),
            ("B2", 0.10, 0.10, 1, 1),
        ]);
        for (id, a, b, ra, rb) in [
            ("s1", "H", "A1", [0.0, 1.0], [0.0, 1.0]),
            ("s2", "A1", "B1", [0.0, 1.0], [0.0, 1.0]),
            ("s3", "B1", "H", [0.0, 1.0 - 8e-5], [8e-5, 1.0]),
            ("s4", "H", "A2", [0.0, 1.0], [0.0, 1.0]),
            ("s5", "A2", "B2", [0.0, 1.0], [0.0, 1.0]),
            ("s6", "B2", "H", [8e-5, 1.0], [0.0, 1.0 - 8e-5]),
        ] {
            t.seams.push(make_seam(
                id,
                rect_ref(a, Side::Right, ra),
                rect_ref(b, Side::Right, rb),
                true,
            ));
        }
        t
    };

    let mut rng: u64 = 0x5EED_0029_A202;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    for (name, base) in [("2a_900um", build_2a()), ("3a_fig8", build_3a())] {
        let base_res = base.compile();
        let base_ok = base_res.is_ok();
        let base_audit = audit_report(&base).unwrap();
        assert_eq!(base_ok, base_audit.valid);
        let base_sig = base_res.ok().map(|g| {
            let ex = semantic_pairs(&g, g.contact_exclusions());
            let wp: BTreeMap<String, Vec<[(String, DVec2); 2]>> = g
                .seams
                .iter()
                .map(|s| (s.id.clone(), semantic_weld_points(&g, s.weld_pairs())))
                .collect();
            let mut cw: Vec<String> = g
                .warnings
                .iter()
                .filter(|w| w.contains("Redundant seam cycle"))
                .cloned()
                .collect();
            cw.sort();
            (ex, wp, cw)
        });
        let mut base_aw: Vec<String> = base_audit
            .warnings
            .iter()
            .map(|w| format!("{}:{}", w.code, w.message))
            .collect();
        base_aw.sort();

        for trial in 0..16 {
            let mut t = base.clone();
            for i in (1..t.panels.len()).rev() {
                let j = (next_u64() as usize) % (i + 1);
                t.panels.swap(i, j);
            }
            for i in (1..t.seams.len()).rev() {
                let j = (next_u64() as usize) % (i + 1);
                t.seams.swap(i, j);
            }
            for s in &mut t.seams {
                if (next_u64() & 1) == 1 {
                    flip_seam_sides_with_notches(s);
                }
            }
            let res = t.compile();
            assert_eq!(res.is_ok(), base_ok, "{name} trial {trial}: Ok/Err flipped");
            let aud = audit_report(&t).unwrap();
            assert_eq!(aud.valid, base_ok);
            let mut aw: Vec<String> = aud
                .warnings
                .iter()
                .map(|w| format!("{}:{}", w.code, w.message))
                .collect();
            aw.sort();
            assert_eq!(aw, base_aw, "{name} trial {trial}: audit warnings differed");
            if let (Some((b_ex, b_wp, b_cw)), Ok(g)) = (&base_sig, res) {
                assert_global_exclusion_invariants(name, &g);
                assert_eq!(semantic_pairs(&g, g.contact_exclusions()), *b_ex);
                for s in &g.seams {
                    let got = semantic_weld_points(&g, s.weld_pairs());
                    assert_semantic_weld_equal(name, &b_wp[&s.id], &got, 1e-12);
                }
                let mut cw: Vec<String> = g
                    .warnings
                    .iter()
                    .filter(|w| w.contains("Redundant seam cycle"))
                    .cloned()
                    .collect();
                cw.sort();
                assert_eq!(cw, *b_cw);
            }
        }
    }

    // Variant 3c: 50 um and 1.0 mm single cycles unconditionally rejected under all 8 A/B swaps
    // and all 6 panel permutations.
    let perms3 = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for (label, shift_m) in [("single_50um", 50e-6), ("single_1mm", 1.0e-3)] {
        let delta = shift_m / 0.10;
        let mut base = multi_rect_template(&[
            ("E0", 0.10, 0.10, 1, 2),
            ("E1", 0.10, 0.10, 1, 2),
            ("E2", 0.10, 0.10, 1, 2),
        ]);
        base.seams.push(make_seam(
            "c01",
            rect_ref("E0", Side::Right, [0.0, 1.0 - delta]),
            rect_ref("E1", Side::Right, [delta, 1.0]),
            true,
        ));
        base.seams.push(make_seam(
            "c12",
            rect_ref("E1", Side::Right, [0.0, 1.0]),
            rect_ref("E2", Side::Right, [0.0, 1.0]),
            true,
        ));
        base.seams.push(make_seam(
            "c20",
            rect_ref("E2", Side::Right, [0.0, 1.0]),
            rect_ref("E0", Side::Right, [0.0, 1.0]),
            true,
        ));
        for mask in 0..(1usize << 3) {
            for perm in &perms3 {
                let mut t = base.clone();
                t.panels = perm.iter().map(|&i| base.panels[i].clone()).collect();
                for (idx, s) in t.seams.iter_mut().enumerate() {
                    if (mask & (1usize << idx)) != 0 {
                        flip_seam_sides_with_notches(s);
                    }
                }
                let err = t
                    .compile()
                    .expect_err(&format!("{label} mask={mask} perm={perm:?} must fail"));
                assert!(
                    err.contains("Transitive seam cycle shifts a boundary onto itself"),
                    "{label}: unexpected error {err}"
                );
                let aud = audit_report(&t).unwrap();
                assert!(!aud.valid);
                assert!(
                    aud.seams
                        .iter()
                        .any(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership"))
                );
            }
        }
    }
}

#[test]
fn hostile_04_fine_mesh_redundant_cycle_dedup_and_seam_order_invariance() {
    // Hostile Construction 4b: genuine redundant 3-cycle over ny = 20 mesh edges emits
    // exact 1 deduplicated warning regardless of seam order.
    let mut base = multi_rect_template(&[
        ("H", 0.10, 0.40, 2, 20),
        ("A", 0.10, 0.40, 2, 20),
        ("B", 0.10, 0.40, 2, 20),
    ]);
    base.seams.push(make_seam(
        "s_ha",
        rect_ref("H", Side::Right, [0.0, 1.0]),
        rect_ref("A", Side::Right, [0.0, 1.0]),
        false,
    ));
    base.seams.push(make_seam(
        "s_hb",
        rect_ref("H", Side::Right, [0.0, 1.0]),
        rect_ref("B", Side::Right, [0.0, 1.0]),
        false,
    ));
    base.seams.push(make_seam(
        "s_ab",
        rect_ref("A", Side::Right, [0.0, 1.0]),
        rect_ref("B", Side::Right, [0.0, 1.0]),
        false,
    ));
    let expected =
        "Redundant seam cycle (s_ab, s_ha, s_hb) adds stiffness; star topology is recommended";
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let mut t = base.clone();
        t.seams = order.iter().map(|&i| base.seams[i].clone()).collect();
        let compiled = t.compile().unwrap();
        assert_global_exclusion_invariants("hostile_04b", &compiled);
        assert_eq!(compiled.warnings, vec![expected.to_string()]);
        let audit = audit_report(&t).unwrap();
        assert!(audit.valid);
        assert_eq!(audit.warnings.len(), 1);
        assert_eq!(audit.warnings[0].code, "redundant_seam_cycle");
        assert_eq!(audit.warnings[0].message, expected);
    }
}

#[test]
fn hostile_05_suppressed_seams_zero_emission_and_warning_attribution() {
    // Hostile Construction 5: suppressed seams emit zero CompiledSeams, zero exclusions,
    // zero fold hinges, and leave the active 2-layer seam with weld_pairs == None.
    let mut t = multi_rect_template(&[
        ("H", 0.20, 0.30, 2, 4),
        ("A", 0.20, 0.30, 2, 4),
        ("B", 0.20, 0.30, 2, 4),
    ]);
    t.seams.push(make_seam(
        "s_ha",
        rect_ref("H", Side::Right, [0.0, 1.0]),
        rect_ref("A", Side::Left, [0.0, 1.0]),
        false,
    ));
    t.seams.push(make_seam(
        "s_hb",
        rect_ref("H", Side::Right, [0.0, 1.0]),
        rect_ref("B", Side::Left, [0.0, 1.0]),
        false,
    ));
    t.seam_folds.insert(
        "s_hb".into(),
        SeamFold {
            angle: 120.0,
            strength: 1.0,
        },
    );
    let mut base_two = t.clone();
    base_two.seams.pop();
    base_two.seam_folds.clear();
    let compiled_two = base_two.compile().unwrap();

    // Suppress s_hb via inactive_seams.
    let mut t_inact = t.clone();
    t_inact.inactive_seams.insert("s_hb".into());
    let c_inact = t_inact.compile().unwrap();
    assert_eq!(c_inact.seams.len(), 1);
    assert!(c_inact.extra_seam_exclusions.is_empty());
    assert_eq!(c_inact.seams[0].weld_pairs, None);
    assert_eq!(c_inact.mesh.hinges.len(), compiled_two.mesh.hinges.len());
    assert_eq!(
        c_inact.contact_exclusions().collect::<BTreeSet<_>>(),
        compiled_two.contact_exclusions().collect::<BTreeSet<_>>()
    );

    // Suppress s_hb via deactivated_panels (sewing: true) on B.
    let mut geom = t.clone();
    geom.seams.clear();
    geom.seam_folds.clear();
    let cg = geom.compile().unwrap();
    let (deact, _) = authoring::prepare_deactivate_edit(
        &geom,
        &cg,
        &cg.initial_state,
        &["B".to_string()],
        true,
        true,
    )
    .unwrap();
    let mut t_deact = t.clone();
    t_deact.deactivated_panels = deact.template.deactivated_panels;
    let c_deact = t_deact.compile().unwrap();
    assert_eq!(c_deact.seams.len(), 1);
    assert!(c_deact.extra_seam_exclusions.is_empty());
    assert_eq!(c_deact.seams[0].weld_pairs, None);
    assert_eq!(c_deact.mesh.hinges.len(), compiled_two.mesh.hinges.len());

    // 5a variant where active + s_self genuinely conflicts: 8-layer active stack + doubly-suppressed
    // 9th seam s_self (both in inactive_seams AND touching deactivated panel P8 with sewing: true).
    let names: Vec<String> = (0..9).map(|i| format!("P{i}")).collect();
    let specs: Vec<(&str, f64, f64, usize, usize)> = names
        .iter()
        .map(|s| (s.as_str(), 0.20, 0.30, 1, 2))
        .collect();
    let mut t5a = multi_rect_template(&specs);
    for i in 1..9 {
        let sid = if i == 8 {
            "s_self".to_string()
        } else {
            format!("s_{i}")
        };
        t5a.seams.push(make_seam(
            &sid,
            rect_ref("P0", Side::Right, [0.0, 1.0]),
            rect_ref(&format!("P{i}"), Side::Left, [0.0, 1.0]),
            false,
        ));
    }
    let mut geom5a = t5a.clone();
    geom5a.seams.clear();
    let cg5a = geom5a.compile().unwrap();
    let (d5a, _) = authoring::prepare_deactivate_edit(
        &geom5a,
        &cg5a,
        &cg5a.initial_state,
        &["P8".to_string()],
        true,
        true,
    )
    .unwrap();
    t5a.deactivated_panels = d5a.template.deactivated_panels;
    t5a.inactive_seams.insert("s_self".into());
    t5a.compile()
        .expect("doubly suppressed 9th seam must compile");
    let aud5a = audit_report(&t5a).unwrap();
    assert!(aud5a.valid);
    assert_eq!(aud5a.warnings.len(), 1);
    assert_eq!(aud5a.warnings[0].code, "inactive_overlapping_ownership");
    assert!(aud5a.warnings[0].message.contains("s_self"));

    // 5e: 9-layer star with P8 deactivated with sewing: false MUST fail.
    let (d5e, _) = authoring::prepare_deactivate_edit(
        &geom5a,
        &cg5a,
        &cg5a.initial_state,
        &["P8".to_string()],
        true,
        false,
    )
    .unwrap();
    let mut t5e = t5a.clone();
    t5e.inactive_seams.clear();
    t5e.deactivated_panels = d5e.template.deactivated_panels;
    assert!(t5e.compile().is_err());
    assert!(!audit_report(&t5e).unwrap().valid);
}

#[test]
fn hostile_06_alternating_zipper_4_intervals_closes_from_separated_panels() {
    // Hostile Construction 6 / Owner's flagship alternating zipper:
    // S (shell, 0.24x0.12, 6x3), F (facing, 0.25x0.12, 5x3), Z (zipper tape, 0.24x0.04, 8x1)
    // placed at z = 0, +2.5 mm, -2.5 mm (< 6 mm contact query distance from step 0),
    // 4 alternating intervals with 0.1-0.3 um switch-point rounding near mesh vertices.
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    t.panels = vec![
        make_placed_rect_panel(
            "S",
            &fabric,
            0.24,
            0.12,
            6,
            3,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![Corner::BottomLeft, Corner::BottomRight],
        ),
        make_placed_rect_panel(
            "F",
            &fabric,
            0.25,
            0.12,
            5,
            3,
            DVec3::new(0.0, 1.0, 0.0025),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "Z",
            &fabric,
            0.24,
            0.04,
            8,
            1,
            DVec3::new(0.0, 1.0, -0.0025),
            DVec3::ZERO,
            vec![],
        ),
    ];

    let z1 = 1.0 / 6.0 + 9.9e-6 / 0.24;
    let z2 = 0.50;
    let z3 = 0.75;
    t.seams = vec![
        make_seam(
            "sf",
            rect_ref("S", Side::Top, [0.0, 1.0]),
            rect_ref("F", Side::Top, [0.0, 1.0]),
            true,
        ),
        make_seam(
            "z0_s",
            rect_ref("Z", Side::Top, [0.0, z1 + 0.15e-6 / 0.24]),
            rect_ref("S", Side::Top, [0.0, z1 + 0.10e-6 / 0.24]),
            true,
        ),
        make_seam(
            "z1_f",
            rect_ref("Z", Side::Top, [z1 - 0.10e-6 / 0.24, z2 - 0.15e-6 / 0.24]),
            rect_ref("F", Side::Top, [z1, z2 - 0.10e-6 / 0.25]),
            true,
        ),
        make_seam(
            "z2_s",
            rect_ref("Z", Side::Top, [z2 + 0.10e-6 / 0.24, z3]),
            rect_ref("S", Side::Top, [z2 + 0.15e-6 / 0.24, z3]),
            true,
        ),
        make_seam(
            "z3_f",
            rect_ref("Z", Side::Top, [z3 - 0.20e-6 / 0.24, 1.0]),
            rect_ref("F", Side::Top, [z3, 1.0]),
            true,
        ),
    ];

    let compiled = Arc::new(t.compile().expect("alternating zipper must compile"));
    assert_global_exclusion_invariants("hostile_06", &compiled);
    let audit = audit_report(&t).unwrap();
    assert!(
        audit.valid,
        "alternating zipper must audit valid: {:?}",
        audit.seams
    );
    assert!(
        audit.warnings.is_empty(),
        "alternating zipper must emit zero audit warnings: {:?}",
        audit.warnings
    );
    assert!(
        compiled
            .warnings
            .iter()
            .all(|w| w.contains("unequal total or notch-interval lengths")),
        "alternating zipper must emit only expected ease warnings: {:?}",
        compiled.warnings
    );

    let s_range = panel_range(&compiled, "S");
    let f_range = panel_range(&compiled, "F");
    let z_range = panel_range(&compiled, "Z");
    let width_of = |v: usize| -> f64 { if f_range.contains(&v) { 0.25 } else { 0.24 } };

    // Transitive (F.Top, Z.Top) on [0, z1] & [z2, z3] and (S.Top, Z.Top) on [z1, z2] & [z3, 1.0].
    let mut fz_count = 0usize;
    let mut sz_count = 0usize;
    for &[u, w] in &compiled.extra_seam_exclusions {
        if (f_range.contains(&u) && z_range.contains(&w))
            || (z_range.contains(&u) && f_range.contains(&w))
        {
            fz_count += 1;
        }
        if (s_range.contains(&u) && z_range.contains(&w))
            || (z_range.contains(&u) && s_range.contains(&w))
        {
            sz_count += 1;
        }
    }
    assert!(
        fz_count > 0,
        "expected transitive (F.Top, Z.Top) exclusions"
    );
    assert!(
        sz_count > 0,
        "expected transitive (S.Top, Z.Top) exclusions"
    );

    // Locality: zero non-top-row vertices and bounded arclength delta along Top.
    for [u, w] in compiled.contact_exclusions() {
        assert!(
            compiled.mesh.uv[u].y <= 1e-9 && compiled.mesh.uv[w].y <= 1e-9,
            "non-top-row vertex excluded: [{u}, {w}] uv=({:?}, {:?})",
            compiled.mesh.uv[u],
            compiled.mesh.uv[w]
        );
        let fu = compiled.mesh.uv[u].x / width_of(u);
        let fw = compiled.mesh.uv[w].x / width_of(w);
        assert!(
            (fu - fw).abs() <= 1.0 / 5.0 + 1.0 / 6.0 + 1e-6,
            "far top-row vertices excluded: frac {fu:.4} vs {fw:.4}"
        );
    }

    // Physics closure from separated < 6 mm panels.
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 20,
        damping: 2.0,
        gravity: DVec3::new(0.0, -9.81, 0.0),
        ..Default::default()
    };
    let mut solver = VbdSolver::new(Arc::clone(&compiled), None, &compiled.initial_state)
        .expect("VbdSolver::new must accept alternating zipper");
    let mut state = compiled.initial_state.clone();
    for step in 0..90 {
        let m = solver
            .step(&mut state, &settings, None)
            .unwrap_or_else(|e| panic!("alternating zipper step {step} failed: {e}"));
        assert!(
            m.minimum_distance_m > 1e-10,
            "step {step} collapsed min distance: {}",
            m.minimum_distance_m
        );
    }
    let mut max_gap_new = 0.0f64;
    for seam in &compiled.seams {
        let gap = seam.max_gap(&state.x);
        assert!(
            gap < 0.002,
            "seam {} failed to close (< 2 mm): gap={:.4} m",
            seam.id,
            gap
        );
        max_gap_new = max_gap_new.max(gap);
    }

    // Negative control proving new exclusions matter: legacy exclusions see < 1.5 mm barrier
    // on closed state and stall / reject during closure.
    let n = compiled.mesh.uv.len();
    let faces: Vec<[usize; 3]> = compiled
        .mesh
        .triangles
        .iter()
        .map(|tr| tr.vertices)
        .collect();
    let mut legacy_world = OgcWorld::new(
        &compiled.initial_state.x,
        faces,
        n,
        legacy_contact_exclusions(&compiled),
    )
    .unwrap();
    let det_legacy = legacy_world
        .detect(&state.x, 0.006, &OgcSettings::default())
        .unwrap();
    assert!(
        det_legacy.minimum_distance < 0.0015,
        "expected legacy OgcWorld to hit unexcluded seam-line contact < 1.5 mm, got {}",
        det_legacy.minimum_distance
    );

    let mut legacy_solver =
        VbdSolver::new(Arc::clone(&compiled), None, &compiled.initial_state).unwrap();
    install_legacy_world(&compiled, &mut legacy_solver, &compiled.initial_state.x);
    let mut legacy_state = compiled.initial_state.clone();
    let mut legacy_failed = false;
    for _ in 0..90 {
        if legacy_solver
            .step(&mut legacy_state, &settings, None)
            .is_err()
        {
            legacy_failed = true;
            break;
        }
    }
    if !legacy_failed {
        let max_gap_legacy = compiled
            .seams
            .iter()
            .map(|s| s.max_gap(&legacy_state.x))
            .fold(0.0f64, f64::max);
        assert!(
            max_gap_legacy > 2.0 * max_gap_new,
            "legacy solver should stall without Part (b) exclusions: legacy={max_gap_legacy:.5} vs new={max_gap_new:.5}"
        );
    }
}

#[test]
fn hostile_07_plain_3_layer_waistband_pleat_skirt_closes_with_active_interior_contact() {
    // Hostile Construction 7: plain 3-layer stack (waistband + skirt + gathered pleat)
    // closed from separated < 6 mm panels with active cloth-cloth interior contact proof.
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    t.panels = vec![
        make_placed_rect_panel(
            "waistband",
            &fabric,
            0.30,
            0.06,
            6,
            2,
            DVec3::new(0.0, 1.06, 0.0),
            DVec3::ZERO,
            vec![Corner::TopLeft, Corner::TopRight],
        ),
        make_placed_rect_panel(
            "skirt",
            &fabric,
            0.30,
            0.24,
            10,
            5,
            DVec3::new(0.0, 1.00, 0.0025),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "pleat",
            &fabric,
            0.27,
            0.24,
            6,
            5,
            DVec3::new(0.015, 1.00, -0.0025),
            DVec3::ZERO,
            vec![],
        ),
    ];
    t.seams = vec![
        SeamSpec {
            id: "wb_skirt".into(),
            a: rect_ref("waistband", Side::Bottom, [0.0, 1.0]),
            b: rect_ref("skirt", Side::Top, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        },
        SeamSpec {
            id: "wb_pleat".into(),
            a: rect_ref("waistband", Side::Bottom, [0.1, 0.9]),
            b: rect_ref("pleat", Side::Top, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        },
    ];

    let compiled = Arc::new(t.compile().expect("3-layer stack must compile"));
    assert_global_exclusion_invariants("hostile_07", &compiled);
    let audit = audit_report(&t).unwrap();
    assert!(audit.valid);
    assert!(audit.warnings.is_empty());
    assert!(
        compiled
            .warnings
            .iter()
            .all(|w| w.contains("unequal total or notch-interval lengths")),
        "3-layer stack must emit only expected ease warnings: {:?}",
        compiled.warnings
    );

    let skirt_r = panel_range(&compiled, "skirt");
    let pleat_r = panel_range(&compiled, "pleat");
    let sp_pairs: Vec<[usize; 2]> = compiled
        .extra_seam_exclusions
        .iter()
        .copied()
        .filter(|&[u, w]| {
            (skirt_r.contains(&u) && pleat_r.contains(&w))
                || (pleat_r.contains(&u) && skirt_r.contains(&w))
        })
        .collect();
    assert!(
        !sp_pairs.is_empty(),
        "expected (skirt.Top, pleat.Top) exclusions"
    );

    // Locality: outer skirt corners (x=0.0, x=0.30) and all interior/bottom vertices untouched.
    for [u, w] in compiled.contact_exclusions() {
        for v in [u, w] {
            if skirt_r.contains(&v) {
                assert!(
                    compiled.mesh.uv[v].y <= 1e-9,
                    "skirt interior vertex excluded"
                );
            }
            if pleat_r.contains(&v) {
                assert!(
                    compiled.mesh.uv[v].y <= 1e-9,
                    "pleat interior vertex excluded"
                );
            }
        }
        if (skirt_r.contains(&u) && pleat_r.contains(&w))
            || (pleat_r.contains(&u) && skirt_r.contains(&w))
        {
            let sv = if skirt_r.contains(&u) { u } else { w };
            let sx = compiled.mesh.uv[sv].x;
            assert!(
                sx > 1e-6 && sx < 0.30 - 1e-6,
                "outer skirt corner x={sx} must not be excluded against pleat"
            );
        }
    }

    // weld_pairs: wb_pleat empty, wb_skirt skips (0.1, 0.9) and welds [0, 0.1] & [0.9, 1.0].
    let wb_skirt = compiled.seams.iter().find(|s| s.id == "wb_skirt").unwrap();
    let wb_pleat = compiled.seams.iter().find(|s| s.id == "wb_pleat").unwrap();
    assert_eq!(wb_pleat.weld_pairs.as_deref(), Some(&[][..]));
    assert!(wb_skirt.weld_pairs.is_some());
    assert!(!wb_skirt.weld_pairs().is_empty());
    for g in wb_skirt.weld_pairs() {
        let (_, uv_wb) = eval_guide_side(&compiled, g[0]);
        let frac = (0.30 - uv_wb.x) / 0.30; // Side::Bottom runs x=0.30 -> 0.0
        assert!(
            frac <= 0.1 + 1e-9 || frac >= 0.9 - 1e-9,
            "wb_skirt weld_pairs leaked into (0.1, 0.9) at frac={frac}"
        );
    }

    // Close with VbdSolver and verify active interior cloth-cloth contact.
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 20,
        damping: 2.0,
        gravity: DVec3::new(0.0, -9.81, 0.0),
        ..Default::default()
    };
    let mut solver = VbdSolver::new(Arc::clone(&compiled), None, &compiled.initial_state).unwrap();
    let mut state = compiled.initial_state.clone();
    let mut last_contacts = 0usize;
    for step in 0..90 {
        let m = solver
            .step(&mut state, &settings, None)
            .unwrap_or_else(|e| panic!("3-layer stack step {step} failed: {e}"));
        last_contacts = m.contacts;
    }
    let max_gap_new = compiled
        .seams
        .iter()
        .map(|s| s.max_gap(&state.x))
        .fold(0.0f64, f64::max);
    assert!(
        max_gap_new < 0.002,
        "3-layer stack failed to close: {max_gap_new:.5} m"
    );
    assert!(
        last_contacts > 0,
        "expected active cloth-cloth contacts between lower skirt & pleat"
    );

    // Check minimum non-excluded lower-hem distance between skirt and pleat >= 2.5 mm.
    let mut min_lower = f64::INFINITY;
    for sv in skirt_r.clone() {
        if compiled.mesh.uv[sv].y < 0.096 - 1e-9 {
            continue;
        }
        for pv in pleat_r.clone() {
            if compiled.mesh.uv[pv].y < 0.096 - 1e-9 {
                continue;
            }
            min_lower = min_lower.min(state.x[sv].distance(state.x[pv]));
        }
    }
    assert!(
        min_lower >= 0.0025,
        "lower skirt/pleat rows collapsed below 2.5 mm: {min_lower:.5} m"
    );

    // Negative control with legacy exclusions stalls.
    let mut legacy_solver =
        VbdSolver::new(Arc::clone(&compiled), None, &compiled.initial_state).unwrap();
    install_legacy_world(&compiled, &mut legacy_solver, &compiled.initial_state.x);
    let mut legacy_state = compiled.initial_state.clone();
    let mut legacy_failed = false;
    for _ in 0..90 {
        if legacy_solver
            .step(&mut legacy_state, &settings, None)
            .is_err()
        {
            legacy_failed = true;
            break;
        }
    }
    if !legacy_failed {
        let max_gap_legacy = compiled
            .seams
            .iter()
            .map(|s| s.max_gap(&legacy_state.x))
            .fold(0.0f64, f64::max);
        assert!(
            max_gap_legacy > 2.0 * max_gap_new,
            "legacy exclusions should stall 3-layer stack: legacy={max_gap_legacy:.5} vs new={max_gap_new:.5}"
        );
    }
}

#[test]
fn hostile_08_belt_loop_weld_pairs_sub_interval_and_tack_invariance() {
    // Hostile Construction 8: belt loop caught into [0.45, 0.50] of a 2-layer side seam + Tack.
    let mut t = multi_rect_template(&[
        ("front", 0.20, 0.40, 2, 4),
        ("back", 0.20, 0.40, 2, 5),
        ("belt_loop", 0.06, 0.02, 2, 2),
    ]);
    t.seams.push(SeamSpec {
        id: "side".into(),
        a: rect_ref("front", Side::Right, [0.0, 1.0]),
        b: rect_ref("back", Side::Left, [0.0, 1.0]),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: true,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    t.seams.push(SeamSpec {
        id: "loop_in".into(),
        a: rect_ref("front", Side::Right, [0.45, 0.50]),
        b: rect_ref("belt_loop", Side::Left, [0.0, 1.0]),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: true,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    t.tacks.push(Tack {
        id: "hold_0".into(),
        a: TackPoint {
            panel: "front".into(),
            uv: DVec2::new(0.10, 0.20),
        },
        b: TackPoint {
            panel: "back".into(),
            uv: DVec2::new(0.10, 0.20),
        },
    });

    let compiled = t.compile().expect("belt loop + tack must compile");
    assert_global_exclusion_invariants("hostile_08", &compiled);
    assert_eq!(compiled.seams.len(), 3);

    let side = &compiled.seams[0];
    let loop_in = &compiled.seams[1];
    let tack = &compiled.seams[2];
    assert_eq!(tack.id, "tack:hold_0");
    assert_eq!(tack.weld_pairs, None);
    assert_eq!(tack.weld_pairs().len(), tack.pairs.len());

    // CompiledSeam.pairs untouched.
    assert_eq!(side.pairs.len(), 9);
    assert_eq!(loop_in.pairs.len(), 3);

    // Sub-interval weld_pairs exactness.
    assert_eq!(loop_in.weld_pairs.as_deref(), Some(&[][..]));
    let side_wp = side
        .weld_pairs
        .as_ref()
        .expect("side must have Some(weld_pairs)");
    let got_params: Vec<f64> = side_wp
        .iter()
        .map(|g| eval_guide_side(&compiled, g[0]).1.y / 0.40)
        .collect();
    let expected = [0.0, 0.20, 0.25, 0.40, 0.45, 0.50, 0.60, 0.75, 0.80, 1.0];
    assert_eq!(
        got_params.len(),
        expected.len(),
        "side weld_pairs params={got_params:?}"
    );
    for (g, e) in got_params.iter().zip(expected) {
        assert!((g - e).abs() <= 1e-12, "got {g} vs expected {e}");
    }
}

#[test]
fn hostile_09_torn_third_layer_uf_all_vs_uf_closed_and_ogc_continuity() {
    // Hostile Construction 9: uf_all vs uf_closed divergence on torn 3rd layers.
    let build_belt = || {
        let mut t = multi_rect_template(&[
            ("front", 0.20, 0.40, 2, 4),
            ("back", 0.20, 0.40, 2, 5),
            ("belt_loop", 0.06, 0.02, 2, 2),
        ]);
        t.seams.push(SeamSpec {
            id: "side".into(),
            a: rect_ref("front", Side::Right, [0.0, 1.0]),
            b: rect_ref("back", Side::Left, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seams.push(SeamSpec {
            id: "loop_in".into(),
            a: rect_ref("front", Side::Right, [0.45, 0.50]),
            b: rect_ref("belt_loop", Side::Left, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t
    };

    // 9a-full: torn belt loop restores weld_pairs == None on side while keeping (back, belt_loop) excluded.
    {
        let mut t = build_belt();
        t.seam_tears.insert("loop_in".into(), vec![[0.0, 1.0]]);
        let c = t.compile().unwrap();
        assert_global_exclusion_invariants("hostile_09a_full", &c);
        assert_eq!(c.seams[0].weld_pairs, None);
        // loop_in is 100% torn over a multi-layer overlap: its weld_pairs must be Some([])
        // so its isolated torn endpoints (s=0.0, s=1.0 in raw `pairs`) never pinch belt_loop
        // onto the welded 2-layer side seam.
        assert_eq!(c.seams[1].weld_pairs, Some(vec![]));
        let back_r = panel_range(&c, "back");
        let loop_r = panel_range(&c, "belt_loop");
        assert!(
            c.extra_seam_exclusions.iter().any(|&[u, w]| {
                (back_r.contains(&u) && loop_r.contains(&w))
                    || (loop_r.contains(&u) && back_r.contains(&w))
            }),
            "torn 3rd layer must keep transitive (back, belt_loop) OGC exclusions"
        );
    }

    // 9a-half: tearing [0.0, 0.5] of loop_in leaves only [0.475, 0.50] 3-layer closed.
    {
        let mut t = build_belt();
        t.seam_tears.insert("loop_in".into(), vec![[0.0, 0.5]]);
        let c = t.compile().unwrap();
        assert_global_exclusion_invariants("hostile_09a_half", &c);
        let side_wp = c.seams[0]
            .weld_pairs
            .as_ref()
            .expect("9a-half side must have Some(weld_pairs)");
        let params: Vec<f64> = side_wp
            .iter()
            .map(|g| eval_guide_side(&c, g[0]).1.y / 0.40)
            .collect();
        // Per Spec §4.5, partition union closed_multilayer_spans endpoints yields
        // [0.0, 0.20, 0.25, 0.40, 0.475, 0.50, 0.60, 0.75, 0.80, 1.0], skipping ONLY (0.475, 0.50).
        let expected = [0.0, 0.20, 0.25, 0.40, 0.475, 0.50, 0.60, 0.75, 0.80, 1.0];
        assert_eq!(params.len(), expected.len(), "9a-half params={params:?}");
        for (g, e) in params.iter().zip(expected) {
            assert!((g - e).abs() <= 1e-12, "got {g} vs {e}");
        }
    }

    // 9b-(i) & 9b-(ii): torn 3-cycle & torn star at 1.2 mm + just-broken 0.05 mm OGC continuity.
    let build_9b = |with_ab: bool| {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.20,
                0.20,
                3,
                3,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![Corner::BottomLeft, Corner::BottomRight],
            ),
            make_placed_rect_panel(
                "A",
                &fabric,
                0.20,
                0.20,
                3,
                3,
                DVec3::new(0.0, 1.0, 0.0012),
                DVec3::new(5.0, 0.0, 0.0),
                vec![],
            ),
            make_placed_rect_panel(
                "B",
                &fabric,
                0.20,
                0.20,
                3,
                3,
                DVec3::new(0.0, 1.0, -0.0012),
                DVec3::new(-5.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t.seams.push(make_seam(
            "s_ha",
            rect_ref("H", Side::Top, [0.0, 1.0]),
            rect_ref("A", Side::Top, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s_hb",
            rect_ref("H", Side::Top, [0.0, 1.0]),
            rect_ref("B", Side::Top, [0.0, 1.0]),
            false,
        ));
        if with_ab {
            t.seams.push(make_seam(
                "s_ab",
                rect_ref("A", Side::Top, [0.0, 1.0]),
                rect_ref("B", Side::Top, [0.0, 1.0]),
                false,
            ));
        }
        t
    };

    // 9b-(i): torn 3-cycle drops runtime compiled warning to 0 while static audit keeps 1.
    {
        let mut t = build_9b(true);
        t.seam_tears.insert("s_ab".into(), vec![[0.0, 1.0]]);
        let c = t.compile().unwrap();
        assert!(
            c.warnings.is_empty(),
            "torn 3-cycle must emit 0 compiled warnings"
        );
        let aud = audit_report(&t).unwrap();
        assert!(aud.valid);
        assert_eq!(aud.warnings.len(), 1);
        assert_eq!(aud.warnings[0].code, "redundant_seam_cycle");
    }

    // 9b-(ii): torn star at 1.2 mm and just-broken 0.05 mm closed state.
    {
        let mut t = build_9b(false);
        t.seam_tears.insert("s_hb".into(), vec![[0.0, 1.0]]);
        let c = Arc::new(t.compile().unwrap());
        assert_global_exclusion_invariants("hostile_09b_ii", &c);
        let mut solver = VbdSolver::new(Arc::clone(&c), None, &c.initial_state)
            .expect("torn star at 1.2 mm must pass validate_start");
        let mut state = c.initial_state.clone();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 15,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        for step in 0..30 {
            solver
                .step(&mut state, &settings, None)
                .unwrap_or_else(|e| panic!("torn star step {step} failed: {e}"));
        }

        // Exact just-broken state: H.Top, A.Top, B.Top sit within 0.05 mm (and even 1e-12 m for A/B).
        let mut x_broken = c.initial_state.clone();
        let a_r = panel_range(&c, "A");
        let b_r = panel_range(&c, "B");
        for v in a_r {
            if c.mesh.uv[v].y <= 1e-9 {
                x_broken.x[v].z = 2.5e-5;
            }
        }
        for v in b_r {
            if c.mesh.uv[v].y <= 1e-9 {
                x_broken.x[v].z = -2.5e-5;
            }
        }
        assert!(
            VbdSolver::new(Arc::clone(&c), None, &x_broken).is_ok(),
            "just-broken 0.05 mm torn star must pass VbdSolver::new via uf_all exclusions"
        );
        // Legacy exclusions see unexcluded (A.Top, B.Top) at 0.05 mm < 3.0 mm (and reject at 1e-12 m).
        let n = c.mesh.uv.len();
        let faces: Vec<[usize; 3]> = c.mesh.triangles.iter().map(|tr| tr.vertices).collect();
        let mut legacy =
            OgcWorld::new(&x_broken.x, faces.clone(), n, legacy_contact_exclusions(&c)).unwrap();
        let det = legacy
            .detect(&x_broken.x, 0.006, &OgcSettings::default())
            .unwrap();
        assert!(det.minimum_distance < 0.0002);

        let mut x_coinc = x_broken.clone();
        for v in panel_range(&c, "A") {
            if c.mesh.uv[v].y <= 1e-9 {
                x_coinc.x[v].z = 0.0;
            }
        }
        for v in panel_range(&c, "B") {
            if c.mesh.uv[v].y <= 1e-9 {
                x_coinc.x[v].z = 0.0;
            }
        }
        assert!(VbdSolver::new(Arc::clone(&c), None, &x_coinc).is_ok());
        let mut legacy_coinc =
            OgcWorld::new(&x_coinc.x, faces, n, legacy_contact_exclusions(&c)).unwrap();
        assert!(
            legacy_coinc.validate_start(&x_coinc.x).is_err(),
            "legacy exclusions must reject coincident torn (A.Top, B.Top)"
        );
    }
}

#[test]
fn hostile_10_open_and_partial_zippers_reversed_b_tail_and_notches() {
    // Hostile Construction 10a: open 3rd-layer zipper (closed = 0.0) emits nothing,
    // while 9-layer open zipper fails Pass 1 validation.
    {
        let mut t = multi_rect_template(&[
            ("H", 0.20, 0.30, 2, 6),
            ("A", 0.20, 0.30, 2, 6),
            ("B", 0.20, 0.30, 2, 6),
        ]);
        t.seams.push(SeamSpec {
            id: "s_ha".into(),
            a: rect_ref("H", Side::Right, [0.0, 1.0]),
            b: rect_ref("A", Side::Left, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seams.push(SeamSpec {
            id: "s_hb".into(),
            a: rect_ref("H", Side::Right, [0.0, 1.0]),
            b: rect_ref("B", Side::Left, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seam_zippers.insert(
            "s_hb".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.012,
            },
        );
        let c = t.compile().unwrap();
        assert_eq!(c.seams.len(), 1);
        assert!(c.extra_seam_exclusions.is_empty());
        assert_eq!(c.seams[0].weld_pairs, None);

        // 10a_invalid: add 6 more active partners (total 9 layers) while s_hb stays closed=0.0.
        let mut t_bad = t.clone();
        let fabric = t_bad.fabrics[0].id.clone();
        for i in 2..8 {
            let pid = format!("P{i}");
            t_bad.panels.push(make_placed_rect_panel(
                &pid,
                &fabric,
                0.20,
                0.30,
                2,
                6,
                DVec3::new(0.0, 1.0, 0.02 * i as f64),
                DVec3::ZERO,
                vec![],
            ));
            t_bad.seams.push(make_seam(
                &format!("s_hp{i}"),
                rect_ref("H", Side::Right, [0.0, 1.0]),
                rect_ref(&pid, Side::Left, [0.0, 1.0]),
                false,
            ));
        }
        assert!(t_bad.compile().is_err());
        let aud_bad = audit_report(&t_bad).unwrap();
        assert!(!aud_bad.valid);
    }

    // Hostile Construction 10b / Spec §5.5 #11: reversed 2-segment b_tail + notches [[0.3, 0.7]]
    // + zipper closed = 0.5 in side-A space.
    {
        let mut t = multi_rect_template(&[
            ("P_zip", 0.15, 0.40, 2, 8),
            ("H1", 0.15, 0.20, 2, 4),
            ("H2", 0.15, 0.20, 2, 4),
            ("A1", 0.15, 0.20, 2, 4),
            ("A2", 0.15, 0.20, 2, 4),
        ]);
        t.seams.push(make_seam(
            "s_h1_a1",
            rect_ref("H1", Side::Right, [0.0, 1.0]),
            rect_ref("A1", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s_h2_a2",
            rect_ref("H2", Side::Right, [0.0, 1.0]),
            rect_ref("A2", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(SeamSpec {
            id: "s_zip".into(),
            a: rect_ref("P_zip", Side::Right, [0.0, 1.0]),
            b: rect_ref("H1", Side::Right, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![rect_ref("H2", Side::Right, [0.0, 1.0])],
            reverse_b: true,
            notches: vec![[0.3, 0.7]],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.seam_zippers.insert(
            "s_zip".into(),
            SeamZipper {
                closed: 0.5,
                width_m: 0.012,
            },
        );

        let c = t.compile().unwrap();
        assert_global_exclusion_invariants("hostile_10b", &c);
        let p_r = panel_range(&c, "P_zip");
        let a1_r = panel_range(&c, "A1");
        let a2_r = panel_range(&c, "A2");

        // All of A2.Right is transitively excluded against P_zip.Right.
        let a2_right_verts: Vec<usize> = a2_r
            .clone()
            .filter(|&v| (c.mesh.uv[v].x - 0.15).abs() < 1e-9)
            .collect();
        for &v2 in &a2_right_verts {
            assert!(
                c.extra_seam_exclusions.iter().any(|&[u, w]| {
                    (u == v2 && p_r.contains(&w)) || (w == v2 && p_r.contains(&u))
                }),
                "A2.Right vertex {v2} (uv={:?}) missing transitive P_zip exclusion",
                c.mesh.uv[v2]
            );
        }

        // A1.Right: u in [0.50, 1.0] excluded against P_zip; top vertex u=0.0 NOT excluded.
        let a1_top = a1_r
            .clone()
            .find(|&v| (c.mesh.uv[v].x - 0.15).abs() < 1e-9 && c.mesh.uv[v].y.abs() < 1e-9)
            .unwrap();
        assert!(
            !c.contact_exclusions().any(
                |[u, w]| (u == a1_top && p_r.contains(&w)) || (w == a1_top && p_r.contains(&u))
            ),
            "unzipped A1.Right top vertex (u=0.0) must not be excluded against P_zip"
        );
        let a1_bot = a1_r
            .clone()
            .find(|&v| (c.mesh.uv[v].x - 0.15).abs() < 1e-9 && (c.mesh.uv[v].y - 0.20).abs() < 1e-9)
            .unwrap();
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&[u, w]| (u == a1_bot && p_r.contains(&w))
                    || (w == a1_bot && p_r.contains(&u))),
            "zipped A1.Right bottom vertex (u=1.0) must be excluded against P_zip"
        );

        // weld_pairs: s_h2_a2 empty, s_h1_a1 welds [0.0, 3/7] (0.0, 0.25, 3/7).
        let s_h1 = c.seams.iter().find(|s| s.id == "s_h1_a1").unwrap();
        let s_h2 = c.seams.iter().find(|s| s.id == "s_h2_a2").unwrap();
        assert_eq!(s_h2.weld_pairs.as_deref(), Some(&[][..]));
        let h1_params: Vec<f64> = s_h1
            .weld_pairs()
            .iter()
            .map(|g| eval_guide_side(&c, g[0]).1.y / 0.20)
            .collect();
        let expected = [0.0, 0.25, 3.0 / 7.0];
        assert_eq!(h1_params.len(), expected.len(), "h1_params={h1_params:?}");
        for (g, e) in h1_params.iter().zip(expected) {
            assert!((g - e).abs() <= 1e-12, "got {g} vs {e}");
        }
    }
}

#[test]
fn hostile_11_mn_chain_joint_right_vs_left_limit_weld_pairs() {
    // Hostile Construction 11: M:N chain joint right-limit vs left-limit disambiguation.
    let build = |c_on_first_half: bool| {
        let mut t = multi_rect_template(&[
            ("A1", 0.15, 0.20, 2, 2),
            ("A2", 0.15, 0.20, 2, 2),
            ("B1", 0.15, 0.20, 2, 2),
            ("B2", 0.15, 0.20, 2, 2),
            ("C", 0.15, 0.20, 2, 2),
        ]);
        t.seams.push(SeamSpec {
            id: "s_chain".into(),
            a: rect_ref("A1", Side::Right, [0.0, 1.0]),
            a_tail: vec![rect_ref("A2", Side::Right, [0.0, 1.0])],
            b: rect_ref("B1", Side::Right, [0.0, 1.0]),
            b_tail: vec![rect_ref("B2", Side::Right, [0.0, 1.0])],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let target = if c_on_first_half { "A1" } else { "A2" };
        t.seams.push(make_seam(
            "s_c",
            rect_ref(target, Side::Right, [0.0, 1.0]),
            rect_ref("C", Side::Right, [0.0, 1.0]),
            false,
        ));
        t
    };

    let right_v = |c: &CompiledGarment, panel: &str, y: f64| -> usize {
        panel_range(c, panel)
            .find(|&v| (c.mesh.uv[v].x - 0.15).abs() < 1e-9 && (c.mesh.uv[v].y - y).abs() < 1e-9)
            .unwrap()
    };

    // 11a: 3-layer before joint [0, 0.5], 2-layer after joint [0.5, 1.0].
    {
        let c = build(true).compile().unwrap();
        assert_global_exclusion_invariants("hostile_11a", &c);
        let chain = &c.seams[0];
        let a1_end = right_v(&c, "A1", 0.20);
        let b1_end = right_v(&c, "B1", 0.20);
        let a2_start = right_v(&c, "A2", 0.0);
        let b2_start = right_v(&c, "B2", 0.0);
        let a2_mid = right_v(&c, "A2", 0.10);
        let b2_mid = right_v(&c, "B2", 0.10);
        let a2_end = right_v(&c, "A2", 0.20);
        let b2_end = right_v(&c, "B2", 0.20);
        assert!(has_exact_vertex_pair(&chain.pairs, a1_end, b1_end));
        assert!(has_exact_vertex_pair(&chain.pairs, a2_start, b2_start));
        assert!(!has_exact_vertex_pair(chain.weld_pairs(), a1_end, b1_end));
        assert!(has_exact_vertex_pair(
            chain.weld_pairs(),
            a2_start,
            b2_start
        ));
        assert!(has_exact_vertex_pair(chain.weld_pairs(), a2_mid, b2_mid));
        assert!(has_exact_vertex_pair(chain.weld_pairs(), a2_end, b2_end));
    }

    // 11b: 2-layer before joint [0, 0.5], 3-layer after joint [0.5, 1.0].
    {
        let c = build(false).compile().unwrap();
        assert_global_exclusion_invariants("hostile_11b", &c);
        let chain = &c.seams[0];
        let a1_start = right_v(&c, "A1", 0.0);
        let b1_start = right_v(&c, "B1", 0.0);
        let a1_mid = right_v(&c, "A1", 0.10);
        let b1_mid = right_v(&c, "B1", 0.10);
        let a1_end = right_v(&c, "A1", 0.20);
        let b1_end = right_v(&c, "B1", 0.20);
        let a2_start = right_v(&c, "A2", 0.0);
        let b2_start = right_v(&c, "B2", 0.0);
        assert!(has_exact_vertex_pair(&chain.pairs, a1_end, b1_end));
        assert!(has_exact_vertex_pair(&chain.pairs, a2_start, b2_start));
        assert!(has_exact_vertex_pair(
            chain.weld_pairs(),
            a1_start,
            b1_start
        ));
        assert!(has_exact_vertex_pair(chain.weld_pairs(), a1_mid, b1_mid));
        assert!(has_exact_vertex_pair(chain.weld_pairs(), a1_end, b1_end));
        assert!(!has_exact_vertex_pair(
            chain.weld_pairs(),
            a2_start,
            b2_start
        ));
    }
}

#[test]
fn hostile_12_mixed_vertex_edge_interior_abutting_seams_0d_1d_uf() {
    // Hostile Construction 12a & 12b: mixed-host and same-host abutting partial seams
    // on coarse H (1 edge) vs refined A (vertex at 0.5), plus VBD closure.
    for (label, mixed_host) in [("12a_mixed", true), ("12b_same_host", false)] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.15,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![Corner::TopLeft, Corner::BottomLeft],
            ),
            make_placed_rect_panel(
                "A",
                &fabric,
                0.15,
                0.20,
                1,
                2,
                DVec3::new(0.0, 1.0, 0.002),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "B1",
                &fabric,
                0.15,
                0.10,
                1,
                1,
                DVec3::new(0.0, 1.0, -0.002),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "B2",
                &fabric,
                0.15,
                0.10,
                1,
                1,
                DVec3::new(0.0, 0.90, -0.0025),
                DVec3::ZERO,
                vec![],
            ),
        ];
        t.seams.push(make_seam(
            "s_ha",
            rect_ref("H", Side::Right, [0.0, 1.0]),
            rect_ref("A", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s_b1",
            rect_ref(if mixed_host { "A" } else { "H" }, Side::Right, [0.0, 0.5]),
            rect_ref("B1", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s_b2",
            rect_ref("H", Side::Right, [0.5, 1.0]),
            rect_ref("B2", Side::Right, [0.0, 1.0]),
            false,
        ));

        let c = Arc::new(t.compile().unwrap());
        assert_global_exclusion_invariants(label, &c);
        let v_at = |panel: &str, x: f64, y: f64| -> usize {
            panel_range(&c, panel)
                .find(|&v| (c.mesh.uv[v].x - x).abs() < 1e-9 && (c.mesh.uv[v].y - y).abs() < 1e-9)
                .unwrap()
        };
        let b1_bot = v_at("B1", 0.15, 0.10);
        let b2_top = v_at("B2", 0.15, 0.0);
        let b1_top = v_at("B1", 0.15, 0.0);
        let b2_bot = v_at("B2", 0.15, 0.10);
        let h0 = v_at("H", 0.15, 0.0);
        let h1 = v_at("H", 0.15, 0.20);

        let meet_pair = [b1_bot.min(b2_top), b1_bot.max(b2_top)];
        assert!(
            c.extra_seam_exclusions.contains(&meet_pair),
            "{label}: meeting pair [B1(1.0), B2(0.0)]={meet_pair:?} must be excluded"
        );
        let far_pair = [b1_top.min(b2_bot), b1_top.max(b2_bot)];
        let all_ex: BTreeSet<[usize; 2]> = c.contact_exclusions().collect();
        assert!(
            !all_ex.contains(&far_pair),
            "{label}: far pair must not be excluded"
        );
        let h_edge = [h0.min(h1), h0.max(h1)];
        assert!(
            !all_ex.contains(&h_edge),
            "{label}: same-panel H edge must never be excluded"
        );

        let mut solver = VbdSolver::new(Arc::clone(&c), None, &c.initial_state).unwrap();
        let mut state = c.initial_state.clone();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 20,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        for step in 0..60 {
            solver
                .step(&mut state, &settings, None)
                .unwrap_or_else(|e| panic!("{label} step {step} failed: {e}"));
        }
        const MAX_CLOSURE_GAP_M: f64 = 0.001;
        let mut max_gap_new = 0.0f64;
        for seam in &c.seams {
            let gap = seam.max_gap(&state.x);
            assert!(
                gap < MAX_CLOSURE_GAP_M,
                "{label} seam {} stalled: gap={gap:.5} m (limit {MAX_CLOSURE_GAP_M} m)",
                seam.id
            );
            max_gap_new = max_gap_new.max(gap);
        }

        // Dynamic negative control for BOTH 12a_mixed and 12b_same_host: without Part (b)
        // exclusions, the legacy exclusion set must fail the exact same closure threshold
        // (stalling >= 1 mm at the unexcluded OGC contact barrier, or rejecting a step).
        let mut legacy_solver = VbdSolver::new(Arc::clone(&c), None, &c.initial_state).unwrap();
        install_legacy_world(&c, &mut legacy_solver, &c.initial_state.x);
        let mut legacy_state = c.initial_state.clone();
        let mut legacy_failed = false;
        for _ in 0..60 {
            if legacy_solver
                .step(&mut legacy_state, &settings, None)
                .is_err()
            {
                legacy_failed = true;
                break;
            }
        }
        if !legacy_failed {
            let max_gap_legacy = c
                .seams
                .iter()
                .map(|s| s.max_gap(&legacy_state.x))
                .fold(0.0f64, f64::max);
            assert!(
                max_gap_legacy >= MAX_CLOSURE_GAP_M,
                "{label}: expected legacy exclusions to stall >= {MAX_CLOSURE_GAP_M} m without Part (b), got legacy={max_gap_legacy:.6} m (new={max_gap_new:.6} m)"
            );
        }
    }
}

#[test]
fn hostile_13_two_layer_abutting_short_refined_edge_zero_false_scope_ii() {
    // Hostile Construction 13:
    // 13a & 13b: 2-layer abutting partial seams on a real compiled polygon edge with Δk < 1e-4
    //            at exact touch, 5e-13, and 1.0e-12 overlap.
    // (Note: the four review B1 cases at 1.0e-12 overlap live in standalone tests `b1_case_a_*`,
    //  `b1_case_b_*`, `b1_case_c1_*`, and `b1_case_c2_*`.)
    // 13c: Micro-edge (delta_k < 1e-8) next to a macro-edge on a compiled boundary at 1.0e-12.
    // 13d: Full sweep over overlaps 0.5e-12..1.0e-12, nx in {1, 2, 3, 7}, all 4 sides,
    //      asserting fast path, legacy exclusion set, and weld_pairs == None.
    // 13e: Isolated <= 10 um sliver (2 um) between distinct partners stays on fast path.
    let mut t_base = base_v2_template();
    let fabric = t_base.fabrics[0].id.clone();
    // Build H (0.20 x 25.0 m) with nested RefineZones (outer 30 mm -> inner 2 mm) near
    // y = 15.25 m (t = 0.61) so the compiled "right" boundary has normalized knot span Δk <= 8e-5 < 1e-4.
    let scale_y = 25.0;
    let y_mid = 0.61 * scale_y;
    let make_box_zone = |x0: f64, x1: f64, y0: f64, y1: f64, edge_m: f64| RefineZone {
        triangles: vec![
            [DVec2::new(x0, y0), DVec2::new(x1, y0), DVec2::new(x1, y1)],
            [DVec2::new(x0, y0), DVec2::new(x1, y1), DVec2::new(x0, y1)],
        ],
        edge_m,
    };
    let h_panel = rect_panel(
        "H",
        &fabric,
        0.20,
        scale_y,
        MeshingSettings {
            target_edge_m: 0.25,
            refine: vec![
                make_box_zone(0.0, 0.20, y_mid - 0.18, y_mid + 0.18, 0.03),
                make_box_zone(0.175, 0.20, y_mid - 0.025, y_mid + 0.025, 0.002),
            ],
            ..Default::default()
        },
        DVec3::new(0.0, scale_y, 0.0),
        vec![],
    );
    let min_dk = |c: &CompiledGarment, edge_name: &str| -> f64 {
        let verts = &c.panels[0].boundaries[edge_name];
        let mut total = 0.0;
        let mut lens = Vec::new();
        for w in verts.windows(2) {
            let l = c.mesh.uv[w[0]].distance(c.mesh.uv[w[1]]);
            total += l;
            lens.push(l);
        }
        lens.into_iter()
            .map(|l| l / total)
            .fold(f64::INFINITY, f64::min)
    };
    let partner_mesh = MeshingSettings {
        target_edge_m: 0.50,
        ..Default::default()
    };
    t_base.panels.push(h_panel);
    t_base.panels.push(rect_panel(
        "P1",
        &fabric,
        0.20,
        0.54 * scale_y,
        partner_mesh.clone(),
        DVec3::new(0.25, scale_y, 0.02),
        vec![],
    ));
    t_base.panels.push(rect_panel(
        "P2",
        &fabric,
        0.20,
        0.32 * scale_y,
        partner_mesh,
        DVec3::new(0.25, scale_y * 0.4, -0.02),
        vec![],
    ));

    for (label, s2_lo) in [
        ("13a_exact_0.61", 0.61),
        ("13b_round_5e-13", 0.61 - 5e-13),
        ("13b_round_1e-12", 0.61 - 1.0e-12),
    ] {
        let mut t = t_base.clone();
        t.seams.push(SeamSpec {
            id: "s1".into(),
            a: edge_ref("H", "right", [0.07, 0.61]),
            b: edge_ref("P1", "left", [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        t.seams.push(SeamSpec {
            id: "s2".into(),
            a: edge_ref("H", "right", [s2_lo, 0.93]),
            b: edge_ref("P2", "left", [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        });
        let c = t.compile().unwrap();
        let dk = min_dk(&c, "right");
        assert!(
            dk < 1e-4,
            "{label}: expected Δk < 1e-4 on H.right, got {dk:.3e}"
        );
        assert!(audit_report(&t).unwrap().valid);
        assert_exclusions_unchanged(label, &c);
        for s in &c.seams {
            assert_eq!(
                s.weld_pairs, None,
                "{label}: {} weld_pairs must be None",
                s.id
            );
        }
    }

    // 13c: Real compiled polygon panel with a micro-edge (delta_k < 1e-8) next to macro-edges
    // on an internal line (total length 300 m, micro-segment 2e-6 m -> delta_k = 6.67e-9 < 1e-8).
    {
        let mut t = base_v2_template();
        let len_x = 300.0;
        let micro = 2.0e-6;
        let line = InternalLine {
            id: "micro_line".into(),
            points: vec![
                DVec2::new(1.0, 0.25),
                DVec2::new(150.0, 0.25),
                DVec2::new(150.0 + micro, 0.25),
                DVec2::new(len_x - 1.0, 0.25),
            ],
            tangents: vec![DVec2::ZERO; 4],
            closed: false,
            group: None,
        };
        let coarse = MeshingSettings {
            target_edge_m: 0.50,
            anisotropy: 4.0,
            min_angle_degrees: 15.0,
            max_vertices: 50_000,
            ..Default::default()
        };
        t.panels.push(rect_panel(
            "H",
            &fabric,
            len_x,
            0.50,
            coarse,
            DVec3::new(0.0, 1.0, 0.0),
            vec![line],
        ));
        t.panels.push(make_placed_rect_panel(
            "P1",
            &fabric,
            1.0,
            0.20,
            1,
            1,
            DVec3::new(0.0, 1.5, 0.02),
            DVec3::ZERO,
            vec![],
        ));
        t.panels.push(make_placed_rect_panel(
            "P2",
            &fabric,
            1.0,
            0.20,
            1,
            1,
            DVec3::new(2.0, 1.5, -0.02),
            DVec3::ZERO,
            vec![],
        ));
        let split = (149.0 + 0.5 * micro) / (len_x - 2.0);
        t.seams = vec![
            make_seam(
                "s1",
                edge_ref("H", "micro_line", [0.0, split]),
                rect_ref("P1", Side::Top, [0.0, 1.0]),
                true,
            ),
            make_seam(
                "s2",
                edge_ref("H", "micro_line", [split - 1.0e-12, 1.0]),
                rect_ref("P2", Side::Top, [0.0, 1.0]),
                true,
            ),
        ];
        let c = t.compile().expect("13c micro-edge panel must compile");
        let dk = min_dk(&c, "micro_line");
        assert!(
            dk < 1e-8,
            "13c: expected micro-edge delta_k < 1e-8, got {dk:.3e}"
        );
        assert!(audit_report(&t).unwrap().valid);
        assert_exclusions_unchanged("13c_micro_edge_1e12", &c);
        assert!(c.seams.iter().all(|s| s.weld_pairs.is_none()));
    }

    // 13d: Sweep over overlaps 0.5e-12..1.0e-12 and nx in {1, 2, 3, 7} on all four sides
    // asserting compile Ok, audit valid, fast path, legacy exclusion set, and weld_pairs == None.
    let sweep_overlaps = [0.5e-12, 0.75e-12, 0.9e-12, 1.0e-12];
    let sweep_splits = [0.15, 0.25, 0.30, 0.40, 0.50, 0.61];
    for side in [Side::Top, Side::Bottom, Side::Left, Side::Right] {
        for nx in [1usize, 2, 3, 7] {
            for &c in &sweep_splits {
                for &ov in &sweep_overlaps {
                    for (dir_tag, hi1, lo2) in [("minus", c, c - ov), ("plus", c + ov, c)] {
                        if lo2 < hi1 - 1e-12 {
                            continue;
                        }
                        let tag = format!("13d_{side:?}_nx{nx}_c{c}_{dir_tag}_ov{ov:.2e}");
                        // Different partners:
                        let mut t = base_v2_template();
                        t.panels = vec![
                            make_placed_rect_panel(
                                "H",
                                &fabric,
                                0.20,
                                0.20,
                                nx,
                                nx,
                                DVec3::new(0.0, 1.0, 0.0),
                                DVec3::ZERO,
                                vec![],
                            ),
                            make_placed_rect_panel(
                                "P1",
                                &fabric,
                                0.20,
                                0.20,
                                1,
                                1,
                                DVec3::new(0.0, 1.3, 0.02),
                                DVec3::ZERO,
                                vec![],
                            ),
                            make_placed_rect_panel(
                                "P2",
                                &fabric,
                                0.20,
                                0.20,
                                1,
                                1,
                                DVec3::new(0.0, 1.3, -0.02),
                                DVec3::ZERO,
                                vec![],
                            ),
                        ];
                        t.seams = vec![
                            make_seam(
                                "s1",
                                rect_ref("H", side, [0.0, hi1]),
                                rect_ref("P1", Side::Top, [0.0, 1.0]),
                                true,
                            ),
                            make_seam(
                                "s2",
                                rect_ref("H", side, [lo2, 1.0]),
                                rect_ref("P2", Side::Top, [0.0, 1.0]),
                                true,
                            ),
                        ];
                        let compiled = t.compile().unwrap_or_else(|e| panic!("{tag}: {e}"));
                        assert!(audit_report(&t).unwrap().valid, "{tag}: audit invalid");
                        assert_exclusions_unchanged(&tag, &compiled);
                        assert!(
                            compiled.seams.iter().all(|s| s.weld_pairs.is_none()),
                            "{tag}: weld_pairs must be None"
                        );

                        // Same partner (Rule 2 Level 2):
                        let mut t1 = base_v2_template();
                        t1.panels = vec![
                            make_placed_rect_panel(
                                "H",
                                &fabric,
                                0.20,
                                0.20,
                                nx,
                                nx,
                                DVec3::new(0.0, 1.0, 0.0),
                                DVec3::ZERO,
                                vec![],
                            ),
                            make_placed_rect_panel(
                                "P",
                                &fabric,
                                0.20,
                                0.20,
                                2,
                                2,
                                DVec3::new(0.0, 1.3, 0.02),
                                DVec3::ZERO,
                                vec![],
                            ),
                        ];
                        t1.seams = vec![
                            make_seam(
                                "s1",
                                rect_ref("H", side, [0.0, hi1]),
                                rect_ref("P", Side::Top, [0.0, c]),
                                true,
                            ),
                            make_seam(
                                "s2",
                                rect_ref("H", side, [lo2, 1.0]),
                                rect_ref("P", Side::Top, [c, 1.0]),
                                true,
                            ),
                        ];
                        let c1 = t1.compile().unwrap_or_else(|e| panic!("{tag}_c1: {e}"));
                        assert!(audit_report(&t1).unwrap().valid, "{tag}_c1: audit invalid");
                        assert_exclusions_unchanged(&format!("{tag}_c1"), &c1);
                        assert!(c1.seams.iter().all(|s| s.weld_pairs.is_none()));

                        // Self-fold (Rule 1 Part B):
                        let mut t2 = base_v2_template();
                        t2.panels = vec![make_placed_rect_panel(
                            "H",
                            &fabric,
                            0.20,
                            0.20,
                            nx,
                            nx,
                            DVec3::new(0.0, 1.0, 0.0),
                            DVec3::ZERO,
                            vec![],
                        )];
                        let mut sf = make_seam(
                            "s_fold",
                            rect_ref("H", side, [0.0, hi1]),
                            rect_ref("H", side, [lo2, 1.0]),
                            true,
                        );
                        sf.reverse_b = true;
                        t2.seams = vec![sf];
                        let c2 = t2.compile().unwrap_or_else(|e| panic!("{tag}_c2: {e}"));
                        assert!(audit_report(&t2).unwrap().valid, "{tag}_c2: audit invalid");
                        assert_exclusions_unchanged(&format!("{tag}_c2"), &c2);
                        assert!(c2.seams.iter().all(|s| s.weld_pairs.is_none()));
                    }
                }
            }
        }
    }

    // 13e: A 2 um (<= 10 um) sliver overlap between two 2-layer seams on distinct partners
    // must still stay on the fast path (zero extra exclusions, weld_pairs == None, bit-identical VBD).
    {
        let mut t = base_v2_template();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.20,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![Corner::BottomLeft, Corner::BottomRight],
            ),
            make_placed_rect_panel(
                "P1",
                &fabric,
                0.10,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.21, 0.002),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "P2",
                &fabric,
                0.10,
                0.20,
                1,
                1,
                DVec3::new(0.10, 1.21, -0.002),
                DVec3::ZERO,
                vec![],
            ),
        ];
        let sliver = 2.0e-6 / 0.20;
        t.seams = vec![
            make_seam(
                "s1",
                rect_ref("H", Side::Top, [0.0, 0.5]),
                rect_ref("P1", Side::Bottom, [0.0, 1.0]),
                true,
            ),
            make_seam(
                "s2",
                rect_ref("H", Side::Top, [0.5 - sliver, 1.0]),
                rect_ref("P2", Side::Bottom, [0.0, 1.0]),
                true,
            ),
        ];
        assert_fast_path_and_bit_identical_vbd("13e_sliver_2um_fast_path", &t, 10);
    }
}

#[test]
fn hostile_14_same_triangle_exclusion_leakage_traps() {
    // Hostile Constructions 14a, 14b, 14c: straddling coarse partner edge, folded self-seam + trim,
    // and 1-row wrapped binding cuff with interior vertical & diagonal triangle edges.
    // 14a: coarse straddling partner edge (s3, s4).
    {
        let mut t = multi_rect_template(&[
            ("H", 0.10, 0.20, 2, 4),
            ("P_coarse", 0.10, 0.20, 1, 1),
            ("B", 0.10, 0.10, 2, 2),
        ]);
        t.seams.push(make_seam(
            "s_hp",
            rect_ref("H", Side::Right, [0.0, 1.0]),
            rect_ref("P_coarse", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s_hb",
            rect_ref("H", Side::Right, [0.25, 0.75]),
            rect_ref("B", Side::Right, [0.0, 1.0]),
            false,
        ));
        let c = t.compile().unwrap();
        assert!(audit_report(&t).unwrap().valid);
        assert_global_exclusion_invariants("hostile_14a", &c);
        let mut pr = panel_range(&c, "P_coarse");
        let s3 = pr
            .clone()
            .find(|&v| (c.mesh.uv[v].x - 0.10).abs() < 1e-9 && c.mesh.uv[v].y.abs() < 1e-9)
            .unwrap();
        let s4 = pr
            .find(|&v| (c.mesh.uv[v].x - 0.10).abs() < 1e-9 && (c.mesh.uv[v].y - 0.20).abs() < 1e-9)
            .unwrap();
        let all: BTreeSet<[usize; 2]> = c.contact_exclusions().collect();
        assert!(!all.contains(&[s3.min(s4), s3.max(s4)]));
    }

    // 14b: folded self-seam + 3rd trim layer.
    {
        let mut t = multi_rect_template(&[("P_fold", 0.20, 0.40, 2, 2), ("T", 0.10, 0.20, 1, 2)]);
        t.seams.push(SeamSpec {
            id: "s_fold".into(),
            a: rect_ref("P_fold", Side::Right, [0.0, 0.5]),
            b: rect_ref("P_fold", Side::Right, [0.5, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seams.push(make_seam(
            "s_trim",
            rect_ref("P_fold", Side::Right, [0.0, 0.5]),
            rect_ref("T", Side::Right, [0.0, 1.0]),
            false,
        ));
        let c = t.compile().unwrap();
        assert!(audit_report(&t).unwrap().valid);
        assert_global_exclusion_invariants("hostile_14b", &c);
        let mut pr = panel_range(&c, "P_fold");
        let v0 = pr
            .clone()
            .find(|&v| (c.mesh.uv[v].x - 0.20).abs() < 1e-9 && c.mesh.uv[v].y.abs() < 1e-9)
            .unwrap();
        let v1 = pr
            .clone()
            .find(|&v| (c.mesh.uv[v].x - 0.20).abs() < 1e-9 && (c.mesh.uv[v].y - 0.20).abs() < 1e-9)
            .unwrap();
        let v2 = pr
            .find(|&v| (c.mesh.uv[v].x - 0.20).abs() < 1e-9 && (c.mesh.uv[v].y - 0.40).abs() < 1e-9)
            .unwrap();
        assert!(!c.extra_seam_exclusions.contains(&[v0.min(v1), v0.max(v1)]));
        assert!(!c.extra_seam_exclusions.contains(&[v1.min(v2), v1.max(v2)]));
        let all: BTreeSet<[usize; 2]> = c.contact_exclusions().collect();
        assert!(all.contains(&[v0.min(v2), v0.max(v2)]));
        let tr = panel_range(&c, "T");
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&[u, w]| (u == v2 && tr.contains(&w)) || (w == v2 && tr.contains(&u))),
            "expected transitive (P_fold[0.5..1.0], T) exclusion"
        );
    }

    // 14c: 1-row wrapped binding cuff (ny = 1) — vertical & diagonal triangle edges between Top & Bottom.
    {
        let mut t =
            multi_rect_template(&[("cuff", 0.20, 0.02, 4, 1), ("bodice", 0.20, 0.15, 4, 3)]);
        t.seams.push(make_seam(
            "s_front",
            rect_ref("bodice", Side::Top, [0.0, 1.0]),
            rect_ref("cuff", Side::Top, [0.0, 1.0]),
            false,
        ));
        t.seams.push(SeamSpec {
            id: "s_back".into(),
            a: rect_ref("bodice", Side::Top, [0.0, 1.0]),
            b: rect_ref("cuff", Side::Bottom, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let c = t.compile().unwrap();
        assert!(audit_report(&t).unwrap().valid);
        assert_global_exclusion_invariants("hostile_14c", &c);
        // Also assert ZERO cuff triangle edges in full contact_exclusions().
        let cuff_tri_edges: BTreeSet<[usize; 2]> = c.mesh.triangles[c.panels[0].triangles.clone()]
            .iter()
            .flat_map(|tr| {
                let [a, b, d] = tr.vertices;
                [
                    [a.min(b), a.max(b)],
                    [b.min(d), b.max(d)],
                    [a.min(d), a.max(d)],
                ]
            })
            .collect();
        for pair in c.contact_exclusions() {
            assert!(
                !cuff_tri_edges.contains(&pair),
                "14c: cuff triangle edge {pair:?} leaked into contact_exclusions()"
            );
        }
    }
}

#[test]
fn hostile_15_folded_long_3_layer_ribbon_u_bend_self_contact_non_leak() {
    // Hostile Construction 15: 0.60 m 3-layer ribbon bent into a U-shape so s in [0, 0.1]
    // approaches within 2.0 mm of s in [0.9, 1.0] — OGC must still detect active contacts.
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    t.panels = vec![
        make_placed_rect_panel(
            "H",
            &fabric,
            0.08,
            0.60,
            2,
            24,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "A",
            &fabric,
            0.08,
            0.60,
            2,
            24,
            DVec3::new(0.0, 1.0, 0.004),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "B",
            &fabric,
            0.08,
            0.60,
            2,
            24,
            DVec3::new(0.0, 1.0, -0.004),
            DVec3::ZERO,
            vec![],
        ),
    ];
    t.seams.push(make_seam(
        "s_ha",
        rect_ref("H", Side::Right, [0.0, 1.0]),
        rect_ref("A", Side::Right, [0.0, 1.0]),
        false,
    ));
    t.seams.push(make_seam(
        "s_hb",
        rect_ref("H", Side::Right, [0.0, 1.0]),
        rect_ref("B", Side::Right, [0.0, 1.0]),
        false,
    ));

    let c = Arc::new(t.compile().unwrap());
    assert_global_exclusion_invariants("hostile_15", &c);
    for [u, w] in c.contact_exclusions() {
        assert!(
            (c.mesh.uv[u].y - c.mesh.uv[w].y).abs() <= 0.025 + 1e-9,
            "3-layer ribbon exclusion leaked beyond 1 mesh edge (25 mm): uv_y {} vs {}",
            c.mesh.uv[u].y,
            c.mesh.uv[w].y
        );
    }

    // Construct smooth folded state bringing A (s <= 0.15) within 2.0 mm of B (s >= 0.85)
    // while keeping corresponding layers at the same arclength 4.0 mm apart.
    let a_r = panel_range(&c, "A");
    let b_r = panel_range(&c, "B");
    let mut x_folded = vec![DVec3::ZERO; c.mesh.uv.len()];
    for (v, &uv) in c.mesh.uv.iter().enumerate() {
        let s_norm = uv.y / 0.60;
        let (yw, zw) = if s_norm <= 0.25 {
            (uv.y, 0.005)
        } else if s_norm >= 0.75 {
            (uv.y - 0.45, -0.005)
        } else {
            let u = (s_norm - 0.25) / 0.50;
            let phi = std::f64::consts::PI * u;
            let y_mid = 0.15 * (1.0 - u) + 0.08 * phi.sin();
            let z_mid = 0.005 * (1.0 - 2.0 * u) + 0.05 * (2.0 * phi).sin();
            (y_mid, z_mid)
        };
        let z_off = if a_r.contains(&v) {
            -0.004
        } else if b_r.contains(&v) {
            0.004
        } else {
            0.0
        };
        x_folded[v] = DVec3::new(uv.x, 1.0 - yw, zw + z_off);
    }

    let mut solver = VbdSolver::new(Arc::clone(&c), None, &c.initial_state).unwrap();
    let det = solver
        .world
        .detect(&x_folded, 0.006, &OgcSettings::default())
        .unwrap();
    assert!(
        !det.contacts.is_empty(),
        "U/Z-folded 3-layer ribbon must detect active self-contacts between opposite ends"
    );
    let has_end_to_end = det.contacts.iter().any(|ct| {
        let has_a_start = ct
            .vertices
            .iter()
            .any(|&v| a_r.contains(&v) && c.mesh.uv[v].y <= 0.15 * 0.60 + 1e-9);
        let has_b_end = ct
            .vertices
            .iter()
            .any(|&v| b_r.contains(&v) && c.mesh.uv[v].y >= 0.85 * 0.60 - 1e-9);
        has_a_start && has_b_end
    });
    assert!(
        has_end_to_end,
        "expected active OGC contact between A(s<=0.15) and B(s>=0.85)"
    );
}

#[test]
fn hostile_18_two_by_two_mn_chain_cross_partner_and_partial_split() {
    // Hostile Construction 18a: 2:2 chain + cross-partner seam -> 4-layer transitive tree.
    {
        let mut t = multi_rect_template(&[
            ("front", 0.20, 0.15, 3, 3),
            ("back", 0.20, 0.15, 3, 3),
            ("left_skirt", 0.20, 0.15, 3, 3),
            ("right_skirt", 0.20, 0.15, 3, 3),
        ]);
        t.seams.push(SeamSpec {
            id: "s_chain".into(),
            a: rect_ref("front", Side::Top, [0.0, 1.0]),
            a_tail: vec![rect_ref("back", Side::Top, [0.0, 1.0])],
            b: rect_ref("left_skirt", Side::Top, [0.0, 1.0]),
            b_tail: vec![rect_ref("right_skirt", Side::Top, [0.0, 1.0])],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seams.push(make_seam(
            "s_cross",
            rect_ref("front", Side::Top, [0.0, 1.0]),
            rect_ref("right_skirt", Side::Top, [0.0, 1.0]),
            false,
        ));
        let c = t.compile().unwrap();
        assert_global_exclusion_invariants("hostile_18a", &c);
        assert!(audit_report(&t).unwrap().valid);
        assert!(c.warnings.is_empty());

        let ls_r = panel_range(&c, "left_skirt");
        let bk_r = panel_range(&c, "back");
        let rs_r = panel_range(&c, "right_skirt");
        let fr_r = panel_range(&c, "front");
        let has_between = |r1: &std::ops::Range<usize>, r2: &std::ops::Range<usize>| {
            c.extra_seam_exclusions.iter().any(|&[u, w]| {
                (r1.contains(&u) && r2.contains(&w)) || (r2.contains(&u) && r1.contains(&w))
            })
        };
        assert!(
            has_between(&ls_r, &bk_r),
            "expected depth-3 (left_skirt, back) exclusions"
        );
        assert!(
            has_between(&ls_r, &rs_r),
            "expected (left_skirt, right_skirt) exclusions"
        );
        assert!(
            has_between(&fr_r, &bk_r),
            "expected (front, back) exclusions"
        );
        assert_eq!(c.seams[0].weld_pairs.as_deref(), Some(&[][..]));
        assert_eq!(c.seams[1].weld_pairs.as_deref(), Some(&[][..]));
    }

    // Hostile Construction 18b: 3rd layer on first half of 2:2 chain only.
    {
        let mut t = multi_rect_template(&[
            ("front", 0.20, 0.15, 3, 3),
            ("back", 0.20, 0.15, 3, 3),
            ("left_skirt", 0.20, 0.15, 3, 3),
            ("right_skirt", 0.20, 0.15, 3, 3),
            ("trim", 0.20, 0.15, 3, 3),
        ]);
        t.seams.push(SeamSpec {
            id: "s_chain".into(),
            a: rect_ref("front", Side::Top, [0.0, 1.0]),
            a_tail: vec![rect_ref("back", Side::Top, [0.0, 1.0])],
            b: rect_ref("left_skirt", Side::Top, [0.0, 1.0]),
            b_tail: vec![rect_ref("right_skirt", Side::Top, [0.0, 1.0])],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seams.push(make_seam(
            "s_trim",
            rect_ref("front", Side::Top, [0.0, 1.0]),
            rect_ref("trim", Side::Top, [0.0, 1.0]),
            false,
        ));
        let c = t.compile().unwrap();
        assert_global_exclusion_invariants("hostile_18b", &c);
        assert!(audit_report(&t).unwrap().valid);

        let ls_r = panel_range(&c, "left_skirt");
        let rs_r = panel_range(&c, "right_skirt");
        let bk_r = panel_range(&c, "back");
        let tr_r = panel_range(&c, "trim");
        let all: BTreeSet<[usize; 2]> = c.contact_exclusions().collect();
        let any_between = |r1: &std::ops::Range<usize>, r2: &std::ops::Range<usize>| {
            all.iter().any(|&[u, w]| {
                (r1.contains(&u) && r2.contains(&w)) || (r2.contains(&u) && r1.contains(&w))
            })
        };
        assert!(any_between(&ls_r, &tr_r));
        assert!(!any_between(&rs_r, &tr_r));
        assert!(!any_between(&bk_r, &tr_r));

        assert_eq!(c.seams[1].weld_pairs.as_deref(), Some(&[][..]));
        let top_v = |panel: &str, x: f64| -> usize {
            panel_range(&c, panel)
                .find(|&v| c.mesh.uv[v].y.abs() < 1e-9 && (c.mesh.uv[v].x - x).abs() < 1e-9)
                .unwrap()
        };
        let front_end = top_v("front", 0.20);
        let ls_end = top_v("left_skirt", 0.20);
        let back_start = top_v("back", 0.0);
        let rs_start = top_v("right_skirt", 0.0);
        assert!(!has_exact_vertex_pair(
            c.seams[0].weld_pairs(),
            front_end,
            ls_end
        ));
        assert!(has_exact_vertex_pair(
            c.seams[0].weld_pairs(),
            back_start,
            rs_start
        ));
    }
}

#[test]
fn hostile_19_zero_change_weld_pairs_none_and_10step_vbd_parity() {
    // Hostile Construction 19: verify weld_pairs == None, exact legacy contact exclusions,
    // and 10-step same-run bit-identical VBD trajectories across existing & synthetic 2-layer cases.
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let check_two_layer = |label: &str, g: &CompiledGarment| {
        assert_exclusions_unchanged(label, g);
        for s in &g.seams {
            assert_eq!(
                s.weld_pairs, None,
                "{label}: 2-layer seam {} must have weld_pairs == None",
                s.id
            );
            assert_eq!(s.weld_pairs().len(), s.pairs.len());
        }
    };

    for name in [
        "two-panel.json",
        "local-ease.json",
        "tshirt.json",
        "dress.json",
        "curved-panels.json",
        "partial-chain.json",
    ] {
        let t = GarmentTemplate::load(&manifest_dir.join("examples/templates").join(name)).unwrap();
        let g = t.compile().unwrap();
        check_two_layer(name, &g);
    }

    // Synthetic 2-layer single-seam self-fold + deactivated_panels (sewing: true / false).
    {
        let mut t = multi_rect_template(&[("P", 0.30, 0.15, 4, 2)]);
        t.seams.push(SeamSpec {
            id: "s_fold".into(),
            a: rect_ref("P", Side::Top, [0.0, 0.5]),
            b: rect_ref("P", Side::Top, [0.5, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let g = t.compile().unwrap();
        check_two_layer("synthetic::self_fold_2layer", &g);
    }
    for sewing_flag in [true, false] {
        let t = GarmentTemplate::two_panel_demo();
        let c0 = t.compile().unwrap();
        let (deact, _) = authoring::prepare_deactivate_edit(
            &t,
            &c0,
            &c0.initial_state,
            &[t.panels[1].id.clone()],
            true,
            sewing_flag,
        )
        .unwrap();
        check_two_layer(
            &format!("synthetic::deactivated_sewing_{sewing_flag}"),
            &deact.garment,
        );
    }

    // 10-step same-run bit-identical VBD trajectory check on two-panel, partial-chain, tshirt,
    // and synthetic 2-layer abutting / tear / zipper fixtures.
    let mut vbd_fixtures: Vec<(String, GarmentTemplate)> = vec![
        (
            "two-panel".into(),
            GarmentTemplate::load(&manifest_dir.join("examples/templates/two-panel.json")).unwrap(),
        ),
        (
            "partial-chain".into(),
            GarmentTemplate::load(&manifest_dir.join("examples/templates/partial-chain.json"))
                .unwrap(),
        ),
        (
            "tshirt".into(),
            GarmentTemplate::load(&manifest_dir.join("examples/templates/tshirt.json")).unwrap(),
        ),
    ];
    // Synthetic tear
    {
        let mut t = GarmentTemplate::two_panel_demo();
        t.seam_tears
            .insert("centre-seam".into(), vec![[0.25, 0.75]]);
        vbd_fixtures.push(("synthetic_tear".into(), t));
    }
    // Synthetic zipper (closed=0.5)
    {
        let mut t = GarmentTemplate::two_panel_demo();
        t.seam_zippers.insert(
            "centre-seam".into(),
            SeamZipper {
                closed: 0.5,
                width_m: 0.012,
            },
        );
        vbd_fixtures.push(("synthetic_zipper_half".into(), t));
    }
    // Synthetic abutting partials
    {
        let mut t = multi_rect_template(&[
            ("H", 0.20, 0.30, 2, 4),
            ("A", 0.20, 0.15, 2, 2),
            ("B", 0.20, 0.15, 2, 2),
        ]);
        t.panels[1].placement.translation = DVec3::new(0.22, 1.0, 0.01);
        t.panels[2].placement.translation = DVec3::new(0.22, 0.85, -0.01);
        t.seams.push(make_seam(
            "s1",
            rect_ref("H", Side::Right, [0.0, 0.5]),
            rect_ref("A", Side::Left, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s2",
            rect_ref("H", Side::Right, [0.5, 1.0]),
            rect_ref("B", Side::Left, [0.0, 1.0]),
            false,
        ));
        vbd_fixtures.push(("synthetic_abutting".into(), t));
    }

    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 10,
        max_substeps: 1,
        ..Default::default()
    };
    for (label, template) in vbd_fixtures {
        let garment = Arc::new(template.compile().unwrap());
        check_two_layer(&label, &garment);
        let mut solver_new =
            VbdSolver::new(Arc::clone(&garment), None, &garment.initial_state).unwrap();
        let mut solver_legacy =
            VbdSolver::new(Arc::clone(&garment), None, &garment.initial_state).unwrap();
        install_legacy_world(&garment, &mut solver_legacy, &garment.initial_state.x);
        let mut s_new = garment.initial_state.clone();
        let mut s_leg = garment.initial_state.clone();
        for step in 0..10 {
            solver_new
                .step(&mut s_new, &settings, None)
                .unwrap_or_else(|e| panic!("{label} step {step} new failed: {e}"));
            solver_legacy
                .step(&mut s_leg, &settings, None)
                .unwrap_or_else(|e| panic!("{label} step {step} legacy failed: {e}"));
        }
        for (i, (a, b)) in s_new.x.iter().zip(&s_leg.x).enumerate() {
            assert_eq!(
                a.to_array().map(f64::to_bits),
                b.to_array().map(f64::to_bits),
                "{label}: x[{i}] bit mismatch"
            );
        }
        for (i, (a, b)) in s_new.v.iter().zip(&s_leg.v).enumerate() {
            assert_eq!(
                a.to_array().map(f64::to_bits),
                b.to_array().map(f64::to_bits),
                "{label}: v[{i}] bit mismatch"
            );
        }
        let d_new = solver_new
            .world
            .detect(&s_new.x, 0.006, &OgcSettings::default())
            .unwrap();
        let d_leg = solver_legacy
            .world
            .detect(&s_leg.x, 0.006, &OgcSettings::default())
            .unwrap();
        assert_eq!(d_new.radii, d_leg.radii);
        assert_eq!(d_new.contacts.len(), d_leg.contacts.len());
    }
}

#[test]
fn hostile_20_three_consumer_ogc_parity_vbd_sdf_arrange_body_comfort() {
    // Hostile Construction 20a: closed 3-layer draped state with mannequin across
    // VbdSolver::new, body_comfort::contact_world, and direct OgcWorld.
    {
        let (mannequin, _) = load_mannequin();
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.24,
                0.20,
                4,
                3,
                DVec3::new(-0.12, 1.20, 0.30),
                DVec3::ZERO,
                vec![Corner::BottomLeft, Corner::BottomRight],
            ),
            make_placed_rect_panel(
                "A",
                &fabric,
                0.24,
                0.20,
                5,
                3,
                DVec3::new(-0.12, 1.20, 0.3025),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "B",
                &fabric,
                0.26,
                0.20,
                6,
                3,
                DVec3::new(-0.12, 1.20, 0.2975),
                DVec3::ZERO,
                vec![],
            ),
        ];
        t.seams.push(make_seam(
            "s_ha",
            rect_ref("H", Side::Top, [0.0, 1.0]),
            rect_ref("A", Side::Top, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s_hb",
            rect_ref("H", Side::Top, [0.0, 1.0]),
            rect_ref("B", Side::Top, [0.0, 1.0]),
            true,
        ));
        let compiled = Arc::new(t.compile().unwrap());
        assert_global_exclusion_invariants("hostile_20a", &compiled);

        let mut solver = VbdSolver::new(
            Arc::clone(&compiled),
            Some(&mannequin),
            &compiled.initial_state,
        )
        .unwrap();
        let mut closed_state = compiled.initial_state.clone();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 20,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        for step in 0..60 {
            solver
                .step(&mut closed_state, &settings, None)
                .unwrap_or_else(|e| panic!("20a step {step} failed: {e}"));
        }
        for s in &compiled.seams {
            assert!(
                s.max_gap(&closed_state.x) < 0.0015,
                "20a seam {} gap={:.5} m",
                s.id,
                s.max_gap(&closed_state.x)
            );
        }

        // 1. VbdSolver::new accepts the closed 3-layer state.
        assert!(VbdSolver::new(Arc::clone(&compiled), Some(&mannequin), &closed_state).is_ok());

        // 2. body_comfort::contact_world agrees identically with reference OgcWorld.
        let mut comfort_world =
            body_comfort::contact_world(&compiled, &closed_state.x, &mannequin).unwrap();
        let n = compiled.mesh.uv.len();
        let mut x_all = closed_state.x.clone();
        x_all.extend_from_slice(&mannequin.vertices);
        let mut faces_all: Vec<[usize; 3]> = compiled
            .mesh
            .triangles
            .iter()
            .map(|tr| tr.vertices)
            .collect();
        faces_all.extend(mannequin.triangles.iter().map(|tr| tr.map(|i| i + n)));
        let mut ref_world =
            OgcWorld::new(&x_all, faces_all.clone(), n, compiled.contact_exclusions()).unwrap();
        ref_world.set_inert(compiled.inert.clone()).unwrap();
        let det_comfort = comfort_world
            .detect(&x_all, 0.006, &OgcSettings::default())
            .unwrap();
        let det_ref = ref_world
            .detect(&x_all, 0.006, &OgcSettings::default())
            .unwrap();
        assert_eq!(det_comfort.radii, det_ref.radii);
        assert_eq!(
            det_comfort.minimum_distance.to_bits(),
            det_ref.minimum_distance.to_bits()
        );
        assert_eq!(det_comfort.contacts.len(), det_ref.contacts.len());

        // 3. Control legacy OgcWorld sees < 1.5 mm unexcluded (A.Top, B.Top).
        let mut legacy_world =
            OgcWorld::new(&x_all, faces_all, n, legacy_contact_exclusions(&compiled)).unwrap();
        let det_legacy = legacy_world
            .detect(&x_all, 0.006, &OgcSettings::default())
            .unwrap();
        assert!(
            det_legacy.minimum_distance < 0.0015,
            "legacy control expected min_dist < 1.5 mm, got {}",
            det_legacy.minimum_distance
        );
    }

    // Hostile Construction 20b: sdf_arrange::separate_for_ogc consumes extra_seam_exclusions
    // both in check_init (0 moves when A.Top/B.Top coincide while bottoms fan apart) and in
    // Step 2's triangles_excluded push loop (0 push on A/B when an unrelated pair D1/D2 triggers separation).
    {
        // Part 1: fanned 1-row strips touching along Top (z=0), separated along Bottom (+/-20 deg).
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.20,
                0.02,
                4,
                1,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "A",
                &fabric,
                0.20,
                0.02,
                4,
                1,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::new(20.0, 0.0, 0.0),
                vec![],
            ),
            make_placed_rect_panel(
                "B",
                &fabric,
                0.20,
                0.02,
                4,
                1,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::new(-20.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t.seams.push(make_seam(
            "s_ha",
            rect_ref("H", Side::Top, [0.0, 1.0]),
            rect_ref("A", Side::Top, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "s_hb",
            rect_ref("H", Side::Top, [0.0, 1.0]),
            rect_ref("B", Side::Top, [0.0, 1.0]),
            false,
        ));
        let compiled = t.compile().unwrap();

        let mut state_with = compiled.initial_state.clone();
        let rep_with = separate_for_ogc(
            &t,
            &compiled,
            &mut state_with,
            None,
            &[],
            ArrangeOptions::default(),
        )
        .expect("20b part1 with extra exclusions must clear");
        assert!(rep_with.cleared);
        assert!(rep_with.moved_panels.is_empty());
        let max_move_with = state_with
            .x
            .iter()
            .zip(&compiled.initial_state.x)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0f64, f64::max);
        assert!(
            max_move_with <= 1e-12,
            "expected 0 move with extra exclusions, got {max_move_with:.6}"
        );

        let mut compiled_no_extra = compiled.clone();
        compiled_no_extra.extra_seam_exclusions.clear();
        let mut state_without = compiled_no_extra.initial_state.clone();
        let rep_without = separate_for_ogc(
            &t,
            &compiled_no_extra,
            &mut state_without,
            None,
            &[],
            ArrangeOptions::default(),
        )
        .expect("20b part1 without extra exclusions must separate");
        assert!(rep_without.cleared);
        assert!(!rep_without.moved_panels.is_empty());
        let max_move_without = state_without
            .x
            .iter()
            .zip(&compiled_no_extra.initial_state.x)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0f64, f64::max);
        assert!(
            max_move_without > 1e-3,
            "without extra_seam_exclusions, separate_for_ogc must push A/B apart > 1 mm, got {max_move_without:.6}"
        );

        // Part 2: enter Step 2 cloth-cloth push loop directly via unrelated colliding pair (D1, D2)
        // while A.Top and B.Top sit 1 mm apart (< cloth_margin = 6 mm).
        let mut t2 = t.clone();
        t2.panels[1].placement.translation = DVec3::new(0.0, 1.0, 0.0005);
        t2.panels[2].placement.translation = DVec3::new(0.0, 1.0, -0.0005);
        t2.panels.push(make_placed_rect_panel(
            "D1",
            &fabric,
            0.10,
            0.10,
            2,
            2,
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t2.panels.push(make_placed_rect_panel(
            "D2",
            &fabric,
            0.10,
            0.10,
            2,
            2,
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        let c2 = t2.compile().unwrap();
        let ab_verts: Vec<usize> = panel_range(&c2, "A").chain(panel_range(&c2, "B")).collect();
        let scope = vec!["A".to_string(), "B".to_string(), "D1".to_string()];

        let mut st2_with = c2.initial_state.clone();
        let rep2_with = separate_for_ogc(
            &t2,
            &c2,
            &mut st2_with,
            None,
            &scope,
            ArrangeOptions::default(),
        )
        .expect("20b part2 with extra exclusions must clear");
        assert!(rep2_with.cleared);
        let ab_move_with = ab_verts
            .iter()
            .map(|&v| st2_with.x[v].distance(c2.initial_state.x[v]))
            .fold(0.0f64, f64::max);
        assert!(
            ab_move_with <= 1e-12,
            "triangles_excluded must skip (A, B) in Step 2 push loop, got ab_move={ab_move_with:.6}"
        );

        let mut c2_no_extra = c2.clone();
        c2_no_extra.extra_seam_exclusions.clear();
        let mut st2_without = c2_no_extra.initial_state.clone();
        let rep2_without = separate_for_ogc(
            &t2,
            &c2_no_extra,
            &mut st2_without,
            None,
            &scope,
            ArrangeOptions::default(),
        )
        .expect("20b part2 without extra exclusions must clear");
        assert!(rep2_without.cleared);
        let ab_move_without = ab_verts
            .iter()
            .map(|&v| st2_without.x[v].distance(c2_no_extra.initial_state.x[v]))
            .fold(0.0f64, f64::max);
        assert!(
            ab_move_without > 1e-3,
            "without extra exclusions, Step 2 push loop must push A/B apart > 1 mm, got {ab_move_without:.6}"
        );
    }
}

#[test]
fn hostile_21_fine_mesh_partial_overlap_locality_zero_two_hop_bleed() {
    // Hostile Construction 21: falsifies 2-hop Gauss-sample scanning bleed past x = 0.10 / x = 0.25.
    let mut t = multi_rect_template(&[
        ("H", 0.50, 0.20, 25, 4),
        ("A", 0.50, 0.20, 20, 4),
        ("B", 0.15, 0.20, 6, 4),
    ]);
    t.seams.push(make_seam(
        "s_ha",
        rect_ref("H", Side::Top, [0.0, 1.0]),
        rect_ref("A", Side::Top, [0.0, 1.0]),
        false,
    ));
    t.seams.push(make_seam(
        "s_hb",
        rect_ref("H", Side::Top, [0.20, 0.50]),
        rect_ref("B", Side::Top, [0.0, 1.0]),
        false,
    ));

    let c = t.compile().unwrap();
    assert_global_exclusion_invariants("hostile_21", &c);
    let a_r = panel_range(&c, "A");
    let b_r = panel_range(&c, "B");
    let mut ab_count = 0usize;
    for [u, w] in c.contact_exclusions() {
        assert!(c.mesh.uv[u].y <= 1e-9 && c.mesh.uv[w].y <= 1e-9);
        if (a_r.contains(&u) && b_r.contains(&w)) || (b_r.contains(&u) && a_r.contains(&w)) {
            ab_count += 1;
            let av = if a_r.contains(&u) { u } else { w };
            let ax = c.mesh.uv[av].x;
            assert!(
                (0.10 - 1e-9..=0.25 + 1e-9).contains(&ax),
                "2-hop bleed detected: A vertex x={ax:.4} outside [0.10, 0.25] excluded against B"
            );
        }
    }
    assert!(ab_count > 0, "expected (A, B) exclusions on [0.10, 0.25]");
}

#[test]
fn hostile_22_layer_cap_eight_vs_nine_stars_chains_bridged_and_staggered() {
    // Hostile Construction 22a: 8-star & 8-chain with nonmatching nx in {3, 4, 5}.
    {
        let names: Vec<String> = (1..=8).map(|i| format!("L{i}")).collect();
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), 0.20, 0.15, 3 + (i % 3), 2))
            .collect();
        // 8-star
        let mut t_star = multi_rect_template(&specs);
        for i in 1..8 {
            t_star.seams.push(make_seam(
                &format!("st_{i}"),
                rect_ref("L1", Side::Top, [0.0, 1.0]),
                rect_ref(&format!("L{}", i + 1), Side::Top, [0.0, 1.0]),
                false,
            ));
        }
        let c_star = t_star.compile().unwrap();
        assert!(audit_report(&t_star).unwrap().valid);
        assert_global_exclusion_invariants("hostile_22a_star", &c_star);
        assert!(
            c_star
                .seams
                .iter()
                .all(|s| s.weld_pairs.as_deref() == Some(&[][..]))
        );

        // 8-chain (local degree <= 2 everywhere)
        let mut t_chain = multi_rect_template(&specs);
        for i in 1..8 {
            t_chain.seams.push(make_seam(
                &format!("ch_{i}"),
                rect_ref(&format!("L{i}"), Side::Top, [0.0, 1.0]),
                rect_ref(&format!("L{}", i + 1), Side::Top, [0.0, 1.0]),
                false,
            ));
        }
        let c_chain = t_chain.compile().unwrap();
        assert!(audit_report(&t_chain).unwrap().valid);
        assert_global_exclusion_invariants("hostile_22a_chain", &c_chain);
        let l1_r = panel_range(&c_chain, "L1");
        let l8_r = panel_range(&c_chain, "L8");
        assert!(
            c_chain.extra_seam_exclusions.iter().any(|&[u, w]| {
                (l1_r.contains(&u) && l8_r.contains(&w)) || (l8_r.contains(&u) && l1_r.contains(&w))
            }),
            "8-chain must emit depth-7 transitive (L1.Top, L8.Top) exclusions"
        );
        assert!(
            c_chain
                .seams
                .iter()
                .all(|s| s.weld_pairs.as_deref() == Some(&[][..]))
        );
    }

    // Hostile Construction 22b: 9-star, 9-chain, 10-layer bridged stars, unzipped-tail 9-chain.
    {
        // 10-layer bridged stars (max local degree = 5 <= 8!).
        let mut specs: Vec<(String, usize)> = vec![("H1".into(), 4), ("H2".into(), 4)];
        for i in 1..=4 {
            specs.push((format!("A{i}"), 3));
            specs.push((format!("B{i}"), 5));
        }
        let ref_specs: Vec<(&str, f64, f64, usize, usize)> = specs
            .iter()
            .map(|(id, nx)| (id.as_str(), 0.20, 0.15, *nx, 2))
            .collect();
        let mut t10 = multi_rect_template(&ref_specs);
        for i in 1..=4 {
            t10.seams.push(make_seam(
                &format!("ha_{i}"),
                rect_ref("H1", Side::Top, [0.0, 1.0]),
                rect_ref(&format!("A{i}"), Side::Top, [0.0, 1.0]),
                false,
            ));
            t10.seams.push(make_seam(
                &format!("hb_{i}"),
                rect_ref("H2", Side::Top, [0.0, 1.0]),
                rect_ref(&format!("B{i}"), Side::Top, [0.0, 1.0]),
                false,
            ));
        }
        t10.seams.push(make_seam(
            "bridge",
            rect_ref("H1", Side::Top, [0.4, 0.6]),
            rect_ref("H2", Side::Top, [0.4, 0.6]),
            false,
        ));
        let err = t10.compile().expect_err("10-layer bridged stars must fail");
        assert!(err.contains("More than 8 layers"));
        let aud = audit_report(&t10).unwrap();
        assert!(!aud.valid);
        assert!(
            aud.seams
                .iter()
                .any(|s| s.errors.iter().any(|e| e.code == "overlapping_ownership"))
        );

        // Unzipped-tail 9-chain (s_89 closed = 0.2 and closed = 0.0).
        let names9: Vec<String> = (1..=9).map(|i| format!("L{i}")).collect();
        let specs9: Vec<(&str, f64, f64, usize, usize)> = names9
            .iter()
            .map(|id| (id.as_str(), 0.20, 0.15, 3, 2))
            .collect();
        let mut t9z = multi_rect_template(&specs9);
        for i in 1..=7 {
            t9z.seams.push(make_seam(
                &format!("c{i}"),
                rect_ref(&format!("L{i}"), Side::Top, [0.0, 1.0]),
                rect_ref(&format!("L{}", i + 1), Side::Top, [0.0, 1.0]),
                false,
            ));
        }
        t9z.seams.push(make_seam(
            "s_89",
            rect_ref("L8", Side::Top, [0.6, 1.0]),
            rect_ref("L9", Side::Top, [0.6, 1.0]),
            false,
        ));
        for closed in [0.2, 0.0] {
            let mut tv = t9z.clone();
            tv.seam_zippers.insert(
                "s_89".into(),
                SeamZipper {
                    closed,
                    width_m: 0.012,
                },
            );
            assert!(
                tv.compile().is_err(),
                "unzipped-tail 9-chain closed={closed} must fail"
            );
            assert!(!audit_report(&tv).unwrap().valid);
        }
    }

    // Hostile Construction 22c: 12 partial seams on ONE boundary H.Top with max pointwise 8 layers.
    {
        let mut names: Vec<String> = vec!["H".into()];
        for k in 0..12 {
            names.push(format!("P{k}"));
        }
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .enumerate()
            .map(|(i, id)| {
                if i == 0 {
                    (id.as_str(), 0.60, 0.15, 12, 2)
                } else {
                    (id.as_str(), 0.21, 0.15, 3, 2)
                }
            })
            .collect();
        let mut t = multi_rect_template(&specs);
        for k in 0..12 {
            let lo = k as f64 * 0.05;
            let hi = lo + 0.35;
            t.seams.push(make_seam(
                &format!("p_{k}"),
                rect_ref("H", Side::Top, [lo, hi]),
                rect_ref(&format!("P{k}"), Side::Top, [0.0, 1.0]),
                false,
            ));
        }
        let c = t
            .compile()
            .expect("12 staggered seams with <= 8 pointwise layers must compile");
        assert_global_exclusion_invariants("hostile_22c", &c);
        assert!(audit_report(&t).unwrap().valid);
    }
}

#[test]
fn hostile_23_coexisting_self_fold_with_three_layer_stack() {
    // Hostile Construction 23c: valid 2-layer single-seam self-fold coexisting with an unrelated
    // 3-layer stack in the same template (so any_overlap == true runs full Step 2 pass).
    let mut t = multi_rect_template(&[
        ("Fold", 0.30, 0.15, 4, 2),
        ("H", 0.20, 0.15, 3, 2),
        ("A", 0.20, 0.15, 3, 2),
        ("B", 0.20, 0.15, 3, 2),
    ]);
    t.seams.push(SeamSpec {
        id: "s_fold".into(),
        a: rect_ref("Fold", Side::Top, [0.0, 0.5]),
        b: rect_ref("Fold", Side::Top, [0.5, 1.0]),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: true,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    t.seams.push(make_seam(
        "s_ha",
        rect_ref("H", Side::Top, [0.0, 1.0]),
        rect_ref("A", Side::Top, [0.0, 1.0]),
        false,
    ));
    t.seams.push(make_seam(
        "s_hb",
        rect_ref("H", Side::Top, [0.0, 1.0]),
        rect_ref("B", Side::Top, [0.0, 1.0]),
        false,
    ));

    let c = t.compile().unwrap();
    assert!(audit_report(&t).unwrap().valid);
    assert_global_exclusion_invariants("hostile_23c", &c);
    assert_eq!(
        c.seams[0].weld_pairs, None,
        "s_fold must keep weld_pairs == None"
    );
    assert_eq!(c.seams[1].weld_pairs.as_deref(), Some(&[][..]));
    assert_eq!(c.seams[2].weld_pairs.as_deref(), Some(&[][..]));
    let a_r = panel_range(&c, "A");
    let b_r = panel_range(&c, "B");
    assert!(
        c.extra_seam_exclusions
            .iter()
            .any(|&[u, w]| (a_r.contains(&u) && b_r.contains(&w))
                || (b_r.contains(&u) && a_r.contains(&w)))
    );
}

#[test]
fn hostile_24_25_large_input_performance_bounds() {
    // Hostile Construction 24: 280 staggered partial seams across an 8-layer nonmatching stack
    // with 0.2 um rounding stagger.
    {
        let mut names = vec!["H".to_string()];
        for m in 1..=7 {
            names.push(format!("P{m}"));
        }
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let ny = if i == 0 { 80 } else { 56 + 4 * i };
                (id.as_str(), 0.08, 2.00, 1, ny)
            })
            .collect();
        let mut t = multi_rect_template(&specs);
        for k in 0..40 {
            for m in 1..=7 {
                let stagger = (m as f64 - 4.0) * 0.04e-6 / 2.0;
                let lo = if k == 0 {
                    0.0
                } else {
                    k as f64 / 40.0 + stagger
                };
                let hi = if k == 39 {
                    1.0
                } else {
                    (k + 1) as f64 / 40.0 + stagger
                };
                t.seams.push(make_seam(
                    &format!("s_{k}_{m}"),
                    rect_ref("H", Side::Right, [lo, hi]),
                    rect_ref(&format!("P{m}"), Side::Right, [lo, hi]),
                    true,
                ));
            }
        }
        assert_eq!(t.seams.len(), 280);
        let t0 = Instant::now();
        let compiled = t
            .compile()
            .expect("280-seam 8-layer staggered stack must compile");
        let audit = audit_report(&t).unwrap();
        let elapsed = t0.elapsed();
        assert!(audit.valid);
        assert!(compiled.warnings.is_empty());
        assert!(audit.warnings.is_empty());
        assert!(
            elapsed < Duration::from_secs(2),
            "280-seam stack took {elapsed:?} (>= 2s)"
        );
        assert_global_exclusion_invariants("hostile_24", &compiled);
        assert!(!compiled.extra_seam_exclusions.is_empty());
        // Two coarsest meshes are P1 (dy = 2/60) and P2 (dy = 2/64); any two edges sharing a
        // cut have opposite endpoints within dy_P1 + dy_P2 = 2/60 + 2/64 = 0.064583... m.
        let max_locality = 2.0 / 60.0 + 2.0 / 64.0 + 1e-9;
        for &[u, w] in &compiled.extra_seam_exclusions {
            assert!(
                (compiled.mesh.uv[u].y - compiled.mesh.uv[w].y).abs() <= max_locality,
                "locality violation in 280-seam stack: dy={:.6} > {max_locality:.6}",
                (compiled.mesh.uv[u].y - compiled.mesh.uv[w].y).abs()
            );
        }
        assert!(
            compiled
                .seams
                .iter()
                .all(|s| s.weld_pairs.as_deref() == Some(&[][..]))
        );
    }

    // Hostile Construction 25a: 196 valid seams + 3-seam 0.9995 contractive cycle (< 3 s).
    {
        let mut names = vec!["H".to_string()];
        for m in 1..=7 {
            names.push(format!("P{m}"));
        }
        names.push("C1".into());
        names.push("C2".into());
        let specs: Vec<(&str, f64, f64, usize, usize)> = names
            .iter()
            .map(|id| (id.as_str(), 0.08, 0.40, 1, 2))
            .collect();
        let mut t = multi_rect_template(&specs);
        for k in 0..28 {
            let lo = k as f64 / 28.0;
            let hi = (k + 1) as f64 / 28.0;
            for m in 1..=7 {
                t.seams.push(make_seam(
                    &format!("st_{k}_{m}"),
                    rect_ref("H", Side::Right, [lo, hi]),
                    rect_ref(&format!("P{m}"), Side::Right, [lo, hi]),
                    true,
                ));
            }
        }
        t.seams.push(make_seam(
            "cy0",
            rect_ref("H", Side::Left, [0.0, 1.0]),
            rect_ref("C1", Side::Right, [0.0, 0.9995]),
            true,
        ));
        t.seams.push(make_seam(
            "cy1",
            rect_ref("C1", Side::Right, [0.0, 1.0]),
            rect_ref("C2", Side::Right, [0.0, 1.0]),
            true,
        ));
        t.seams.push(make_seam(
            "cy2",
            rect_ref("C2", Side::Right, [0.0, 1.0]),
            rect_ref("H", Side::Left, [0.0, 1.0]),
            true,
        ));
        let t0 = Instant::now();
        let err = t.compile().expect_err("25a contractive cycle must fail");
        let aud = audit_report(&t).unwrap();
        let elapsed = t0.elapsed();
        assert!(
            err.contains("unbounded refinement"),
            "unexpected err: {err}"
        );
        assert!(!aud.valid);
        assert!(
            elapsed < Duration::from_secs(3),
            "25a took {elapsed:?} (>= 3s)"
        );
    }

    // Hostile Construction 25b: 96 identical cloned seams + 40 valid 3-layer partials (< 0.5 s).
    {
        let mut t = multi_rect_template(&[
            ("H", 0.20, 0.40, 2, 4),
            ("A", 0.20, 0.40, 2, 4),
            ("H2", 0.20, 0.40, 2, 4),
            ("P1", 0.20, 0.40, 2, 4),
            ("P2", 0.20, 0.40, 2, 4),
        ]);
        for i in 0..96 {
            t.seams.push(SeamSpec {
                id: format!("dup_{i}"),
                a: rect_ref("H", Side::Right, [0.0, 1.0]),
                b: rect_ref("A", Side::Left, [0.0, 1.0]),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
        }
        for k in 0..20 {
            let lo = k as f64 / 20.0;
            let hi = (k + 1) as f64 / 20.0;
            t.seams.push(make_seam(
                &format!("v1_{k}"),
                rect_ref("H2", Side::Right, [lo, hi]),
                rect_ref("P1", Side::Right, [lo, hi]),
                false,
            ));
            t.seams.push(make_seam(
                &format!("v2_{k}"),
                rect_ref("H2", Side::Right, [lo, hi]),
                rect_ref("P2", Side::Right, [lo, hi]),
                false,
            ));
        }
        let t0 = Instant::now();
        assert!(t.compile().is_err());
        let aud = audit_report(&t).unwrap();
        let elapsed = t0.elapsed();
        assert!(!aud.valid);
        for i in 0..96 {
            assert_eq!(
                aud.seams[i].errors.len(),
                2,
                "dup_{i} must have exact 2 overlapping_ownership errors, got {:?}",
                aud.seams[i].errors
            );
        }
        assert!(
            elapsed < Duration::from_millis(500),
            "25b took {elapsed:?} (>= 0.5s)"
        );
    }
}

fn assemble_seam_grad_hess(garment: &CompiledGarment, x: &[DVec3]) -> (f64, Vec<f64>, Vec<f64>) {
    let ndof = 3 * x.len();
    let mut e_sum = 0.0;
    let mut g = vec![0.0; ndof];
    let mut h = vec![0.0; ndof * ndof];
    for seam in &garment.seams {
        for elem in seam.elements(x) {
            e_sum += elem.energy;
            let m = elem.dofs.len();
            for (i, &di) in elem.dofs.iter().enumerate() {
                g[di] += elem.gradient[i];
                for (j, &dj) in elem.dofs.iter().enumerate() {
                    h[di * ndof + dj] += elem.hessian[i * m + j];
                }
            }
        }
    }
    (e_sum, g, h)
}

fn implicit_euler_objective_zero_grav_no_damp(
    garment: &CompiledGarment,
    old: &State,
    x: &[DVec3],
    dt: f64,
) -> f64 {
    let inertial: f64 = x
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let x_tilde = old.x[i] + old.v[i] * dt;
            0.5 * garment.mesh.masses[i] / (dt * dt) * (*p - x_tilde).length_squared()
        })
        .sum();
    let membrane: f64 = garment
        .mesh
        .triangles
        .iter()
        .map(|t| {
            energy::membrane(
                t.vertices.map(|i| x[i].to_array()),
                t,
                &garment.materials[t.material],
            )
        })
        .sum();
    let bending: f64 = garment
        .mesh
        .hinges
        .iter()
        .map(|h| {
            energy::bending(
                h.vertices.map(|i| x[i].to_array()),
                h,
                &garment.materials[h.material],
            )
        })
        .sum();
    let seams: f64 = garment.seams.iter().map(|s| s.energy(x)).sum();
    inertial + membrane + bending + seams
}

fn build_fanned_3_panel_physics_fixture() -> (CompiledGarment, State) {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    t.panels = vec![
        make_placed_rect_panel(
            "H",
            &fabric,
            0.24,
            0.16,
            4,
            3,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "A",
            &fabric,
            0.24,
            0.16,
            5,
            3,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "B",
            &fabric,
            0.32,
            0.16,
            6,
            3,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
    ];
    t.seams = vec![
        SeamSpec {
            id: "s_ha".into(),
            a: rect_ref("H", Side::Top, [0.0, 1.0]),
            b: rect_ref("A", Side::Top, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: 3_000.0,
            allow_ease: false,
        },
        SeamSpec {
            id: "s_hb".into(),
            a: rect_ref("H", Side::Top, [0.0, 1.0]),
            b: rect_ref("B", Side::Top, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: 1_800.0,
            allow_ease: true,
        },
    ];
    let compiled = t.compile().unwrap();
    let mut state = compiled.initial_state.clone();
    // Fan panels radially around shared Top axis y = 1.0, z = 0.0 at 0, +120, -120 degrees
    // with 6 mm radial offset so interiors stay > 10 mm apart (0 OGC contacts) and a single
    // dt = 1/120 s implicit Euler step stays strictly inside the OGC trust-region ball.
    let angles_deg = [0.0f64, 120.0, -120.0];
    let axis_y = 1.0;
    for (p_idx, panel_range) in compiled.panels.iter().enumerate() {
        let theta = angles_deg[p_idx].to_radians();
        let dir_y = -theta.cos();
        let dir_z = theta.sin();
        for v in panel_range.vertices.clone() {
            let uv = compiled.mesh.uv[v];
            let r = 0.006 + uv.y;
            state.x[v] = DVec3::new(uv.x, axis_y + r * dir_y, r * dir_z);
            state.v[v] = DVec3::new(0.05, -0.03, 0.02)
                + 0.008
                    * DVec3::new(
                        (0.9 * v as f64).sin(),
                        (1.3 * v as f64).cos(),
                        (1.7 * v as f64).sin(),
                    );
        }
    }
    (compiled, state)
}

#[test]
fn physics_5_1_fd_gradient_hessian_symmetry_psd_nullspace() {
    // Spec §5.1 / Hostile Construction 26: central FD gradient, Hessian, symmetry, PSD, nullspace.
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    t.panels = vec![
        make_placed_rect_panel(
            "H",
            &fabric,
            0.30,
            0.20,
            4,
            3,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "A",
            &fabric,
            0.30,
            0.20,
            5,
            3,
            DVec3::new(0.0, 1.0, 0.05),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "B",
            &fabric,
            0.45,
            0.20,
            7,
            3,
            DVec3::new(0.0, 1.0, 0.10),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "C",
            &fabric,
            0.15,
            0.20,
            3,
            3,
            DVec3::new(0.0, 1.0, 0.15),
            DVec3::ZERO,
            vec![],
        ),
    ];
    t.seams = vec![
        SeamSpec {
            id: "s_ha".into(),
            a: rect_ref("H", Side::Top, [0.0, 1.0]),
            b: rect_ref("A", Side::Top, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: 50_000.0,
            allow_ease: false,
        },
        SeamSpec {
            id: "s_hb".into(),
            a: rect_ref("H", Side::Top, [0.0, 1.0]),
            b: rect_ref("B", Side::Top, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![[0.35, 0.45]],
            stiffness: 30_000.0,
            allow_ease: true,
        },
        SeamSpec {
            id: "s_hc".into(),
            a: rect_ref("H", Side::Top, [0.2, 0.7]),
            b: rect_ref("C", Side::Top, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: 75_000.0,
            allow_ease: false,
        },
    ];
    let compiled = t.compile().unwrap();
    let mut x = compiled.initial_state.x.clone();
    for (v, p) in x.iter_mut().enumerate() {
        *p += 0.015
            * DVec3::new(
                (1.7 * v as f64).sin(),
                (2.3 * v as f64).cos(),
                (3.1 * v as f64 + 0.4).sin(),
            );
    }

    let e_total: f64 = compiled.seams.iter().map(|s| s.energy(&x)).sum();
    let (e_elem, g, h_mat) = assemble_seam_grad_hess(&compiled, &x);
    assert!((e_total - e_elem).abs() <= 1e-12 * e_total.max(1.0));

    let ndof = 3 * x.len();
    let eps = 1e-6;
    let eval_energy = |pos: &[DVec3]| -> f64 { compiled.seams.iter().map(|s| s.energy(pos)).sum() };
    let eval_grad = |pos: &[DVec3]| -> Vec<f64> {
        let mut grad = vec![0.0; ndof];
        for seam in &compiled.seams {
            for elem in seam.elements(pos) {
                for (i, &di) in elem.dofs.iter().enumerate() {
                    grad[di] += elem.gradient[i];
                }
            }
        }
        grad
    };

    // Only perturb DOFs that have non-zero seam support or check all 3n DOFs cleanly.
    let mut x_pert = x.clone();
    for i in 0..ndof {
        let v = i / 3;
        let c = i % 3;
        let orig = x_pert[v][c];
        x_pert[v][c] = orig + eps;
        let ep = eval_energy(&x_pert);
        let gp = eval_grad(&x_pert);
        x_pert[v][c] = orig - eps;
        let em = eval_energy(&x_pert);
        let gm = eval_grad(&x_pert);
        x_pert[v][c] = orig;

        let fd_g = (ep - em) / (2.0 * eps);
        assert!(
            (fd_g - g[i]).abs() <= 1e-6 * g[i].abs().max(1.0),
            "DOF {i}: FD grad {fd_g} vs analytic {}",
            g[i]
        );
        for j in 0..ndof {
            let fd_h = (gp[j] - gm[j]) / (2.0 * eps);
            let hij = h_mat[i * ndof + j];
            assert!(
                (fd_h - hij).abs() <= 1e-5 * hij.abs().max(1.0),
                "({i}, {j}): FD hess {fd_h} vs analytic {hij}"
            );
        }
    }

    // Symmetry, PSD, and translation nullspace.
    let mut h_inf = 0.0f64;
    for i in 0..ndof {
        let mut row_sum = 0.0;
        for j in 0..ndof {
            let hij = h_mat[i * ndof + j];
            let hji = h_mat[j * ndof + i];
            assert!((hij - hji).abs() <= 1e-12 * hij.abs().max(1.0));
            row_sum += hij.abs();
        }
        h_inf = h_inf.max(row_sum);
    }

    let mut rng: u64 = 0x5EED_5101;
    let mut next_f = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng as f64 / u64::MAX as f64) * 2.0 - 1.0
    };
    for _ in 0..32 {
        let v: Vec<f64> = (0..ndof).map(|_| next_f()).collect();
        let v_norm2: f64 = v.iter().map(|x| x * x).sum();
        let mut vhv = 0.0;
        for i in 0..ndof {
            let mut row = 0.0;
            for j in 0..ndof {
                row += h_mat[i * ndof + j] * v[j];
            }
            vhv += v[i] * row;
        }
        assert!(vhv >= -1e-10 * v_norm2, "non-PSD quadratic form: {vhv:.3e}");
    }

    for axis in 0..3 {
        let mut max_hu = 0.0f64;
        for i in 0..ndof {
            let mut sum = 0.0;
            for v in 0..x.len() {
                sum += h_mat[i * ndof + 3 * v + axis];
            }
            max_hu = max_hu.max(sum.abs());
        }
        assert!(
            max_hu <= 1e-10 * h_inf,
            "axis {axis} translation not in Hessian nullspace: {max_hu:.3e}"
        );
    }
}

#[test]
fn physics_5_2_force_torque_balance_reference_com_and_vbd_descent() {
    // Spec §5.2 / Hostile Construction 28: exact force/torque balance, tight ReferenceSolver
    // COM conservation, and VBD monotonic Phi(x) descent converging to ReferenceSolver.
    let (compiled, initial_state) = build_fanned_3_panel_physics_fixture();
    let (_, g, _) = assemble_seam_grad_hess(&compiled, &initial_state.x);
    let n = initial_state.x.len();

    let mut net_force = DVec3::ZERO;
    let mut force_sum = 0.0;
    let mut net_torque = DVec3::ZERO;
    let mut torque_scale = 0.0;
    for v in 0..n {
        let f = -DVec3::new(g[3 * v], g[3 * v + 1], g[3 * v + 2]);
        net_force += f;
        force_sum += f.length();
        net_torque += initial_state.x[v].cross(f);
        torque_scale += initial_state.x[v].length() * f.length();
    }
    assert!(net_force.length() <= 1e-11 * force_sum);
    assert!(net_torque.length() <= 1e-11 * torque_scale);

    let dt = 1.0 / 240.0;
    let masses = compiled.mesh.masses.clone();
    let total_mass: f64 = masses.iter().sum();
    let com = |xs: &[DVec3]| -> DVec3 {
        xs.iter().zip(&masses).map(|(&p, &m)| p * m).sum::<DVec3>() / total_mass
    };
    let com0 = com(&initial_state.x);
    let v_cm0: DVec3 = initial_state
        .v
        .iter()
        .zip(&masses)
        .map(|(&v, &m)| v * m)
        .sum::<DVec3>()
        / total_mass;

    let ref_settings = SolverSettings {
        dt,
        gravity: DVec3::ZERO,
        damping: 0.0,
        newton_iterations: 50,
        pcg_iterations: 1000,
        absolute_tolerance: 1e-12,
        relative_tolerance: 1e-12,
    };
    let mut ref_state = initial_state.clone();
    let init_gap = compiled.max_seam_gap(&initial_state.x);
    let ref_metrics = ReferenceSolver::step_garment(&compiled, &mut ref_state, &ref_settings, None)
        .expect("ReferenceSolver::step_garment must succeed");
    assert!(ref_metrics.converged);
    assert!(ref_metrics.max_seam_gap_m < init_gap);
    let com_expected = com0 + v_cm0 * dt;
    let com_ref = com(&ref_state.x);
    assert!(
        (com_ref - com_expected).length() <= 1e-12,
        "ReferenceSolver COM drift: {:.3e} m",
        (com_ref - com_expected).length()
    );

    let phi_0 =
        implicit_euler_objective_zero_grav_no_damp(&compiled, &initial_state, &initial_state.x, dt);
    let phi_ref =
        implicit_euler_objective_zero_grav_no_damp(&compiled, &initial_state, &ref_state.x, dt);
    let compiled_arc = Arc::new(compiled);

    let mut prev_phi = phi_0;
    let mut x_vbd_200 = Vec::new();
    // VbdSettings::validate caps iterations <= 200.
    for iterations in [5usize, 20, 80, 200] {
        let vbd_settings = VbdSettings {
            dt,
            iterations,
            damping: 0.0,
            gravity: DVec3::ZERO,
            max_substeps: 1,
            ..Default::default()
        };
        let mut solver = VbdSolver::new(Arc::clone(&compiled_arc), None, &initial_state).unwrap();
        let mut st = initial_state.clone();
        let m = solver.step(&mut st, &vbd_settings, None).unwrap();
        assert_eq!(
            m.contacts, 0,
            "expected contact-free fanned step (iter={iterations})"
        );
        let phi =
            implicit_euler_objective_zero_grav_no_damp(&compiled_arc, &initial_state, &st.x, dt);
        assert!(
            phi < prev_phi,
            "VBD objective did not strictly descend at iter={iterations}: {phi} vs prev {prev_phi}"
        );
        assert!(
            phi >= phi_ref - 1e-11,
            "VBD objective below reference optimum: {phi} vs {phi_ref}"
        );
        prev_phi = phi;
        if iterations == 200 {
            x_vbd_200 = st.x;
        }
    }

    let max_diff = x_vbd_200
        .iter()
        .zip(&ref_state.x)
        .map(|(a, b)| a.distance(*b))
        .fold(0.0f64, f64::max);
    assert!(
        max_diff <= 1e-5,
        "VBD(200) did not converge to ReferenceSolver: max_diff={max_diff:.3e} m"
    );
    let com_vbd = com(&x_vbd_200);
    assert!(
        (com_vbd - com_ref).length() <= 1e-5,
        "VBD(200) COM drift vs ref: {:.3e} m",
        (com_vbd - com_ref).length()
    );
}

#[test]
fn physics_5_4_objectivity_reference_rigid_motion_and_vbd_translation_convergence() {
    // Spec §5.4 / Hostile Construction 29: exact energy/gradient/Hessian/ReferenceSolver
    // rigid-motion equivariance + exact VBD translation equivariance + rotated VBD convergence.
    let (compiled, initial_state) = build_fanned_3_panel_physics_fixture();
    let n = initial_state.x.len();
    let t_vec = DVec3::new(1.7, -0.9, 2.3);
    let r_quat = DQuat::from_euler(
        EulerRot::XYZ,
        37.0f64.to_radians(),
        (-53.0f64).to_radians(),
        112.0f64.to_radians(),
    );
    let r_mat = DMat3::from_quat(r_quat);

    let state_trans = State {
        x: initial_state.x.iter().map(|&p| p + t_vec).collect(),
        v: initial_state.v.clone(),
        time: initial_state.time,
    };
    let state_rot = State {
        x: initial_state
            .x
            .iter()
            .map(|&p| r_quat * p + t_vec)
            .collect(),
        v: initial_state.v.iter().map(|&v| r_quat * v).collect(),
        time: initial_state.time,
    };

    // 1-3: Seam energy, gradient, Hessian equivariance.
    let (e0, g0, h0) = assemble_seam_grad_hess(&compiled, &initial_state.x);
    let (e1, g1, h1) = assemble_seam_grad_hess(&compiled, &state_rot.x);
    assert!((e1 - e0).abs() <= 1e-12 * e0.max(1.0));

    let g_norm: f64 = g0.iter().map(|v| v * v).sum::<f64>().sqrt();
    for v in 0..n {
        let gv0 = DVec3::new(g0[3 * v], g0[3 * v + 1], g0[3 * v + 2]);
        let gv1 = DVec3::new(g1[3 * v], g1[3 * v + 1], g1[3 * v + 2]);
        assert!((gv1 - r_mat * gv0).length() <= 1e-11 * g_norm.max(1.0));
    }

    let ndof = 3 * n;
    let h_frob: f64 = h0.iter().map(|v| v * v).sum::<f64>().sqrt();
    for u in 0..n {
        for v in 0..n {
            let mut buv0 = DMat3::ZERO;
            let mut buv1 = DMat3::ZERO;
            for r in 0..3 {
                for c in 0..3 {
                    buv0.col_mut(c)[r] = h0[(3 * u + r) * ndof + (3 * v + c)];
                    buv1.col_mut(c)[r] = h1[(3 * u + r) * ndof + (3 * v + c)];
                }
            }
            let diff = buv1 - r_mat * buv0 * r_mat.transpose();
            let err = (0..3)
                .flat_map(|r| (0..3).map(move |c| diff.col(c)[r].powi(2)))
                .sum::<f64>()
                .sqrt();
            assert!(err <= 1e-11 * h_frob.max(1.0));
        }
    }

    // 4: ReferenceSolver rigid-motion equivariance (tight 1e-12 tolerances).
    let dt = 1.0 / 240.0;
    let ref_settings = SolverSettings {
        dt,
        gravity: DVec3::ZERO,
        damping: 0.0,
        newton_iterations: 50,
        pcg_iterations: 1000,
        absolute_tolerance: 1e-12,
        relative_tolerance: 1e-12,
    };
    let mut ref_base = initial_state.clone();
    let mut ref_rot = state_rot.clone();
    assert!(
        ReferenceSolver::step_garment(&compiled, &mut ref_base, &ref_settings, None)
            .unwrap()
            .converged
    );
    assert!(
        ReferenceSolver::step_garment(&compiled, &mut ref_rot, &ref_settings, None)
            .unwrap()
            .converged
    );
    for v in 0..n {
        let expected = r_quat * ref_base.x[v] + t_vec;
        assert!(
            (ref_rot.x[v] - expected).length() <= 1e-10,
            "ReferenceSolver rigid equivariance err at v={v}: {:.3e}",
            (ref_rot.x[v] - expected).length()
        );
    }

    // 5a: VBD pure translation equivariance (exact to <= 1e-11 m).
    let compiled_arc = Arc::new(compiled);
    let vbd_trans_settings = VbdSettings {
        dt,
        iterations: 20,
        damping: 0.0,
        gravity: DVec3::ZERO,
        max_substeps: 1,
        ..Default::default()
    };
    let mut solver_base = VbdSolver::new(Arc::clone(&compiled_arc), None, &initial_state).unwrap();
    let mut solver_trans = VbdSolver::new(Arc::clone(&compiled_arc), None, &state_trans).unwrap();
    let mut st_base = initial_state.clone();
    let mut st_trans = state_trans.clone();
    assert_eq!(
        solver_base
            .step(&mut st_base, &vbd_trans_settings, None)
            .unwrap()
            .contacts,
        0
    );
    assert_eq!(
        solver_trans
            .step(&mut st_trans, &vbd_trans_settings, None)
            .unwrap()
            .contacts,
        0
    );
    for v in 0..n {
        assert!(
            (st_trans.x[v] - (st_base.x[v] + t_vec)).length() <= 1e-11,
            "VBD translation equivariance err at v={v}: {:.3e}",
            (st_trans.x[v] - (st_base.x[v] + t_vec)).length()
        );
    }

    // 5b: VBD rotated fixed-point convergence across [10, 40, 200] sweeps.
    let mut prev_phi =
        implicit_euler_objective_zero_grav_no_damp(&compiled_arc, &state_rot, &state_rot.x, dt);
    let mut x_rot_200 = Vec::new();
    for iterations in [10usize, 40, 200] {
        let settings = VbdSettings {
            dt,
            iterations,
            damping: 0.0,
            gravity: DVec3::ZERO,
            max_substeps: 1,
            ..Default::default()
        };
        let mut solver = VbdSolver::new(Arc::clone(&compiled_arc), None, &state_rot).unwrap();
        let mut st = state_rot.clone();
        let m = solver.step(&mut st, &settings, None).unwrap();
        assert_eq!(m.contacts, 0);
        let phi = implicit_euler_objective_zero_grav_no_damp(&compiled_arc, &state_rot, &st.x, dt);
        assert!(
            phi < prev_phi,
            "rotated VBD Phi did not descend at iter={iterations}"
        );
        prev_phi = phi;
        if iterations == 200 {
            x_rot_200 = st.x;
        }
    }
    let max_err = x_rot_200
        .iter()
        .enumerate()
        .map(|(v, &p)| (p - (r_quat * ref_base.x[v] + t_vec)).length())
        .fold(0.0f64, f64::max);
    assert!(
        max_err <= 1e-5,
        "rotated VBD(200) did not converge to R*x_ref+t: max_err={max_err:.3e}"
    );
}

#[test]
fn physics_5_3_zero_seam_stiffness_limit_and_inactive_recovery() {
    // Spec §5.3 / Hostile Construction 30: k_HB -> 0+ recovers 2-layer dynamics monotonically,
    // and inactive_seams recovers exact 2-layer trajectory.
    let build_template = |eps_k: Option<f64>, permute_b_first: bool| {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let p_h = make_placed_rect_panel(
            "H",
            &fabric,
            0.20,
            0.15,
            3,
            3,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        );
        let p_a = make_placed_rect_panel(
            "A",
            &fabric,
            0.20,
            0.15,
            4,
            3,
            DVec3::new(0.0, 1.0, 0.006),
            DVec3::ZERO,
            vec![],
        );
        let p_b = make_placed_rect_panel(
            "B",
            &fabric,
            0.20,
            0.15,
            5,
            3,
            DVec3::new(0.0, 1.0, 0.025),
            DVec3::ZERO,
            vec![],
        );
        t.panels = if permute_b_first {
            vec![p_b, p_h, p_a]
        } else {
            vec![p_h, p_a, p_b]
        };
        t.seams.push(SeamSpec {
            id: "s_ha".into(),
            a: rect_ref("H", Side::Top, [0.0, 1.0]),
            b: rect_ref("A", Side::Top, [0.0, 1.0]),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: 2_000.0,
            allow_ease: false,
        });
        if let Some(k) = eps_k {
            t.seams.push(SeamSpec {
                id: "s_hb".into(),
                a: rect_ref("H", Side::Top, [0.0, 1.0]),
                b: rect_ref("B", Side::Top, [0.0, 1.0]),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: k,
                allow_ease: false,
            });
        }
        t
    };

    let base2 = Arc::new(build_template(None, false).compile().unwrap());
    let ha_end = base2.panels[1].vertices.end; // H and A vertices are 0..ha_end

    // 1. Static seam energy linearity across eps in [1e3, 1e1, 1e-1, 1e-4, 1e-6].
    let e2 = base2.seams[0].energy(&base2.initial_state.x);
    let unit3 = build_template(Some(1.0), false).compile().unwrap();
    let e_unit = unit3.seams[1].energy(&unit3.initial_state.x);
    for eps in [1e3, 1e1, 1e-1, 1e-4, 1e-6] {
        let g = build_template(Some(eps), false).compile().unwrap();
        let e_hb = g.seams[1].energy(&g.initial_state.x);
        let e3: f64 = g.seams.iter().map(|s| s.energy(&g.initial_state.x)).sum();
        assert!(
            (e_hb / eps - e_unit).abs() <= 1e-12 * e_unit.max(1.0),
            "static linearity (s_hb/eps) failed at eps={eps}"
        );
        assert!(
            (e3 - (e2 + eps * e_unit)).abs() <= 1e-12 * e3.max(1.0),
            "static additivity (e3 == e2 + eps*e_unit) failed at eps={eps}"
        );
    }

    // 2. ReferenceSolver 5 dynamic steps.
    let ref_settings = SolverSettings {
        dt: 1.0 / 240.0,
        gravity: DVec3::ZERO,
        damping: 2.0,
        newton_iterations: 100,
        pcg_iterations: 2000,
        absolute_tolerance: 1e-10,
        relative_tolerance: 1e-10,
    };
    let mut ref_base_state = base2.initial_state.clone();
    for _ in 0..5 {
        assert!(
            ReferenceSolver::step_garment(&base2, &mut ref_base_state, &ref_settings, None)
                .unwrap()
                .converged
        );
    }
    let mut prev_err = f64::INFINITY;
    for eps in [1e2, 1e0, 1e-2, 1e-4, 1e-6] {
        let g = build_template(Some(eps), false).compile().unwrap();
        let mut st = g.initial_state.clone();
        for _ in 0..5 {
            assert!(
                ReferenceSolver::step_garment(&g, &mut st, &ref_settings, None)
                    .unwrap()
                    .converged
            );
        }
        let err = (0..ha_end)
            .map(|v| st.x[v].distance(ref_base_state.x[v]))
            .fold(0.0f64, f64::max);
        assert!(
            err < prev_err,
            "ReferenceSolver diff not monotonic at eps={eps}: {err} >= {prev_err}"
        );
        prev_err = err;
    }
    assert!(
        prev_err <= 1e-9,
        "ReferenceSolver err at 1e-6: {prev_err:.3e}"
    );

    // 3. VbdSolver 5 dynamic steps (fixed [H, A, B] panel order).
    let vbd_settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 20,
        max_substeps: 1,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    let mut vbd_base_solver =
        VbdSolver::new(Arc::clone(&base2), None, &base2.initial_state).unwrap();
    let mut vbd_base_state = base2.initial_state.clone();
    for _ in 0..5 {
        vbd_base_solver
            .step(&mut vbd_base_state, &vbd_settings, None)
            .unwrap();
    }
    let mut prev_vbd_err = f64::INFINITY;
    for eps in [1e2, 1e0, 1e-2, 1e-4, 1e-6] {
        let g = Arc::new(build_template(Some(eps), false).compile().unwrap());
        let mut solver = VbdSolver::new(Arc::clone(&g), None, &g.initial_state).unwrap();
        let mut st = g.initial_state.clone();
        for _ in 0..5 {
            solver.step(&mut st, &vbd_settings, None).unwrap();
        }
        let err = (0..ha_end)
            .map(|v| st.x[v].distance(vbd_base_state.x[v]))
            .fold(0.0f64, f64::max);
        assert!(
            err < prev_vbd_err,
            "VBD diff not monotonic at eps={eps}: {err} >= {prev_vbd_err}"
        );
        prev_vbd_err = err;
    }
    assert!(prev_vbd_err <= 1e-8, "VBD err at 1e-6: {prev_vbd_err:.3e}");

    // 4. Exact recovery via inactive_seams on [H, A, B] (bit-identical) and [B, H, A] (<= 1e-13 m).
    let mut t_inact = build_template(Some(50_000.0), false);
    t_inact.inactive_seams.insert("s_hb".into());
    let g_inact = Arc::new(t_inact.compile().unwrap());
    let mut st_ref_inact = g_inact.initial_state.clone();
    for _ in 0..5 {
        ReferenceSolver::step_garment(&g_inact, &mut st_ref_inact, &ref_settings, None).unwrap();
    }
    let mut solver_inact =
        VbdSolver::new(Arc::clone(&g_inact), None, &g_inact.initial_state).unwrap();
    let mut st_vbd_inact = g_inact.initial_state.clone();
    for _ in 0..5 {
        solver_inact
            .step(&mut st_vbd_inact, &vbd_settings, None)
            .unwrap();
    }
    for v in 0..ha_end {
        assert_eq!(
            st_ref_inact.x[v].to_array().map(f64::to_bits),
            ref_base_state.x[v].to_array().map(f64::to_bits)
        );
        assert_eq!(
            st_vbd_inact.x[v].to_array().map(f64::to_bits),
            vbd_base_state.x[v].to_array().map(f64::to_bits)
        );
    }

    let mut t_perm = build_template(Some(50_000.0), true);
    t_perm.inactive_seams.insert("s_hb".into());
    let g_perm = t_perm.compile().unwrap();
    let mut st_perm = g_perm.initial_state.clone();
    for _ in 0..5 {
        ReferenceSolver::step_garment(&g_perm, &mut st_perm, &ref_settings, None).unwrap();
    }
    for panel_id in ["H", "A"] {
        let r_base = panel_range(&base2, panel_id);
        let r_perm = panel_range(&g_perm, panel_id);
        for (vb, vp) in r_base.zip(r_perm) {
            assert!(
                st_perm.x[vp].distance(ref_base_state.x[vb]) <= 1e-13,
                "permuted inactive_seams recovery err on {panel_id}"
            );
        }
    }
}

#[test]
fn hostile_31_cycle_vs_star_stiffness_and_independent_seam_folds() {
    // Hostile Construction 31a: Cycle has stronger A-B coupling than Star (proving 3rd seam is assembled).
    let build_31a = |with_ab: bool| {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.20,
                0.10,
                4,
                2,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "A",
                &fabric,
                0.20,
                0.10,
                4,
                2,
                DVec3::new(0.0, 1.0, 0.008),
                DVec3::new(10.0, 0.0, 0.0),
                vec![Corner::BottomLeft, Corner::BottomRight],
            ),
            make_placed_rect_panel(
                "B",
                &fabric,
                0.20,
                0.10,
                4,
                2,
                DVec3::new(0.0, 1.0, -0.008),
                DVec3::new(-10.0, 0.0, 0.0),
                vec![Corner::BottomLeft, Corner::BottomRight],
            ),
        ];
        let mk = |id: &str, p1: &str, p2: &str| {
            let mut s = make_seam(
                id,
                rect_ref(p1, Side::Top, [0.0, 1.0]),
                rect_ref(p2, Side::Top, [0.0, 1.0]),
                false,
            );
            s.stiffness = 2_000.0;
            s
        };
        t.seams.push(mk("s_ha", "H", "A"));
        t.seams.push(mk("s_hb", "H", "B"));
        if with_ab {
            t.seams.push(mk("s_ab", "A", "B"));
        }
        t
    };
    let c_star = build_31a(false).compile().unwrap();
    let c_cycle = build_31a(true).compile().unwrap();
    assert!(c_star.warnings.is_empty());
    assert_eq!(c_cycle.warnings.len(), 1);
    let ref_settings = SolverSettings {
        dt: 1.0 / 240.0,
        gravity: DVec3::ZERO,
        damping: 4.0,
        newton_iterations: 100,
        pcg_iterations: 1000,
        absolute_tolerance: 1e-8,
        relative_tolerance: 1e-8,
    };
    let mut s_star = c_star.initial_state.clone();
    let mut s_cycle = c_cycle.initial_state.clone();
    for _ in 0..25 {
        assert!(
            ReferenceSolver::step_garment(&c_star, &mut s_star, &ref_settings, None)
                .unwrap()
                .converged
        );
        assert!(
            ReferenceSolver::step_garment(&c_cycle, &mut s_cycle, &ref_settings, None)
                .unwrap()
                .converged
        );
    }
    let ab_gap = |c: &CompiledGarment, st: &State| -> f64 {
        let a_r = panel_range(c, "A");
        let b_r = panel_range(c, "B");
        let a_top: Vec<usize> = a_r.filter(|&v| c.mesh.uv[v].y <= 1e-9).collect();
        let b_top: Vec<usize> = b_r.filter(|&v| c.mesh.uv[v].y <= 1e-9).collect();
        a_top
            .iter()
            .zip(&b_top)
            .map(|(&va, &vb)| st.x[va].distance(st.x[vb]))
            .fold(0.0f64, f64::max)
    };
    let gap_star = ab_gap(&c_star, &s_star);
    let gap_cycle = ab_gap(&c_cycle, &s_cycle);
    assert!(
        gap_cycle < 0.5 * gap_star,
        "expected cycle A-B gap ({gap_cycle:.5}) < 0.5 * star ({gap_star:.5})"
    );

    // Hostile Construction 31b: independent SeamFold hinges on both s_ha and s_hb.
    let mut t_fold = base_v2_template();
    let fabric = t_fold.fabrics[0].id.clone();
    t_fold.panels = vec![
        make_placed_rect_panel(
            "H",
            &fabric,
            0.20,
            0.15,
            3,
            3,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        make_placed_rect_panel(
            "A",
            &fabric,
            0.20,
            0.15,
            3,
            3,
            DVec3::new(0.0, 1.0, 0.010),
            DVec3::new(45.0, 0.0, 0.0),
            vec![],
        ),
        make_placed_rect_panel(
            "B",
            &fabric,
            0.20,
            0.15,
            3,
            3,
            DVec3::new(0.0, 1.0, -0.010),
            DVec3::new(-45.0, 0.0, 0.0),
            vec![],
        ),
    ];
    t_fold.seams.push(make_seam(
        "s_ha",
        rect_ref("H", Side::Top, [0.0, 1.0]),
        rect_ref("A", Side::Top, [0.0, 1.0]),
        false,
    ));
    t_fold.seams.push(make_seam(
        "s_hb",
        rect_ref("H", Side::Top, [0.0, 1.0]),
        rect_ref("B", Side::Top, [0.0, 1.0]),
        false,
    ));
    let unfolded_hinges = t_fold.compile().unwrap().mesh.hinges.len();
    let mut t_one = t_fold.clone();
    t_one.seam_folds.insert(
        "s_ha".into(),
        SeamFold {
            angle: 120.0,
            strength: 1.0,
        },
    );
    let one_fold_hinges = t_one.compile().unwrap().mesh.hinges.len();
    let mut t_both = t_one;
    t_both.seam_folds.insert(
        "s_hb".into(),
        SeamFold {
            angle: 240.0,
            strength: 1.0,
        },
    );
    let c_both = Arc::new(t_both.compile().unwrap());
    assert!(audit_report(&t_both).unwrap().valid);
    assert!(one_fold_hinges > unfolded_hinges);
    assert_eq!(
        c_both.mesh.hinges.len(),
        unfolded_hinges + 2 * (one_fold_hinges - unfolded_hinges)
    );
    let mut solver = VbdSolver::new(Arc::clone(&c_both), None, &c_both.initial_state).unwrap();
    let mut st = c_both.initial_state.clone();
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 15,
        damping: 2.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    for _ in 0..20 {
        solver.step(&mut st, &settings, None).unwrap();
    }
    assert!(st.x.iter().all(|p| p.is_finite()));
}

#[test]
fn hostile_32_v1_legacy_rectangle_stack_and_multicomponent_cycles_reversed_leaf() {
    // Hostile Construction 32a: GarmentTemplate version == 1 legacy rectangle 3-layer stack.
    {
        let mut t = GarmentTemplate::two_panel_demo();
        assert_eq!(t.version, 1);
        let p0_id = t.panels[0].id.clone();
        let p1_id = t.panels[1].id.clone();
        t.panels[0].placement.translation = DVec3::new(0.0, 1.0, 0.0);
        t.panels[0].placement.rotation_degrees = DVec3::ZERO;
        t.panels[0].pins = vec![Corner::TopLeft, Corner::BottomLeft];
        t.panels[1].placement.translation = DVec3::new(0.0, 1.0, -0.004);
        t.panels[1].placement.rotation_degrees = DVec3::ZERO;
        t.panels[1].pins.clear();
        let mut third = t.panels[1].clone();
        third.id = "third".into();
        third.name = "third".into();
        third.placement.translation = DVec3::new(0.0, 1.0, 0.004);
        third.placement.rotation_degrees = DVec3::ZERO;
        t.panels.push(third);
        t.seams = vec![
            SeamSpec {
                id: "s01".into(),
                a: rect_ref(&p0_id, Side::Right, [0.0, 1.0]),
                b: rect_ref(&p1_id, Side::Left, [0.0, 1.0]),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
            SeamSpec {
                id: "s02".into(),
                a: rect_ref(&p0_id, Side::Right, [0.0, 1.0]),
                b: rect_ref("third", Side::Left, [0.0, 1.0]),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
        ];

        let c = Arc::new(t.compile().unwrap());
        assert!(audit_report(&t).unwrap().valid);
        assert_global_exclusion_invariants("hostile_32a", &c);
        let p1_r = panel_range(&c, &p1_id);
        let p3_r = panel_range(&c, "third");
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&[u, w]| (p1_r.contains(&u) && p3_r.contains(&w))
                    || (p3_r.contains(&u) && p1_r.contains(&w)))
        );
        assert!(
            c.seams
                .iter()
                .all(|s| s.weld_pairs.as_deref() == Some(&[][..]))
        );

        let mut solver = VbdSolver::new(Arc::clone(&c), None, &c.initial_state).unwrap();
        let mut st = c.initial_state.clone();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 20,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        for _ in 0..45 {
            solver.step(&mut st, &settings, None).unwrap();
        }
        for s in &c.seams {
            assert!(
                s.max_gap(&st.x) < 0.002,
                "v1 seam {} gap={:.5}",
                s.id,
                s.max_gap(&st.x)
            );
        }
    }

    // Hostile Construction 32b: 3 disconnected components (2 cycles + 1 acyclic star with per-leaf reversed).
    {
        let mut t = multi_rect_template(&[
            ("H1", 0.15, 0.24, 2, 6),
            ("A1", 0.15, 0.24, 2, 6),
            ("B1", 0.15, 0.24, 2, 6),
            ("H2", 0.15, 0.24, 2, 6),
            ("D2", 0.15, 0.24, 2, 6),
            ("E2", 0.15, 0.24, 2, 6),
            ("P3_a", 0.15, 0.20, 2, 2),
            ("P3_b", 0.15, 0.20, 2, 2),
            ("Q3_a", 0.15, 0.20, 2, 2),
            ("Q3_b", 0.15, 0.20, 2, 2),
            ("T3", 0.15, 0.20, 2, 2),
        ]);
        // Component 1: cycle (c1_ab, c1_ha, c1_hb)
        t.seams.push(make_seam(
            "c1_ha",
            rect_ref("H1", Side::Right, [0.0, 1.0]),
            rect_ref("A1", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "c1_hb",
            rect_ref("H1", Side::Right, [0.0, 1.0]),
            rect_ref("B1", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "c1_ab",
            rect_ref("A1", Side::Right, [0.0, 1.0]),
            rect_ref("B1", Side::Right, [0.0, 1.0]),
            false,
        ));
        // Component 2: cycle (c2_de, c2_hd, c2_he)
        t.seams.push(make_seam(
            "c2_hd",
            rect_ref("H2", Side::Right, [0.0, 1.0]),
            rect_ref("D2", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "c2_he",
            rect_ref("H2", Side::Right, [0.0, 1.0]),
            rect_ref("E2", Side::Right, [0.0, 1.0]),
            false,
        ));
        t.seams.push(make_seam(
            "c2_de",
            rect_ref("D2", Side::Right, [0.0, 1.0]),
            rect_ref("E2", Side::Right, [0.0, 1.0]),
            false,
        ));
        // Component 3: chain with a.reversed = true on P3_a, a_tail[0].reversed = false on P3_b.
        let mut rev_a = rect_ref("P3_a", Side::Right, [0.0, 1.0]);
        rev_a.reversed = true;
        t.seams.push(SeamSpec {
            id: "s3_chain".into(),
            a: rev_a,
            a_tail: vec![rect_ref("P3_b", Side::Right, [0.0, 1.0])],
            b: rect_ref("Q3_a", Side::Right, [0.0, 1.0]),
            b_tail: vec![rect_ref("Q3_b", Side::Right, [0.0, 1.0])],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seams.push(make_seam(
            "s3_t3",
            rect_ref("T3", Side::Right, [0.0, 1.0]),
            rect_ref("P3_a", Side::Right, [0.0, 1.0]),
            false,
        ));

        let c = t.compile().unwrap();
        assert_global_exclusion_invariants("hostile_32b", &c);
        let aud = audit_report(&t).unwrap();
        assert!(aud.valid);
        let expected_w1 = "Redundant seam cycle (c1_ab, c1_ha, c1_hb) adds stiffness; star topology is recommended";
        let expected_w2 = "Redundant seam cycle (c2_de, c2_hd, c2_he) adds stiffness; star topology is recommended";
        assert_eq!(
            c.warnings,
            vec![expected_w1.to_string(), expected_w2.to_string()]
        );
        assert_eq!(aud.warnings.len(), 2);
        assert_eq!(aud.warnings[0].message, expected_w1);
        assert_eq!(aud.warnings[1].message, expected_w2);

        // Zero cross-component exclusions.
        let comp_of = |v: usize| -> usize {
            let pid = semantic_vertex(&c, v).0;
            if matches!(pid.as_str(), "H1" | "A1" | "B1") {
                1
            } else if matches!(pid.as_str(), "H2" | "D2" | "E2") {
                2
            } else {
                3
            }
        };
        for [u, w] in c.contact_exclusions() {
            assert_eq!(
                comp_of(u),
                comp_of(w),
                "cross-component exclusion [{u}, {w}]"
            );
        }

        // Component 3 reversed leaf pairing: T3(y=0.0) <-> P3_a(y=0.0) <-> Q3_a(y=0.20, s=0.5),
        // and T3(y=0.20) <-> P3_a(y=0.20) <-> Q3_a(y=0.0, s=0.0).
        let right_v = |panel: &str, y: f64| -> usize {
            panel_range(&c, panel)
                .find(|&v| {
                    (c.mesh.uv[v].x - 0.15).abs() < 1e-9 && (c.mesh.uv[v].y - y).abs() < 1e-9
                })
                .unwrap()
        };
        let t3_top = right_v("T3", 0.0);
        let t3_bot = right_v("T3", 0.20);
        let q3a_top = right_v("Q3_a", 0.0);
        let q3a_bot = right_v("Q3_a", 0.20);
        assert!(
            c.extra_seam_exclusions
                .contains(&[t3_top.min(q3a_bot), t3_top.max(q3a_bot)])
        );
        assert!(
            c.extra_seam_exclusions
                .contains(&[t3_bot.min(q3a_top), t3_bot.max(q3a_top)])
        );
        assert!(
            !c.extra_seam_exclusions
                .contains(&[t3_top.min(q3a_top), t3_top.max(q3a_top)])
        );
        assert!(
            !c.extra_seam_exclusions
                .contains(&[t3_bot.min(q3a_bot), t3_bot.max(q3a_bot)])
        );

        // s3_chain weld_pairs skips [0, 0.5] (omits left-limit (P3_a_top, Q3_a_bot) at s=0.5)
        // and keeps right-limit (P3_b_top, Q3_b_top) at s=0.5.
        let s3_chain = c.seams.iter().find(|s| s.id == "s3_chain").unwrap();
        let p3a_top = right_v("P3_a", 0.0);
        let p3b_top = right_v("P3_b", 0.0);
        let q3b_top = right_v("Q3_b", 0.0);
        assert!(!has_exact_vertex_pair(
            s3_chain.weld_pairs(),
            p3a_top,
            q3a_bot
        ));
        assert!(has_exact_vertex_pair(
            s3_chain.weld_pairs(),
            p3b_top,
            q3b_top
        ));
    }
}

fn assert_fast_path_and_bit_identical_vbd(label: &str, t: &GarmentTemplate, steps: usize) {
    let compiled = Arc::new(
        t.compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}")),
    );
    let audit = audit_report(t).unwrap_or_else(|e| panic!("{label}: audit failed: {e}"));
    assert!(
        audit.valid,
        "{label}: audit must be valid, got seams={:?}",
        audit.seams
    );
    assert!(
        audit.warnings.is_empty(),
        "{label}: audit warnings must be empty, got {:?}",
        audit.warnings
    );
    assert_exclusions_unchanged(label, &compiled);
    for seam in &compiled.seams {
        assert_eq!(
            seam.weld_pairs, None,
            "{label}: seam {} must stay on fast path (weld_pairs == None)",
            seam.id
        );
    }

    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 15,
        damping: 2.0,
        gravity: DVec3::new(0.0, -9.81, 0.0),
        ..Default::default()
    };
    let mut solver_new = VbdSolver::new(Arc::clone(&compiled), None, &compiled.initial_state)
        .unwrap_or_else(|e| panic!("{label}: VbdSolver::new failed: {e}"));
    let mut state_new = compiled.initial_state.clone();

    let mut solver_legacy = VbdSolver::new(Arc::clone(&compiled), None, &compiled.initial_state)
        .unwrap_or_else(|e| panic!("{label}: legacy VbdSolver::new failed: {e}"));
    install_legacy_world(&compiled, &mut solver_legacy, &compiled.initial_state.x);
    let mut state_legacy = compiled.initial_state.clone();

    for step in 0..steps {
        solver_new
            .step(&mut state_new, &settings, None)
            .unwrap_or_else(|e| panic!("{label}: new step {step} failed: {e}"));
        solver_legacy
            .step(&mut state_legacy, &settings, None)
            .unwrap_or_else(|e| panic!("{label}: legacy step {step} failed: {e}"));
    }
    for (i, (xn, xl)) in state_new.x.iter().zip(&state_legacy.x).enumerate() {
        assert_eq!(
            [xn.x.to_bits(), xn.y.to_bits(), xn.z.to_bits()],
            [xl.x.to_bits(), xl.y.to_bits(), xl.z.to_bits()],
            "{label}: vertex {i} position diverged from legacy after {steps} VBD steps ({xn:?} vs {xl:?})"
        );
    }
    for (i, (vn, vl)) in state_new.v.iter().zip(&state_legacy.v).enumerate() {
        assert_eq!(
            [vn.x.to_bits(), vn.y.to_bits(), vn.z.to_bits()],
            [vl.x.to_bits(), vl.y.to_bits(), vl.z.to_bits()],
            "{label}: vertex {i} velocity diverged from legacy after {steps} VBD steps ({vn:?} vs {vl:?})"
        );
    }
}

#[test]
fn b1_case_a_side_bottom_nx1_abutting_1e12_keeps_fast_path_and_bit_identical_vbd() {
    // Review B1 Case A (v0 > v1 on Side::Bottom, nx = 1):
    // H (0.20 x 0.20, 1x1) sewn to P1 and P2 along H.Bottom with exact 71da698-valid 1e-12 touch.
    // Includes both c = 0.30 (1.0 - (0.30 - 1e-12) rounds up by +1 ULP to 1.0000889e-12 > 1e-12)
    // and c = 0.40 (matching the review's geometry).
    for (tag, hi1, lo2, w1, w2) in [
        ("c0.30", 0.30, 0.30 - 1.0e-12, 0.06, 0.14),
        ("c0.40", 0.40, 0.40 - 1.0e-12, 0.08, 0.12),
    ] {
        assert!(
            lo2 >= hi1 - 1e-12,
            "{tag} must satisfy 71da698 touching comparator"
        );
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.20,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.20, 0.0),
                DVec3::ZERO,
                vec![Corner::TopLeft, Corner::TopRight],
            ),
            make_placed_rect_panel(
                "P1",
                &fabric,
                w1,
                0.20,
                1,
                1,
                DVec3::new(0.20 - w1, 0.99, 0.002),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "P2",
                &fabric,
                w2,
                0.20,
                1,
                1,
                DVec3::new(0.0, 0.99, -0.002),
                DVec3::ZERO,
                vec![],
            ),
        ];
        t.seams = vec![
            make_seam(
                "s1",
                rect_ref("H", Side::Bottom, [0.0, hi1]),
                rect_ref("P1", Side::Top, [0.0, 1.0]),
                true,
            ),
            make_seam(
                "s2",
                rect_ref("H", Side::Bottom, [lo2, 1.0]),
                rect_ref("P2", Side::Top, [0.0, 1.0]),
                true,
            ),
        ];
        assert_fast_path_and_bit_identical_vbd(&format!("b1_case_a_{tag}"), &t, 10);
    }
}

#[test]
fn b1_case_b_side_top_nx3_abutting_1e12_keeps_fast_path_and_bit_identical_vbd() {
    // Review B1 Case B (v0 < v1 on Side::Top, nx = 3):
    // H (0.20 x 0.20, 3x2) sewn to P1 and P2 along H.Top with exact 71da698-valid 1e-12 touch.
    // Includes c = 0.15 + 1e-12 vs 0.15 (ULP-amplified above 3e-12 on nx=3 Side::Top) and c = 0.50.
    for (tag, hi1, lo2, w1, w2) in [
        ("c0.15", 0.15 + 1.0e-12, 0.15, 0.03, 0.17),
        ("c0.50", 0.50, 0.50 - 1.0e-12, 0.10, 0.10),
    ] {
        assert!(
            lo2 >= hi1 - 1e-12,
            "{tag} must satisfy 71da698 touching comparator"
        );
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.20,
                0.20,
                3,
                2,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![Corner::BottomLeft, Corner::BottomRight],
            ),
            make_placed_rect_panel(
                "P1",
                &fabric,
                w1,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.21, 0.002),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "P2",
                &fabric,
                w2,
                0.20,
                1,
                1,
                DVec3::new(w1, 1.21, -0.002),
                DVec3::ZERO,
                vec![],
            ),
        ];
        t.seams = vec![
            make_seam(
                "s1",
                rect_ref("H", Side::Top, [0.0, hi1]),
                rect_ref("P1", Side::Bottom, [0.0, 1.0]),
                true,
            ),
            make_seam(
                "s2",
                rect_ref("H", Side::Top, [lo2, 1.0]),
                rect_ref("P2", Side::Bottom, [0.0, 1.0]),
                true,
            ),
        ];
        assert_fast_path_and_bit_identical_vbd(&format!("b1_case_b_{tag}"), &t, 10);
    }
}

#[test]
fn b1_case_c1_same_partner_abutting_1e12_compiles_and_keeps_fast_path() {
    // Review B1 Case C1 (same partner on 71da698 limit):
    // H sewn to the SAME partner P along two abutting stretches within 1e-12.
    // Tested on both Side::Bottom (nx=1, c=0.30) and Side::Top (nx=3, c=0.15 and nx=1, c=0.50).
    for (tag, side, nx, hi1, lo2) in [
        (
            "bottom_nx1_c0.30",
            Side::Bottom,
            1usize,
            0.30,
            0.30 - 1.0e-12,
        ),
        ("top_nx3_c0.15", Side::Top, 3usize, 0.15 + 1.0e-12, 0.15),
        ("top_nx1_c0.50", Side::Top, 1usize, 0.50, 0.50 - 1.0e-12),
    ] {
        assert!(
            lo2 >= hi1 - 1e-12,
            "{tag} must satisfy 71da698 touching comparator"
        );
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![
            make_placed_rect_panel(
                "H",
                &fabric,
                0.20,
                0.20,
                nx,
                1,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![Corner::BottomLeft, Corner::BottomRight],
            ),
            make_placed_rect_panel(
                "P",
                &fabric,
                0.20,
                0.20,
                2,
                1,
                DVec3::new(0.0, 1.21, 0.002),
                DVec3::ZERO,
                vec![],
            ),
        ];
        t.seams = vec![
            make_seam(
                "s1",
                rect_ref("H", side, [0.0, hi1]),
                rect_ref("P", Side::Bottom, [0.0, hi1]),
                true,
            ),
            make_seam(
                "s2",
                rect_ref("H", side, [lo2, 1.0]),
                rect_ref("P", Side::Bottom, [hi1, 1.0]),
                true,
            ),
        ];
        assert_fast_path_and_bit_identical_vbd(&format!("b1_case_c1_{tag}"), &t, 10);

        // Also verify Rule 2 Level 2 passes C1 when an unrelated 3-layer stack forces
        // `overlapping_edges` to be non-empty.
        t.panels.extend([
            make_placed_rect_panel(
                "S_H",
                &fabric,
                0.15,
                0.15,
                1,
                1,
                DVec3::new(0.5, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "S_A",
                &fabric,
                0.15,
                0.15,
                1,
                1,
                DVec3::new(0.5, 1.0, 0.01),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "S_B",
                &fabric,
                0.15,
                0.15,
                1,
                1,
                DVec3::new(0.5, 1.0, -0.01),
                DVec3::ZERO,
                vec![],
            ),
        ]);
        t.seams.extend([
            make_seam(
                "s_sa",
                rect_ref("S_H", Side::Top, [0.0, 1.0]),
                rect_ref("S_A", Side::Top, [0.0, 1.0]),
                false,
            ),
            make_seam(
                "s_sb",
                rect_ref("S_H", Side::Top, [0.0, 1.0]),
                rect_ref("S_B", Side::Top, [0.0, 1.0]),
                false,
            ),
        ]);
        let with_stack = t
            .compile()
            .unwrap_or_else(|e| panic!("b1_case_c1_{tag} with active stack failed: {e}"));
        assert!(audit_report(&t).unwrap().valid);
        for id in ["s1", "s2"] {
            let seam = with_stack.seams.iter().find(|s| s.id == id).unwrap();
            assert_eq!(
                seam.weld_pairs, None,
                "b1_case_c1_{tag}: {id} weld_pairs must stay None"
            );
        }
    }
}

#[test]
fn b1_case_c2_single_seam_self_fold_1e12_compiles_and_keeps_fast_path() {
    // Review B1 Case C2 (single-seam self-fold on 71da698 limit):
    // Single seam folding one boundary onto itself with exact 1e-12 touch (reverse_b = true).
    for (tag, side, nx, hi1, lo2) in [
        (
            "bottom_nx1_c0.30",
            Side::Bottom,
            1usize,
            0.30,
            0.30 - 1.0e-12,
        ),
        ("top_nx3_c0.15", Side::Top, 3usize, 0.15 + 1.0e-12, 0.15),
        ("top_nx1_c0.50", Side::Top, 1usize, 0.50, 0.50 - 1.0e-12),
    ] {
        assert!(
            lo2 >= hi1 - 1e-12,
            "{tag} must satisfy 71da698 touching comparator"
        );
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels = vec![make_placed_rect_panel(
            "H",
            &fabric,
            0.20,
            0.20,
            nx,
            1,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![Corner::BottomLeft, Corner::BottomRight],
        )];
        let mut sf = make_seam(
            "s_fold",
            rect_ref("H", side, [0.0, hi1]),
            rect_ref("H", side, [lo2, 1.0]),
            true,
        );
        sf.reverse_b = true;
        sf.stiffness = 1_000.0;
        t.seams = vec![sf];
        assert_fast_path_and_bit_identical_vbd(&format!("b1_case_c2_{tag}"), &t, 10);

        // Also verify Rule 1 Part B passes C2 when an unrelated 3-layer stack forces
        // `overlapping_edges` to be non-empty.
        t.panels.extend([
            make_placed_rect_panel(
                "S_H",
                &fabric,
                0.15,
                0.15,
                1,
                1,
                DVec3::new(0.5, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "S_A",
                &fabric,
                0.15,
                0.15,
                1,
                1,
                DVec3::new(0.5, 1.0, 0.01),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "S_B",
                &fabric,
                0.15,
                0.15,
                1,
                1,
                DVec3::new(0.5, 1.0, -0.01),
                DVec3::ZERO,
                vec![],
            ),
        ]);
        t.seams.extend([
            make_seam(
                "s_sa",
                rect_ref("S_H", Side::Top, [0.0, 1.0]),
                rect_ref("S_A", Side::Top, [0.0, 1.0]),
                false,
            ),
            make_seam(
                "s_sb",
                rect_ref("S_H", Side::Top, [0.0, 1.0]),
                rect_ref("S_B", Side::Top, [0.0, 1.0]),
                false,
            ),
        ]);
        let with_stack = t
            .compile()
            .unwrap_or_else(|e| panic!("b1_case_c2_{tag} with active stack failed: {e}"));
        assert!(audit_report(&t).unwrap().valid);
        let fold = with_stack.seams.iter().find(|s| s.id == "s_fold").unwrap();
        assert_eq!(
            fold.weld_pairs, None,
            "b1_case_c2_{tag}: s_fold weld_pairs must stay None"
        );
    }
}

#[test]
fn l1_full_3503_case_overlap_slack_sweep_matches_71da698() {
    // Re-runs the full 3,503-case overlap-slack sweep from review-v029-a2c.md Check 1 against
    // the exact 71da698 boundary-parameter comparator `lo < hi - 1e-12`, covering:
    //  1. Rectangle edges: 4 sides x nx in {1, 2, 3, 7} x c in {0.15, 0.30, 0.50} x 3 topologies
    //     x 11 overlaps x 2 directions (3,168 cases).
    //  2. Refined polygon edge (0.20 x 25.0 m, 2 mm RefineZone, Δk < 1e-4) x 3 topologies x 22 (66).
    //  3. Compiled internal-line micro-edges (300 m with 2 um segment Δk=6.7e-9, 950 m with
    //     1.1 um segment Δk=1.16e-9) split inside micro-edge & at macro/micro boundary
    //     x 3 topologies x 22 (264).
    //  4. Extreme M:N length-ratio chain (50.0 m + 0.01 m vs 50.01 m same_partner) x 5 (5).
    // Total: 3,168 + 66 + 264 + 5 = 3,503 cases.
    let overlaps = [
        0.0, 1e-13, 5e-13, 9e-13, 1.0e-12, 1.01e-12, 1.1e-12, 2.0e-12, 1.0e-11, 1.0e-9, 1.0e-6,
    ];
    let mut total_cases = 0usize;
    let mut same_or_fold_checked = 0usize;
    let mut diff_fast_path = 0usize;
    let mut diff_overlap_sliver = 0usize;
    let mut diff_overlap_active = 0usize;

    let check_case = |tag: &str,
                      t: &GarmentTemplate,
                      topology: &str,
                      hi1: f64,
                      lo2: f64,
                      boundary_len_m: f64,
                      total_cases: &mut usize,
                      same_or_fold_checked: &mut usize,
                      diff_fast_path: &mut usize,
                      diff_overlap_sliver: &mut usize,
                      diff_overlap_active: &mut usize| {
        *total_cases += 1;
        // Exact 71da698 comparator: `lo1.max(lo2) < hi1.min(hi2) - 1e-12`, where lo1=0, hi2=1.
        let legacy_accepts = lo2 >= hi1 - 1e-12;
        let compiled = t.compile();
        let audit = audit_report(t).expect("audit_report must succeed");
        assert_eq!(
            compiled.is_ok(),
            audit.valid,
            "{tag}: compile/audit parity broken (compile={:?}, audit.valid={})",
            compiled.as_ref().err(),
            audit.valid
        );

        match topology {
            "same" | "fold" => {
                *same_or_fold_checked += 1;
                if legacy_accepts {
                    let g = compiled.unwrap_or_else(|e| {
                        panic!("{tag}: 71da698-valid {topology} case must compile, got: {e}")
                    });
                    assert!(
                        g.extra_seam_exclusions.is_empty(),
                        "{tag}: 71da698-valid {topology} case must emit zero extra exclusions"
                    );
                    assert!(
                        g.seams.iter().all(|s| s.weld_pairs.is_none()),
                        "{tag}: 71da698-valid {topology} case must keep weld_pairs == None"
                    );
                } else {
                    assert!(
                        compiled.is_err(),
                        "{tag}: 71da698-rejected {topology} case must be rejected"
                    );
                }
            }
            "diff" => {
                let g = compiled.unwrap_or_else(|e| {
                    panic!("{tag}: distinct-partner case must compile, got: {e}")
                });
                if legacy_accepts {
                    *diff_fast_path += 1;
                    assert!(
                        g.extra_seam_exclusions.is_empty(),
                        "{tag}: 71da698-valid diff case must stay on fast path (zero extra exclusions)"
                    );
                    assert!(
                        g.seams.iter().all(|s| s.weld_pairs.is_none()),
                        "{tag}: 71da698-valid diff case must keep weld_pairs == None"
                    );
                } else {
                    let phys_ov_m = (hi1 - lo2).max(0.0) * boundary_len_m;
                    if phys_ov_m > 1e-5 + 1e-9 {
                        *diff_overlap_active += 1;
                        assert!(
                            g.seams.iter().all(|s| s.weld_pairs.is_some()),
                            "{tag}: >10 um physical overlap ({phys_ov_m:.3e} m) must activate weld_pairs"
                        );
                    } else if phys_ov_m < 1e-5 - 1e-9 {
                        *diff_overlap_sliver += 1;
                        assert!(
                            g.extra_seam_exclusions.is_empty(),
                            "{tag}: <=10 um sliver ({phys_ov_m:.3e} m) must stay on fast path"
                        );
                        assert!(
                            g.seams.iter().all(|s| s.weld_pairs.is_none()),
                            "{tag}: <=10 um sliver ({phys_ov_m:.3e} m) must keep weld_pairs == None"
                        );
                    }
                }
            }
            _ => unreachable!(),
        }
    };

    let base = base_v2_template();
    let fabric = base.fabrics[0].id.clone();

    // 1. Rectangle sweep: 4 sides x nx in {1, 2, 3, 7} x c in {0.15, 0.30, 0.50} x 3 topologies x 22
    for side in [Side::Top, Side::Bottom, Side::Left, Side::Right] {
        for nx in [1usize, 2, 3, 7] {
            let mut t_rect = base.clone();
            t_rect.panels = vec![
                make_placed_rect_panel(
                    "H",
                    &fabric,
                    0.30,
                    0.30,
                    nx,
                    nx,
                    DVec3::new(0.0, 1.0, 0.0),
                    DVec3::ZERO,
                    vec![],
                ),
                make_placed_rect_panel(
                    "P1",
                    &fabric,
                    0.30,
                    0.30,
                    1,
                    1,
                    DVec3::new(0.0, 1.4, 0.02),
                    DVec3::ZERO,
                    vec![],
                ),
                make_placed_rect_panel(
                    "P2",
                    &fabric,
                    0.30,
                    0.30,
                    1,
                    1,
                    DVec3::new(0.0, 1.4, -0.02),
                    DVec3::ZERO,
                    vec![],
                ),
            ];
            for &c in &[0.15, 0.30, 0.50] {
                for &ov in &overlaps {
                    for (dir_tag, hi1, lo2) in [("minus", c, c - ov), ("plus", c + ov, c)] {
                        // diff
                        t_rect.seams = vec![
                            make_seam(
                                "s1",
                                rect_ref("H", side, [0.0, hi1]),
                                rect_ref("P1", Side::Top, [0.0, 1.0]),
                                true,
                            ),
                            make_seam(
                                "s2",
                                rect_ref("H", side, [lo2, 1.0]),
                                rect_ref("P2", Side::Top, [0.0, 1.0]),
                                true,
                            ),
                        ];
                        check_case(
                            &format!("rect_{side:?}_nx{nx}_c{c}_{dir_tag}_ov{ov:.2e}_diff"),
                            &t_rect,
                            "diff",
                            hi1,
                            lo2,
                            0.30,
                            &mut total_cases,
                            &mut same_or_fold_checked,
                            &mut diff_fast_path,
                            &mut diff_overlap_sliver,
                            &mut diff_overlap_active,
                        );
                        // same
                        t_rect.seams = vec![
                            make_seam(
                                "s1",
                                rect_ref("H", side, [0.0, hi1]),
                                rect_ref("P1", Side::Top, [0.0, 0.5]),
                                true,
                            ),
                            make_seam(
                                "s2",
                                rect_ref("H", side, [lo2, 1.0]),
                                rect_ref("P1", Side::Top, [0.5, 1.0]),
                                true,
                            ),
                        ];
                        check_case(
                            &format!("rect_{side:?}_nx{nx}_c{c}_{dir_tag}_ov{ov:.2e}_same"),
                            &t_rect,
                            "same",
                            hi1,
                            lo2,
                            0.30,
                            &mut total_cases,
                            &mut same_or_fold_checked,
                            &mut diff_fast_path,
                            &mut diff_overlap_sliver,
                            &mut diff_overlap_active,
                        );
                        // fold
                        t_rect.seams = vec![make_seam(
                            "fold",
                            rect_ref("H", side, [0.0, hi1]),
                            rect_ref("H", side, [lo2, 1.0]),
                            true,
                        )];
                        check_case(
                            &format!("rect_{side:?}_nx{nx}_c{c}_{dir_tag}_ov{ov:.2e}_fold"),
                            &t_rect,
                            "fold",
                            hi1,
                            lo2,
                            0.30,
                            &mut total_cases,
                            &mut same_or_fold_checked,
                            &mut diff_fast_path,
                            &mut diff_overlap_sliver,
                            &mut diff_overlap_active,
                        );
                    }
                }
            }
        }
    }

    // 2. Refined polygon edge (0.20 x 25.0 m, 2 mm RefineZone, Δk < 1e-4): 66 cases.
    {
        let scale_y = 25.0;
        let y_mid = 0.61 * scale_y;
        let make_box_zone = |x0: f64, x1: f64, y0: f64, y1: f64, edge_m: f64| RefineZone {
            triangles: vec![
                [DVec2::new(x0, y0), DVec2::new(x1, y0), DVec2::new(x1, y1)],
                [DVec2::new(x0, y0), DVec2::new(x1, y1), DVec2::new(x0, y1)],
            ],
            edge_m,
        };
        let mut t_ref = base.clone();
        t_ref.panels = vec![
            rect_panel(
                "H",
                &fabric,
                0.20,
                scale_y,
                MeshingSettings {
                    target_edge_m: 0.25,
                    anisotropy: 1.0,
                    min_angle_degrees: 20.0,
                    max_vertices: 50_000,
                    refine: vec![
                        make_box_zone(0.05, 0.20, y_mid - 0.12, y_mid + 0.12, 0.03),
                        make_box_zone(0.14, 0.20, y_mid - 0.025, y_mid + 0.025, 0.002),
                    ],
                    ..Default::default()
                },
                DVec3::new(0.0, 1.0, 0.0),
                vec![],
            ),
            make_placed_rect_panel(
                "P1",
                &fabric,
                0.20,
                0.20,
                1,
                1,
                DVec3::new(0.3, 1.0, 0.02),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "P2",
                &fabric,
                0.20,
                0.20,
                1,
                1,
                DVec3::new(0.3, 1.0, -0.02),
                DVec3::ZERO,
                vec![],
            ),
        ];
        let c = 0.61;
        for &ov in &overlaps {
            for (dir_tag, hi1, lo2) in [("minus", c, c - ov), ("plus", c + ov, c)] {
                t_ref.seams = vec![
                    make_seam(
                        "s1",
                        edge_ref("H", "right", [0.0, hi1]),
                        rect_ref("P1", Side::Top, [0.0, 1.0]),
                        true,
                    ),
                    make_seam(
                        "s2",
                        edge_ref("H", "right", [lo2, 1.0]),
                        rect_ref("P2", Side::Top, [0.0, 1.0]),
                        true,
                    ),
                ];
                check_case(
                    &format!("refined_{dir_tag}_ov{ov:.2e}_diff"),
                    &t_ref,
                    "diff",
                    hi1,
                    lo2,
                    scale_y,
                    &mut total_cases,
                    &mut same_or_fold_checked,
                    &mut diff_fast_path,
                    &mut diff_overlap_sliver,
                    &mut diff_overlap_active,
                );
                t_ref.seams = vec![
                    make_seam(
                        "s1",
                        edge_ref("H", "right", [0.0, hi1]),
                        rect_ref("P1", Side::Top, [0.0, 0.5]),
                        true,
                    ),
                    make_seam(
                        "s2",
                        edge_ref("H", "right", [lo2, 1.0]),
                        rect_ref("P1", Side::Top, [0.5, 1.0]),
                        true,
                    ),
                ];
                check_case(
                    &format!("refined_{dir_tag}_ov{ov:.2e}_same"),
                    &t_ref,
                    "same",
                    hi1,
                    lo2,
                    scale_y,
                    &mut total_cases,
                    &mut same_or_fold_checked,
                    &mut diff_fast_path,
                    &mut diff_overlap_sliver,
                    &mut diff_overlap_active,
                );
                t_ref.seams = vec![make_seam(
                    "fold",
                    edge_ref("H", "right", [0.0, hi1]),
                    edge_ref("H", "right", [lo2, 1.0]),
                    true,
                )];
                check_case(
                    &format!("refined_{dir_tag}_ov{ov:.2e}_fold"),
                    &t_ref,
                    "fold",
                    hi1,
                    lo2,
                    scale_y,
                    &mut total_cases,
                    &mut same_or_fold_checked,
                    &mut diff_fast_path,
                    &mut diff_overlap_sliver,
                    &mut diff_overlap_active,
                );
            }
        }
    }

    // 3. Compiled internal-line micro-edges (300 m / 2 um and 950 m / 1.1 um) x 2 split locations
    //    x 3 topologies x 22 = 264 cases.
    for (curve_tag, len_x, micro) in [("micro300", 300.0, 2.0e-6), ("micro950", 950.0, 1.1e-6)] {
        let line_len = len_x - 2.0;
        let x_mid = 0.5 * len_x;
        let line = InternalLine {
            id: "micro_line".into(),
            points: vec![
                DVec2::new(1.0, 0.25),
                DVec2::new(x_mid, 0.25),
                DVec2::new(x_mid + micro, 0.25),
                DVec2::new(len_x - 1.0, 0.25),
            ],
            tangents: vec![DVec2::ZERO; 4],
            closed: false,
            group: None,
        };
        let mut t_micro = base.clone();
        t_micro.panels = vec![
            rect_panel(
                "H",
                &fabric,
                len_x,
                0.50,
                MeshingSettings {
                    target_edge_m: 0.50,
                    anisotropy: 4.0,
                    min_angle_degrees: 15.0,
                    max_vertices: 100_000,
                    ..Default::default()
                },
                DVec3::new(0.0, 1.0, 0.0),
                vec![line],
            ),
            make_placed_rect_panel(
                "P1",
                &fabric,
                1.0,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.5, 0.02),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "P2",
                &fabric,
                1.0,
                0.20,
                1,
                1,
                DVec3::new(2.0, 1.5, -0.02),
                DVec3::ZERO,
                vec![],
            ),
        ];
        let split_inside = (x_mid - 1.0 + 0.5 * micro) / line_len;
        let split_boundary = (x_mid - 1.0) / line_len;
        for (split_tag, c) in [("inside", split_inside), ("boundary", split_boundary)] {
            for &ov in &overlaps {
                for (dir_tag, hi1, lo2) in [("minus", c, c - ov), ("plus", c + ov, c)] {
                    t_micro.seams = vec![
                        make_seam(
                            "s1",
                            edge_ref("H", "micro_line", [0.0, hi1]),
                            rect_ref("P1", Side::Top, [0.0, 1.0]),
                            true,
                        ),
                        make_seam(
                            "s2",
                            edge_ref("H", "micro_line", [lo2, 1.0]),
                            rect_ref("P2", Side::Top, [0.0, 1.0]),
                            true,
                        ),
                    ];
                    check_case(
                        &format!("{curve_tag}_{split_tag}_{dir_tag}_ov{ov:.2e}_diff"),
                        &t_micro,
                        "diff",
                        hi1,
                        lo2,
                        line_len,
                        &mut total_cases,
                        &mut same_or_fold_checked,
                        &mut diff_fast_path,
                        &mut diff_overlap_sliver,
                        &mut diff_overlap_active,
                    );
                    t_micro.seams = vec![
                        make_seam(
                            "s1",
                            edge_ref("H", "micro_line", [0.0, hi1]),
                            rect_ref("P1", Side::Top, [0.0, 0.5]),
                            true,
                        ),
                        make_seam(
                            "s2",
                            edge_ref("H", "micro_line", [lo2, 1.0]),
                            rect_ref("P1", Side::Top, [0.5, 1.0]),
                            true,
                        ),
                    ];
                    check_case(
                        &format!("{curve_tag}_{split_tag}_{dir_tag}_ov{ov:.2e}_same"),
                        &t_micro,
                        "same",
                        hi1,
                        lo2,
                        line_len,
                        &mut total_cases,
                        &mut same_or_fold_checked,
                        &mut diff_fast_path,
                        &mut diff_overlap_sliver,
                        &mut diff_overlap_active,
                    );
                    t_micro.seams = vec![make_seam(
                        "fold",
                        edge_ref("H", "micro_line", [0.0, hi1]),
                        edge_ref("H", "micro_line", [lo2, 1.0]),
                        true,
                    )];
                    check_case(
                        &format!("{curve_tag}_{split_tag}_{dir_tag}_ov{ov:.2e}_fold"),
                        &t_micro,
                        "fold",
                        hi1,
                        lo2,
                        line_len,
                        &mut total_cases,
                        &mut same_or_fold_checked,
                        &mut diff_fast_path,
                        &mut diff_overlap_sliver,
                        &mut diff_overlap_active,
                    );
                }
            }
        }
    }

    // 4. Extreme M:N length-ratio chain (50.0 m + 0.01 m vs 50.01 m same_partner): 5 cases.
    {
        let mut t_mn = base.clone();
        t_mn.panels = vec![
            make_placed_rect_panel(
                "H_LONG",
                &fabric,
                50.0,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "H_SHORT",
                &fabric,
                0.01,
                0.20,
                1,
                1,
                DVec3::new(50.1, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            make_placed_rect_panel(
                "P",
                &fabric,
                50.01,
                0.20,
                1,
                1,
                DVec3::new(0.0, 1.4, 0.02),
                DVec3::ZERO,
                vec![],
            ),
        ];
        let c = 0.5;
        for &ov in &[1.0e-12, 1.05e-12, 2.0e-12, 1.0e-11, 1.0e-9] {
            let hi1 = c;
            let lo2 = c - ov;
            t_mn.seams = vec![
                SeamSpec {
                    id: "s1".into(),
                    a: rect_ref("H_LONG", Side::Top, [0.0, 1.0]),
                    a_tail: vec![rect_ref("H_SHORT", Side::Top, [0.0, hi1])],
                    b: rect_ref("P", Side::Top, [0.0, 0.5]),
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: true,
                },
                make_seam(
                    "s2",
                    rect_ref("H_SHORT", Side::Top, [lo2, 1.0]),
                    rect_ref("P", Side::Top, [0.5, 1.0]),
                    true,
                ),
            ];
            check_case(
                &format!("mn_extreme_ov{ov:.2e}"),
                &t_mn,
                "same",
                hi1,
                lo2,
                0.01,
                &mut total_cases,
                &mut same_or_fold_checked,
                &mut diff_fast_path,
                &mut diff_overlap_sliver,
                &mut diff_overlap_active,
            );
        }
    }

    assert_eq!(total_cases, 3503, "expected all 3,503 sweep cases");
    assert_eq!(same_or_fold_checked, 2337);
    assert!(diff_fast_path > 500 && diff_overlap_sliver > 500 && diff_overlap_active >= 8);
}

mod track_a_fix2_layer_cap {
    use super::*;
    use fashioncraft::authoring::{self, Command};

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

    fn r(p: usize, range: [f64; 2]) -> BoundaryRef {
        BoundaryRef {
            panel: format!("P{p}"),
            side: Side::Top,
            edge: None,
            range,
            reversed: false,
        }
    }

    fn r_rev(p: usize, range: [f64; 2], reversed: bool) -> BoundaryRef {
        BoundaryRef {
            panel: format!("P{p}"),
            side: Side::Top,
            edge: None,
            range,
            reversed,
        }
    }

    fn seam(id: &str, a: BoundaryRef, b: BoundaryRef, notches: Vec<[f64; 2]>) -> SeamSpec {
        SeamSpec {
            id: id.into(),
            a,
            b,
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches,
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        }
    }

    fn assert_refused_over_cap(label: &str, t: &GarmentTemplate, expected_seams: &[&str]) {
        let err = t
            .compile()
            .expect_err(&format!("{label}: compile must refuse >8-layer stretch"));
        assert!(
            err.contains("More than 8 layers"),
            "{label}: compile error must state 8-layer maximum, got: {err}"
        );
        for id in expected_seams {
            assert!(
                err.contains(id),
                "{label}: compile error must name offending seam {id}, got: {err}"
            );
        }
        let aud = audit_report(t).expect("audit must succeed");
        assert!(!aud.valid, "{label}: audit must be invalid");
        for id in expected_seams {
            let sa = aud
                .seams
                .iter()
                .find(|s| s.seam_id == *id)
                .unwrap_or_else(|| panic!("{label}: missing seam {id} in audit"));
            assert!(
                sa.errors.iter().any(|e| e.code == "overlapping_ownership"),
                "{label}: audit seam {id} must report overlapping_ownership, got {:?}",
                sa.errors
            );
        }
    }

    #[test]
    fn fix2_h01_nine_layer_star_chopped_by_notches_refused() {
        let all_seams = ["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8"];

        // H01a: 16 um, identity notch on all seams and on s8 only.
        for s8_only in [false, true] {
            let mut t = base(9, 1);
            t.seams = (1..9)
                .map(|i| {
                    let notches = if !s8_only || i == 8 {
                        vec![[0.5, 0.5]]
                    } else {
                        vec![]
                    };
                    seam(
                        &format!("s{i}"),
                        r(0, [0.4, 0.4 + 1.6e-4]),
                        r(i, [0.4, 0.4 + 1.6e-4]),
                        notches,
                    )
                })
                .collect();
            assert_refused_over_cap(&format!("H01a(s8_only={s8_only})"), &t, &all_seams);
        }

        // H01b: 10.1 um = 5.05 um + 5.05 um.
        {
            let mut t = base(9, 1);
            t.seams = (1..9)
                .map(|i| {
                    seam(
                        &format!("s{i}"),
                        r(0, [0.4, 0.4 + 1.01e-4]),
                        r(i, [0.4, 0.4 + 1.01e-4]),
                        vec![[0.5, 0.5]],
                    )
                })
                .collect();
            assert_refused_over_cap("H01b(10.1um)", &t, &all_seams);
        }

        // H01c: 25 um = 3 x 8.33 um.
        {
            let mut t = base(9, 1);
            t.seams = (1..9)
                .map(|i| {
                    seam(
                        &format!("s{i}"),
                        r(0, [0.4, 0.4 + 2.5e-4]),
                        r(i, [0.4, 0.4 + 2.5e-4]),
                        vec![[1.0 / 3.0; 2], [2.0 / 3.0; 2]],
                    )
                })
                .collect();
            assert_refused_over_cap("H01c(25um)", &t, &all_seams);
        }

        // H01d: 1 mm = 125 x 8 um via 124-notch grid on s8 only.
        {
            let mut t = base(9, 1);
            let grid: Vec<[f64; 2]> = (1..125).map(|k| [k as f64 / 125.0; 2]).collect();
            t.seams = (1..9)
                .map(|i| {
                    seam(
                        &format!("s{i}"),
                        r(0, [0.4, 0.41]),
                        r(i, [0.4, 0.41]),
                        if i == 8 { grid.clone() } else { vec![] },
                    )
                })
                .collect();
            assert_refused_over_cap("H01d(1mm_124_notches)", &t, &all_seams);
        }
    }

    #[test]
    fn fix2_h02_nine_plus_layers_chopped_by_mesh_vertices_zippers_tears() {
        let all_seams = ["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8"];

        // H02a: Host & partner mesh-vertex straddling (nx=2, 16 um = 8 um + 8 um across s=0.5).
        {
            let mut t = base(9, 2);
            t.seams = (1..9)
                .map(|i| {
                    seam(
                        &format!("s{i}"),
                        r(0, [0.49992, 0.50008]),
                        r(i, [0.49992, 0.50008]),
                        vec![],
                    )
                })
                .collect();
            assert_refused_over_cap("H02a(nx=2_mesh_vertex)", &t, &all_seams);

            // Companion 3-layer check: 16 um 3-layer stack straddling s=0.5 must keep exclusions.
            let mut t3 = base(3, 2);
            t3.seams = (1..3)
                .map(|i| {
                    seam(
                        &format!("s{i}"),
                        r(0, [0.49992, 0.50008]),
                        r(i, [0.49992, 0.50008]),
                        vec![],
                    )
                })
                .collect();
            let g3 = t3.compile().expect("H02a 3-layer companion must compile");
            assert!(
                !g3.extra_seam_exclusions.is_empty(),
                "H02a 3-layer companion straddling s=0.5 must emit transitive exclusions"
            );
            assert!(audit_report(&t3).unwrap().valid);
        }

        // H02b: Single partner mesh-vertex propagation (P8 width=0.0128, nx=2, allow_ease=false).
        {
            let mut t = base(9, 1);
            t.panels[8].pattern.width = 0.0128;
            t.panels[8].pattern.nx = 2;
            t.seams = (1..8)
                .map(|i| {
                    let mut s = seam(
                        &format!("s{i}"),
                        r(0, [0.4, 0.40016]),
                        r(i, [0.4, 0.40016]),
                        vec![],
                    );
                    s.allow_ease = false;
                    s
                })
                .collect();
            let mut s8 = seam(
                "s8",
                r(0, [0.4, 0.40016]),
                r(8, [0.499375, 0.500625]),
                vec![],
            );
            s8.allow_ease = false;
            t.seams.push(s8);
            assert_refused_over_cap("H02b(partner_mesh_vertex)", &t, &all_seams);
        }

        // H02c: 10-layer-to-9-layer continuous 16 um stretch split by zipper slider or tear.
        let chain_seams = ["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9"];
        for with_notch in [true, false] {
            for use_tear in [false, true] {
                let mut t = base(10, 1);
                t.seams = (1..=9)
                    .map(|i| {
                        seam(
                            &format!("s{i}"),
                            r(i - 1, [0.4, 0.40016]),
                            r(i, [0.4, 0.40016]),
                            if with_notch && i == 1 {
                                vec![[0.5, 0.5]]
                            } else {
                                vec![]
                            },
                        )
                    })
                    .collect();
                if use_tear {
                    t.seam_tears.insert("s9".into(), vec![[0.45, 0.55]]);
                } else {
                    t.seam_zippers.insert(
                        "s9".into(),
                        SeamZipper {
                            closed: 0.5,
                            width_m: 0.01,
                        },
                    );
                }
                assert_refused_over_cap(
                    &format!("H02c(notch={with_notch},tear={use_tear})"),
                    &t,
                    &chain_seams,
                );
            }
        }
    }

    #[test]
    fn fix2_h03_abutting_sub_seams_on_ninth_layer_refused() {
        let mut t = base(11, 1);
        t.seams = (1..=7)
            .map(|i| {
                seam(
                    &format!("s{i}"),
                    r(0, [0.40000, 0.40024]),
                    r(i, [0.40000, 0.40024]),
                    vec![],
                )
            })
            .collect();
        t.seams.push(seam(
            "s8a",
            r(0, [0.40000, 0.40008]),
            r(8, [0.40000, 0.40008]),
            vec![],
        ));
        t.seams.push(seam(
            "s8b",
            r(0, [0.40008, 0.40016]),
            r(9, [0.40008, 0.40016]),
            vec![],
        ));
        t.seams.push(seam(
            "s8c",
            r(0, [0.40016, 0.40024]),
            r(10, [0.40016, 0.40024]),
            vec![],
        ));
        assert_refused_over_cap(
            "H03(abutting_9th_layer)",
            &t,
            &[
                "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8a", "s8b", "s8c",
            ],
        );
    }

    #[test]
    fn fix2_h04_transitive_multihop_nine_layer_chains_trees_mn_refused() {
        let all_seams = ["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8"];

        // H04a: 8-hop path P0-P1-...-P8 over 16 um, reversed sides, single notch on s4.
        {
            let mut t = base(9, 1);
            t.seams = (1..=8)
                .map(|i| {
                    let mut s = seam(
                        &format!("s{i}"),
                        r_rev(i - 1, [0.4, 0.40016], i % 2 == 1),
                        r_rev(i, [0.4, 0.40016], i % 3 == 0),
                        if i == 4 { vec![[0.5, 0.5]] } else { vec![] },
                    );
                    s.reverse_b = i % 2 == 0;
                    s
                })
                .collect();
            assert_refused_over_cap("H04a(8hop_chain)", &t, &all_seams);
        }

        // H04b: 9-panel binary tree over 100 um with 11 notches on s1.
        {
            let mut t = base(9, 1);
            let edges = [
                (0, 1),
                (0, 2),
                (1, 3),
                (1, 4),
                (2, 5),
                (2, 6),
                (3, 7),
                (3, 8),
            ];
            let notches11: Vec<[f64; 2]> = (1..12).map(|j| [j as f64 / 12.0; 2]).collect();
            t.seams = edges
                .iter()
                .enumerate()
                .map(|(k, &(u, v))| {
                    let mut s = seam(
                        &format!("s{}", k + 1),
                        r(u, [0.4, 0.401]),
                        r(v, [0.4, 0.401]),
                        if k == 0 { notches11.clone() } else { vec![] },
                    );
                    s.reverse_b = k % 2 == 1;
                    s
                })
                .collect();
            assert_refused_over_cap("H04b(binary_tree)", &t, &all_seams);
        }

        // H04c: 9-layer chain over 16 um chopped at 8 um solely by an M:N b_tail joint.
        {
            let mut t = base(10, 1);
            t.seams = (1..=7)
                .map(|i| {
                    let mut s = seam(
                        &format!("s{i}"),
                        r(i - 1, [0.4, 0.40016]),
                        r(i, [0.4, 0.40016]),
                        vec![],
                    );
                    s.allow_ease = false;
                    s
                })
                .collect();
            let mut s8 = seam("s8", r(7, [0.4, 0.40016]), r(8, [0.4, 0.40008]), vec![]);
            s8.b_tail = vec![r(9, [0.40008, 0.40016])];
            s8.allow_ease = false;
            t.seams.push(s8);
            assert_refused_over_cap("H04c(mn_b_tail_joint)", &t, &all_seams);
        }
    }

    #[test]
    fn fix2_h05_control_guards_eight_layers_sliver_and_inactive_ninth() {
        // H05a: 8-layer star with and without [0.5, 0.5] notches must compile bit-identically.
        {
            let build = |with_notch: bool| {
                let mut t = base(8, 1);
                t.seams = (1..8)
                    .map(|i| {
                        seam(
                            &format!("s{i}"),
                            r(0, [0.4, 0.40016]),
                            r(i, [0.4, 0.40016]),
                            if with_notch { vec![[0.5, 0.5]] } else { vec![] },
                        )
                    })
                    .collect();
                t
            };
            let t_plain = build(false);
            let t_notched = build(true);
            let g_plain = t_plain.compile().expect("H05a plain 8-layer must compile");
            let g_notched = t_notched
                .compile()
                .expect("H05a notched 8-layer must compile");
            assert_eq!(g_plain.extra_seam_exclusions.len(), 84);
            assert_eq!(
                g_plain.contact_exclusions().collect::<Vec<_>>(),
                g_notched.contact_exclusions().collect::<Vec<_>>()
            );
            assert!(g_notched.seams.iter().all(|s| s.weld_pairs().is_empty()));
            let aud = audit_report(&t_notched).unwrap();
            assert!(aud.valid && aud.warnings.is_empty());
        }

        // H05b: Genuine standalone 6 um (<= 10 um) 9-layer transition sliver flanked by 5-layer stretches.
        {
            let mut t = base(9, 1);
            for i in 1..=4 {
                t.seams.push(seam(
                    &format!("s{i}"),
                    r(0, [0.0, 0.50003]),
                    r(i, [0.0, 0.50003]),
                    vec![],
                ));
            }
            for i in 5..=8 {
                t.seams.push(seam(
                    &format!("s{i}"),
                    r(0, [0.49997, 1.0]),
                    r(i, [0.49997, 1.0]),
                    vec![],
                ));
            }
            t.compile()
                .expect("H05b standalone 6 um 9-layer sliver must still compile");
            assert!(audit_report(&t).unwrap().valid);
        }

        // H05c: Inactive 9th layer compiles, warns in audit, fails on reactivation.
        {
            let mut t = base(9, 1);
            t.seams = (1..9)
                .map(|i| seam(&format!("s{i}"), r(0, [0.0, 1.0]), r(i, [0.0, 1.0]), vec![]))
                .collect();
            t.inactive_seams.insert("s8".into());
            t.compile().expect("H05c inactive 9th layer must compile");
            let aud = audit_report(&t).unwrap();
            assert!(aud.valid);
            assert!(
                aud.warnings
                    .iter()
                    .any(|w| w.code == "inactive_overlapping_ownership" && w.message.contains("s8")),
                "H05c audit must warn on inactive s8, got {:?}",
                aud.warnings
            );
            assert!(
                authoring::apply(
                    &t,
                    Command::SetSeamsActive {
                        seams: vec!["s8".into()],
                        active: true,
                    }
                )
                .is_err(),
                "H05c reactivating s8 must be refused"
            );
        }
    }
}

mod track_a_fix2_cut_overflow {
    use super::*;
    use fashioncraft::authoring::{self, Command};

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

    fn r(p: usize, range: [f64; 2]) -> BoundaryRef {
        BoundaryRef {
            panel: format!("P{p}"),
            side: Side::Top,
            edge: None,
            range,
            reversed: false,
        }
    }

    fn seam(id: &str, a: BoundaryRef, b: BoundaryRef, notches: Vec<[f64; 2]>) -> SeamSpec {
        SeamSpec {
            id: id.into(),
            a,
            b,
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches,
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: true,
        }
    }

    fn assert_cut_overflow_refused(label: &str, t: &GarmentTemplate, expected_seams: &[&str]) {
        let err = t
            .compile()
            .expect_err(&format!("{label}: compile must refuse cut overflow"));
        assert!(
            err.contains("4096") && err.contains("unbounded refinement"),
            "{label}: compile error must explain 4096 cut-budget overflow, got: {err}"
        );
        assert!(
            !err.contains("Transitive seam cycle"),
            "{label}: cut overflow error must not falsely claim a seam cycle, got: {err}"
        );
        for id in expected_seams {
            assert!(
                err.contains(id),
                "{label}: compile error must name seam {id}, got: {err}"
            );
        }
        let aud = audit_report(t).expect("audit must succeed");
        assert!(!aud.valid, "{label}: audit must be invalid");
        for id in expected_seams {
            let sa = aud
                .seams
                .iter()
                .find(|s| s.seam_id == *id)
                .unwrap_or_else(|| panic!("{label}: missing seam {id} in audit"));
            let diag = sa
                .errors
                .iter()
                .find(|e| e.code == "overlapping_ownership")
                .unwrap_or_else(|| {
                    panic!(
                        "{label}: audit seam {id} must report overlapping_ownership, got {:?}",
                        sa.errors
                    )
                });
            assert_eq!(
                diag.message, err,
                "{label}: audit and compile must report the same refusal for seam {id}"
            );
        }
    }

    #[test]
    fn fix2_h06_notches_plus_partial_zipper_cut_overflow_refused() {
        let notches: Vec<[f64; 2]> = (1..=4094).map(|i| [i as f64 / 4095.0; 2]).collect();
        let cases = [
            ("H06a(hb_0.5)", "hb", 0.5),
            ("H06b(ha_4094.5/4095)", "ha", 4094.5 / 4095.0),
            ("H06c(hb_1e-6)", "hb", 1e-6),
        ];
        for (label, zip_seam, closed) in cases {
            let mut t = base(3, 1);
            t.seams = vec![
                seam("ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), notches.clone()),
                seam("hb", r(0, [0.0, 1.0]), r(2, [0.0, 1.0]), vec![]),
            ];
            t.seam_zippers.insert(
                zip_seam.into(),
                SeamZipper {
                    closed,
                    width_m: 0.01,
                },
            );
            assert_cut_overflow_refused(label, &t, &["ha", "hb"]);
        }
    }

    #[test]
    fn fix2_h07_tear_endpoints_cut_overflow_refused() {
        // H07a: 4,093 notches + single [0.2, 0.8] tear = 4,097 cuts.
        {
            let mut t = base(3, 1);
            let notches: Vec<[f64; 2]> = (1..=4093).map(|i| [i as f64 / 4094.0; 2]).collect();
            t.seams = vec![
                seam("ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), notches),
                seam("hb", r(0, [0.0, 1.0]), r(2, [0.0, 1.0]), vec![]),
            ];
            t.seam_tears.insert("hb".into(), vec![[0.2, 0.8]]);
            assert_cut_overflow_refused("H07a(4093_notches+1_tear)", &t, &["ha", "hb"]);
        }

        // H07b: 3,967 notches + 64 disjoint tears = 4,097 cuts (within MAX_TEARS_PER_SEAM = 64).
        {
            let mut t = base(3, 1);
            let notches: Vec<[f64; 2]> = (1..=3967).map(|i| [i as f64 / 3968.0; 2]).collect();
            t.seams = vec![
                seam("ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), notches),
                seam("hb", r(0, [0.0, 1.0]), r(2, [0.0, 1.0]), vec![]),
            ];
            let tears: Vec<[f64; 2]> = (0..64)
                .map(|k| {
                    [
                        (2 * k + 1) as f64 / 10_000.0 + 0.1234567,
                        (2 * k + 2) as f64 / 10_000.0 + 0.1234567,
                    ]
                })
                .collect();
            t.seam_tears.insert("hb".into(), tears);
            assert_cut_overflow_refused("H07b(3967_notches+64_tears)", &t, &["ha", "hb"]);
        }

        // H07c: 65 disjoint tears (> 64 limit) fails compile; audit preserves documented map-stripping scope.
        {
            let mut t = base(3, 1);
            t.seams = vec![
                seam("ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![]),
                seam("hb", r(0, [0.0, 1.0]), r(2, [0.0, 1.0]), vec![]),
            ];
            let tears: Vec<[f64; 2]> = (0..65)
                .map(|k| {
                    [
                        (2 * k + 1) as f64 / 10_000.0 + 0.1,
                        (2 * k + 2) as f64 / 10_000.0 + 0.1,
                    ]
                })
                .collect();
            t.seam_tears.insert("hb".into(), tears);
            assert!(t.compile().is_err(), "H07c: 65 tears must fail compile");
            let aud = audit_report(&t).unwrap();
            assert!(
                aud.valid,
                "H07c: audit retains documented seam-map stripping scope for <= 4096 cuts"
            );
        }
    }

    #[test]
    fn fix2_h08_multiseam_transitive_chain_cut_overflow_names_all_seams() {
        let odd: Vec<[f64; 2]> = (1..=2047)
            .map(|i| [(2 * i - 1) as f64 / 4096.0; 2])
            .collect();
        let even: Vec<[f64; 2]> = (1..=2047).map(|i| [(2 * i) as f64 / 4096.0; 2]).collect();

        // H08a: Runtime zipper cut on s23 -> 4,097 propagated cuts across acyclic 4-panel chain.
        {
            let mut t = base(4, 1);
            t.seams = vec![
                seam("s01", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), odd.clone()),
                seam("s12", r(1, [0.0, 1.0]), r(2, [0.0, 1.0]), even.clone()),
                seam("s23", r(2, [0.0, 1.0]), r(3, [0.0, 1.0]), vec![]),
            ];
            t.seam_zippers.insert(
                "s23".into(),
                SeamZipper {
                    closed: std::f64::consts::FRAC_1_SQRT_2,
                    width_m: 0.01,
                },
            );
            assert_cut_overflow_refused("H08a(chain_zipper)", &t, &["s01", "s12", "s23"]);
        }

        // H08b: Structural notch on s23 -> 4,097 structural cuts on acyclic 4-panel chain.
        {
            let mut t = base(4, 1);
            t.seams = vec![
                seam("s01", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), odd),
                seam("s12", r(1, [0.0, 1.0]), r(2, [0.0, 1.0]), even),
                seam(
                    "s23",
                    r(2, [0.0, 1.0]),
                    r(3, [0.0, 1.0]),
                    vec![[std::f64::consts::FRAC_1_SQRT_2; 2]],
                ),
            ];
            assert_cut_overflow_refused("H08b(chain_notch)", &t, &["s01", "s12", "s23"]);
        }
    }

    #[test]
    fn fix2_h09_suppressed_reactivation_cut_overflow_warns_and_blocks() {
        let odd: Vec<[f64; 2]> = (1..=2047)
            .map(|i| [(2 * i - 1) as f64 / 4096.0; 2])
            .collect();
        let even: Vec<[f64; 2]> = (1..=2046).map(|i| [(2 * i) as f64 / 4096.0; 2]).collect();

        // H09a: Inactive s3 with 2 structural notches -> 4,097 cuts on reactivation.
        {
            let mut t = base(4, 1);
            t.seams = vec![
                seam("s1", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), odd.clone()),
                seam("s2", r(0, [0.0, 1.0]), r(2, [0.0, 1.0]), even.clone()),
                seam(
                    "s3",
                    r(0, [0.0, 1.0]),
                    r(3, [0.0, 1.0]),
                    vec![[0.314159; 2], [std::f64::consts::FRAC_1_SQRT_2; 2]],
                ),
            ];
            t.inactive_seams.insert("s3".into());
            let g = t.compile().expect("H09a active template must compile");
            assert_eq!(g.extra_seam_exclusions.len(), 4);
            let aud = audit_report(&t).unwrap();
            assert!(aud.valid);
            assert!(
                aud.warnings.iter().any(|w| {
                    w.code == "inactive_overlapping_ownership"
                        && w.message.contains("s3")
                        && w.message.contains("4096")
                }),
                "H09a audit must warn on s3 cut overflow, got {:?}",
                aud.warnings
            );
            let err = authoring::apply(
                &t,
                Command::SetSeamsActive {
                    seams: vec!["s3".into()],
                    active: true,
                },
            )
            .err()
            .expect("H09a reactivating s3 must be refused");
            assert!(err.contains("4096") && err.contains("s3"), "got: {err}");
        }

        // H09b: Inactive s3 with 1 notch + zipper closed=0.707106 -> 4,097 runtime cuts on reactivation.
        {
            let mut t = base(4, 1);
            t.seams = vec![
                seam("s1", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), odd.clone()),
                seam("s2", r(0, [0.0, 1.0]), r(2, [0.0, 1.0]), even.clone()),
                seam(
                    "s3",
                    r(0, [0.0, 1.0]),
                    r(3, [0.0, 1.0]),
                    vec![[0.314159; 2]],
                ),
            ];
            t.seam_zippers.insert(
                "s3".into(),
                SeamZipper {
                    closed: std::f64::consts::FRAC_1_SQRT_2,
                    width_m: 0.01,
                },
            );
            t.inactive_seams.insert("s3".into());
            let g = t.compile().expect("H09b active template must compile");
            assert_eq!(g.extra_seam_exclusions.len(), 4);
            let aud = audit_report(&t).unwrap();
            assert!(aud.valid);
            assert!(
                aud.warnings.iter().any(|w| {
                    w.code == "inactive_overlapping_ownership"
                        && w.message.contains("s3")
                        && w.message.contains("4096")
                }),
                "H09b audit must warn on s3 runtime cut overflow, got {:?}",
                aud.warnings
            );
            let err = authoring::apply(
                &t,
                Command::SetSeamsActive {
                    seams: vec!["s3".into()],
                    active: true,
                },
            )
            .err()
            .expect("H09b reactivating s3 must be refused");
            assert!(err.contains("4096") && err.contains("s3"), "got: {err}");
        }

        // H09c: Deactivated panel P3 { sewing: true } with s3 having 1 notch + tear -> 4,098 cuts.
        {
            let mut t = base(4, 1);
            t.version = 2;
            t.seams = vec![
                seam("s1", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), odd),
                seam("s2", r(0, [0.0, 1.0]), r(2, [0.0, 1.0]), even),
            ];
            let g0 = t.compile().unwrap();
            let p3_range = g0.panels.iter().find(|p| p.id == "P3").unwrap();
            let targets = p3_range
                .vertices
                .clone()
                .map(|v| fashioncraft::garment::pins::MaterialPinTarget {
                    panel: "P3".into(),
                    uv: g0.mesh.uv[v],
                    world: g0.initial_state.x[v],
                })
                .collect();
            t.deactivated_panels
                .push(fashioncraft::garment::pins::DeactivatedPanel {
                    panel: "P3".into(),
                    topology: fashioncraft::garment::pins::topology_fingerprint(&g0, "P3").unwrap(),
                    targets,
                    sewing: true,
                });
            t.seams.push(seam(
                "s3",
                r(0, [0.0, 1.0]),
                r(3, [0.0, 1.0]),
                vec![[0.314159; 2]],
            ));
            t.seam_tears.insert(
                "s3".into(),
                vec![[0.271828, std::f64::consts::FRAC_1_SQRT_2]],
            );
            let g = t.compile().expect("H09c active template must compile");
            assert_eq!(g.extra_seam_exclusions.len(), 4);
            let aud = audit_report(&t).unwrap();
            assert!(aud.valid);
            assert!(
                aud.warnings.iter().any(|w| {
                    w.code == "inactive_overlapping_ownership"
                        && w.message.contains("s3")
                        && w.message.contains("4096")
                }),
                "H09c audit must warn on s3 cut overflow, got {:?}",
                aud.warnings
            );
            assert!(
                aud.warnings.iter().any(|w| {
                    w.code == "inactive_overlapping_ownership"
                        && w.message.contains("P3")
                        && w.message.contains("4096")
                }),
                "H09c audit must warn on P3 reactivation cut overflow, got {:?}",
                aud.warnings
            );
        }
    }

    #[test]
    fn fix2_h10_control_guards_exact_4096_budget_preserved() {
        let cases = [
            ("H10a(4093+zip0.5=4095)", 4093usize, Some(0.5f64), 2048usize),
            ("H10b(4093+zip_mid=4096)", 4093, Some(4095.0 / 8188.0), 2048),
            ("H10c(4094_no_zip=4096)", 4094, None, 0),
        ];
        for (label, n, zip, expected_ha_welds) in cases {
            let mut t = base(3, 1);
            let notches: Vec<[f64; 2]> = (1..=n).map(|i| [i as f64 / (n + 1) as f64; 2]).collect();
            t.seams = vec![
                seam("ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), notches),
                seam("hb", r(0, [0.0, 1.0]), r(2, [0.0, 1.0]), vec![]),
            ];
            if let Some(closed) = zip {
                t.seam_zippers.insert(
                    "hb".into(),
                    SeamZipper {
                        closed,
                        width_m: 0.01,
                    },
                );
            }
            let g = t
                .compile()
                .unwrap_or_else(|e| panic!("{label}: must compile, got: {e}"));
            assert_eq!(g.extra_seam_exclusions.len(), 4, "{label}: 4 exclusions");
            let ha = g.seams.iter().find(|s| s.id == "ha").unwrap();
            let hb = g.seams.iter().find(|s| s.id == "hb").unwrap();
            assert_eq!(hb.weld_pairs().len(), 0, "{label}: hb must not weld");
            assert_eq!(
                ha.weld_pairs().len(),
                expected_ha_welds,
                "{label}: ha weld_pairs count"
            );
            let aud = audit_report(&t).unwrap();
            assert!(aud.valid && aud.warnings.is_empty(), "{label}: clean audit");
        }
    }
}
