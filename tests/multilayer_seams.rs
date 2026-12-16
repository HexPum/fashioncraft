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
