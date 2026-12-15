//! Multi-layer seams Step 0 tests:
//! - Hard-requirement regression `existing_garment_contact_exclusions_unchanged` proving
//!   `CompiledGarment::contact_exclusions()` matches the legacy exclusion loop identically
//!   on all existing templates, rewrite fixtures, built-in `garment_spec` presets, and
//!   synthetic v0.2.8 cases.
//! - End-to-end CPU VBD & OGC determinism and consumer parity check across `VbdSolver::new`
//!   and `body_comfort::contact_world`.

use fashioncraft::{
    avatar::SurfaceMesh,
    body_comfort,
    garment::{
        CompiledGarment, GarmentTemplate,
        arrangement::load_sidecar,
        domain::InternalLine,
        meshing::{MeshingSettings, RefineZone},
        polygon::PolygonPattern,
        presets::{self, GarmentKind},
        seam::{BoundaryRef, SeamSpec, Side},
        template::{Panel, Placement, SeamZipper},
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

        // Run two independent VbdSolver instances for 5 CPU steps and assert bit-identical
        // positions and velocities (and re-check OgcWorld parity on the stepped state).
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 8,
            max_substeps: 1,
            ..Default::default()
        };
        let mut solver_a = VbdSolver::new(Arc::clone(&garment), None, &garment.initial_state)
            .expect("VbdSolver::new A");
        let mut solver_b = VbdSolver::new(Arc::clone(&garment), None, &garment.initial_state)
            .expect("VbdSolver::new B");
        let mut state_a = garment.initial_state.clone();
        let mut state_b = garment.initial_state.clone();
        for step in 0..5 {
            solver_a
                .step(&mut state_a, &settings, None)
                .unwrap_or_else(|e| panic!("{} step {step} A failed: {e}", path.display()));
            solver_b
                .step(&mut state_b, &settings, None)
                .unwrap_or_else(|e| panic!("{} step {step} B failed: {e}", path.display()));
        }
        for (i, (pa, pb)) in state_a.x.iter().zip(&state_b.x).enumerate() {
            assert_eq!(
                pa.to_array().map(f64::to_bits),
                pb.to_array().map(f64::to_bits),
                "{}: vertex {i} position mismatch",
                path.display()
            );
        }
        for (i, (va, vb)) in state_a.v.iter().zip(&state_b.v).enumerate() {
            assert_eq!(
                va.to_array().map(f64::to_bits),
                vb.to_array().map(f64::to_bits),
                "{}: vertex {i} velocity mismatch",
                path.display()
            );
        }

        let det_step_old = world_old
            .detect(&state_a.x, query_radius, &ogc_settings)
            .unwrap();
        let det_step_new = world_new
            .detect(&state_a.x, query_radius, &ogc_settings)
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
