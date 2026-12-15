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
    body_comfort,
    garment::{
        CompiledGarment, GarmentTemplate,
        arrangement::load_sidecar,
        domain::InternalLine,
        meshing::{MeshingSettings, RefineZone},
        polygon::PolygonPattern,
        presets::{self, GarmentKind},
        seam::{
            BoundaryRef, DEFAULT_SEAM_STIFFNESS, MAX_LAYERS_PER_POINT, SeamSpec, Side,
            audit::report as audit_report,
        },
        template::{Panel, Placement, SeamFold, SeamZipper},
    },
    garment_spec::{self, Body, GarmentSpec},
    model::Pattern,
    ogc::{OgcSettings, OgcWorld},
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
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

    // 2. Contractive shifted self-cycle hitting MAX_CUTS_PER_EDGE = 4096:
    //    E0[0, 1] <-> E1[0, 1] <-> E2[0, 1] <-> E0[0, 0.999] (x -> 0.999 * x).
    let mut contractive = multi_rect_template(&[
        ("e0", 0.25, 0.40, 1, 1),
        ("e1", 0.25, 0.40, 1, 1),
        ("e2", 0.25, 0.40, 1, 1),
    ]);
    contractive.seams.push(make_seam(
        "c01",
        rect_ref("e0", Side::Right, [0.0, 1.0]),
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        true,
    ));
    contractive.seams.push(make_seam(
        "c12",
        rect_ref("e1", Side::Right, [0.0, 1.0]),
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        true,
    ));
    contractive.seams.push(make_seam(
        "c20",
        rect_ref("e2", Side::Right, [0.0, 1.0]),
        rect_ref("e0", Side::Right, [0.0, 0.999]),
        true,
    ));
    let overflow_err = contractive
        .compile()
        .expect_err("contractive self-cycle exceeding MAX_CUTS_PER_EDGE must fail compile");
    assert!(
        overflow_err.contains("unbounded refinement"),
        "unexpected cut-overflow error: {overflow_err}"
    );
    let overflow_audit = audit_report(&contractive).expect(
        "MAX_CUTS_PER_EDGE overflow in audit::report must return Ok(valid=false), NEVER Err",
    );
    assert!(!overflow_audit.valid);
    assert!(
        overflow_audit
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
            "{label}: compile() must reject conflict even when inactive/deactivated/unzipped"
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
    assert_both_reject("dup_inactive", &dup_inactive);

    // Inactive-vs-inactive conflict (previously missed by front 1's active-only check!).
    let mut dup_both_inactive = base_dup();
    dup_both_inactive.inactive_seams.insert("s0".into());
    dup_both_inactive.inactive_seams.insert("s1".into());
    assert_both_reject("dup_both_inactive", &dup_both_inactive);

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

    let dup_deactivated = deactivate_panel(&base_dup(), "partner");
    assert_both_reject("dup_deactivated", &dup_deactivated);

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
    assert_both_reject("chain9_inactive", &chain9_inactive);

    let chain9_deactivated = deactivate_panel(&build_chain9(), "c8");
    assert_both_reject("chain9_deactivated", &chain9_deactivated);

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
    assert_both_reject("shifted_inactive", &sh_inactive);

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
