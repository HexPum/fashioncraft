//! Crossing lines Step 3 integration & hostile test suite:
//! seams on crossing lines, `CompiledGarment::junction_vertices` wiring,
//! collinear multi-layer ownership, topological `extend_straight` (`line_folds`),
//! and all 24 hostile constructions from `hostile-v029-b3.md`.

use fashioncraft::{
    authoring,
    avatar::SurfaceMesh,
    body_comfort, fcraft,
    fitting::{FittingProject, mesh_signature},
    garment::{
        CompiledGarment, GarmentTemplate, curves,
        domain::{Hole, InternalLine},
        grading::{Grading, PanelRules, Rule, apply::template_in_size},
        meshing::{MeshingSettings, RefineZone},
        polygon::PolygonPattern,
        presets::{self, GarmentKind},
        sdf_arrange::{ArrangeOptions, separate_for_ogc},
        seam::{BoundaryRef, SeamSpec, Side, audit},
        template::{LineFold, LineKind, LineSpring, Panel, PanelRange, Placement, SeamZipper},
    },
    garment_spec::{self, Body, GarmentSpec},
    gltf_export,
    model::{Material, Pattern},
    ogc::{OgcSettings, OgcWorld},
    vbd::{VbdSettings, VbdSolver},
    weld,
};
use glam::{DVec2, DVec3};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

type SemanticUv = (String, i64, i64);

fn quantize_uv(panel_id: &str, uv: DVec2) -> SemanticUv {
    (
        panel_id.to_string(),
        (uv.x * 1e11).round() as i64,
        (uv.y * 1e11).round() as i64,
    )
}

fn rect_poly_std(w: f64, h: f64, meshing: MeshingSettings) -> PolygonPattern {
    PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(w, 0.0),
            DVec2::new(w, h),
            DVec2::new(0.0, h),
        ],
        edges: vec!["e_y0".into(), "e_xw".into(), "e_yh".into(), "e_x0".into()],
        subdivisions: 0,
        meshing: Some(meshing),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    }
}

fn iline(id: &str, pts: &[(f64, f64)], closed: bool) -> InternalLine {
    InternalLine {
        id: id.into(),
        points: pts.iter().map(|&(x, y)| DVec2::new(x, y)).collect(),
        tangents: vec![DVec2::ZERO; pts.len()],
        closed,
        group: None,
    }
}

fn cw_hole_named(edges: [&str; 4], x0: f64, y0: f64, x1: f64, y1: f64) -> Hole {
    Hole {
        points: vec![
            DVec2::new(x0, y0),
            DVec2::new(x0, y1),
            DVec2::new(x1, y1),
            DVec2::new(x1, y0),
        ],
        edges: edges.into_iter().map(String::from).collect(),
    }
}

fn base_v2_template() -> GarmentTemplate {
    let mut t = presets::empty();
    t.version = 2;
    t
}

#[allow(clippy::too_many_arguments)]
fn poly_panel(
    id: &str,
    fabric: &str,
    w: f64,
    h: f64,
    poly: PolygonPattern,
    translation: DVec3,
    rotation_degrees: DVec3,
    pin_points: Vec<DVec2>,
) -> Panel {
    Panel {
        id: id.into(),
        name: id.into(),
        pattern: Pattern {
            width: w.max(0.05),
            height: h.max(0.05),
            nx: 1,
            ny: 1,
        },
        polygon: Some(poly),
        fabric: fabric.into(),
        grain_degrees: 0.0,
        placement: Placement {
            translation,
            rotation_degrees,
        },
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points,
        cutting: Default::default(),
    }
}

#[allow(clippy::too_many_arguments)]
fn rect_panel_v1(
    id: &str,
    fabric: &str,
    w: f64,
    h: f64,
    nx: usize,
    ny: usize,
    translation: DVec3,
    rotation_degrees: DVec3,
) -> Panel {
    Panel {
        id: id.into(),
        name: id.into(),
        pattern: Pattern {
            width: w,
            height: h,
            nx,
            ny,
        },
        polygon: None,
        fabric: fabric.into(),
        grain_degrees: 0.0,
        placement: Placement {
            translation,
            rotation_degrees,
        },
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points: vec![],
        cutting: Default::default(),
    }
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

fn side_ref(panel: &str, side: Side, range: [f64; 2], reversed: bool) -> BoundaryRef {
    BoundaryRef {
        panel: panel.into(),
        side,
        edge: None,
        range,
        reversed,
    }
}

fn seam_spec(
    id: &str,
    a: BoundaryRef,
    b: BoundaryRef,
    reverse_b: bool,
    allow_ease: bool,
) -> SeamSpec {
    SeamSpec {
        id: id.into(),
        a,
        a_tail: vec![],
        b,
        b_tail: vec![],
        reverse_b,
        allow_ease,
        notches: vec![],
        stiffness: 50_000.0,
    }
}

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

fn all_tri_edges(garment: &CompiledGarment) -> BTreeSet<[usize; 2]> {
    let mut set = BTreeSet::new();
    for t in &garment.mesh.triangles {
        let [a, b, c] = t.vertices;
        set.insert([a.min(b), a.max(b)]);
        set.insert([b.min(c), b.max(c)]);
        set.insert([c.min(a), c.max(a)]);
    }
    set
}

fn panel_range<'a>(garment: &'a CompiledGarment, id: &str) -> &'a PanelRange {
    garment
        .panels
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("missing panel {id}"))
}

fn find_panel_vertex(garment: &CompiledGarment, panel_id: &str, uv: DVec2, tol: f64) -> usize {
    let r = panel_range(garment, panel_id);
    r.vertices
        .clone()
        .find(|&v| garment.mesh.uv[v].distance(uv) <= tol)
        .unwrap_or_else(|| {
            panic!(
                "panel {panel_id} has no vertex within {tol:e} of ({:.6}, {:.6})",
                uv.x, uv.y
            )
        })
}

fn owner_panel_id(garment: &CompiledGarment, v: usize) -> &str {
    garment
        .panels
        .iter()
        .find(|p| p.vertices.contains(&v))
        .map(|p| p.id.as_str())
        .unwrap_or_else(|| panic!("vertex {v} has no owning panel"))
}

fn semantic_junctions(garment: &CompiledGarment) -> BTreeSet<SemanticUv> {
    garment
        .junction_vertices
        .iter()
        .map(|&v| quantize_uv(owner_panel_id(garment, v), garment.mesh.uv[v]))
        .collect()
}

fn semantic_pairs<I: IntoIterator<Item = [usize; 2]>>(
    garment: &CompiledGarment,
    pairs: I,
) -> BTreeSet<[SemanticUv; 2]> {
    pairs
        .into_iter()
        .map(|[u, w]| {
            let su = quantize_uv(owner_panel_id(garment, u), garment.mesh.uv[u]);
            let sw = quantize_uv(owner_panel_id(garment, w), garment.mesh.uv[w]);
            if su <= sw { [su, sw] } else { [sw, su] }
        })
        .collect()
}

fn assert_global_step3_invariants(
    label: &str,
    template: &GarmentTemplate,
    garment: &CompiledGarment,
) {
    let n = garment.mesh.uv.len();
    let ce: Vec<[usize; 2]> = garment.contact_exclusions().collect();
    for &[u, w] in &ce {
        assert!(
            u < w && w < n,
            "{label}: invalid contact_exclusion [{u}, {w}] (n={n})"
        );
    }
    for win in ce.windows(2) {
        assert!(
            win[0] < win[1],
            "{label}: contact_exclusions not strictly ascending: {win:?}"
        );
    }
    for &[u, w] in &garment.extra_seam_exclusions {
        assert!(
            u < w && w < n,
            "{label}: invalid extra_seam_exclusion [{u}, {w}] (n={n})"
        );
    }
    for win in garment.extra_seam_exclusions.windows(2) {
        assert!(
            win[0] < win[1],
            "{label}: extra_seam_exclusions not strictly ascending: {win:?}"
        );
    }
    let direct: BTreeSet<[usize; 2]> = garment
        .seams
        .iter()
        .flat_map(|s| s.contact_exclusions())
        .filter(|&[a, b]| a != b)
        .map(|[a, b]| [a.min(b), a.max(b)])
        .collect();
    for pair in &garment.extra_seam_exclusions {
        assert!(
            !direct.contains(pair),
            "{label}: extra_seam_exclusions overlaps direct seam exclusion {pair:?}"
        );
    }
    let tri_edges = all_tri_edges(garment);
    for pair in &garment.extra_seam_exclusions {
        assert!(
            !tri_edges.contains(pair),
            "{label}: extra_seam_exclusions leaked same-triangle edge {pair:?}"
        );
    }
    for &v in &garment.junction_vertices {
        assert!(v < n, "{label}: junction vertex {v} out of range (n={n})");
        let pid = owner_panel_id(garment, v);
        let p = template
            .panels
            .iter()
            .find(|p| p.id == pid)
            .unwrap_or_else(|| panic!("{label}: missing template panel {pid}"));
        assert!(
            p.polygon.is_some(),
            "{label}: junction vertex {v} belongs to non-polygon panel {pid}"
        );
    }
}

fn has_ogc_refused_mesh(mesh: &fashioncraft::model::Mesh) -> bool {
    mesh.triangles.iter().any(|t| {
        let a = DVec3::new(mesh.uv[t.vertices[0]].x, -mesh.uv[t.vertices[0]].y, 0.0);
        let b = DVec3::new(mesh.uv[t.vertices[1]].x, -mesh.uv[t.vertices[1]].y, 0.0);
        let c = DVec3::new(mesh.uv[t.vertices[2]].x, -mesh.uv[t.vertices[2]].y, 0.0);
        (b - a).cross(c - a).length_squared() < 1e-24
    })
}

fn swap_seam_ab(s: &SeamSpec) -> SeamSpec {
    let notches = if s.reverse_b {
        s.notches
            .iter()
            .rev()
            .map(|&[a, b]| [1.0 - b, 1.0 - a])
            .collect()
    } else {
        s.notches.iter().map(|&[a, b]| [b, a]).collect()
    };
    SeamSpec {
        id: s.id.clone(),
        a: s.b.clone(),
        a_tail: s.b_tail.clone(),
        b: s.a.clone(),
        b_tail: s.a_tail.clone(),
        reverse_b: s.reverse_b,
        allow_ease: s.allow_ease,
        notches,
        stiffness: s.stiffness,
    }
}

fn build_legacy_solver(garment: &Arc<CompiledGarment>) -> VbdSolver {
    let mut solver = VbdSolver::new(Arc::clone(garment), None, &garment.initial_state)
        .expect("VbdSolver::new for legacy control");
    let faces: Vec<[usize; 3]> = garment.mesh.triangles.iter().map(|t| t.vertices).collect();
    let n = garment.mesh.uv.len();
    let mut legacy_world = OgcWorld::new(
        &garment.initial_state.x,
        faces,
        n,
        legacy_contact_exclusions(garment),
    )
    .expect("legacy control OgcWorld::new");
    legacy_world.set_inert(garment.inert.clone()).unwrap();
    legacy_world
        .validate_start(&garment.initial_state.x)
        .unwrap();
    legacy_world.directional_bounds = solver.world.directional_bounds;
    solver.world = legacy_world;
    solver
}

fn canon_pair(u: usize, v: usize) -> [usize; 2] {
    [u.min(v), u.max(v)]
}

fn pair_between(garment: &CompiledGarment, pair: [usize; 2], panel_a: &str, panel_b: &str) -> bool {
    let pa = owner_panel_id(garment, pair[0]);
    let pb = owner_panel_id(garment, pair[1]);
    (pa == panel_a && pb == panel_b) || (pa == panel_b && pb == panel_a)
}

fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn shuffle_with<T>(slice: &mut [T], seed: &mut u64) {
    for i in (1..slice.len()).rev() {
        let j = (xorshift64(seed) as usize) % (i + 1);
        slice.swap(i, j);
    }
}

// ---------------------------------------------------------------------------
// Group A — junction_vertices wiring, offsets, retry & 71da698 invariance
// ---------------------------------------------------------------------------

#[test]
fn hostile_b3_01_multipanel_vertex_start_offset_exactness() {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();

    let p_rect0 = rect_panel_v1(
        "p_rect0",
        &fabric,
        0.20,
        0.20,
        3,
        4,
        DVec3::new(0.0, 1.0, 0.0),
        DVec3::ZERO,
    );

    let mut p_disjoint_poly = rect_poly_std(
        0.24,
        0.24,
        MeshingSettings {
            target_edge_m: 0.03,
            ..Default::default()
        },
    );
    p_disjoint_poly.holes.push(cw_hole_named(
        ["dh_l", "dh_t", "dh_r", "dh_b"],
        0.04,
        0.04,
        0.09,
        0.09,
    ));
    p_disjoint_poly
        .lines
        .push(iline("d_line", &[(0.12, 0.05), (0.12, 0.19)], false));
    let p_disjoint = poly_panel(
        "p_disjoint",
        &fabric,
        0.24,
        0.24,
        p_disjoint_poly,
        DVec3::new(0.50, 1.0, 0.0),
        DVec3::ZERO,
        vec![],
    );

    let mut p_arranged_poly = rect_poly_std(
        0.30,
        0.30,
        MeshingSettings {
            target_edge_m: 0.03,
            ..Default::default()
        },
    );
    p_arranged_poly.holes.push(cw_hole_named(
        ["h_left", "h_top", "h_right", "h_bottom"],
        0.04,
        0.18,
        0.10,
        0.24,
    ));
    p_arranged_poly
        .lines
        .push(iline("x_h", &[(0.12, 0.10), (0.26, 0.10)], false));
    p_arranged_poly
        .lines
        .push(iline("x_v", &[(0.19, 0.04), (0.19, 0.16)], false));
    p_arranged_poly
        .lines
        .push(iline("t_outer", &[(0.15, 0.0), (0.15, 0.06)], false));
    p_arranged_poly
        .lines
        .push(iline("t_hole", &[(0.07, 0.24), (0.07, 0.28)], false));
    let p_arranged = poly_panel(
        "p_arranged",
        &fabric,
        0.30,
        0.30,
        p_arranged_poly.clone(),
        DVec3::new(1.00, 1.0, 0.0),
        DVec3::ZERO,
        vec![],
    );

    let p_empty_poly = rect_poly_std(
        0.20,
        0.20,
        MeshingSettings {
            target_edge_m: 0.04,
            ..Default::default()
        },
    );
    let p_empty = poly_panel(
        "p_empty",
        &fabric,
        0.20,
        0.20,
        p_empty_poly,
        DVec3::new(1.50, 1.0, 0.0),
        DVec3::ZERO,
        vec![],
    );

    t.panels = vec![p_rect0, p_disjoint, p_arranged, p_empty];
    let compiled = t.compile().expect("mixed 4-panel garment compiles");
    assert_global_step3_invariants("hostile_b3_01", &t, &compiled);

    let mat = t.fabrics[0].properties.bind(0.0);
    let standalone = p_arranged_poly
        .build(&mat)
        .expect("standalone p_arranged builds");
    let expected_uvs = [
        DVec2::new(0.19, 0.10),
        DVec2::new(0.15, 0.0),
        DVec2::new(0.07, 0.24),
    ];
    assert_eq!(standalone.junction_vertices.len(), 3);
    for &exp in &expected_uvs {
        assert!(
            standalone
                .junction_vertices
                .iter()
                .any(|&v| standalone.mesh.uv[v].distance(exp) <= 1e-12),
            "standalone missing junction at {exp:?}"
        );
    }
    let forbidden_uvs = [
        DVec2::new(0.0, 0.0),
        DVec2::new(0.30, 0.0),
        DVec2::new(0.30, 0.30),
        DVec2::new(0.0, 0.30),
        DVec2::new(0.04, 0.18),
        DVec2::new(0.04, 0.24),
        DVec2::new(0.10, 0.24),
        DVec2::new(0.10, 0.18),
        DVec2::new(0.12, 0.10),
        DVec2::new(0.26, 0.10),
        DVec2::new(0.19, 0.04),
        DVec2::new(0.19, 0.16),
        DVec2::new(0.15, 0.06),
        DVec2::new(0.07, 0.28),
    ];
    for &forb in &forbidden_uvs {
        assert!(
            !standalone
                .junction_vertices
                .iter()
                .any(|&v| standalone.mesh.uv[v].distance(forb) <= 1e-12),
            "standalone unexpectedly included {forb:?} in junction_vertices"
        );
    }

    assert!(compiled.panels[2].vertices.start > 45);
    for idx in [0usize, 1, 3] {
        let r = &compiled.panels[idx].vertices;
        assert!(
            compiled.junction_vertices.iter().all(|v| !r.contains(v)),
            "panel {} must have zero junction_vertices",
            compiled.panels[idx].id
        );
    }
    let shifted: BTreeSet<usize> = standalone
        .junction_vertices
        .iter()
        .map(|&v| v + compiled.panels[2].vertices.start)
        .collect();
    assert_eq!(compiled.junction_vertices, shifted);
    for &exp in &expected_uvs {
        assert!(
            compiled
                .junction_vertices
                .iter()
                .any(|&v| compiled.mesh.uv[v].distance(exp) <= 1e-12),
            "compiled.junction_vertices missing {exp:?}"
        );
    }
}

#[test]
fn hostile_b3_02_garment_level_legacy_retry_clears_reverted_junctions_and_keeps_arranged() {
    let mat = Material::default();
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };

    // Build `p_rescue` (0.5 µm near-miss, OGC-refused legacy mesh, rescued by Pass 1).
    let make_p_rescue = || {
        let mut p = rect_poly_std(0.20, 0.20, ms.clone());
        p.lines.push(iline(
            "l1",
            &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
            false,
        ));
        p.lines
            .push(iline("l2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
        p
    };
    let p_rescue_poly = make_p_rescue();
    assert_eq!(
        p_rescue_poly.domain_validation_kind().as_deref(),
        Ok("legacy_disjoint_with_fallback")
    );
    let p_rescue_legacy = p_rescue_poly.build_legacy_direct(&mat).unwrap();
    assert!(
        has_ogc_refused_mesh(&p_rescue_legacy.mesh),
        "p_rescue precondition: legacy mesh must be OGC-refused"
    );
    let p_rescue_arr = p_rescue_poly.build(&mat).unwrap();
    assert!(!has_ogc_refused_mesh(&p_rescue_arr.mesh));
    assert_eq!(p_rescue_arr.junction_vertices.len(), 1);

    // 4-leg near-miss X-crossing sub-variant `p_rescue_x`.
    {
        let mut px = make_p_rescue();
        px.lines
            .push(iline("l3", &[(0.10, 0.05), (0.10, 0.0999995)], false));
        let px_leg = px.build_legacy_direct(&mat).unwrap();
        assert!(
            has_ogc_refused_mesh(&px_leg.mesh),
            "p_rescue_x precondition: legacy mesh must be OGC-refused"
        );
        let px_arr = px.build(&mat).unwrap();
        assert!(!has_ogc_refused_mesh(&px_arr.mesh));
        assert_eq!(px_arr.junction_vertices.len(), 1);
        let jv = *px_arr.junction_vertices.iter().next().unwrap();
        assert!(px_arr.mesh.uv[jv].distance(DVec2::new(0.10, 0.10)) <= 1e-12);
    }

    let build_garment = |s_l2_ease: bool, add_trigger: bool| -> GarmentTemplate {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();

        let p_rescue = poly_panel(
            "p_rescue",
            &fabric,
            0.20,
            0.20,
            make_p_rescue(),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        );
        let p_mate1 = poly_panel(
            "p_mate1",
            &fabric,
            0.10,
            0.06,
            rect_poly_std(0.10, 0.06, ms.clone()),
            DVec3::new(0.05, 0.90, 0.010),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        );
        let mut p_mate2_poly = rect_poly_std(0.20, 0.20, ms.clone());
        p_mate2_poly
            .lines
            .push(iline("mate2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
        let p_mate2 = poly_panel(
            "p_mate2",
            &fabric,
            0.20,
            0.20,
            p_mate2_poly,
            DVec3::new(0.0, 1.0, -0.010),
            DVec3::ZERO,
            vec![],
        );

        let mut p_cross_poly = rect_poly_std(0.20, 0.20, ms.clone());
        p_cross_poly
            .lines
            .push(iline("x1", &[(0.04, 0.10), (0.16, 0.10)], false));
        p_cross_poly
            .lines
            .push(iline("x2", &[(0.10, 0.04), (0.10, 0.16)], false));
        let p_cross = poly_panel(
            "p_cross",
            &fabric,
            0.20,
            0.20,
            p_cross_poly,
            DVec3::new(0.50, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        );
        let q_x = poly_panel(
            "q_x",
            &fabric,
            0.12,
            0.06,
            rect_poly_std(0.12, 0.06, ms.clone()),
            DVec3::new(0.54, 0.90, 0.010),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        );
        let r_x = poly_panel(
            "r_x",
            &fabric,
            0.06,
            0.12,
            rect_poly_std(0.06, 0.12, ms.clone()),
            DVec3::new(0.60, 0.96, -0.010),
            DVec3::new(0.0, 90.0, 0.0),
            vec![],
        );

        t.panels = vec![p_rescue, p_mate1, p_mate2, p_cross, q_x, r_x];
        t.seams = vec![
            seam_spec(
                "s_l1",
                edge_ref("p_rescue", "l1", [0.0, 1.0], false),
                edge_ref("p_mate1", "e_y0", [0.0, 1.0], false),
                false,
                true,
            ),
            seam_spec(
                "s_l2",
                edge_ref("p_rescue", "l2", [0.0, 1.0], false),
                edge_ref("p_mate2", "mate2", [0.0, 1.0], false),
                false,
                s_l2_ease,
            ),
            seam_spec(
                "s_x1",
                edge_ref("p_cross", "x1", [0.0, 1.0], false),
                edge_ref("q_x", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s_x2",
                edge_ref("p_cross", "x2", [0.0, 1.0], false),
                edge_ref("r_x", "e_x0", [0.0, 1.0], true),
                false,
                false,
            ),
        ];

        if add_trigger {
            let p_trigger = poly_panel(
                "p_trigger",
                &fabric,
                0.20,
                0.20,
                make_p_rescue(),
                DVec3::new(1.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            );
            let mut p_trig_mate_poly = rect_poly_std(0.20, 0.20, ms.clone());
            p_trig_mate_poly
                .lines
                .push(iline("tm", &[(0.10, 0.1000005), (0.10, 0.15)], false));
            let p_trig_mate = poly_panel(
                "p_trig_mate",
                &fabric,
                0.20,
                0.20,
                p_trig_mate_poly,
                DVec3::new(1.0, 1.0, -0.010),
                DVec3::ZERO,
                vec![],
            );
            t.panels.push(p_trigger);
            t.panels.push(p_trig_mate);
            t.seams.push(seam_spec(
                "s_trig",
                edge_ref("p_trigger", "l2", [0.0, 1.0], false),
                edge_ref("p_trig_mate", "tm", [0.0, 1.0], false),
                false,
                false,
            ));
        }
        t
    };

    // 2a: Pass 1 succeeds (p_rescue rescued).
    {
        let t = build_garment(true, false);
        let c = t.compile().expect("2a compiles");
        assert_global_step3_invariants("2a", &t, &c);
        let pr = panel_range(&c, "p_rescue");
        let pr_juncs: Vec<usize> = c
            .junction_vertices
            .iter()
            .copied()
            .filter(|v| pr.vertices.contains(v))
            .collect();
        assert_eq!(
            pr_juncs.len(),
            1,
            "2a: p_rescue must have 1 junction vertex"
        );
        assert!(c.mesh.uv[pr_juncs[0]].distance(DVec2::new(0.10, 0.10)) <= 1e-12);
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "p_mate1", "p_mate2")),
            "2a: rescued p_rescue must emit (p_mate1, p_mate2) Scope (i) exclusion"
        );
    }

    // 2b: Pass 2 retry triggered on p_rescue across 12 (panels, seams, A/B) permutations.
    let base_2b = build_garment(false, false);
    let mut seed = 0xB302_2B00_0001_u64;
    let mut ref_sem_juncs: Option<BTreeSet<SemanticUv>> = None;
    let mut ref_sem_extra: Option<BTreeSet<[SemanticUv; 2]>> = None;
    for perm in 0..12 {
        let mut t = base_2b.clone();
        if perm == 0 {
            // p_rescue strictly before p_cross (default).
        } else if perm == 1 {
            // p_cross strictly before p_rescue.
            t.panels.reverse();
            t.seams.reverse();
        } else {
            shuffle_with(&mut t.panels, &mut seed);
            shuffle_with(&mut t.seams, &mut seed);
            for s in &mut t.seams {
                if (xorshift64(&mut seed) & 1) == 1 {
                    *s = swap_seam_ab(s);
                }
            }
        }
        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("2b perm {perm} failed: {e}"));
        assert_global_step3_invariants(&format!("2b-{perm}"), &t, &c);

        let pr = panel_range(&c, "p_rescue");
        assert_eq!(
            &c.mesh.uv[pr.vertices.clone()],
            &p_rescue_legacy.mesh.uv[..],
            "2b perm {perm}: p_rescue must revert bit-for-bit to legacy mesh"
        );
        assert!(
            c.junction_vertices.iter().all(|v| !pr.vertices.contains(v)),
            "2b perm {perm}: reverted p_rescue must emit 0 junction_vertices"
        );
        assert!(
            !c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "p_mate1", "p_mate2")),
            "2b perm {perm}: reverted p_rescue must emit 0 (p_mate1, p_mate2) extra exclusions"
        );
        assert!(
            !c.contact_exclusions()
                .any(|p| pair_between(&c, p, "p_mate1", "p_mate2")),
            "2b perm {perm}: reverted p_rescue must emit 0 (p_mate1, p_mate2) contact exclusions"
        );

        let pc = panel_range(&c, "p_cross");
        let pc_juncs: Vec<usize> = c
            .junction_vertices
            .iter()
            .copied()
            .filter(|v| pc.vertices.contains(v))
            .collect();
        assert_eq!(
            pc_juncs.len(),
            1,
            "2b perm {perm}: p_cross must keep 1 junction"
        );
        assert!(c.mesh.uv[pc_juncs[0]].distance(DVec2::new(0.10, 0.10)) <= 1e-12);
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "q_x", "r_x")),
            "2b perm {perm}: p_cross must keep (q_x, r_x) Scope (i) exclusion"
        );

        let sj = semantic_junctions(&c);
        let se = semantic_pairs(&c, c.extra_seam_exclusions.iter().copied());
        if let Some(ref exp_sj) = ref_sem_juncs {
            assert_eq!(&sj, exp_sj, "2b perm {perm}: semantic junctions differed");
            assert_eq!(
                &se,
                ref_sem_extra.as_ref().unwrap(),
                "2b perm {perm}: semantic extra exclusions differed"
            );
        } else {
            ref_sem_juncs = Some(sj);
            ref_sem_extra = Some(se);
        }
    }

    // 2c: Pass 2 retry triggered by a DIFFERENT panel `p_trigger`.
    {
        let t = build_garment(true, true);
        let c = t.compile().expect("2c compiles via Pass 2 retry");
        assert_global_step3_invariants("2c", &t, &c);
        let pr = panel_range(&c, "p_rescue");
        assert_eq!(
            &c.mesh.uv[pr.vertices.clone()],
            &p_rescue_legacy.mesh.uv[..]
        );
        assert!(c.junction_vertices.iter().all(|v| !pr.vertices.contains(v)));
        assert!(
            !c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "p_mate1", "p_mate2"))
        );
        let pc = panel_range(&c, "p_cross");
        let pc_juncs: Vec<usize> = c
            .junction_vertices
            .iter()
            .copied()
            .filter(|v| pc.vertices.contains(v))
            .collect();
        assert_eq!(pc_juncs.len(), 1);
        assert!(c.mesh.uv[pc_juncs[0]].distance(DVec2::new(0.10, 0.10)) <= 1e-12);
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "q_x", "r_x"))
        );
    }
}

#[test]
fn hostile_b3_03_unsewn_quilting_lattice_and_unsewn_guideline_on_ordinary_corner() {
    let ms = MeshingSettings {
        target_edge_m: 0.03,
        ..Default::default()
    };

    // 3a: Unsewn 6x6 zero-gap quilting lattice on a sewn 3-panel garment.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.28, 0.28, ms.clone());
        for k in 1..=6 {
            let c = 0.04 * k as f64;
            p_poly
                .lines
                .push(iline(&format!("qh_{k}"), &[(0.0, c), (0.28, c)], false));
            p_poly
                .lines
                .push(iline(&format!("qv_{k}"), &[(c, 0.0), (c, 0.28)], false));
        }
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.28,
                0.28,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Yoke",
                &fabric,
                0.28,
                0.08,
                rect_poly_std(0.28, 0.08, ms.clone()),
                DVec3::new(0.0, 1.12, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "SidePanel",
                &fabric,
                0.08,
                0.28,
                rect_poly_std(0.08, 0.28, ms.clone()),
                DVec3::new(0.32, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s_top",
                edge_ref("P", "e_y0", [0.0, 1.0], false),
                edge_ref("Yoke", "e_yh", [0.0, 1.0], false),
                true,
                false,
            ),
            seam_spec(
                "s_side",
                edge_ref("P", "e_xw", [0.0, 1.0], false),
                edge_ref("SidePanel", "e_x0", [0.0, 1.0], false),
                true,
                false,
            ),
        ];
        let c = t.compile().expect("3a compiles");
        assert_global_step3_invariants("3a", &t, &c);
        assert_eq!(c.junction_vertices.len(), 60);
        assert!(c.extra_seam_exclusions.is_empty());
        assert_eq!(
            c.contact_exclusions().collect::<BTreeSet<_>>(),
            legacy_contact_exclusions(&c)
        );
        assert!(c.seams.iter().all(|s| s.weld_pairs.is_none()));
    }

    // 3b: Unsewn guideline ending at exact 0.0 m on a multi-seam ordinary outer corner.
    {
        let make_3b = |with_guideline: bool| -> GarmentTemplate {
            let mut t = base_v2_template();
            let fabric = t.fabrics[0].id.clone();
            let mut p_poly = rect_poly_std(0.20, 0.20, ms.clone());
            if with_guideline {
                p_poly
                    .lines
                    .push(iline("guideline", &[(0.04, 0.16), (0.20, 0.0)], false));
            }
            t.panels = vec![
                poly_panel(
                    "P",
                    &fabric,
                    0.20,
                    0.20,
                    p_poly,
                    DVec3::new(0.0, 1.0, 0.0),
                    DVec3::ZERO,
                    vec![],
                ),
                poly_panel(
                    "Q",
                    &fabric,
                    0.20,
                    0.06,
                    rect_poly_std(0.20, 0.06, ms.clone()),
                    DVec3::new(0.0, 1.10, 0.0),
                    DVec3::ZERO,
                    vec![],
                ),
                poly_panel(
                    "R",
                    &fabric,
                    0.06,
                    0.20,
                    rect_poly_std(0.06, 0.20, ms.clone()),
                    DVec3::new(0.24, 1.0, 0.0),
                    DVec3::ZERO,
                    vec![],
                ),
            ];
            t.seams = vec![
                seam_spec(
                    "s_top",
                    edge_ref("P", "e_y0", [0.0, 1.0], false),
                    edge_ref("Q", "e_yh", [0.0, 1.0], false),
                    true,
                    false,
                ),
                seam_spec(
                    "s_right",
                    edge_ref("P", "e_xw", [0.0, 1.0], false),
                    edge_ref("R", "e_x0", [0.0, 1.0], false),
                    true,
                    false,
                ),
            ];
            t
        };

        let t_with = make_3b(true);
        let c_with = t_with.compile().expect("3b with guideline compiles");
        assert_global_step3_invariants("3b-with", &t_with, &c_with);
        let v_corner = find_panel_vertex(&c_with, "P", DVec2::new(0.20, 0.0), 1e-12);
        assert_eq!(c_with.junction_vertices.len(), 1);
        assert!(c_with.junction_vertices.contains(&v_corner));
        assert!(c_with.extra_seam_exclusions.is_empty());
        assert!(
            !c_with
                .contact_exclusions()
                .any(|p| pair_between(&c_with, p, "Q", "R"))
        );
        assert_eq!(
            c_with.contact_exclusions().collect::<BTreeSet<_>>(),
            legacy_contact_exclusions(&c_with)
        );

        let t_ctrl = make_3b(false);
        let c_ctrl = t_ctrl.compile().expect("3b control compiles");
        assert!(c_ctrl.junction_vertices.is_empty());
        assert!(c_ctrl.extra_seam_exclusions.is_empty());
        assert!(
            !c_ctrl
                .contact_exclusions()
                .any(|p| pair_between(&c_ctrl, p, "Q", "R"))
        );
        let q_corner = find_panel_vertex(&c_with, "Q", DVec2::new(0.20, 0.06), 1e-12);
        let r_corner = find_panel_vertex(&c_with, "R", DVec2::new(0.0, 0.0), 1e-12);
        let ce_with: BTreeSet<[usize; 2]> = c_with.contact_exclusions().collect();
        assert!(ce_with.contains(&canon_pair(v_corner, q_corner)));
        assert!(ce_with.contains(&canon_pair(v_corner, r_corner)));
        assert!(!ce_with.contains(&canon_pair(q_corner, r_corner)));
    }
}

#[test]
fn hostile_b3_04_71da698_compatibility_and_same_run_bit_identical_vbd_trajectories() {
    let assert_legacy_clean = |label: &str, t: &GarmentTemplate| -> CompiledGarment {
        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}"));
        assert_global_step3_invariants(label, t, &c);
        assert!(
            c.junction_vertices.is_empty(),
            "{label}: junction_vertices must be empty"
        );
        assert!(
            c.extra_seam_exclusions.is_empty(),
            "{label}: extra_seam_exclusions must be empty"
        );
        assert_eq!(
            c.contact_exclusions().collect::<BTreeSet<_>>(),
            legacy_contact_exclusions(&c),
            "{label}: contact_exclusions must match legacy"
        );
        assert!(
            c.seams.iter().all(|s| s.weld_pairs.is_none()),
            "{label}: weld_pairs must be None"
        );
        c
    };

    let assert_10_step_vbd_bit_identical = |label: &str, c: &CompiledGarment| {
        let arc = Arc::new(c.clone());
        let mut solver_new = VbdSolver::new(Arc::clone(&arc), None, &arc.initial_state)
            .unwrap_or_else(|e| panic!("{label}: VbdSolver::new failed: {e}"));
        let mut solver_leg = build_legacy_solver(&arc);
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 10,
            max_substeps: 1,
            ..Default::default()
        };
        let mut st_new = arc.initial_state.clone();
        let mut st_leg = arc.initial_state.clone();
        for step in 0..10 {
            solver_new
                .step(&mut st_new, &settings, None)
                .unwrap_or_else(|e| panic!("{label} step {step} new failed: {e}"));
            solver_leg
                .step(&mut st_leg, &settings, None)
                .unwrap_or_else(|e| panic!("{label} step {step} leg failed: {e}"));
        }
        for (i, (a, b)) in st_new.x.iter().zip(&st_leg.x).enumerate() {
            assert_eq!(
                [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                "{label}: x[{i}] bit divergence"
            );
        }
        for (i, (a, b)) in st_new.v.iter().zip(&st_leg.v).enumerate() {
            assert_eq!(
                [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                "{label}: v[{i}] bit divergence"
            );
        }
    };

    // 1. examples/templates/*.json
    for name in [
        "two-panel",
        "local-ease",
        "tshirt",
        "dress",
        "curved-panels",
        "partial-chain",
    ] {
        let path = Path::new("examples/templates").join(format!("{name}.json"));
        let t = GarmentTemplate::load(&path).unwrap();
        let c = assert_legacy_clean(&format!("example:{name}"), &t);
        if matches!(name, "two-panel" | "tshirt" | "partial-chain") {
            assert_10_step_vbd_bit_identical(&format!("example:{name}"), &c);
        }
    }

    // 2. tests/fixtures/rewrite/*.json (all valid templates)
    if let Ok(entries) = std::fs::read_dir("tests/fixtures/rewrite") {
        let mut paths: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for path in paths {
            if let Ok(t) = GarmentTemplate::load(&path)
                && t.compile().is_ok()
            {
                assert_legacy_clean(&format!("rewrite:{}", path.display()), &t);
            }
        }
    }

    // 3. Built-in presets + garment_spec presets (including polo & outerwear with line_folds).
    for kind in [GarmentKind::Tshirt, GarmentKind::Dress] {
        let t = presets::basic(kind, 1);
        assert_legacy_clean(&format!("preset:{kind:?}"), &t);
    }
    let mannequin_path = Path::new("assets/makehuman/mannequin.obj");
    let surface = SurfaceMesh::load_obj(mannequin_path).expect("load mannequin.obj");
    let body = Body::of_avatar(mannequin_path).expect("Body::of_avatar");
    for spec_name in ["polo", "jacket", "trench", "blazer", "shirt"] {
        let spec: GarmentSpec =
            serde_json::from_value(json!({"kind": spec_name})).expect("parse GarmentSpec");
        let built = garment_spec::compile(&spec, &body, Some(&surface.vertices))
            .unwrap_or_else(|e| panic!("garment_spec {spec_name} failed: {e}"));
        assert_legacy_clean(&format!("garment_spec:{spec_name}"), &built.template);
    }

    // 4a. 50 µm disjoint internal line parallel to an outer edge, sewn to a strip on +z.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let ms = MeshingSettings {
            target_edge_m: 0.025,
            ..Default::default()
        };
        let mut p_poly = rect_poly_std(0.20, 0.30, ms.clone());
        p_poly.lines.push(iline(
            "near_out",
            &[(0.02, 0.00005), (0.18, 0.00005)],
            false,
        ));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.20,
                0.30,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Strip",
                &fabric,
                0.16,
                0.06,
                rect_poly_std(0.16, 0.06, ms),
                DVec3::new(0.02, 0.99995, 0.008),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t.seams.push(seam_spec(
            "s_near",
            edge_ref("P", "near_out", [0.0, 1.0], false),
            edge_ref("Strip", "e_y0", [0.0, 1.0], false),
            false,
            false,
        ));
        let c = assert_legacy_clean("synth:4a-50um", &t);
        assert_10_step_vbd_bit_identical("synth:4a-50um", &c);
    }

    // 4b. 5 µm disjoint internal lines (90° OGC-accepted legacy) + two 5 µm-separated holes.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let ms = MeshingSettings {
            target_edge_m: 0.03,
            ..Default::default()
        };
        let mut p_poly = rect_poly_std(0.30, 0.30, ms);
        p_poly
            .lines
            .push(iline("l1", &[(0.05, 0.10), (0.15, 0.10)], false));
        p_poly
            .lines
            .push(iline("l2", &[(0.10, 0.100005), (0.10, 0.18)], false));
        p_poly.holes.push(cw_hole_named(
            ["h1l", "h1t", "h1r", "h1b"],
            0.16,
            0.04,
            0.21,
            0.09,
        ));
        p_poly.holes.push(cw_hole_named(
            ["h2l", "h2t", "h2r", "h2b"],
            0.21 + 5e-6,
            0.09,
            0.26 + 5e-6,
            0.14,
        ));
        t.panels.push(poly_panel(
            "P",
            &fabric,
            0.30,
            0.30,
            p_poly,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        let _ = assert_legacy_clean("synth:4b-5um", &t);
    }

    // 4c. 2.0 mm-inset crease fold + oracle unconstrained collinear walk check + 10-step VBD parity.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let ms = MeshingSettings {
            target_edge_m: 0.03,
            ..Default::default()
        };
        let mut p_poly = rect_poly_std(0.40, 0.30, ms);
        p_poly
            .lines
            .push(iline("crease", &[(0.20, 0.002), (0.20, 0.298)], false));
        t.panels.push(poly_panel(
            "P",
            &fabric,
            0.40,
            0.30,
            p_poly,
            DVec3::new(-0.20, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t.line_folds.push(LineFold {
            panel: "P".into(),
            line: "crease".into(),
            angle: 90.0,
            strength: 10.0,
        });
        let c = assert_legacy_clean("synth:4c-fold", &t);
        let folded_edges: BTreeSet<[usize; 2]> = c
            .mesh
            .hinges
            .iter()
            .filter(|h| h.rest_angle != 0.0)
            .map(|h| canon_pair(h.vertices[0], h.vertices[1]))
            .collect();
        // Every interior hinge on x = 0.20 from y = 0.0 to y = 0.30 must be folded.
        let oracle_edges: BTreeSet<[usize; 2]> = c
            .mesh
            .hinges
            .iter()
            .filter(|h| {
                let a = c.mesh.uv[h.vertices[0]];
                let b = c.mesh.uv[h.vertices[1]];
                (a.x - 0.20).abs() < 1e-6 && (b.x - 0.20).abs() < 1e-6
            })
            .map(|h| canon_pair(h.vertices[0], h.vertices[1]))
            .collect();
        assert_eq!(
            folded_edges, oracle_edges,
            "2.0 mm fold must bridge cleanly to both outlines"
        );
        assert_10_step_vbd_bit_identical("synth:4c-fold", &c);
    }

    // 4d. 2-layer abutting partial seams [0, 0.5] + [0.5, 1] and 2:2 M:N chain across ordinary corners.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let ms = MeshingSettings {
            target_edge_m: 0.03,
            ..Default::default()
        };
        t.panels = vec![
            poly_panel(
                "A",
                &fabric,
                0.20,
                0.20,
                rect_poly_std(0.20, 0.20, ms.clone()),
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "B1",
                &fabric,
                0.10,
                0.10,
                rect_poly_std(0.10, 0.10, ms.clone()),
                DVec3::new(0.0, 1.15, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "B2",
                &fabric,
                0.10,
                0.10,
                rect_poly_std(0.10, 0.10, ms.clone()),
                DVec3::new(0.12, 1.15, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "C1",
                &fabric,
                0.20,
                0.10,
                rect_poly_std(0.20, 0.10, ms.clone()),
                DVec3::new(0.40, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "C2",
                &fabric,
                0.20,
                0.10,
                rect_poly_std(0.20, 0.10, ms),
                DVec3::new(0.40, 0.85, 0.0),
                DVec3::ZERO,
                vec![],
            ),
        ];
        t.seams.push(seam_spec(
            "s_ab1",
            edge_ref("A", "e_y0", [0.0, 0.5], false),
            edge_ref("B1", "e_yh", [0.0, 1.0], false),
            true,
            false,
        ));
        t.seams.push(seam_spec(
            "s_ab2",
            edge_ref("A", "e_y0", [0.5, 1.0], false),
            edge_ref("B2", "e_yh", [0.0, 1.0], false),
            true,
            false,
        ));
        t.seams.push(SeamSpec {
            id: "s_mn".into(),
            a: edge_ref("A", "e_xw", [0.0, 1.0], false),
            a_tail: vec![edge_ref("A", "e_yh", [0.0, 1.0], false)],
            b: edge_ref("C1", "e_y0", [0.0, 1.0], false),
            b_tail: vec![edge_ref("C2", "e_y0", [0.0, 1.0], false)],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: 50_000.0,
        });
        let _ = assert_legacy_clean("synth:4d-abutting-mn", &t);
    }
}

// ---------------------------------------------------------------------------
// Group B — Crossing & T-junction sewn internal lines, Scope (i) & locality
// ---------------------------------------------------------------------------

fn make_opposite_x_crossing(nonmatching_r: bool, angle_deg: f64) -> GarmentTemplate {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let ms = MeshingSettings {
        target_edge_m: 0.02,
        ..Default::default()
    };
    let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
    p_poly
        .lines
        .push(iline("L1", &[(0.04, 0.12), (0.20, 0.12)], false));
    let rad = angle_deg.to_radians();
    let dx = 0.08 * rad.cos();
    let dy = 0.08 * rad.sin();
    // For angle_deg = 90.0: (0.12, 0.04) -> (0.12, 0.20).
    let l2_p0 = DVec2::new(0.12 - dx, 0.12 - dy);
    let l2_p1 = DVec2::new(0.12 + dx, 0.12 + dy);
    p_poly.lines.push(iline(
        "L2",
        &[(l2_p0.x, l2_p0.y), (l2_p1.x, l2_p1.y)],
        false,
    ));

    let p_panel = poly_panel(
        "P",
        &fabric,
        0.24,
        0.24,
        p_poly,
        DVec3::new(0.0, 1.0, 0.0),
        DVec3::ZERO,
        vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.24, 0.0),
            DVec2::new(0.24, 0.24),
            DVec2::new(0.0, 0.24),
        ],
    );
    let q_panel = poly_panel(
        "Q",
        &fabric,
        0.16,
        0.06,
        rect_poly_std(0.16, 0.06, ms.clone()),
        DVec3::new(0.04, 0.88, 0.0020),
        DVec3::new(-90.0, 0.0, 0.0),
        vec![],
    );
    let (r_panel, r_ref) = if nonmatching_r {
        (
            rect_panel_v1(
                "R",
                &fabric,
                0.06,
                0.16,
                2,
                3,
                DVec3::new(0.12, 0.96, -0.0020),
                DVec3::new(0.0, 90.0, 0.0),
            ),
            side_ref("R", Side::Left, [0.0, 1.0], true),
        )
    } else if (angle_deg - 90.0).abs() < 1e-9 {
        (
            poly_panel(
                "R",
                &fabric,
                0.06,
                0.16,
                rect_poly_std(0.06, 0.16, ms),
                DVec3::new(0.12, 0.96, -0.0020),
                DVec3::new(0.0, 90.0, 0.0),
                vec![],
            ),
            edge_ref("R", "e_x0", [0.0, 1.0], true),
        )
    } else {
        // EulerRot::XYZ applies Rx * Ry * Rz: Ry(-angle_deg) then Rx(+90°) maps
        // (u, 0, 0) -> (u cos θ, -u sin θ, 0) matching L2 in world (u, -v, 0),
        // and maps (0, -v, 0) -> (0, 0, -v) standing straight down in -z!
        (
            poly_panel(
                "R",
                &fabric,
                0.16,
                0.06,
                rect_poly_std(0.16, 0.06, ms),
                DVec3::new(l2_p0.x, 1.0 - l2_p0.y, -0.0020),
                DVec3::new(90.0, -angle_deg, 0.0),
                vec![],
            ),
            edge_ref("R", "e_y0", [0.0, 1.0], false),
        )
    };
    t.panels = vec![p_panel, q_panel, r_panel];
    t.seams = vec![
        seam_spec(
            "s1",
            edge_ref("P", "L1", [0.0, 1.0], false),
            edge_ref("Q", "e_y0", [0.0, 1.0], false),
            false,
            false,
        ),
        seam_spec(
            "s2",
            edge_ref("P", "L2", [0.0, 1.0], false),
            r_ref,
            false,
            false,
        ),
    ];
    t
}

#[test]
fn hostile_b3_05_opposite_side_x_crossing_matching_nonmatching_oblique_and_negative_control() {
    for (label, nonmatching_r, angle_deg) in [
        ("5a-matching-90", false, 90.0),
        ("5b-nonmatching-90", true, 90.0),
        ("5c-oblique-35", false, 35.0),
    ] {
        let t = make_opposite_x_crossing(nonmatching_r, angle_deg);
        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}"));
        assert_global_step3_invariants(label, &t, &c);
        assert!(audit::report(&t).unwrap().valid, "{label}: audit valid");

        let v_x = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.12), 1e-12);
        assert!(
            c.junction_vertices.contains(&v_x),
            "{label}: v_x in junction_vertices"
        );
        let q_x = find_panel_vertex(&c, "Q", DVec2::new(0.08, 0.0), 1e-9);

        if !nonmatching_r && (angle_deg - 90.0).abs() < 1e-9 {
            let r_x = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.08), 1e-9);
            assert_eq!(
                c.extra_seam_exclusions,
                vec![canon_pair(q_x, r_x)],
                "{label}: exact 1 exclusion pair"
            );
        } else if nonmatching_r {
            // R has 3 edges along Side::Left (ny=3), so 0.5 lands strictly inside the central edge (r1, r2).
            let r1 = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.16 / 3.0), 1e-9);
            let r2 = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.32 / 3.0), 1e-9);
            let mut expected = vec![canon_pair(q_x, r1), canon_pair(q_x, r2)];
            expected.sort();
            assert_eq!(
                c.extra_seam_exclusions, expected,
                "{label}: exact 2 EdgeInterior exclusion pairs without [r1, r2]"
            );
            assert!(!c.extra_seam_exclusions.contains(&canon_pair(r1, r2)));
        } else {
            assert!(
                (1..=2).contains(&c.extra_seam_exclusions.len()),
                "{label}: oblique expected 1..=2 exclusions, got {:?}",
                c.extra_seam_exclusions
            );
            assert!(
                c.extra_seam_exclusions
                    .iter()
                    .all(|&p| pair_between(&c, p, "Q", "R"))
            );
        }

        // Dynamic < 6 mm closure (60 CPU VBD steps).
        let arc = Arc::new(c.clone());
        let mut solver = VbdSolver::new(Arc::clone(&arc), None, &arc.initial_state)
            .unwrap_or_else(|e| panic!("{label}: VbdSolver::new failed: {e}"));
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 20,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        let mut state = arc.initial_state.clone();
        let mut last_min_dist = f64::INFINITY;
        for step in 0..60 {
            let m = solver
                .step(&mut state, &settings, None)
                .unwrap_or_else(|e| panic!("{label}: step {step} failed: {e}"));
            last_min_dist = m.minimum_distance_m;
        }
        let max_gap_new = arc.max_seam_gap(&state.x);
        assert!(
            max_gap_new < 0.001,
            "{label}: seams must close < 1.0 mm, got {max_gap_new:.6}"
        );
        assert!(last_min_dist > 1e-10, "{label}: min_dist={last_min_dist:e}");

        // Q stays strictly on +z, R stays strictly on -z.
        let q_range = panel_range(&c, "Q");
        for v in q_range.vertices.clone() {
            if c.mesh.uv[v].y > 0.015 {
                assert!(
                    state.x[v].z > 0.010,
                    "{label}: Q vertex {v} crossed +z side: z={}",
                    state.x[v].z
                );
            }
        }
        let r_range = panel_range(&c, "R");
        for v in r_range.vertices.clone() {
            let off_seam = if (angle_deg - 90.0).abs() < 1e-9 {
                c.mesh.uv[v].x > 0.015
            } else {
                c.mesh.uv[v].y > 0.015
            };
            if off_seam {
                assert!(
                    state.x[v].z < -0.010,
                    "{label}: R vertex {v} crossed -z side: z={}",
                    state.x[v].z
                );
            }
        }

        // Negative control on 5a and 5b: without extra_seam_exclusions.
        if (angle_deg - 90.0).abs() < 1e-9 {
            let faces: Vec<[usize; 3]> = c.mesh.triangles.iter().map(|tr| tr.vertices).collect();
            let n = c.mesh.uv.len();
            let mut control_world =
                OgcWorld::new(&state.x, faces.clone(), n, legacy_contact_exclusions(&c))
                    .expect("control_world on closed_state");
            let det = control_world
                .detect(&state.x, 0.006, &OgcSettings::default())
                .unwrap();
            assert!(
                det.minimum_distance < 0.001,
                "{label}: negative control must detect unexcluded (Q,R) < 1.0 mm, got {}",
                det.minimum_distance
            );

            // Exact closed coincidence check on 5a: OgcWorld::new Ok with exclusions vs Err without.
            if !nonmatching_r {
                let mut x_coinc = c.initial_state.x.clone();
                for v in q_range.vertices.clone() {
                    x_coinc[v].z -= 0.0020;
                }
                for v in r_range.vertices.clone() {
                    x_coinc[v].z += 0.0020;
                }
                let mut w_with =
                    OgcWorld::new(&x_coinc, faces.clone(), n, c.contact_exclusions()).unwrap();
                assert!(
                    w_with.validate_start(&x_coinc).is_ok(),
                    "{label}: exact closed coincidence must pass OgcWorld::validate_start with exclusions"
                );
                let mut w_leg =
                    OgcWorld::new(&x_coinc, faces, n, legacy_contact_exclusions(&c)).unwrap();
                assert!(
                    w_leg.validate_start(&x_coinc).is_err(),
                    "{label}: exact closed coincidence must fail OgcWorld::validate_start without exclusions"
                );
            }

            // Negative-control solver stalls from the exact same < 6 mm initial state.
            let mut leg_solver = build_legacy_solver(&arc);
            let mut leg_state = arc.initial_state.clone();
            for step in 0..60 {
                leg_solver
                    .step(&mut leg_state, &settings, None)
                    .unwrap_or_else(|e| panic!("{label}: legacy step {step} failed: {e}"));
            }
            let max_gap_leg = arc.max_seam_gap(&leg_state.x);
            assert!(
                max_gap_leg > 2.5 * max_gap_new && max_gap_leg > 0.0015,
                "{label}: negative control must stall (leg={max_gap_leg:.6}, new={max_gap_new:.6})"
            );
        }
    }
}

#[test]
fn hostile_b3_06_same_side_t_junctions_internal_outer_hole_and_snapped() {
    let ms = MeshingSettings {
        target_edge_m: 0.02,
        ..Default::default()
    };

    // 6a (0.0 m) & 6a_snap (0.4 µm snapped)
    for (label, stem_y0, ease) in [
        ("6a-exact", 0.12_f64, false),
        ("6a-snap-0.4um", 0.1200004_f64, true),
    ] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        // For 6a_snap, anchor L_bar at x=0.0 so the panel takes Arranged and snaps L_stem's 0.4 µm gap.
        let bar_x0 = if ease { 0.0 } else { 0.04 };
        p_poly
            .lines
            .push(iline("L_bar", &[(bar_x0, 0.12), (0.20, 0.12)], false));
        p_poly
            .lines
            .push(iline("L_stem", &[(0.12, stem_y0), (0.12, 0.22)], false));
        let bar_len = 0.20 - bar_x0;
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.24, 0.0),
                    DVec2::new(0.24, 0.24),
                    DVec2::new(0.0, 0.24),
                ],
            ),
            poly_panel(
                "Q_bar",
                &fabric,
                bar_len,
                0.06,
                rect_poly_std(bar_len, 0.06, ms.clone()),
                DVec3::new(bar_x0, 0.88, 0.0018),
                DVec3::new(-120.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R_stem",
                &fabric,
                0.06,
                0.10,
                rect_poly_std(0.06, 0.10, ms.clone()),
                DVec3::new(0.12, 0.88, 0.0052),
                DVec3::new(0.0, -90.0, 0.0),
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s_bar",
                edge_ref("P", "L_bar", [0.0, 1.0], false),
                edge_ref("Q_bar", "e_y0", [0.0, 1.0], false),
                false,
                ease,
            ),
            seam_spec(
                "s_stem",
                edge_ref("P", "L_stem", [0.0, 1.0], false),
                edge_ref("R_stem", "e_x0", [0.0, 1.0], true),
                false,
                ease,
            ),
        ];

        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}"));
        assert_global_step3_invariants(label, &t, &c);
        let v_t = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.12), 1e-12);
        assert!(
            c.junction_vertices.contains(&v_t),
            "{label}: v_T in junction_vertices"
        );
        let q_t = find_panel_vertex(&c, "Q_bar", DVec2::new(0.12 - bar_x0, 0.0), 1e-9);
        let r_t = find_panel_vertex(&c, "R_stem", DVec2::new(0.0, 0.0), 1e-9);
        assert_eq!(
            c.extra_seam_exclusions,
            vec![canon_pair(q_t, r_t)],
            "{label}: exact 1 exclusion at v_T"
        );

        let arc = Arc::new(c.clone());
        let mut solver = VbdSolver::new(Arc::clone(&arc), None, &arc.initial_state).unwrap();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 20,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        let mut state = arc.initial_state.clone();
        for step in 0..65 {
            solver
                .step(&mut state, &settings, None)
                .unwrap_or_else(|e| panic!("{label}: step {step} failed: {e}"));
        }
        let max_gap_new = arc.max_seam_gap(&state.x);
        assert!(
            max_gap_new < 0.0015,
            "{label}: same-side T-junction must close < 1.5 mm, got {max_gap_new:.6}"
        );
        // Both Q_bar and R_stem stay on +z side of P.
        for v in panel_range(&c, "Q_bar").vertices.clone() {
            if c.mesh.uv[v].y > 0.015 {
                assert!(
                    state.x[v].z > 0.005,
                    "{label}: Q_bar stayed +z: z={}",
                    state.x[v].z
                );
            }
        }
        for v in panel_range(&c, "R_stem").vertices.clone() {
            if c.mesh.uv[v].x > 0.015 {
                assert!(
                    state.x[v].z > 0.005,
                    "{label}: R_stem stayed +z: z={}",
                    state.x[v].z
                );
            }
        }

        // Negative control on 6a-exact.
        if !ease {
            let mut leg_solver = build_legacy_solver(&arc);
            let mut leg_state = arc.initial_state.clone();
            for _step in 0..65 {
                leg_solver.step(&mut leg_state, &settings, None).unwrap();
            }
            let max_gap_leg = arc.max_seam_gap(&leg_state.x);
            assert!(
                max_gap_leg > 2.2 * max_gap_new,
                "{label}: negative control must stall (leg={max_gap_leg:.6}, new={max_gap_new:.6})"
            );
            let faces: Vec<[usize; 3]> = c.mesh.triangles.iter().map(|tr| tr.vertices).collect();
            let mut control_world = OgcWorld::new(
                &state.x,
                faces,
                c.mesh.uv.len(),
                legacy_contact_exclusions(&c),
            )
            .unwrap();
            let det = control_world
                .detect(&state.x, 0.006, &OgcSettings::default())
                .unwrap();
            assert!(
                det.minimum_distance < 0.001,
                "{label}: control detect expected < 1.0 mm, got {}",
                det.minimum_distance
            );
        }
    }

    // 6b: Sewn internal line ending on sewn outer edge AND on sewn Hole rim.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        p_poly.holes.push(cw_hole_named(
            ["h_l", "h_t", "h_r", "h_b"],
            0.08,
            0.16,
            0.16,
            0.22,
        ));
        p_poly
            .lines
            .push(iline("L_placket", &[(0.12, 0.0), (0.12, 0.12)], false));
        p_poly
            .lines
            .push(iline("L_dart", &[(0.12, 0.14), (0.12, 0.16)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Collar",
                &fabric,
                0.24,
                0.06,
                rect_poly_std(0.24, 0.06, ms.clone()),
                DVec3::new(0.0, 1.08, 0.004),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Placket",
                &fabric,
                0.06,
                0.12,
                rect_poly_std(0.06, 0.12, ms.clone()),
                DVec3::new(0.12, 1.0, -0.004),
                DVec3::new(0.0, 90.0, 0.0),
                vec![],
            ),
            poly_panel(
                "Welt",
                &fabric,
                0.08,
                0.06,
                rect_poly_std(0.08, 0.06, ms.clone()),
                DVec3::new(0.08, 0.84, 0.004),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "DartStrip",
                &fabric,
                0.06,
                0.02,
                rect_poly_std(0.06, 0.02, ms),
                DVec3::new(0.12, 0.86, -0.004),
                DVec3::new(0.0, 90.0, 0.0),
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s_out",
                edge_ref("P", "e_y0", [0.0, 1.0], false),
                edge_ref("Collar", "e_yh", [0.0, 1.0], false),
                true,
                false,
            ),
            seam_spec(
                "s_placket",
                edge_ref("P", "L_placket", [0.0, 1.0], false),
                edge_ref("Placket", "e_x0", [0.0, 1.0], true),
                false,
                false,
            ),
            seam_spec(
                "s_hole",
                edge_ref("P", "h_b", [0.0, 1.0], false),
                edge_ref("Welt", "e_y0", [0.0, 1.0], false),
                true,
                false,
            ),
            seam_spec(
                "s_dart",
                edge_ref("P", "L_dart", [0.0, 1.0], false),
                edge_ref("DartStrip", "e_x0", [0.0, 1.0], true),
                false,
                false,
            ),
        ];
        let c = t.compile().expect("6b compiles");
        assert_global_step3_invariants("6b", &t, &c);
        let v_t_out = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.0), 1e-12);
        let v_t_hole = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.16), 1e-12);
        assert!(c.junction_vertices.contains(&v_t_out));
        assert!(c.junction_vertices.contains(&v_t_hole));
        let collar_mid = find_panel_vertex(&c, "Collar", DVec2::new(0.12, 0.06), 1e-9);
        let placket_0 = find_panel_vertex(&c, "Placket", DVec2::new(0.0, 0.0), 1e-9);
        let welt_mid = find_panel_vertex(&c, "Welt", DVec2::new(0.04, 0.0), 1e-9);
        let dart_end = find_panel_vertex(&c, "DartStrip", DVec2::new(0.0, 0.02), 1e-9);
        assert!(
            c.extra_seam_exclusions
                .contains(&canon_pair(collar_mid, placket_0)),
            "6b: (Collar(0.5), Placket(0.0)) missing from {:?}",
            c.extra_seam_exclusions
        );
        assert!(
            c.extra_seam_exclusions
                .contains(&canon_pair(welt_mid, dart_end)),
            "6b: (Welt(0.5), DartStrip(end)) missing from {:?}",
            c.extra_seam_exclusions
        );
    }
}

#[test]
fn hostile_b3_07_three_and_four_layers_through_crossing_and_combined_scope_i_ii() {
    // 7a: Concurrent 3-line star (0°, 60°, 120°) at (0.14, 0.14).
    let make_star = |sew_q3: bool| -> GarmentTemplate {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let ms = MeshingSettings {
            target_edge_m: 0.025,
            ..Default::default()
        };
        let mut p_poly = rect_poly_std(0.28, 0.28, ms.clone());
        let cx = 0.14_f64;
        let cy = 0.14_f64;
        let half = 0.08_f64;
        let angles = [0.0_f64, 60.0, 120.0];
        let mut starts = Vec::new();
        for (idx, &deg) in angles.iter().enumerate() {
            let r = deg.to_radians();
            let p0 = DVec2::new(cx - half * r.cos(), cy - half * r.sin());
            let p1 = DVec2::new(cx + half * r.cos(), cy + half * r.sin());
            starts.push(p0);
            p_poly.lines.push(iline(
                &format!("L{}", idx + 1),
                &[(p0.x, p0.y), (p1.x, p1.y)],
                false,
            ));
        }
        t.panels.push(poly_panel(
            "P",
            &fabric,
            0.28,
            0.28,
            p_poly,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.28, 0.0),
                DVec2::new(0.28, 0.28),
                DVec2::new(0.0, 0.28),
            ],
        ));
        t.panels.push(poly_panel(
            "Q1",
            &fabric,
            0.16,
            0.06,
            rect_poly_std(0.16, 0.06, ms.clone()),
            DVec3::new(starts[0].x, 1.0 - starts[0].y, 0.0020),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        ));
        t.panels.push(poly_panel(
            "Q2",
            &fabric,
            0.16,
            0.06,
            rect_poly_std(0.16, 0.06, ms.clone()),
            DVec3::new(starts[1].x, 1.0 - starts[1].y, -0.0020),
            DVec3::new(90.0, 0.0, -60.0),
            vec![],
        ));
        t.seams.push(seam_spec(
            "s1",
            edge_ref("P", "L1", [0.0, 1.0], false),
            edge_ref("Q1", "e_y0", [0.0, 1.0], false),
            false,
            false,
        ));
        t.seams.push(seam_spec(
            "s2",
            edge_ref("P", "L2", [0.0, 1.0], false),
            edge_ref("Q2", "e_y0", [0.0, 1.0], false),
            false,
            false,
        ));
        if sew_q3 {
            t.panels.push(poly_panel(
                "Q3",
                &fabric,
                0.16,
                0.06,
                rect_poly_std(0.16, 0.06, ms),
                DVec3::new(starts[2].x, 1.0 - starts[2].y, 0.0060),
                DVec3::new(-90.0, 0.0, -120.0),
                vec![],
            ));
            t.seams.push(seam_spec(
                "s3",
                edge_ref("P", "L3", [0.0, 1.0], false),
                edge_ref("Q3", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ));
        }
        t
    };

    // 7a — 2-sewn (3 layers through v_star) + 60-step VBD closure.
    {
        let t = make_star(false);
        let c = t.compile().expect("7a 3-layer star compiles");
        assert_global_step3_invariants("7a-3layer", &t, &c);
        assert_eq!(c.junction_vertices.len(), 1);
        let v_star = *c.junction_vertices.iter().next().unwrap();
        assert!(c.mesh.uv[v_star].distance(DVec2::new(0.14, 0.14)) <= 1e-12);
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "Q1", "Q2"))
        );

        let arc = Arc::new(c.clone());
        let mut solver = VbdSolver::new(Arc::clone(&arc), None, &arc.initial_state).unwrap();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 20,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        let mut state = arc.initial_state.clone();
        for _ in 0..60 {
            solver.step(&mut state, &settings, None).unwrap();
        }
        let max_gap = arc.max_seam_gap(&state.x);
        assert!(
            max_gap < 0.001,
            "7a 3-layer star must close < 1.0 mm, got {max_gap:.6}"
        );
    }

    // 7a — 3-sewn (4 layers through v_star): all 3 partner pairs excluded.
    {
        let t = make_star(true);
        let c = t.compile().expect("7a 4-layer star compiles");
        assert_global_step3_invariants("7a-4layer", &t, &c);
        assert_eq!(c.junction_vertices.len(), 1);
        for (pa, pb) in [("Q1", "Q2"), ("Q1", "Q3"), ("Q2", "Q3")] {
            assert!(
                c.extra_seam_exclusions
                    .iter()
                    .any(|&p| pair_between(&c, p, pa, pb)),
                "7a-4layer missing ({pa}, {pb}) exclusion"
            );
        }
    }

    // 7b: Combined Scope (i) + Scope (ii): 3-layer stack on L1 crossed at 90° by sewn L2.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let ms = MeshingSettings {
            target_edge_m: 0.02,
            ..Default::default()
        };
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        p_poly
            .lines
            .push(iline("L1", &[(0.04, 0.12), (0.20, 0.12)], false));
        p_poly
            .lines
            .push(iline("L2", &[(0.12, 0.04), (0.12, 0.20)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.24, 0.0),
                    DVec2::new(0.24, 0.24),
                    DVec2::new(0.0, 0.24),
                ],
            ),
            poly_panel(
                "Q1",
                &fabric,
                0.16,
                0.06,
                rect_poly_std(0.16, 0.06, ms.clone()),
                DVec3::new(0.04, 0.88, 0.0018),
                DVec3::new(-120.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "Q2",
                &fabric,
                0.16,
                0.06,
                rect_poly_std(0.16, 0.06, ms.clone()),
                DVec3::new(0.04, 0.88, 0.0038),
                DVec3::new(-60.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                0.06,
                0.16,
                rect_poly_std(0.06, 0.16, ms),
                DVec3::new(0.12, 0.96, -0.0020),
                DVec3::new(0.0, 90.0, 0.0),
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s_q1",
                edge_ref("P", "L1", [0.0, 1.0], false),
                edge_ref("Q1", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s_q2",
                edge_ref("P", "L1", [0.0, 1.0], false),
                edge_ref("Q2", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s_r",
                edge_ref("P", "L2", [0.0, 1.0], false),
                edge_ref("R", "e_x0", [0.0, 1.0], true),
                false,
                false,
            ),
        ];
        let c = t.compile().expect("7b compiles");
        assert_global_step3_invariants("7b", &t, &c);
        assert!(audit::report(&t).unwrap().valid);
        assert!(c.warnings.is_empty());

        let q1_mid = find_panel_vertex(&c, "Q1", DVec2::new(0.08, 0.0), 1e-9);
        let q2_mid = find_panel_vertex(&c, "Q2", DVec2::new(0.08, 0.0), 1e-9);
        let r_mid = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.08), 1e-9);
        assert!(c.extra_seam_exclusions.contains(&canon_pair(r_mid, q1_mid)));
        assert!(c.extra_seam_exclusions.contains(&canon_pair(r_mid, q2_mid)));
        assert!(
            c.extra_seam_exclusions
                .contains(&canon_pair(q1_mid, q2_mid))
        );
        // Along L1 away from v_x: (Q1, Q2) excluded, (R, Q1)/(R, Q2) NOT excluded.
        assert!(c.extra_seam_exclusions.iter().any(|&[u, w]| {
            pair_between(&c, [u, w], "Q1", "Q2") && (c.mesh.uv[u].x - 0.08).abs() >= 0.02
        }));
        for &[u, w] in &c.extra_seam_exclusions {
            if pair_between(&c, [u, w], "R", "Q1") || pair_between(&c, [u, w], "R", "Q2") {
                assert!(
                    (u == r_mid || w == r_mid),
                    "7b: R must only be excluded against Q1/Q2 at v_x, got [{u}, {w}]"
                );
            }
        }
        // weld_pairs: 3-layer stack on L1 skips welding, 2-layer L2 keeps weld_pairs == None.
        let s_q1 = c.seams.iter().find(|s| s.id == "s_q1").unwrap();
        let s_q2 = c.seams.iter().find(|s| s.id == "s_q2").unwrap();
        let s_r = c.seams.iter().find(|s| s.id == "s_r").unwrap();
        assert_eq!(s_q1.weld_pairs.as_deref(), Some(&[][..]));
        assert_eq!(s_q2.weld_pairs.as_deref(), Some(&[][..]));
        assert!(s_r.weld_pairs.is_none());

        // 70-step CPU VBD closure < 1.5 mm.
        let arc = Arc::new(c);
        let mut solver = VbdSolver::new(Arc::clone(&arc), None, &arc.initial_state).unwrap();
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 20,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        let mut state = arc.initial_state.clone();
        for step in 0..70 {
            solver
                .step(&mut state, &settings, None)
                .unwrap_or_else(|e| panic!("7b step {step} failed: {e}"));
        }
        let max_gap = arc.max_seam_gap(&state.x);
        assert!(max_gap < 0.0015, "7b must close < 1.5 mm, got {max_gap:.6}");
    }
}

#[test]
fn hostile_b3_08_depth_3_transitive_0d_crossing_chain_across_two_panels() {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let ms = MeshingSettings {
        target_edge_m: 0.02,
        ..Default::default()
    };
    let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
    p_poly
        .lines
        .push(iline("L1", &[(0.04, 0.12), (0.20, 0.12)], false));
    p_poly
        .lines
        .push(iline("L2", &[(0.12, 0.04), (0.12, 0.20)], false));
    let mut q_poly = rect_poly_std(0.24, 0.24, ms.clone());
    q_poly
        .lines
        .push(iline("M1", &[(0.04, 0.12), (0.20, 0.12)], false));
    q_poly
        .lines
        .push(iline("M2", &[(0.12, 0.04), (0.12, 0.20)], false));

    t.panels = vec![
        poly_panel(
            "P",
            &fabric,
            0.24,
            0.24,
            p_poly,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        poly_panel(
            "Q",
            &fabric,
            0.24,
            0.24,
            q_poly,
            DVec3::new(0.0, 1.0, 0.0040),
            DVec3::ZERO,
            vec![],
        ),
        poly_panel(
            "A",
            &fabric,
            0.06,
            0.16,
            rect_poly_std(0.06, 0.16, ms.clone()),
            DVec3::new(0.12, 0.96, -0.0020),
            DVec3::new(0.0, 90.0, 0.0),
            vec![],
        ),
        poly_panel(
            "B",
            &fabric,
            0.06,
            0.16,
            rect_poly_std(0.06, 0.16, ms),
            DVec3::new(0.12, 0.96, 0.0060),
            DVec3::new(0.0, -90.0, 0.0),
            vec![],
        ),
    ];
    t.seams = vec![
        seam_spec(
            "s_pa",
            edge_ref("P", "L2", [0.0, 1.0], false),
            edge_ref("A", "e_x0", [0.0, 1.0], true),
            false,
            false,
        ),
        seam_spec(
            "s_pq",
            edge_ref("P", "L1", [0.0, 1.0], false),
            edge_ref("Q", "M1", [0.0, 1.0], false),
            false,
            false,
        ),
        seam_spec(
            "s_qb",
            edge_ref("Q", "M2", [0.0, 1.0], false),
            edge_ref("B", "e_x0", [0.0, 1.0], true),
            false,
            false,
        ),
    ];

    let c = t.compile().expect("hostile_b3_08 compiles");
    assert_global_step3_invariants("hostile_b3_08", &t, &c);
    let v_p = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.12), 1e-12);
    let v_q = find_panel_vertex(&c, "Q", DVec2::new(0.12, 0.12), 1e-12);
    assert_eq!(c.junction_vertices.len(), 2);
    assert!(c.junction_vertices.contains(&v_p));
    assert!(c.junction_vertices.contains(&v_q));

    let a_mid = find_panel_vertex(&c, "A", DVec2::new(0.0, 0.08), 1e-9);
    let b_mid = find_panel_vertex(&c, "B", DVec2::new(0.0, 0.08), 1e-9);
    assert!(c.extra_seam_exclusions.contains(&canon_pair(a_mid, v_q)));
    assert!(c.extra_seam_exclusions.contains(&canon_pair(v_p, b_mid)));
    assert!(c.extra_seam_exclusions.contains(&canon_pair(a_mid, b_mid)));
    for &[u, w] in &c.extra_seam_exclusions {
        if pair_between(&c, [u, w], "A", "B") {
            assert_eq!(canon_pair(u, w), canon_pair(a_mid, b_mid));
        }
    }
}

#[test]
fn hostile_b3_09_mn_chain_joint_at_crossing_split_and_shared_apex_dart() {
    let ms = MeshingSettings {
        target_edge_m: 0.02,
        ..Default::default()
    };

    // 9a: 2:2 M:N chain turning 90° at crossing vertex v_J on Side A (both X-crossing and L-touch).
    for (label, l_touch) in [("9a-x-crossing", false), ("9a-l-touch", true)] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        if l_touch {
            p_poly
                .lines
                .push(iline("L1", &[(0.04, 0.12), (0.12, 0.12)], false));
            p_poly
                .lines
                .push(iline("L2", &[(0.12, 0.12), (0.12, 0.20)], false));
        } else {
            p_poly
                .lines
                .push(iline("L1", &[(0.04, 0.12), (0.20, 0.12)], false));
            p_poly
                .lines
                .push(iline("L2", &[(0.12, 0.04), (0.12, 0.20)], false));
        }
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Q",
                &fabric,
                0.08,
                0.05,
                rect_poly_std(0.08, 0.05, ms.clone()),
                DVec3::new(0.04, 0.88, 0.004),
                DVec3::new(-120.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                0.05,
                0.08,
                rect_poly_std(0.05, 0.08, ms.clone()),
                DVec3::new(0.12, 0.88, 0.008),
                DVec3::new(0.0, -90.0, 0.0),
                vec![],
            ),
        ];
        let (r1, r2) = if l_touch {
            ([0.0, 1.0], [0.0, 1.0])
        } else {
            ([0.0, 0.5], [0.5, 1.0])
        };
        t.seams.push(SeamSpec {
            id: "s_mn".into(),
            a: edge_ref("P", "L1", r1, false),
            a_tail: vec![edge_ref("P", "L2", r2, false)],
            b: edge_ref("Q", "e_y0", [0.0, 1.0], false),
            b_tail: vec![edge_ref("R", "e_x0", [0.0, 1.0], true)],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: 50_000.0,
        });
        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}"));
        assert_global_step3_invariants(label, &t, &c);
        let v_j = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.12), 1e-12);
        assert!(
            c.junction_vertices.contains(&v_j),
            "{label}: v_J in junction_vertices"
        );
        let q_joint = find_panel_vertex(&c, "Q", DVec2::new(0.08, 0.0), 1e-9);
        let r_joint = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.0), 1e-9);
        let q_far = find_panel_vertex(&c, "Q", DVec2::new(0.0, 0.0), 1e-9);
        let r_far = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.08), 1e-9);
        assert!(
            c.extra_seam_exclusions
                .contains(&canon_pair(q_joint, r_joint)),
            "{label}: meeting corner pair missing from {:?}",
            c.extra_seam_exclusions
        );
        assert!(!c.extra_seam_exclusions.contains(&canon_pair(q_far, r_far)));
    }

    // 9b: Same 2:2 M:N chain placed on Side B with reverse_b: true AND per-leaf L2_rev reversed: true.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        p_poly
            .lines
            .push(iline("L1", &[(0.04, 0.12), (0.20, 0.12)], false));
        // L2_rev runs from (0.12, 0.20) toward v_J = (0.12, 0.12) and on to (0.12, 0.04):
        // range [0.0, 0.5] reversed runs (0.12, 0.12) -> (0.12, 0.20)!
        p_poly
            .lines
            .push(iline("L2_rev", &[(0.12, 0.20), (0.12, 0.04)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Q",
                &fabric,
                0.08,
                0.05,
                rect_poly_std(0.08, 0.05, ms.clone()),
                DVec3::new(0.04, 0.88, 0.004),
                DVec3::new(-120.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                0.05,
                0.08,
                rect_poly_std(0.05, 0.08, ms.clone()),
                DVec3::new(0.12, 0.88, 0.008),
                DVec3::new(0.0, -90.0, 0.0),
                vec![],
            ),
        ];
        // Side B forward is [P.L1[0,0.5], P.L2_rev[0,0.5](reversed)] = (0.04,0.12)->v_J->(0.12,0.20).
        // With reverse_b: true, Side B runs (0.12,0.20)->v_J->(0.04,0.12), matching Side A:
        // R.e_x0[0,1] ((0,0.08)->(0,0)) then Q.e_y0[0,1](reversed) ((0.08,0)->(0,0))!
        t.seams.push(SeamSpec {
            id: "s_mn_b_rev".into(),
            a: edge_ref("R", "e_x0", [0.0, 1.0], false),
            a_tail: vec![edge_ref("Q", "e_y0", [0.0, 1.0], true)],
            b: edge_ref("P", "L1", [0.0, 0.5], false),
            b_tail: vec![edge_ref("P", "L2_rev", [0.0, 0.5], true)],
            reverse_b: true,
            allow_ease: false,
            notches: vec![],
            stiffness: 50_000.0,
        });
        let c = t.compile().expect("9b compiles");
        assert_global_step3_invariants("9b", &t, &c);
        let v_j = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.12), 1e-12);
        assert!(c.junction_vertices.contains(&v_j));
        let q_joint = find_panel_vertex(&c, "Q", DVec2::new(0.08, 0.0), 1e-9);
        let r_joint = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.0), 1e-9);
        let q_far = find_panel_vertex(&c, "Q", DVec2::new(0.0, 0.0), 1e-9);
        let r_far = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.08), 1e-9);
        assert!(
            c.extra_seam_exclusions
                .contains(&canon_pair(q_joint, r_joint)),
            "9b: meeting corner pair missing from {:?}",
            c.extra_seam_exclusions
        );
        assert!(!c.extra_seam_exclusions.contains(&canon_pair(q_far, r_far)));
    }

    // 9c: Two separate 1:1 seams meeting at zero-gap collinear split vertex v_split.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        p_poly
            .lines
            .push(iline("L_left", &[(0.04, 0.12), (0.12, 0.12)], false));
        p_poly
            .lines
            .push(iline("L_right", &[(0.12, 0.12), (0.20, 0.12)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Q",
                &fabric,
                0.08,
                0.05,
                rect_poly_std(0.08, 0.05, ms.clone()),
                DVec3::new(0.04, 0.88, 0.004),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                0.08,
                0.05,
                rect_poly_std(0.08, 0.05, ms.clone()),
                DVec3::new(0.12, 0.88, -0.004),
                DVec3::new(90.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L_left", [0.0, 1.0], false),
                edge_ref("Q", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L_right", [0.0, 1.0], false),
                edge_ref("R", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
        ];
        let c = t.compile().expect("9c compiles");
        assert_global_step3_invariants("9c", &t, &c);
        let v_split = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.12), 1e-12);
        assert!(c.junction_vertices.contains(&v_split));
        let q_end = find_panel_vertex(&c, "Q", DVec2::new(0.08, 0.0), 1e-9);
        let r_start = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.0), 1e-9);
        assert!(
            c.extra_seam_exclusions
                .contains(&canon_pair(q_end, r_start))
        );
    }

    // 9d: Internal V-dart self-seam meeting at shared apex v_apex.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms);
        p_poly
            .lines
            .push(iline("dart_l", &[(0.10, 0.04), (0.12, 0.16)], false));
        p_poly
            .lines
            .push(iline("dart_r", &[(0.14, 0.04), (0.12, 0.16)], false));
        t.panels.push(poly_panel(
            "P",
            &fabric,
            0.24,
            0.24,
            p_poly,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(seam_spec(
            "s_dart",
            edge_ref("P", "dart_l", [0.0, 1.0], false),
            edge_ref("P", "dart_r", [0.0, 1.0], false),
            false,
            false,
        ));
        let c = t.compile().expect("9d shared-apex dart compiles");
        assert_global_step3_invariants("9d", &t, &c);
        let v_apex = find_panel_vertex(&c, "P", DVec2::new(0.12, 0.16), 1e-12);
        assert!(c.junction_vertices.contains(&v_apex));
        for [u, w] in c.contact_exclusions() {
            assert_ne!(u, w);
        }
    }
}

#[test]
fn hostile_b3_10_strict_locality_horizon_active_far_contact_and_three_consumer_parity() {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let ms20 = MeshingSettings {
        target_edge_m: 0.020,
        ..Default::default()
    };
    let ms25 = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let mut p_poly = rect_poly_std(0.40, 0.40, ms20.clone());
    p_poly
        .lines
        .push(iline("L1", &[(0.04, 0.20), (0.36, 0.20)], false));
    p_poly
        .lines
        .push(iline("L2", &[(0.20, 0.04), (0.20, 0.36)], false));
    let y0 = 2.25_f64;
    t.panels = vec![
        poly_panel(
            "P",
            &fabric,
            0.40,
            0.40,
            p_poly,
            DVec3::new(0.0, y0, 0.0),
            DVec3::ZERO,
            vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.40),
                DVec2::new(0.0, 0.40),
            ],
        ),
        poly_panel(
            "Q",
            &fabric,
            0.32,
            0.06,
            rect_poly_std(0.32, 0.06, ms20),
            DVec3::new(0.04, y0 - 0.20, 0.0020),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        ),
        poly_panel(
            "R",
            &fabric,
            0.06,
            0.32,
            rect_poly_std(0.06, 0.32, ms25),
            DVec3::new(0.20, y0 - 0.04, -0.0020),
            DVec3::new(0.0, 90.0, 0.0),
            vec![],
        ),
    ];
    t.seams = vec![
        seam_spec(
            "s1",
            edge_ref("P", "L1", [0.0, 1.0], false),
            edge_ref("Q", "e_y0", [0.0, 1.0], false),
            false,
            false,
        ),
        seam_spec(
            "s2",
            edge_ref("P", "L2", [0.0, 1.0], false),
            edge_ref("R", "e_x0", [0.0, 1.0], true),
            false,
            false,
        ),
    ];

    let c = t.compile().expect("hostile_b3_10 compiles");
    assert_global_step3_invariants("hostile_b3_10", &t, &c);

    // 1. Exact 1-support horizon (<= 2 pairs, zero 2-hop bleed 1 edge away on Q).
    assert!(
        (1..=2).contains(&c.extra_seam_exclusions.len()),
        "expected 1..=2 pairs, got {:?}",
        c.extra_seam_exclusions
    );
    for &[u, w] in &c.extra_seam_exclusions {
        assert!(pair_between(&c, [u, w], "Q", "R"));
        let (qv, rv) = if owner_panel_id(&c, u) == "Q" {
            (u, w)
        } else {
            (w, u)
        };
        assert!(
            (c.mesh.uv[qv].x - 0.16).abs() < 1e-9,
            "Q vertex must be exact midpoint 0.16, got {:?}",
            c.mesh.uv[qv]
        );
        assert!(
            (c.mesh.uv[rv].y - 0.16).abs() <= 0.025 + 1e-6,
            "R vertex must lie on straddling edge near 0.16, got {:?}",
            c.mesh.uv[rv]
        );
    }
    for [u, w] in c.contact_exclusions() {
        if pair_between(&c, [u, w], "Q", "R") {
            let qv = if owner_panel_id(&c, u) == "Q" { u } else { w };
            assert!(
                c.mesh.uv[qv].x > 0.14 + 1e-6 && c.mesh.uv[qv].x < 0.18 - 1e-6,
                "zero bleed 1 edge away on Q: uv={:?}",
                c.mesh.uv[qv]
            );
        }
    }

    // 2. Active OGC contact >= 60 mm away from v_x.
    let arc = Arc::new(c.clone());
    let mut solver = VbdSolver::new(Arc::clone(&arc), None, &arc.initial_state).unwrap();
    {
        let mut x_probe = c.initial_state.x.clone();
        // Move entire Q panel rigidly so Q(0.08, 0.03) sits 2.0 mm in front of R(0.03, 0.08)
        // well away from v_x (while P stays far away along y).
        let q_sample = find_panel_vertex(&c, "Q", DVec2::new(0.08, 0.0), 0.015);
        let r_sample = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.08), 0.02);
        let shift = x_probe[r_sample] - x_probe[q_sample] + DVec3::new(0.0, 0.0, 0.0020);
        // Shift P far away so only (Q, R) are within 6 mm.
        for v in panel_range(&c, "P").vertices.clone() {
            x_probe[v] += DVec3::new(0.0, 0.0, 1.0);
        }
        for v in panel_range(&c, "Q").vertices.clone() {
            x_probe[v] += shift;
        }
        let det = solver
            .world
            .detect(&x_probe, 0.006, &OgcSettings::default())
            .unwrap();
        assert!(
            !det.contacts.is_empty(),
            "far-end Q and R faces must remain in active OGC contact"
        );
    }

    // 3. Three-consumer parity on closed state + mannequin + sdf_arrange.
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 20,
        damping: 2.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    let mut closed_state = arc.initial_state.clone();
    for _ in 0..55 {
        solver.step(&mut closed_state, &settings, None).unwrap();
    }
    assert!(arc.max_seam_gap(&closed_state.x) < 0.001);

    let mannequin = SurfaceMesh::load_obj(Path::new("assets/makehuman/mannequin.obj"))
        .expect("load mannequin.obj");
    VbdSolver::new(Arc::clone(&arc), Some(&mannequin), &closed_state)
        .expect("10: VbdSolver::new with mannequin on closed_state");

    let mut comfort_world =
        body_comfort::contact_world(&c, &closed_state.x, &mannequin).expect("comfort_world Ok");
    let n = c.mesh.uv.len();
    let mut x_all = closed_state.x.clone();
    x_all.extend_from_slice(&mannequin.vertices);
    let mut faces_all: Vec<[usize; 3]> = c.mesh.triangles.iter().map(|tr| tr.vertices).collect();
    faces_all.extend(mannequin.triangles.iter().map(|tr| tr.map(|i| i + n)));
    let mut ref_world = OgcWorld::new(&x_all, faces_all, n, c.contact_exclusions()).unwrap();
    ref_world.set_inert(c.inert.clone()).unwrap();
    let det_comfort = comfort_world
        .detect(&x_all, 0.006, &OgcSettings::default())
        .unwrap();
    let det_ref = ref_world
        .detect(&x_all, 0.006, &OgcSettings::default())
        .unwrap();
    assert_eq!(
        det_comfort.minimum_distance.to_bits(),
        det_ref.minimum_distance.to_bits()
    );
    assert_eq!(det_comfort.contacts.len(), det_ref.contacts.len());

    // sdf_arrange::separate_for_ogc consumer parity on a 1-row coplanar junction probe.
    {
        let mut ts = base_v2_template();
        let fab = ts.fabrics[0].id.clone();
        let ms = MeshingSettings {
            target_edge_m: 0.04,
            ..Default::default()
        };
        let mut pp = rect_poly_std(0.16, 0.16, ms);
        pp.lines
            .push(iline("L1", &[(0.04, 0.08), (0.12, 0.08)], false));
        pp.lines
            .push(iline("L2", &[(0.08, 0.04), (0.08, 0.12)], false));
        // Q_1row (nx=2, ny=1) and R_1row (nx=1, ny=2) both meet at (0.08, 0.92, 0.0), fanning ±45° away from P.
        ts.panels = vec![
            poly_panel(
                "P",
                &fab,
                0.16,
                0.16,
                pp,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            rect_panel_v1(
                "Q1",
                &fab,
                0.08,
                0.04,
                2,
                1,
                DVec3::new(0.04, 0.92, 0.0),
                DVec3::new(-90.0, 0.0, 0.0),
            ),
            rect_panel_v1(
                "R1",
                &fab,
                0.04,
                0.08,
                1,
                2,
                DVec3::new(0.08, 0.96, 0.0),
                DVec3::new(0.0, 90.0, 0.0),
            ),
        ];
        ts.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L1", [0.0, 1.0], false),
                side_ref("Q1", Side::Top, [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L2", [0.0, 1.0], false),
                side_ref("R1", Side::Left, [0.0, 1.0], true),
                false,
                false,
            ),
        ];
        let mut cs = ts.compile().unwrap();
        assert!(!cs.extra_seam_exclusions.is_empty());

        let mut st_with = cs.initial_state.clone();
        let _ = separate_for_ogc(&ts, &cs, &mut st_with, None, &[], ArrangeOptions::default());
        let max_move_with = st_with
            .x
            .iter()
            .zip(&cs.initial_state.x)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0_f64, f64::max);
        assert!(
            max_move_with < 1e-12,
            "sdf_arrange must skip excluded junction triangles (moved {max_move_with:e})"
        );

        cs.extra_seam_exclusions.clear();
        let mut st_without = cs.initial_state.clone();
        let _ = separate_for_ogc(
            &ts,
            &cs,
            &mut st_without,
            None,
            &[],
            ArrangeOptions::default(),
        );
        let max_move_without = st_without
            .x
            .iter()
            .zip(&cs.initial_state.x)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0_f64, f64::max);
        assert!(
            max_move_without > 1e-3,
            "without extra_seam_exclusions sdf_arrange must push coincident junction apart (moved {max_move_without:e})"
        );
    }
}

#[test]
fn hostile_b3_11_torn_and_partially_zipped_seams_across_0d_crossing() {
    let base_5a = make_opposite_x_crossing(false, 90.0);

    // 11a: Torn across v_x [0.25, 0.75] at 2.6 mm separation (±1.3 mm) + 0.05 mm just-broken state.
    {
        let mut t = base_5a.clone();
        t.panels[1].placement.translation.z = 0.0013;
        t.panels[2].placement.translation.z = -0.0013;
        t.seam_tears.insert("s2".into(), vec![[0.25, 0.75]]);
        let c = t.compile().expect("11a compiles");
        assert_global_step3_invariants("11a", &t, &c);
        let q_x = find_panel_vertex(&c, "Q", DVec2::new(0.08, 0.0), 1e-9);
        let r_x = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.08), 1e-9);
        assert!(
            c.extra_seam_exclusions.contains(&canon_pair(q_x, r_x)),
            "11a: torn crossing must retain junction exclusion"
        );
        let arc = Arc::new(c.clone());
        let mut solver = VbdSolver::new(Arc::clone(&arc), None, &arc.initial_state)
            .expect("11a VbdSolver::new at 2.6 mm");
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 16,
            damping: 2.0,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        let mut st = arc.initial_state.clone();
        for _ in 0..25 {
            solver.step(&mut st, &settings, None).unwrap();
        }
        // Just-broken state where Q(q_x) and R(r_x) sit 0.05 mm apart.
        let mut st_broken = arc.initial_state.clone();
        for v in panel_range(&c, "Q").vertices.clone() {
            st_broken.x[v].z -= 0.001275;
        }
        for v in panel_range(&c, "R").vertices.clone() {
            st_broken.x[v].z += 0.001275;
        }
        assert!(
            VbdSolver::new(Arc::clone(&arc), None, &st_broken).is_ok(),
            "11a: just-broken 0.05 mm state must pass VbdSolver::new"
        );
    }

    // 11b: Partially zipped stopping before v_x (closed = 0.40 and closed = 0.0).
    for closed in [0.40_f64, 0.0] {
        let mut t = base_5a.clone();
        t.seam_zippers.insert(
            "s2".into(),
            SeamZipper {
                closed,
                width_m: 0.012,
            },
        );
        let c = t.compile().unwrap();
        assert_global_step3_invariants(&format!("11b-{closed}"), &t, &c);
        assert!(
            c.extra_seam_exclusions.is_empty(),
            "11b closed={closed}: zipper does not reach v_x, must emit 0 extra exclusions"
        );
    }

    // 11c: Partially zipped reaching past v_x (closed = 0.60).
    {
        let mut t = base_5a.clone();
        t.seam_zippers.insert(
            "s2".into(),
            SeamZipper {
                closed: 0.60,
                width_m: 0.012,
            },
        );
        let c = t.compile().unwrap();
        assert_global_step3_invariants("11c", &t, &c);
        let q_x = find_panel_vertex(&c, "Q", DVec2::new(0.08, 0.0), 1e-9);
        let r_x = find_panel_vertex(&c, "R", DVec2::new(0.0, 0.08), 1e-9);
        assert!(c.extra_seam_exclusions.contains(&canon_pair(q_x, r_x)));
    }
}

#[test]
fn hostile_b3_12_same_triangle_exclusion_leakage_traps() {
    let ms = MeshingSettings {
        target_edge_m: 0.03,
        ..Default::default()
    };

    // 12a: 1-row wrapped strip B_strip sewn to both L1 and L2 across v_x.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        p_poly
            .lines
            .push(iline("L1", &[(0.04, 0.12), (0.20, 0.12)], false));
        p_poly
            .lines
            .push(iline("L2", &[(0.12, 0.04), (0.12, 0.20)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            rect_panel_v1(
                "B_strip",
                &fabric,
                0.16,
                0.02,
                4,
                1,
                DVec3::new(0.04, 0.88, 0.010),
                DVec3::ZERO,
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L1", [0.0, 1.0], false),
                side_ref("B_strip", Side::Top, [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L2", [0.0, 1.0], false),
                side_ref("B_strip", Side::Bottom, [0.0, 1.0], false),
                true,
                false,
            ),
        ];
        let c = t.compile().expect("12a compiles");
        assert!(audit::report(&t).unwrap().valid);
        assert_global_step3_invariants("12a", &t, &c);
        let top_2 = find_panel_vertex(&c, "B_strip", DVec2::new(0.08, 0.0), 1e-9);
        let bot_2 = find_panel_vertex(&c, "B_strip", DVec2::new(0.08, 0.02), 1e-9);
        assert!(!c.extra_seam_exclusions.contains(&canon_pair(top_2, bot_2)));
    }

    // 12b: Acute 15° V-junction sewn onto 1-edge coarse partner Q (q0, q1).
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        let len = 0.14_f64;
        let rad = 15.0_f64.to_radians();
        p_poly
            .lines
            .push(iline("L1", &[(0.04, 0.12), (0.04 + len, 0.12)], false));
        p_poly.lines.push(iline(
            "L2",
            &[
                (0.04, 0.12),
                (0.04 + len * rad.cos(), 0.12 + len * rad.sin()),
            ],
            false,
        ));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            rect_panel_v1(
                "Q",
                &fabric,
                0.28,
                0.06,
                1,
                1,
                DVec3::new(0.0, 0.88, 0.010),
                DVec3::ZERO,
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L1", [0.0, 1.0], false),
                side_ref("Q", Side::Top, [0.0, 0.5], false),
                true,
                false,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L2", [0.0, 1.0], false),
                side_ref("Q", Side::Top, [0.5, 1.0], false),
                false,
                false,
            ),
        ];
        let c = t.compile().expect("12b compiles");
        assert!(audit::report(&t).unwrap().valid);
        assert_global_step3_invariants("12b", &t, &c);
        let q0 = find_panel_vertex(&c, "Q", DVec2::new(0.0, 0.0), 1e-9);
        let q1 = find_panel_vertex(&c, "Q", DVec2::new(0.28, 0.0), 1e-9);
        assert!(!c.extra_seam_exclusions.contains(&canon_pair(q0, q1)));
    }

    // 12c: Self-sewn V-dart crossed through apex by sewn L_waist.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let ms25 = MeshingSettings {
            target_edge_m: 0.025,
            ..Default::default()
        };
        let mut p_poly = rect_poly_std(0.24, 0.24, ms25.clone());
        p_poly
            .lines
            .push(iline("dart_l", &[(0.10, 0.04), (0.12, 0.12)], false));
        p_poly
            .lines
            .push(iline("dart_r", &[(0.14, 0.04), (0.12, 0.12)], false));
        p_poly
            .lines
            .push(iline("L_waist", &[(0.04, 0.12), (0.20, 0.12)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Waist",
                &fabric,
                0.16,
                0.06,
                rect_poly_std(0.16, 0.06, ms25),
                DVec3::new(0.04, 0.88, 0.008),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s_dart",
                edge_ref("P", "dart_l", [0.0, 1.0], false),
                edge_ref("P", "dart_r", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s_waist",
                edge_ref("P", "L_waist", [0.0, 1.0], false),
                edge_ref("Waist", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
        ];
        let c = t.compile().expect("12c compiles");
        assert!(audit::report(&t).unwrap().valid);
        assert_global_step3_invariants("12c", &t, &c);
    }
}

// ---------------------------------------------------------------------------
// Group C — Collinear sewn internal lines, closed shapes & curved armhole
// ---------------------------------------------------------------------------

#[test]
fn hostile_b3_13_collinear_open_lines_and_closed_shapes_distinct_partners() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };

    // 13a: Opposite-direction collinear open lines with partial overlap [0.20, 0.80].
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.30, 0.24, ms.clone());
        p_poly
            .lines
            .push(iline("L1", &[(0.05, 0.12), (0.25, 0.12)], false));
        p_poly
            .lines
            .push(iline("L2", &[(0.21, 0.12), (0.09, 0.12)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.30,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Q",
                &fabric,
                0.20,
                0.06,
                rect_poly_std(0.20, 0.06, ms.clone()),
                DVec3::new(0.05, 0.88, 0.005),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                0.12,
                0.06,
                rect_poly_std(0.12, 0.06, ms.clone()),
                DVec3::new(0.09, 0.88, -0.005),
                DVec3::new(90.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L1", [0.0, 1.0], false),
                edge_ref("Q", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L2", [0.0, 1.0], true),
                edge_ref("R", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
        ];
        let c = t.compile().expect("13a compiles");
        assert_global_step3_invariants("13a", &t, &c);
        let aud = audit::report(&t).unwrap();
        assert!(aud.valid && aud.warnings.is_empty() && c.warnings.is_empty());

        let q0 = find_panel_vertex(&c, "Q", DVec2::new(0.0, 0.0), 1e-9);
        let q1 = find_panel_vertex(&c, "Q", DVec2::new(0.20, 0.0), 1e-9);
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "Q", "R"))
        );
        for &[u, w] in &c.extra_seam_exclusions {
            if pair_between(&c, [u, w], "Q", "R") {
                assert_ne!(u, q0);
                assert_ne!(w, q0);
                assert_ne!(u, q1);
                assert_ne!(w, q1);
            }
        }
        let s1 = c.seams.iter().find(|s| s.id == "s1").unwrap();
        let s2 = c.seams.iter().find(|s| s.id == "s2").unwrap();
        assert_eq!(s2.weld_pairs.as_deref(), Some(&[][..]));
        let w1 = s1
            .weld_pairs
            .as_ref()
            .expect("13a: s1 must have sub-interval weld_pairs");
        assert!(!w1.is_empty());
        // Every welded point on Q must lie outside the 3-layer stretch (0.04, 0.16) on Q!
        for pair in w1 {
            for pt in pair {
                let uv = pt.iter().map(|&(v, wt)| c.mesh.uv[v] * wt).sum::<DVec2>();
                let pid = owner_panel_id(&c, pt[0].0);
                if pid == "Q" {
                    assert!(
                        uv.x <= 0.04 + 1e-9 || uv.x >= 0.16 - 1e-9,
                        "13a: s1 welded inside 3-layer stretch at Q.x={}",
                        uv.x
                    );
                }
            }
        }
    }

    // 13b: Two edge-sharing closed squares sewn on full AND partial mid-edge sub-ranges.
    for (label, r1, r2, w1_len, w2_len, partial) in [
        ("13b-full", [0.25, 0.50], [0.75, 1.00], 0.10, 0.10, false),
        ("13b-partial", [0.20, 0.55], [0.80, 0.95], 0.14, 0.06, true),
    ] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.30, 0.24, ms.clone());
        p_poly.lines.push(iline(
            "sq_left",
            &[(0.05, 0.07), (0.15, 0.07), (0.15, 0.17), (0.05, 0.17)],
            true,
        ));
        p_poly.lines.push(iline(
            "sq_right",
            &[(0.15, 0.07), (0.25, 0.07), (0.25, 0.17), (0.15, 0.17)],
            true,
        ));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.30,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Q",
                &fabric,
                w1_len,
                0.05,
                rect_poly_std(w1_len, 0.05, ms.clone()),
                DVec3::new(0.0, 0.85, 0.006),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                w2_len,
                0.05,
                rect_poly_std(w2_len, 0.05, ms.clone()),
                DVec3::new(0.0, 0.85, -0.006),
                DVec3::new(90.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "sq_left", r1, false),
                edge_ref("Q", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "sq_right", r2, true),
                edge_ref("R", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
        ];
        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}"));
        assert_global_step3_invariants(label, &t, &c);
        let aud = audit::report(&t).unwrap();
        assert!(
            aud.valid && aud.warnings.is_empty() && !c.warnings.iter().any(|w| w.contains("cycle")),
            "{label}: aud.valid={} aud.seams={:?} aud.warnings={:?} c.warnings={:?}",
            aud.valid,
            aud.seams,
            aud.warnings,
            c.warnings
        );
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "Q", "R"))
        );

        let s1 = c.seams.iter().find(|s| s.id == "s1").unwrap();
        let s2 = c.seams.iter().find(|s| s.id == "s2").unwrap();
        assert_eq!(s2.weld_pairs.as_deref(), Some(&[][..]));
        if !partial {
            assert_eq!(s1.weld_pairs.as_deref(), Some(&[][..]));
        } else {
            // Overlap on Q is [0.04, 0.10] (0.06 m inside 0.14 m).
            for &[u, w] in &c.extra_seam_exclusions {
                if pair_between(&c, [u, w], "Q", "R") {
                    let qv = if owner_panel_id(&c, u) == "Q" { u } else { w };
                    assert!(
                        c.mesh.uv[qv].x >= 0.04 - 0.025 - 1e-6
                            && c.mesh.uv[qv].x <= 0.10 + 0.025 + 1e-6,
                        "{label}: Q exclusion outside overlap at x={}",
                        c.mesh.uv[qv].x
                    );
                }
            }
            let w1 = s1
                .weld_pairs
                .as_ref()
                .expect("13b-partial: s1 has sub-interval weld_pairs");
            assert!(!w1.is_empty());
            for pair in w1 {
                for pt in pair {
                    let uv = pt.iter().map(|&(v, wt)| c.mesh.uv[v] * wt).sum::<DVec2>();
                    let pid = owner_panel_id(&c, pt[0].0);
                    if pid == "Q" {
                        assert!(
                            uv.x <= 0.04 + 1e-9 || uv.x >= 0.10 - 1e-9,
                            "{label}: welded inside 3-layer stretch at Q.x={}",
                            uv.x
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn hostile_b3_14_collinear_curved_armhole_and_hole_rim_distinct_vs_same_and_self() {
    let ms = MeshingSettings {
        target_edge_m: 0.022,
        ..Default::default()
    };

    let make_armhole_base = |curved_subcubic: bool| -> PolygonPattern {
        let mut poly = PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.22, 0.0),
                DVec2::new(0.22, 0.14),
                DVec2::new(0.16, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec![
                "bottom".into(),
                "side".into(),
                "armhole".into(),
                "shoulder".into(),
                "center".into(),
            ],
            subdivisions: 0,
            meshing: Some(ms.clone()),
            curves: BTreeMap::from([(
                "armhole".into(),
                [DVec2::new(0.19, 0.19), DVec2::new(0.16, 0.25)],
            )]),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let pts = poly.edge_points(2).unwrap();
        let n = pts.len();
        let k0 = (n * 3) / 10;
        let k1 = ((n * 3) / 4).max(k0 + 2).min(n - 2);
        if !curved_subcubic {
            let sub: Vec<(f64, f64)> = pts[k0..=k1].iter().map(|p| (p.x, p.y)).collect();
            poly.lines.push(iline("L_arm", &sub, false));
        } else {
            // Exact dyadic de Casteljau sub-cubic on [0.25, 0.75] of the `"armhole"` cubic (matching
            // `curves::sample_cubic`'s binary subdivision so interior samples lie within <= 4 µm
            // chord bow of `"armhole"` and project onto `"armhole"`'s atomic edges in arrangement Step 3).
            let p0 = poly.points[2];
            let c1 = poly.curves["armhole"][0];
            let c2 = poly.curves["armhole"][1];
            let p3 = poly.points[3];
            let split = |a: DVec2, b: DVec2, c: DVec2, d: DVec2, t: f64| {
                let ab = a.lerp(b, t);
                let bc = b.lerp(c, t);
                let cd = c.lerp(d, t);
                let abc = ab.lerp(bc, t);
                let bcd = bc.lerp(cd, t);
                let m = abc.lerp(bcd, t);
                ([a, ab, abc, m], [m, bcd, cd, d])
            };
            let (_, right) = split(p0, c1, c2, p3, 0.25);
            let t_rel = (0.75 - 0.25) / (1.0 - 0.25);
            let (sub, _) = split(right[0], right[1], right[2], right[3], t_rel);
            // Tiny 2 µm inward offset on interior control points so it truly exercises Step 3 projection.
            let n_in = DVec2::new(-1.0, 0.0);
            let sub_c1 = sub[1] + 2e-6 * n_in;
            let sub_c2 = sub[2] + 2e-6 * n_in;
            poly.lines.push(InternalLine {
                id: "L_arm".into(),
                points: vec![sub[0], sub[3]],
                tangents: vec![sub_c1 - sub[0], sub[3] - sub_c2],
                closed: false,
                group: None,
            });
        }
        poly
    };

    // 14a: Distinct partners on curved armhole (both flattened sub-chain and de Casteljau curved sub-cubic)
    //      + strictly 2-manifold weld::weld check!
    for (label, curved_subcubic) in [("14a-subchain", false), ("14a-subcubic", true)] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let p_poly = make_armhole_base(curved_subcubic);
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.25,
                0.32,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Sleeve",
                &fabric,
                0.08,
                0.18,
                rect_poly_std(0.08, 0.18, ms.clone()),
                DVec3::new(0.24, 0.86, 0.008),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Facing",
                &fabric,
                0.08,
                0.10,
                rect_poly_std(0.08, 0.10, ms.clone()),
                DVec3::new(0.24, 0.82, -0.008),
                DVec3::ZERO,
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s_sleeve",
                edge_ref("P", "armhole", [0.0, 1.0], false),
                edge_ref("Sleeve", "e_x0", [0.0, 1.0], false),
                false,
                true,
            ),
            seam_spec(
                "s_facing",
                edge_ref("P", "L_arm", [0.0, 1.0], false),
                edge_ref("Facing", "e_x0", [0.0, 1.0], false),
                false,
                true,
            ),
        ];
        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: compile failed: {e}"));
        assert_global_step3_invariants(label, &t, &c);
        let aud = audit::report(&t).unwrap();
        assert!(
            aud.valid && aud.warnings.is_empty() && !c.warnings.iter().any(|w| w.contains("cycle")),
            "{label}: aud.valid={} aud.seams={:?} aud.warnings={:?} c.warnings={:?}",
            aud.valid,
            aud.seams,
            aud.warnings,
            c.warnings
        );

        let sl0 = find_panel_vertex(&c, "Sleeve", DVec2::new(0.0, 0.18), 1e-9);
        let sl1 = find_panel_vertex(&c, "Sleeve", DVec2::new(0.0, 0.0), 1e-9);
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "Sleeve", "Facing"))
        );
        for &[u, w] in &c.extra_seam_exclusions {
            if pair_between(&c, [u, w], "Sleeve", "Facing") {
                assert_ne!(u, sl0);
                assert_ne!(w, sl0);
                assert_ne!(u, sl1);
                assert_ne!(w, sl1);
            }
        }
        let s_sleeve = c.seams.iter().find(|s| s.id == "s_sleeve").unwrap();
        let s_facing = c.seams.iter().find(|s| s.id == "s_facing").unwrap();
        assert_eq!(s_facing.weld_pairs.as_deref(), Some(&[][..]));
        assert!(s_sleeve.weld_pairs.as_ref().is_some_and(|w| !w.is_empty()));

        // End-to-end weld::weld strictly 2-manifold check!
        let tris = gltf_export::front_triangles(&t, &c);
        let welded = weld::weld(&c, &tris, &[true, true, true]);
        assert!(
            welded.groups < c.mesh.uv.len(),
            "{label}: 2-layer ends of armhole must weld P to Sleeve"
        );
        // Facing must remain completely unwelded (distinct group per vertex, none shared with P/Sleeve).
        let facing_range = panel_range(&c, "Facing").vertices.clone();
        let mut other_groups = BTreeSet::new();
        for v in 0..c.mesh.uv.len() {
            if !facing_range.contains(&v) {
                other_groups.insert(welded.group[v]);
            }
        }
        for v in facing_range {
            assert!(
                !other_groups.contains(&welded.group[v]),
                "{label}: Facing vertex {v} must stay unwelded"
            );
        }
        let mut edge_uses: BTreeMap<[usize; 2], usize> = BTreeMap::new();
        for piece_tris in &welded.triangles {
            for &[a, b, d] in piece_tris {
                let ga = welded.group[a];
                let gb = welded.group[b];
                let gd = welded.group[d];
                for (p, q) in [(ga, gb), (gb, gd), (gd, ga)] {
                    *edge_uses.entry(canon_pair(p, q)).or_default() += 1;
                }
            }
        }
        for (edge, uses) in edge_uses {
            assert!(
                (1..=2).contains(&uses),
                "{label}: non-manifold welded edge {edge:?} has {uses} incident faces"
            );
        }
    }

    // 14a companion: Hole rim collinear distinct partners.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.30, 0.30, ms.clone());
        p_poly.holes.push(cw_hole_named(
            ["h_l", "h_t", "h_r", "h_b"],
            0.06,
            0.08,
            0.24,
            0.20,
        ));
        // h_t runs (0.06, 0.20) -> (0.24, 0.20). Place collinear internal line along middle [0.10, 0.20].
        p_poly
            .lines
            .push(iline("L_hole", &[(0.10, 0.20), (0.20, 0.20)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.30,
                0.30,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Q",
                &fabric,
                0.18,
                0.05,
                rect_poly_std(0.18, 0.05, ms.clone()),
                DVec3::new(0.06, 0.80, 0.006),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                0.10,
                0.05,
                rect_poly_std(0.10, 0.05, ms.clone()),
                DVec3::new(0.10, 0.80, -0.006),
                DVec3::new(90.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t.seams = vec![
            seam_spec(
                "s_h",
                edge_ref("P", "h_t", [0.0, 1.0], false),
                edge_ref("Q", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s_l",
                edge_ref("P", "L_hole", [0.0, 1.0], false),
                edge_ref("R", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
        ];
        let c = t.compile().expect("14a hole-rim companion compiles");
        assert_global_step3_invariants("14a-hole", &t, &c);
        assert!(audit::report(&t).unwrap().valid);
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, "Q", "R"))
        );
        let s_l = c.seams.iter().find(|s| s.id == "s_l").unwrap();
        let s_h = c.seams.iter().find(|s| s.id == "s_h").unwrap();
        assert_eq!(s_l.weld_pairs.as_deref(), Some(&[][..]));
        assert!(s_h.weld_pairs.as_ref().is_some_and(|w| !w.is_empty()));
    }

    // 14b (same partner) & 14c (self-sewn) rejected in both compile() and audit::report().
    for (label, self_sewn) in [("14b-same-partner", false), ("14c-self-sewn", true)] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels.push(poly_panel(
            "P",
            &fabric,
            0.25,
            0.32,
            make_armhole_base(false),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        if !self_sewn {
            t.panels.push(poly_panel(
                "Sleeve",
                &fabric,
                0.08,
                0.18,
                rect_poly_std(0.08, 0.18, ms.clone()),
                DVec3::new(0.24, 0.86, 0.008),
                DVec3::ZERO,
                vec![],
            ));
            t.seams = vec![
                seam_spec(
                    "s1",
                    edge_ref("P", "armhole", [0.0, 1.0], false),
                    edge_ref("Sleeve", "e_x0", [0.0, 1.0], false),
                    false,
                    true,
                ),
                seam_spec(
                    "s2",
                    edge_ref("P", "L_arm", [0.0, 1.0], false),
                    edge_ref("Sleeve", "e_x0", [0.25, 0.80], false),
                    false,
                    true,
                ),
            ];
        } else {
            t.seams.push(seam_spec(
                "s_self",
                edge_ref("P", "armhole", [0.20, 0.85], false),
                edge_ref("P", "L_arm", [0.0, 1.0], false),
                false,
                true,
            ));
        }
        assert!(t.compile().is_err(), "{label}: compile must fail");
        let aud = audit::report(&t).expect("audit::report Ok");
        assert!(!aud.valid, "{label}: audit must be invalid");
        let has_overlap = aud.seams.iter().any(|s| {
            s.errors.iter().any(|d| d.code == "overlapping_ownership")
                || s.a
                    .iter()
                    .chain(&s.b)
                    .any(|seg| seg.errors.iter().any(|d| d.code == "overlapping_ownership"))
        });
        assert!(
            has_overlap,
            "{label}: expected overlapping_ownership diagnostic, got {:?}",
            aud.seams
        );
    }
}

#[test]
fn hostile_b3_15_collinear_same_partner_self_mn_zipper_and_inactive_suppression() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let make_base = || -> GarmentTemplate {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        p_poly
            .lines
            .push(iline("L_fwd", &[(0.04, 0.12), (0.20, 0.12)], false));
        p_poly
            .lines
            .push(iline("L_rev", &[(0.18, 0.12), (0.06, 0.12)], false));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Q",
                &fabric,
                0.16,
                0.08,
                rect_poly_std(0.16, 0.08, ms.clone()),
                DVec3::new(0.04, 0.88, 0.008),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
        ];
        t
    };

    let assert_rejected = |label: &str, t: &GarmentTemplate| {
        assert!(t.compile().is_err(), "{label}: compile must fail");
        let aud = audit::report(t).expect("audit::report Ok");
        assert!(!aud.valid, "{label}: audit must be invalid");
        let has_overlap = aud.seams.iter().any(|s| {
            s.errors.iter().any(|d| d.code == "overlapping_ownership")
                || s.a
                    .iter()
                    .chain(&s.b)
                    .any(|seg| seg.errors.iter().any(|d| d.code == "overlapping_ownership"))
        });
        assert!(
            has_overlap,
            "{label}: missing overlapping_ownership diagnostic: {:?}",
            aud.seams
        );
    };

    // 15a: Same partner, overlapping on P while disjoint on Q ("either side" Level-2 Rule 2).
    {
        let mut t = make_base();
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L_fwd", [0.0, 0.60], false),
                edge_ref("Q", "e_y0", [0.0, 0.50], false),
                false,
                true,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L_rev", [0.25, 0.75], false),
                edge_ref("Q", "e_y0", [0.50, 1.00], false),
                false,
                true,
            ),
        ];
        assert_rejected("15a", &t);
    }

    // 15b: Intra-seam collinear self-overlap via M:N chain a + a_tail (Rule 1).
    {
        let mut t = make_base();
        t.seams.push(SeamSpec {
            id: "s_chain_self".into(),
            a: edge_ref("P", "L_fwd", [0.0, 0.60], false),
            a_tail: vec![edge_ref("P", "L_rev", [0.20, 0.80], false)],
            b: edge_ref("Q", "e_y0", [0.0, 1.0], false),
            b_tail: vec![],
            reverse_b: false,
            allow_ease: true,
            notches: vec![],
            stiffness: 50_000.0,
        });
        assert_rejected("15b", &t);
    }

    // 15c: Same-partner collinear conflict behind open (0.0) and partial (0.20) zippers.
    for closed in [0.0_f64, 0.20] {
        let mut t = make_base();
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L_fwd", [0.0, 1.0], false),
                edge_ref("Q", "e_y0", [0.0, 1.0], false),
                false,
                true,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L_rev", [0.10, 0.40], false),
                edge_ref("Q", "e_y0", [0.60, 0.85], false),
                false,
                true,
            ),
        ];
        t.seam_zippers.insert(
            "s2".into(),
            SeamZipper {
                closed,
                width_m: 0.012,
            },
        );
        assert_rejected(&format!("15c-zipper-{closed}"), &t);
    }

    // 15d-(i): s2 in inactive_seams -> compiles Ok with audit warning; reactivating fails.
    {
        let mut t = make_base();
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L_fwd", [0.0, 1.0], false),
                edge_ref("Q", "e_y0", [0.0, 1.0], false),
                false,
                true,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L_rev", [0.0, 1.0], true),
                edge_ref("Q", "e_y0", [0.125, 0.875], false),
                false,
                true,
            ),
        ];
        t.inactive_seams.insert("s2".into());
        let c = t.compile().expect("15d-(i) inactive seam compiles Ok");
        assert_global_step3_invariants("15d-i", &t, &c);
        assert_eq!(c.seams.len(), 1);
        assert!(c.extra_seam_exclusions.is_empty());
        let aud = audit::report(&t).unwrap();
        assert!(aud.valid);
        assert!(
            aud.warnings
                .iter()
                .any(|w| w.code == "inactive_overlapping_ownership" && w.message.contains("s2")),
            "15d-(i): expected inactive_overlapping_ownership warning naming s2, got {:?}",
            aud.warnings
        );
        t.inactive_seams.remove("s2");
        assert_rejected("15d-i-reactivated", &t);
    }

    // 15d-(ii): Q in deactivated_panels with sewing: false -> STILL rejected!
    {
        let mut t = make_base();
        let c_valid = t.compile().unwrap();
        let (deact, _) = authoring::prepare_deactivate_edit(
            &t,
            &c_valid,
            &c_valid.initial_state,
            &["Q".to_string()],
            true,
            false,
        )
        .unwrap();
        assert_eq!(deact.template.deactivated_panels.len(), 1);
        assert!(!deact.template.deactivated_panels[0].sewing);
        t.deactivated_panels = deact.template.deactivated_panels;
        t.seams = vec![
            seam_spec(
                "s1",
                edge_ref("P", "L_fwd", [0.0, 1.0], false),
                edge_ref("Q", "e_y0", [0.0, 1.0], false),
                false,
                true,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L_rev", [0.0, 1.0], true),
                edge_ref("Q", "e_y0", [0.125, 0.875], false),
                false,
                true,
            ),
        ];
        assert_rejected("15d-ii-deactivated-sewing-false", &t);
    }
}

// ---------------------------------------------------------------------------
// Group D — 5-axis permutation invariance, tolerance boundaries, quadrature/FD
// ---------------------------------------------------------------------------

#[test]
fn hostile_b3_16_simultaneous_5_axis_permutation_invariance() {
    let ms = MeshingSettings {
        target_edge_m: 0.03,
        ..Default::default()
    };
    let mut base = base_v2_template();
    let fabric = base.fabrics[0].id.clone();
    let mut p_poly = rect_poly_std(0.30, 0.30, ms.clone());
    p_poly
        .lines
        .push(iline("L_h1", &[(0.03, 0.15), (0.27, 0.15)], false));
    p_poly
        .lines
        .push(iline("L_h2", &[(0.09, 0.15), (0.21, 0.15)], false));
    p_poly
        .lines
        .push(iline("L_v", &[(0.15, 0.03), (0.15, 0.27)], false));
    p_poly
        .lines
        .push(iline("L_t", &[(0.21, 0.15), (0.21, 0.27)], false));

    base.panels = vec![
        poly_panel(
            "P",
            &fabric,
            0.30,
            0.30,
            p_poly,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        poly_panel(
            "Q",
            &fabric,
            0.24,
            0.06,
            rect_poly_std(0.24, 0.06, ms.clone()),
            DVec3::new(0.03, 0.85, 0.005),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        ),
        poly_panel(
            "R",
            &fabric,
            0.126,
            0.06,
            rect_poly_std(0.126, 0.06, ms.clone()),
            DVec3::new(0.09, 0.85, -0.005),
            DVec3::new(90.0, 0.0, 0.0),
            vec![],
        ),
        poly_panel(
            "S",
            &fabric,
            0.06,
            0.24,
            rect_poly_std(0.06, 0.24, ms.clone()),
            DVec3::new(0.15, 0.97, 0.012),
            DVec3::new(0.0, -90.0, 0.0),
            vec![],
        ),
        poly_panel(
            "T",
            &fabric,
            0.06,
            0.12,
            rect_poly_std(0.06, 0.12, ms),
            DVec3::new(0.21, 0.85, -0.012),
            DVec3::new(0.0, 90.0, 0.0),
            vec![],
        ),
    ];
    let mut s_h1 = seam_spec(
        "s_h1",
        edge_ref("P", "L_h1", [0.0, 1.0], false),
        edge_ref("Q", "e_y0", [0.0, 1.0], false),
        false,
        true,
    );
    s_h1.notches = vec![[0.40, 0.45]];
    let s_h2 = seam_spec(
        "s_h2",
        edge_ref("P", "L_h2", [0.0, 1.0], false),
        edge_ref("R", "e_y0", [0.0, 1.0], false),
        false,
        true,
    );
    let s_v = seam_spec(
        "s_v",
        edge_ref("P", "L_v", [0.0, 1.0], false),
        edge_ref("S", "e_x0", [0.0, 1.0], true),
        false,
        false,
    );
    let s_t = seam_spec(
        "s_t",
        edge_ref("P", "L_t", [0.0, 1.0], false),
        edge_ref("T", "e_x0", [0.0, 1.0], true),
        false,
        false,
    );
    base.seams = vec![s_h1, s_h2, s_v, s_t];

    let extract_weld_map = |c: &CompiledGarment| -> BTreeMap<String, Vec<[SemanticUv; 2]>> {
        let mut out = BTreeMap::new();
        for s in &c.seams {
            let mut pairs: Vec<[SemanticUv; 2]> = s
                .weld_pairs()
                .iter()
                .map(|[pa, pb]| {
                    let uva = pa.iter().map(|&(v, w)| c.mesh.uv[v] * w).sum::<DVec2>();
                    let uvb = pb.iter().map(|&(v, w)| c.mesh.uv[v] * w).sum::<DVec2>();
                    let sa = quantize_uv(owner_panel_id(c, pa[0].0), uva);
                    let sb = quantize_uv(owner_panel_id(c, pb[0].0), uvb);
                    if sa <= sb { [sa, sb] } else { [sb, sa] }
                })
                .collect();
            pairs.sort();
            out.insert(s.id.clone(), pairs);
        }
        out
    };

    let mut seed = 0x5EED_0029_B316_u64;
    let mut ref_juncs: Option<BTreeSet<SemanticUv>> = None;
    let mut ref_ce: Option<BTreeSet<[SemanticUv; 2]>> = None;
    let mut ref_extra: Option<BTreeSet<[SemanticUv; 2]>> = None;
    let mut ref_weld: Option<BTreeMap<String, Vec<[SemanticUv; 2]>>> = None;

    for perm in 0..32usize {
        let mut t = base.clone();
        if perm == 1 {
            // Explicit reversed line order + reversed panels/seams.
            t.panels[0].polygon.as_mut().unwrap().lines.reverse();
            t.panels.reverse();
            t.seams.reverse();
        } else if perm > 1 {
            shuffle_with(&mut t.panels[0].polygon.as_mut().unwrap().lines, &mut seed);
            shuffle_with(&mut t.panels, &mut seed);
            shuffle_with(&mut t.seams, &mut seed);
        }
        // Randomly reverse internal line points & flip BoundaryRef.reversed on every reference to that line.
        let rev_mask = if perm == 0 {
            0usize
        } else {
            (xorshift64(&mut seed) as usize) & 0xF
        };
        let line_names = ["L_h1", "L_h2", "L_v", "L_t"];
        let mut reversed_lines = BTreeSet::new();
        for (bit, &name) in line_names.iter().enumerate() {
            if (rev_mask & (1 << bit)) != 0 {
                reversed_lines.insert(name);
            }
        }
        for p in &mut t.panels {
            if p.id == "P" {
                for l in &mut p.polygon.as_mut().unwrap().lines {
                    if reversed_lines.contains(l.id.as_str()) {
                        l.points.reverse();
                        l.tangents.reverse();
                    }
                }
            }
        }
        for s in &mut t.seams {
            for r in std::iter::once(&mut s.a)
                .chain(s.a_tail.iter_mut())
                .chain(std::iter::once(&mut s.b))
                .chain(s.b_tail.iter_mut())
            {
                if r.panel == "P"
                    && r.edge
                        .as_deref()
                        .is_some_and(|e| reversed_lines.contains(e))
                {
                    r.reversed = !r.reversed;
                }
            }
        }
        // Cover all 2^4 = 16 A/B seam side swaps across the 32 permutations.
        let ab_mask = perm & 0xF;
        for (bit, id) in ["s_h1", "s_h2", "s_v", "s_t"].iter().enumerate() {
            if (ab_mask & (1 << bit)) != 0 {
                let s = t.seams.iter_mut().find(|s| s.id == *id).unwrap();
                *s = swap_seam_ab(s);
            }
        }

        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("perm {perm} compile failed: {e}"));
        assert_global_step3_invariants(&format!("perm-{perm}"), &t, &c);
        let aud = audit::report(&t).unwrap();
        assert!(
            aud.valid && aud.warnings.is_empty() && !c.warnings.iter().any(|w| w.contains("cycle")),
            "perm {perm}: aud.valid={} aud.seams={:?} aud.warnings={:?} c.warnings={:?}",
            aud.valid,
            aud.seams,
            aud.warnings,
            c.warnings
        );

        let sj = semantic_junctions(&c);
        let sce = semantic_pairs(&c, c.contact_exclusions());
        let sex = semantic_pairs(&c, c.extra_seam_exclusions.iter().copied());
        let sw = extract_weld_map(&c);

        // Verify expected semantic junctions and exclusions on perm 0.
        if perm == 0 {
            for pt in [
                DVec2::new(0.09, 0.15),
                DVec2::new(0.15, 0.15),
                DVec2::new(0.21, 0.15),
            ] {
                assert!(sj.contains(&quantize_uv("P", pt)));
            }
            assert!(sj.iter().all(|(pid, _, _)| pid == "P"));
            assert!(
                c.extra_seam_exclusions
                    .iter()
                    .any(|&p| pair_between(&c, p, "Q", "R"))
            );
            assert!(
                c.extra_seam_exclusions
                    .iter()
                    .any(|&p| pair_between(&c, p, "S", "Q"))
            );
            assert!(
                c.extra_seam_exclusions
                    .iter()
                    .any(|&p| pair_between(&c, p, "S", "R"))
            );
            assert!(
                c.extra_seam_exclusions
                    .iter()
                    .any(|&p| pair_between(&c, p, "T", "Q"))
            );
            assert!(
                c.extra_seam_exclusions
                    .iter()
                    .any(|&p| pair_between(&c, p, "T", "R"))
            );
            let sh1 = c.seams.iter().find(|s| s.id == "s_h1").unwrap();
            let sh2 = c.seams.iter().find(|s| s.id == "s_h2").unwrap();
            let sv = c.seams.iter().find(|s| s.id == "s_v").unwrap();
            let st = c.seams.iter().find(|s| s.id == "s_t").unwrap();
            assert_eq!(sh2.weld_pairs.as_deref(), Some(&[][..]));
            assert!(sv.weld_pairs.is_none());
            assert!(st.weld_pairs.is_none());
            assert!(sh1.weld_pairs.as_ref().is_some_and(|w| !w.is_empty()));
            ref_juncs = Some(sj);
            ref_ce = Some(sce);
            ref_extra = Some(sex);
            ref_weld = Some(sw);
        } else {
            assert_eq!(
                &sj,
                ref_juncs.as_ref().unwrap(),
                "perm {perm}: junction_vertices diverged"
            );
            assert_eq!(
                &sce,
                ref_ce.as_ref().unwrap(),
                "perm {perm}: contact_exclusions diverged"
            );
            assert_eq!(
                &sex,
                ref_extra.as_ref().unwrap(),
                "perm {perm}: extra_seam_exclusions diverged"
            );
            assert_eq!(
                &sw,
                ref_weld.as_ref().unwrap(),
                "perm {perm}: weld_pairs diverged"
            );
        }
    }
}

#[test]
fn hostile_b3_17_snap_and_range_tolerance_boundary_probes_under_permutations() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };

    // 17a: Near-miss threshold straddling EPS_SNAP_M = 10 µm on an Arranged panel across all 96 permutations.
    let panel_perms: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for (label, gap_m, should_snap) in [
        ("0.4um", 0.4e-6_f64, true),
        ("9.5um", 9.5e-6_f64, true),
        ("10.5um", 10.5e-6_f64, false),
        ("50um", 50.0e-6_f64, false),
    ] {
        let mut ref_juncs: Option<BTreeSet<SemanticUv>> = None;
        let mut ref_extra: Option<BTreeSet<[SemanticUv; 2]>> = None;
        let mut count = 0usize;
        for &rev_lines in &[false, true] {
            for &pp in &panel_perms {
                for &rev_seams in &[false, true] {
                    for ab_mask in 0..4usize {
                        let mut t = base_v2_template();
                        let fabric = t.fabrics[0].id.clone();
                        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
                        let l_bar = iline("L_bar", &[(0.0, 0.12), (0.24, 0.12)], false);
                        let l_stem = iline("L_stem", &[(0.12, 0.12 + gap_m), (0.12, 0.22)], false);
                        if rev_lines {
                            p_poly.lines = vec![l_stem, l_bar];
                        } else {
                            p_poly.lines = vec![l_bar, l_stem];
                        }
                        let panels_base = [
                            poly_panel(
                                "P",
                                &fabric,
                                0.24,
                                0.24,
                                p_poly,
                                DVec3::new(0.0, 1.0, 0.0),
                                DVec3::ZERO,
                                vec![],
                            ),
                            poly_panel(
                                "Q",
                                &fabric,
                                0.24,
                                0.05,
                                rect_poly_std(0.24, 0.05, ms.clone()),
                                DVec3::new(0.0, 0.88, 0.005),
                                DVec3::new(-90.0, 0.0, 0.0),
                                vec![],
                            ),
                            poly_panel(
                                "R",
                                &fabric,
                                0.05,
                                0.10,
                                rect_poly_std(0.05, 0.10, ms.clone()),
                                DVec3::new(0.12, 0.88, -0.005),
                                DVec3::new(0.0, 90.0, 0.0),
                                vec![],
                            ),
                        ];
                        t.panels = vec![
                            panels_base[pp[0]].clone(),
                            panels_base[pp[1]].clone(),
                            panels_base[pp[2]].clone(),
                        ];
                        let mut s_bar = seam_spec(
                            "s_bar",
                            edge_ref("P", "L_bar", [0.0, 1.0], false),
                            edge_ref("Q", "e_y0", [0.0, 1.0], false),
                            false,
                            true,
                        );
                        let mut s_stem = seam_spec(
                            "s_stem",
                            edge_ref("P", "L_stem", [0.0, 1.0], false),
                            edge_ref("R", "e_x0", [0.0, 1.0], true),
                            false,
                            true,
                        );
                        if (ab_mask & 1) != 0 {
                            s_bar = swap_seam_ab(&s_bar);
                        }
                        if (ab_mask & 2) != 0 {
                            s_stem = swap_seam_ab(&s_stem);
                        }
                        t.seams = if rev_seams {
                            vec![s_stem, s_bar]
                        } else {
                            vec![s_bar, s_stem]
                        };
                        let c = t
                            .compile()
                            .unwrap_or_else(|e| panic!("17a {label} #{count} failed: {e}"));
                        assert_global_step3_invariants(&format!("17a-{label}-{count}"), &t, &c);
                        let sj = semantic_junctions(&c);
                        let sex = semantic_pairs(&c, c.extra_seam_exclusions.iter().copied());
                        let q_t = quantize_uv("P", DVec2::new(0.12, 0.12));
                        if should_snap {
                            assert!(
                                sj.contains(&q_t),
                                "17a {label} #{count}: expected snap at (0.12, 0.12)"
                            );
                            let ss = c.seams.iter().find(|s| s.id == "s_stem").unwrap();
                            let p_len = if (ab_mask & 2) == 0 {
                                ss.lengths[0]
                            } else {
                                ss.lengths[1]
                            };
                            assert!(
                                (p_len - 0.10).abs() <= 1e-12,
                                "17a {label} #{count}: post-snap L_stem length expected 0.10, got {p_len}"
                            );
                            assert!(
                                c.extra_seam_exclusions
                                    .iter()
                                    .any(|&p| pair_between(&c, p, "Q", "R")),
                                "17a {label} #{count}: snapped T-junction must exclude (Q, R)"
                            );
                        } else {
                            assert!(
                                !sj.contains(&q_t),
                                "17a {label} #{count}: must NOT snap at {gap_m:e}"
                            );
                            assert_eq!(
                                sj.len(),
                                2,
                                "17a {label} #{count}: only 2 outline T-junctions"
                            );
                            assert!(
                                !c.extra_seam_exclusions
                                    .iter()
                                    .any(|&p| pair_between(&c, p, "Q", "R")),
                                "17a {label} #{count}: unsnapped must emit 0 (Q, R) exclusions"
                            );
                        }
                        if let Some(ref exp) = ref_juncs {
                            assert_eq!(&sj, exp, "17a {label} #{count}: junctions perm mismatch");
                            assert_eq!(
                                &sex,
                                ref_extra.as_ref().unwrap(),
                                "17a {label} #{count}: extra perm mismatch"
                            );
                        } else {
                            ref_juncs = Some(sj);
                            ref_extra = Some(sex);
                        }
                        count += 1;
                    }
                }
            }
        }
        assert_eq!(count, 96);
    }

    // 17a !allow_ease authoritative UV length check on gap_m = 9.5 µm.
    for (r_height, expect_ok) in [(0.10 - 9.5e-6, false), (0.10, true)] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        p_poly
            .lines
            .push(iline("L_bar", &[(0.0, 0.12), (0.24, 0.12)], false));
        p_poly.lines.push(iline(
            "L_stem",
            &[(0.12, 0.12 + 9.5e-6), (0.12, 0.22)],
            false,
        ));
        t.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                0.05,
                r_height,
                rect_poly_std(0.05, r_height, ms.clone()),
                DVec3::new(0.12, 0.88, -0.005),
                DVec3::new(0.0, 90.0, 0.0),
                vec![],
            ),
        ];
        t.seams.push(seam_spec(
            "s_stem",
            edge_ref("P", "L_stem", [0.0, 1.0], false),
            edge_ref("R", "e_x0", [0.0, 1.0], true),
            false,
            false,
        ));
        let res = t.compile();
        if expect_ok {
            assert!(res.is_ok(), "post-snap !allow_ease must succeed: {res:?}");
        } else {
            let err = res.expect_err("pre-snap !allow_ease must fail with unequal lengths");
            assert!(
                err.contains("unequal lengths") || err.contains("allow_ease"),
                "unexpected error: {err}"
            );
        }
    }

    // 17b: 5e-13 < EPS sub-tolerance range rounding right at crossing vertex s = 0.5.
    {
        let mut base = base_v2_template();
        let fabric = base.fabrics[0].id.clone();
        let mut p_poly = rect_poly_std(0.24, 0.24, ms.clone());
        p_poly
            .lines
            .push(iline("L1", &[(0.04, 0.12), (0.20, 0.12)], false));
        p_poly
            .lines
            .push(iline("L2", &[(0.12, 0.04), (0.12, 0.20)], false));
        base.panels = vec![
            poly_panel(
                "P",
                &fabric,
                0.24,
                0.24,
                p_poly,
                DVec3::new(0.0, 1.0, 0.0),
                DVec3::ZERO,
                vec![],
            ),
            poly_panel(
                "Q1",
                &fabric,
                0.08,
                0.05,
                rect_poly_std(0.08, 0.05, ms.clone()),
                DVec3::new(0.04, 0.88, 0.005),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "Q2",
                &fabric,
                0.08,
                0.05,
                rect_poly_std(0.08, 0.05, ms.clone()),
                DVec3::new(0.12, 0.88, 0.009),
                DVec3::new(-90.0, 0.0, 0.0),
                vec![],
            ),
            poly_panel(
                "R",
                &fabric,
                0.05,
                0.16,
                rect_poly_std(0.05, 0.16, ms),
                DVec3::new(0.12, 0.96, -0.005),
                DVec3::new(0.0, 90.0, 0.0),
                vec![],
            ),
        ];
        base.seams = vec![
            seam_spec(
                "s1_lo",
                edge_ref("P", "L1", [0.0, 0.5], false),
                edge_ref("Q1", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s1_hi",
                edge_ref("P", "L1", [0.5 - 5e-13, 1.0], false),
                edge_ref("Q2", "e_y0", [0.0, 1.0], false),
                false,
                false,
            ),
            seam_spec(
                "s2",
                edge_ref("P", "L2", [0.0, 1.0], false),
                edge_ref("R", "e_x0", [0.0, 1.0], true),
                false,
                false,
            ),
        ];
        let mut seed = 0x17B0_0001_u64;
        let mut ref_sex: Option<BTreeSet<[SemanticUv; 2]>> = None;
        for perm in 0..8 {
            let mut t = base.clone();
            if perm > 0 {
                shuffle_with(&mut t.panels, &mut seed);
                shuffle_with(&mut t.seams, &mut seed);
                for s in &mut t.seams {
                    if (xorshift64(&mut seed) & 1) == 1 {
                        *s = swap_seam_ab(s);
                    }
                }
            }
            let c = t
                .compile()
                .unwrap_or_else(|e| panic!("17b perm {perm} failed: {e}"));
            assert_global_step3_invariants(&format!("17b-{perm}"), &t, &c);
            assert!(audit::report(&t).unwrap().valid);
            assert!(c.warnings.is_empty());
            for s in &c.seams {
                assert!(
                    s.weld_pairs.is_none(),
                    "17b perm {perm}: {} must keep weld_pairs == None",
                    s.id
                );
            }
            let q1_end = find_panel_vertex(&c, "Q1", DVec2::new(0.08, 0.0), 1e-9);
            let q2_start = find_panel_vertex(&c, "Q2", DVec2::new(0.0, 0.0), 1e-9);
            // R (height 0.16 at target_edge_m 0.025) has 7 edges along e_x0, so 0.08 lands
            // strictly inside R's middle edge (r_lo, r_hi) (`EdgeInterior` support).
            let r_edge_verts: Vec<usize> = panel_range(&c, "R").boundaries["e_x0"]
                .windows(2)
                .find(|w| {
                    let y0 = c.mesh.uv[w[0]].y.min(c.mesh.uv[w[1]].y);
                    let y1 = c.mesh.uv[w[0]].y.max(c.mesh.uv[w[1]].y);
                    y0 <= 0.08 + 1e-9 && y1 >= 0.08 - 1e-9
                })
                .map(|w| vec![w[0], w[1]])
                .expect("R edge straddling y=0.08");
            assert!(
                c.extra_seam_exclusions
                    .contains(&canon_pair(q1_end, q2_start))
            );
            for &rv in &r_edge_verts {
                assert!(c.extra_seam_exclusions.contains(&canon_pair(q1_end, rv)));
                assert!(c.extra_seam_exclusions.contains(&canon_pair(q2_start, rv)));
            }
            assert!(
                !c.extra_seam_exclusions
                    .contains(&canon_pair(r_edge_verts[0], r_edge_verts[1]))
            );
            let sex = semantic_pairs(&c, c.extra_seam_exclusions.iter().copied());
            if let Some(ref exp) = ref_sex {
                assert_eq!(&sex, exp, "17b perm {perm}: extra exclusions diverged");
            } else {
                ref_sex = Some(sex);
            }
        }
    }
}

#[test]
fn hostile_b3_18_seam_quadrature_arclength_fd_gradient_hessian_and_force_torque_balance() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let make_host_poly = || -> PolygonPattern {
        let mut p = rect_poly_std(0.32, 0.24, ms.clone());
        p.lines
            .push(iline("L_main", &[(0.04, 0.12), (0.28, 0.12)], false));
        p.lines
            .push(iline("c_90", &[(0.08, 0.04), (0.08, 0.20)], false));
        let r60 = 60.0_f64.to_radians();
        p.lines.push(iline(
            "c_60",
            &[
                (0.12 - 0.08 * r60.cos(), 0.12 - 0.08 * r60.sin()),
                (0.12 + 0.08 * r60.cos(), 0.12 + 0.08 * r60.sin()),
            ],
            false,
        ));
        let r45 = 45.0_f64.to_radians();
        p.lines.push(iline(
            "c_45",
            &[
                (0.16 - 0.08 * r45.cos(), 0.12 - 0.08 * r45.sin()),
                (0.16 + 0.08 * r45.cos(), 0.12 + 0.08 * r45.sin()),
            ],
            false,
        ));
        let r120 = 120.0_f64.to_radians();
        p.lines.push(iline(
            "c_120",
            &[
                (0.20 - 0.08 * r120.cos(), 0.12 - 0.08 * r120.sin()),
                (0.20 + 0.08 * r120.cos(), 0.12 + 0.08 * r120.sin()),
            ],
            false,
        ));
        p.lines.push(InternalLine {
            id: "c_curve".into(),
            points: vec![DVec2::new(0.24, 0.04), DVec2::new(0.24, 0.20)],
            tangents: vec![DVec2::new(0.015, 0.03), DVec2::new(-0.015, 0.03)],
            closed: false,
            group: None,
        });
        p
    };

    // Test 4 seam configurations: full, partial, reversed, eased_notched + s_cross.
    type SeamConfig<'a> = (
        &'a str,
        [f64; 2],
        bool,
        bool,
        f64,
        bool,
        Vec<[f64; 2]>,
        bool,
    );
    let configs: [SeamConfig<'_>; 4] = [
        ("full", [0.0, 1.0], false, false, 0.24, false, vec![], false),
        (
            "partial",
            [0.20, 0.80],
            false,
            false,
            0.144,
            false,
            vec![],
            false,
        ),
        (
            "reversed",
            [0.0, 1.0],
            true,
            true,
            0.24,
            false,
            vec![],
            false,
        ),
        (
            "eased_notched",
            [0.0, 1.0],
            false,
            false,
            0.30,
            true,
            vec![[0.35, 0.45], [0.70, 0.75]],
            true,
        ),
    ];

    for (label, range_a, rev_a, rev_b, q_w, allow_ease, notches, add_cross) in configs {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        t.panels.push(poly_panel(
            "P",
            &fabric,
            0.32,
            0.24,
            make_host_poly(),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t.panels.push(poly_panel(
            "Q",
            &fabric,
            q_w,
            0.05,
            rect_poly_std(q_w, 0.05, ms.clone()),
            DVec3::new(0.04, 0.88, 0.008),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        ));
        let mut s_main = seam_spec(
            "s_main",
            edge_ref("P", "L_main", range_a, rev_a),
            edge_ref("Q", "e_y0", [0.0, 1.0], false),
            rev_b,
            allow_ease,
        );
        s_main.notches = notches;
        s_main.stiffness = if add_cross { 55_000.0 } else { 50_000.0 };
        t.seams.push(s_main);
        if add_cross {
            t.panels.push(poly_panel(
                "R",
                &fabric,
                0.05,
                0.16,
                rect_poly_std(0.05, 0.16, ms.clone()),
                DVec3::new(0.16, 0.96, -0.008),
                DVec3::new(0.0, 90.0, 0.0),
                vec![],
            ));
            let mut s_cross = seam_spec(
                "s_cross",
                edge_ref("P", "c_45", [0.0, 1.0], false),
                edge_ref("R", "e_x0", [0.0, 1.0], true),
                false,
                false,
            );
            s_cross.stiffness = 35_000.0;
            t.seams.push(s_cross);
        }

        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("18 {label} compile failed: {e}"));
        assert_global_step3_invariants(&format!("18-{label}"), &t, &c);
        let sm = c.seams.iter().find(|s| s.id == "s_main").unwrap();
        let expected_len_a = 0.24 * (range_a[1] - range_a[0]);
        assert!(
            (sm.lengths[0] - expected_len_a).abs() < 1e-12,
            "{label}: len0={}",
            sm.lengths[0]
        );
        assert!(
            (sm.lengths[1] - q_w).abs() < 1e-12,
            "{label}: len1={}",
            sm.lengths[1]
        );
        let weight_sum: f64 = sm.samples.iter().map(|q| q.weight_m).sum();
        assert!(
            (weight_sum - sm.measure()).abs() < 1e-12,
            "{label}: sum(weight_m)={weight_sum} vs measure={}",
            sm.measure()
        );

        // Every crossing vertex of L_main inside (range_a[0], range_a[1]) is an exact partition breakpoint.
        let l_chain = &panel_range(&c, "P").boundaries["L_main"];
        let mut cum = 0.0_f64;
        let mut s_of_v: Vec<(usize, f64)> = vec![(l_chain[0], 0.0)];
        for w in l_chain.windows(2) {
            cum += c.mesh.uv[w[0]].distance(c.mesh.uv[w[1]]);
            s_of_v.push((w[1], cum / 0.24));
        }
        let mut checked_crossings = 0usize;
        for &(v, s_full) in &s_of_v {
            if !c.junction_vertices.contains(&v) {
                continue;
            }
            if s_full <= range_a[0] + 1e-9 || s_full >= range_a[1] - 1e-9 {
                continue;
            }
            let s_norm = if rev_a {
                (range_a[1] - s_full) / (range_a[1] - range_a[0])
            } else {
                (s_full - range_a[0]) / (range_a[1] - range_a[0])
            };
            for sample in &sm.samples {
                assert!(
                    !(sample.span[0] < s_norm - 1e-12 && sample.span[1] > s_norm + 1e-12),
                    "{label}: sample span {:?} straddles crossing s={s_norm}",
                    sample.span
                );
            }
            assert!(
                sm.probes.iter().any(|pr| pr
                    .terms
                    .iter()
                    .any(|&(pv, pw)| pv == v && pw >= 1.0 - 1e-12)),
                "{label}: crossing vertex {v} missing unit-weight probe"
            );
            checked_crossings += 1;
        }
        assert!(
            checked_crossings >= 3,
            "{label}: expected >= 3 interior crossings checked, got {checked_crossings}"
        );

        // Full central finite-difference gradient, Hessian, symmetry, PSD, nullspace & force/torque balance
        // on `eased_notched + s_cross`!
        if add_cross {
            let n = c.mesh.uv.len();
            let x: Vec<DVec3> = c
                .initial_state
                .x
                .iter()
                .enumerate()
                .map(|(v, &p)| {
                    p + 0.012
                        * DVec3::new(
                            (1.7 * v as f64).sin(),
                            (2.3 * v as f64).cos(),
                            (3.1 * v as f64 + 0.4).sin(),
                        )
                })
                .collect();

            let total_energy =
                |pos: &[DVec3]| -> f64 { c.seams.iter().map(|s| s.energy(pos)).sum() };
            let assemble = |pos: &[DVec3]| -> (f64, Vec<f64>, BTreeMap<(usize, usize), f64>) {
                let mut e_elem = 0.0_f64;
                let mut g = vec![0.0_f64; 3 * n];
                let mut h_map: BTreeMap<(usize, usize), f64> = BTreeMap::new();
                for s in &c.seams {
                    for el in s.elements(pos) {
                        e_elem += el.energy;
                        let m = el.dofs.len();
                        for (i, &di) in el.dofs.iter().enumerate() {
                            g[di] += el.gradient[i];
                            for (j, &dj) in el.dofs.iter().enumerate() {
                                let val = el.hessian[i * m + j];
                                if val != 0.0 {
                                    *h_map.entry((di, dj)).or_default() += val;
                                }
                            }
                        }
                    }
                }
                (e_elem, g, h_map)
            };

            let e0 = total_energy(&x);
            let (e_elem, g0, h0) = assemble(&x);
            assert!(
                (e0 - e_elem).abs() <= 1e-12 * e0.abs().max(1.0),
                "seam.energy()={e0} vs elements energy={e_elem}"
            );

            // Force & torque balance (f_v = -g_v).
            let mut sum_f = DVec3::ZERO;
            let mut sum_f_norm = 0.0_f64;
            let mut sum_tau = DVec3::ZERO;
            let mut sum_tau_scale = 0.0_f64;
            for v in 0..n {
                let fv = -DVec3::new(g0[3 * v], g0[3 * v + 1], g0[3 * v + 2]);
                sum_f += fv;
                sum_f_norm += fv.length();
                sum_tau += x[v].cross(fv);
                sum_tau_scale += x[v].length() * fv.length();
            }
            assert!(
                sum_f.length() <= 1e-11 * sum_f_norm,
                "force balance: {}",
                sum_f.length()
            );
            assert!(
                sum_tau.length() <= 1e-11 * sum_tau_scale,
                "torque balance: {}",
                sum_tau.length()
            );

            // Identify active seam DOFs + check ALL 3n DOFs for gradient FD and active DOFs for Hessian FD.
            let h_step = 1e-6_f64;
            let mut x_mut = x.clone();
            let mut active_dofs: BTreeSet<usize> = BTreeSet::new();
            for s in &c.seams {
                for smp in &s.samples {
                    for &(v, _) in &smp.point.terms {
                        active_dofs.insert(3 * v);
                        active_dofs.insert(3 * v + 1);
                        active_dofs.insert(3 * v + 2);
                    }
                }
            }
            // Gradient FD across ALL 3n DOFs (inactive DOFs have g=0 and E unchanged).
            for (dof, &g_val) in g0.iter().enumerate() {
                let v = dof / 3;
                let ax = dof % 3;
                let orig = x_mut[v][ax];
                x_mut[v][ax] = orig + h_step;
                let ep = total_energy(&x_mut);
                x_mut[v][ax] = orig - h_step;
                let em = total_energy(&x_mut);
                x_mut[v][ax] = orig;
                let fd = (ep - em) / (2.0 * h_step);
                assert!(
                    (fd - g_val).abs() <= 1e-6 * g_val.abs().max(1.0),
                    "grad FD mismatch at dof {dof}: fd={fd}, g={g_val}"
                );
            }

            // Hessian FD across all active DOFs (inactive rows/cols are identically 0).
            let grad_only = |pos: &[DVec3]| -> Vec<f64> {
                let mut g = vec![0.0_f64; 3 * n];
                for s in &c.seams {
                    for el in s.elements(pos) {
                        for (i, &di) in el.dofs.iter().enumerate() {
                            g[di] += el.gradient[i];
                        }
                    }
                }
                g
            };
            for &dof_i in &active_dofs {
                let v = dof_i / 3;
                let ax = dof_i % 3;
                let orig = x_mut[v][ax];
                x_mut[v][ax] = orig + h_step;
                let gp = grad_only(&x_mut);
                x_mut[v][ax] = orig - h_step;
                let gm = grad_only(&x_mut);
                x_mut[v][ax] = orig;
                for &dof_j in &active_dofs {
                    let fd = (gp[dof_j] - gm[dof_j]) / (2.0 * h_step);
                    let hij = h0.get(&(dof_j, dof_i)).copied().unwrap_or(0.0);
                    assert!(
                        (fd - hij).abs() <= 1e-5 * hij.abs().max(1.0),
                        "Hessian FD mismatch at ({dof_j}, {dof_i}): fd={fd}, H={hij}"
                    );
                }
            }

            // Symmetry, PSD over 16 deterministic vectors, and translation nullspace.
            let mut h_inf = 0.0_f64;
            for (&(i, j), &val) in &h0 {
                h_inf = h_inf.max(val.abs());
                let sym = h0.get(&(j, i)).copied().unwrap_or(0.0);
                assert!(
                    (val - sym).abs() <= 1e-12 * val.abs().max(1.0),
                    "Hessian asymmetry at ({i}, {j}): {val} vs {sym}"
                );
            }
            for k in 0..16usize {
                let vec_v: Vec<f64> = (0..(3 * n))
                    .map(|i| ((i as f64 + 1.0) * (k as f64 + 0.7)).sin())
                    .collect();
                let norm2: f64 = vec_v.iter().map(|x| x * x).sum();
                let mut quad = 0.0_f64;
                for (&(i, j), &val) in &h0 {
                    quad += vec_v[i] * val * vec_v[j];
                }
                assert!(quad >= -1e-10 * norm2, "Hessian not PSD on vec {k}: {quad}");
            }
            for axis in 0..3usize {
                let mut hu = vec![0.0_f64; 3 * n];
                for (&(i, j), &val) in &h0 {
                    if j % 3 == axis {
                        hu[i] += val;
                    }
                }
                let max_err = hu.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
                assert!(
                    max_err <= 1e-10 * h_inf.max(1.0),
                    "Hessian translation nullspace axis {axis}: {max_err}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Group E — Topological extend_straight (line_folds) & conflicting line_folds
// ---------------------------------------------------------------------------

#[test]
fn hostile_b3_19_fold_non_bleed_across_single_l_perp_on_legacy_disjoint_plus_3d_dihedral() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let make_t = |inset: f64, with_fold: bool, quads: bool| -> GarmentTemplate {
        let mut t = base_v2_template();
        t.fabrics[0].properties.density = 0.20;
        let fabric = t.fabrics[0].id.clone();
        let mut p_ms = ms.clone();
        p_ms.quads = quads;
        let mut p_poly = rect_poly_std(0.40, 0.30, p_ms);
        p_poly
            .lines
            .push(iline("L_perp", &[(0.20, 0.02), (0.20, 0.28)], false));
        p_poly.lines.push(iline(
            "L_crease",
            &[(inset, 0.15), (0.20 - inset, 0.15)],
            false,
        ));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p_poly,
            DVec3::new(-0.20, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        if with_fold {
            t.line_folds.push(LineFold {
                panel: "p0".into(),
                line: "L_crease".into(),
                angle: 90.0,
                strength: 10.0,
            });
        }
        t
    };

    let expected_rest = -90.0_f64.to_radians();
    for (label, inset, quads) in [
        ("2.0mm-tri", 0.002_f64, false),
        ("0.5mm-tri", 0.0005_f64, false),
        ("2.0mm-quad", 0.002_f64, true),
    ] {
        let t_plain = make_t(inset, false, quads);
        let t_fold = make_t(inset, true, quads);
        let c_plain = t_plain.compile().unwrap();
        let c_fold = t_fold.compile().unwrap();
        assert_global_step3_invariants(&format!("19-{label}"), &t_fold, &c_fold);
        assert!(
            c_fold.junction_vertices.is_empty(),
            "19 {label}: must take LegacyDisjoint with empty junction_vertices"
        );

        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut folded_count = 0usize;
        for (hp, hf) in c_plain.mesh.hinges.iter().zip(&c_fold.mesh.hinges) {
            let a = c_fold.mesh.uv[hf.vertices[0]];
            let b = c_fold.mesh.uv[hf.vertices[1]];
            let mid_x = 0.5 * (a.x + b.x);
            let on_l_perp = (a.x - 0.20).abs() < 1e-6 && (b.x - 0.20).abs() < 1e-6;
            if (hf.rest_angle - expected_rest).abs() < 1e-12 {
                folded_count += 1;
                assert!((a.y - 0.15).abs() < 1e-6 && (b.y - 0.15).abs() < 1e-6);
                assert!(
                    a.x.max(b.x) <= 0.20 + 1e-9,
                    "19 {label}: bled past L_perp: {a:?}..{b:?}"
                );
                min_x = min_x.min(a.x.min(b.x));
                max_x = max_x.max(a.x.max(b.x));
            } else {
                assert_eq!(hf.rest_angle, 0.0);
                assert_eq!(hf.weight, hp.weight);
            }
            if mid_x > 0.20 + 1e-9 || on_l_perp {
                assert_eq!(
                    hf.rest_angle, 0.0,
                    "19 {label}: hinge beyond/on L_perp must be flat"
                );
                assert_eq!(
                    hf.weight, hp.weight,
                    "19 {label}: hinge beyond/on L_perp weight modified"
                );
            }
        }
        assert!(
            folded_count >= 6,
            "19 {label}: expected >= 6 folded hinges, got {folded_count}"
        );
        assert!(
            min_x < 1e-9,
            "19 {label}: must bridge gap to x=0.0, got min_x={min_x}"
        );
        assert!(
            max_x > 0.20 - 1e-9,
            "19 {label}: must bridge gap to L_perp x=0.20, got max_x={max_x}"
        );

        // On the quad mesh, verify a collinear chain of unconstrained mesh edges really DOES
        // continue straight along y = 0.15 from x = 0.20 across the right half (proving
        // `extend_straight` actively stopped at `L_perp` rather than lacking collinear edges).
        if quads {
            let collinear_right_edges = c_fold
                .mesh
                .hinges
                .iter()
                .filter(|h| {
                    let a = c_fold.mesh.uv[h.vertices[0]];
                    let b = c_fold.mesh.uv[h.vertices[1]];
                    (a.y - 0.15).abs() < 1e-6
                        && (b.y - 0.15).abs() < 1e-6
                        && 0.5 * (a.x + b.x) > 0.20 + 1e-9
                })
                .count();
            assert!(
                collinear_right_edges >= 6,
                "quad mesh precondition: expected >= 6 collinear right edges along y=0.15, got {collinear_right_edges}"
            );
        }

        // 3D VBD settled dihedral proof on the 2.0 mm variant:
        // Note: on an uncut inextensible woven sheet (`warp = weft = 1000 N/m >> bend`), Gauss's
        // developable-surface constraint prevents a discontinuous 90° -> 0° jump at `(0.20, 0.15)`,
        // so the stopped sheet settles at a ~66° left / ~42° right cone (vs ~88° / ~88° when the
        // crease bleeds across `x = 0.20`!). We verify both the strong left-vs-right contrast AND
        // the > 30° reduction on the right half compared to a full-width bled crease.
        if (inset - 0.002).abs() < 1e-9 && !quads {
            let run_drape = |tmpl: &GarmentTemplate| -> (f64, f64) {
                let g = Arc::new(tmpl.compile().unwrap());
                let mut st = g.initial_state.clone();
                for (i, (p, uv)) in st.x.iter_mut().zip(&g.mesh.uv).enumerate() {
                    if g.mesh.pins[i].is_none() {
                        p.z += 0.002 * (uv.y - 0.15).abs();
                    }
                }
                let mut solver = VbdSolver::new(Arc::clone(&g), None, &st).unwrap();
                let settings = VbdSettings {
                    dt: 1.0 / 120.0,
                    iterations: 20,
                    damping: 4.0,
                    gravity: DVec3::ZERO,
                    ..Default::default()
                };
                for _ in 0..240 {
                    solver.step(&mut st, &settings, None).unwrap();
                }
                let region_angle = |x_lo: f64, x_hi: f64| -> f64 {
                    let (mut upper, mut lower) = (DVec3::ZERO, DVec3::ZERO);
                    for tr in &g.mesh.triangles {
                        let [a, b, c_i] = tr.vertices;
                        let cx = (g.mesh.uv[a].x + g.mesh.uv[b].x + g.mesh.uv[c_i].x) / 3.0;
                        let cy = (g.mesh.uv[a].y + g.mesh.uv[b].y + g.mesh.uv[c_i].y) / 3.0;
                        if cx < x_lo || cx > x_hi {
                            continue;
                        }
                        let n = (st.x[b] - st.x[a]).cross(st.x[c_i] - st.x[a]).normalize();
                        if cy > 0.18 {
                            upper += n;
                        } else if cy < 0.12 {
                            lower += n;
                        }
                    }
                    upper
                        .normalize()
                        .angle_between(lower.normalize())
                        .to_degrees()
                };
                (region_angle(0.03, 0.16), region_angle(0.28, 0.38))
            };
            let mut t_drape = t_fold.clone();
            t_drape.line_folds[0].strength = 50.0;
            let (angle_left, angle_right) = run_drape(&t_drape);

            // Full-width bled crease control (simulating bleeding across x = 0.20 to x = 0.40).
            let mut t_bled = t_drape.clone();
            t_bled.panels[0].polygon.as_mut().unwrap().lines =
                vec![iline("L_crease", &[(0.002, 0.15), (0.398, 0.15)], false)];
            let (bled_left, bled_right) = run_drape(&t_bled);

            assert!(
                angle_left > 55.0 && angle_left < 105.0,
                "creased left half must fold strongly, got {angle_left:.2}°"
            );
            assert!(
                angle_right < 0.70 * angle_left
                    && bled_right > 75.0
                    && angle_right < bled_right - 30.0,
                "L_perp must prevent fold bleed into right half: stopped=({angle_left:.2}°, {angle_right:.2}°), bled=({bled_left:.2}°, {bled_right:.2}°)"
            );
        }
    }
}

#[test]
fn hostile_b3_20_fold_non_bleed_across_t_junction_collinear_hole_and_full_crossing() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let expected_rest = -90.0_f64.to_radians();

    // 20a: Zero-gap T-junction — endpoint stop guard.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.lines
            .push(iline("L_bar", &[(0.20, 0.02), (0.20, 0.28)], false));
        p.lines
            .push(iline("L_fold", &[(0.0, 0.15), (0.20, 0.15)], false));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        let c_plain = t.compile().unwrap();
        t.line_folds.push(LineFold {
            panel: "p0".into(),
            line: "L_fold".into(),
            angle: 90.0,
            strength: 10.0,
        });
        let c = t.compile().unwrap();
        assert_global_step3_invariants("20a", &t, &c);
        let mut folded = 0usize;
        for (hp, hf) in c_plain.mesh.hinges.iter().zip(&c.mesh.hinges) {
            let a = c.mesh.uv[hf.vertices[0]];
            let b = c.mesh.uv[hf.vertices[1]];
            let mid_x = 0.5 * (a.x + b.x);
            if mid_x > 0.20 + 1e-9 || ((a.x - 0.20).abs() < 1e-6 && (b.x - 0.20).abs() < 1e-6) {
                assert_eq!(hf.rest_angle, 0.0);
                assert_eq!(hf.weight, hp.weight);
            } else if (a.y - 0.15).abs() < 1e-6 && (b.y - 0.15).abs() < 1e-6 {
                assert!((hf.rest_angle - expected_rest).abs() < 1e-12);
                folded += 1;
            }
        }
        assert!(folded >= 6);
    }

    // 20b: Collinear neighbor line (touching & 2.0 mm gap).
    for (label, x_end) in [("20b-touching", 0.20_f64), ("20b-gap-2mm", 0.198_f64)] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.lines
            .push(iline("L_fold", &[(0.002, 0.15), (x_end, 0.15)], false));
        p.lines
            .push(iline("L_neighbor", &[(0.20, 0.15), (0.398, 0.15)], false));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        let c_plain = t.compile().unwrap();
        t.line_folds.push(LineFold {
            panel: "p0".into(),
            line: "L_fold".into(),
            angle: 90.0,
            strength: 10.0,
        });
        let c = t.compile().unwrap();
        assert_global_step3_invariants(label, &t, &c);
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        for (hp, hf) in c_plain.mesh.hinges.iter().zip(&c.mesh.hinges) {
            let a = c.mesh.uv[hf.vertices[0]];
            let b = c.mesh.uv[hf.vertices[1]];
            let mid_x = 0.5 * (a.x + b.x);
            if mid_x > 0.20 + 1e-9 {
                assert_eq!(hf.rest_angle, 0.0, "{label}: bled into L_neighbor");
                assert_eq!(hf.weight, hp.weight);
            }
            if (hf.rest_angle - expected_rest).abs() < 1e-12 {
                min_x = min_x.min(a.x.min(b.x));
                max_x = max_x.max(a.x.max(b.x));
            }
        }
        assert!(min_x < 1e-9, "{label}: must bridge x=0.002 -> 0.0");
        assert!(
            max_x > 0.20 - 1e-9 && max_x <= 0.20 + 1e-9,
            "{label}: must stop exactly at x=0.20, got max_x={max_x}"
        );
    }

    // 20c: 2.0 mm-inset fold approaching a clockwise Hole rim.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.holes.push(cw_hole_named(
            ["hl", "ht", "hr", "hb"],
            0.20,
            0.10,
            0.28,
            0.20,
        ));
        p.lines
            .push(iline("L_fold", &[(0.002, 0.15), (0.198, 0.15)], false));
        p.lines
            .push(iline("L_far", &[(0.282, 0.15), (0.398, 0.15)], false));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.line_folds.push(LineFold {
            panel: "p0".into(),
            line: "L_fold".into(),
            angle: 90.0,
            strength: 10.0,
        });
        let c = t.compile().unwrap();
        assert_global_step3_invariants("20c", &t, &c);
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        for hf in &c.mesh.hinges {
            let a = c.mesh.uv[hf.vertices[0]];
            let b = c.mesh.uv[hf.vertices[1]];
            if 0.5 * (a.x + b.x) > 0.28 - 1e-9 {
                assert_eq!(hf.rest_angle, 0.0, "20c: L_far must stay flat");
            }
            if (hf.rest_angle - expected_rest).abs() < 1e-12 {
                min_x = min_x.min(a.x.min(b.x));
                max_x = max_x.max(a.x.max(b.x));
            }
        }
        assert!(min_x < 1e-9);
        assert!(max_x > 0.20 - 1e-9 && max_x <= 0.20 + 1e-9);
    }

    // 20d: Full-span fold crossing an uncreased perpendicular line folds both halves.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms);
        p.lines
            .push(iline("L_full", &[(0.002, 0.15), (0.398, 0.15)], false));
        p.lines
            .push(iline("L_cross", &[(0.20, 0.02), (0.20, 0.28)], false));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.line_folds.push(LineFold {
            panel: "p0".into(),
            line: "L_full".into(),
            angle: 90.0,
            strength: 10.0,
        });
        let c = t.compile().unwrap();
        assert_global_step3_invariants("20d", &t, &c);
        let mut left_count = 0usize;
        let mut right_count = 0usize;
        for hf in &c.mesh.hinges {
            let a = c.mesh.uv[hf.vertices[0]];
            let b = c.mesh.uv[hf.vertices[1]];
            if (a.y - 0.15).abs() < 1e-6 && (b.y - 0.15).abs() < 1e-6 {
                assert!((hf.rest_angle - expected_rest).abs() < 1e-12);
                if 0.5 * (a.x + b.x) < 0.20 {
                    left_count += 1;
                } else {
                    right_count += 1;
                }
            }
            if (a.x - 0.20).abs() < 1e-6 && (b.x - 0.20).abs() < 1e-6 {
                assert_eq!(hf.rest_angle, 0.0, "20d: L_cross must remain unfolded");
            }
        }
        assert!(left_count >= 6 && right_count >= 6);
    }
}

#[test]
fn hostile_b3_21_conflicting_line_folds_rejection_vs_non_conflicting_acceptance() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };

    // 21a: Overlapping collinear open OWN lines with differing angle or differing strength -> Err!
    for (label, a1, s1, a2, s2) in [
        ("21a-diff-angle", 90.0, 10.0, 270.0, 6.0),
        ("21a-diff-strength", 90.0, 10.0, 90.0, 6.0),
    ] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.lines
            .push(iline("L1", &[(0.04, 0.15), (0.28, 0.15)], false));
        p.lines
            .push(iline("L2", &[(0.12, 0.15), (0.36, 0.15)], false));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.line_folds = vec![
            LineFold {
                panel: "p0".into(),
                line: "L1".into(),
                angle: a1,
                strength: s1,
            },
            LineFold {
                panel: "p0".into(),
                line: "L2".into(),
                angle: a2,
                strength: s2,
            },
        ];
        assert!(
            t.compile().is_err(),
            "{label}: overlapping own-line folds with differing angle/strength must return Err"
        );
    }

    // 21b: Overlapping collinear open OWN lines with equal angle AND strength -> Ok, applied once!
    for (label, angle, strength) in [("21b-same-90", 90.0, 10.0), ("21b-flat-180", 180.0, 10.0)] {
        let mut base = base_v2_template();
        let fabric = base.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.lines
            .push(iline("L1", &[(0.04, 0.15), (0.28, 0.15)], false));
        p.lines
            .push(iline("L2", &[(0.12, 0.15), (0.36, 0.15)], false));
        base.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        let plain = base.compile().unwrap();
        let mut t = base;
        t.line_folds = vec![
            LineFold {
                panel: "p0".into(),
                line: "L1".into(),
                angle,
                strength,
            },
            LineFold {
                panel: "p0".into(),
                line: "L2".into(),
                angle,
                strength,
            },
        ];
        let c = t
            .compile()
            .unwrap_or_else(|e| panic!("{label}: equal own-line folds must compile Ok: {e}"));
        let exp_rest = (angle - 180.0).to_radians();
        let mut shared_count = 0usize;
        for (hp, hf) in plain.mesh.hinges.iter().zip(&c.mesh.hinges) {
            let a = c.mesh.uv[hf.vertices[0]];
            let b = c.mesh.uv[hf.vertices[1]];
            if (a.y - 0.15).abs() < 1e-6 && (b.y - 0.15).abs() < 1e-6 {
                let mid_x = 0.5 * (a.x + b.x);
                if mid_x > 0.12 && mid_x < 0.28 {
                    shared_count += 1;
                    assert!((hf.rest_angle - exp_rest).abs() < 1e-12);
                    assert!(
                        (hf.weight - strength * hp.weight).abs() <= 1e-12 * hp.weight.max(1.0),
                        "{label}: shared own hinge must apply strength once, never squared"
                    );
                }
            }
        }
        assert!(shared_count >= 1, "{label}: expected shared own hinges");
    }

    // 21c: Two edge-sharing closed shapes: equal angle & strength -> Ok (applied once);
    // differing angle or strength -> Err.
    {
        let mut base = base_v2_template();
        let fabric = base.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.lines.push(iline(
            "sq_left",
            &[(0.05, 0.05), (0.15, 0.05), (0.15, 0.15), (0.05, 0.15)],
            true,
        ));
        p.lines.push(iline(
            "sq_right",
            &[(0.15, 0.05), (0.25, 0.05), (0.25, 0.15), (0.15, 0.15)],
            true,
        ));
        base.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        let plain = base.compile().unwrap();
        let mut t_eq = base.clone();
        t_eq.line_folds = vec![
            LineFold {
                panel: "p0".into(),
                line: "sq_left".into(),
                angle: 90.0,
                strength: 10.0,
            },
            LineFold {
                panel: "p0".into(),
                line: "sq_right".into(),
                angle: 90.0,
                strength: 10.0,
            },
        ];
        let c_eq = t_eq
            .compile()
            .expect("21c: equal folds on edge-sharing closed shapes must compile Ok");
        let mut shared_vertical = 0usize;
        for (hp, hf) in plain.mesh.hinges.iter().zip(&c_eq.mesh.hinges) {
            let a = c_eq.mesh.uv[hf.vertices[0]];
            let b = c_eq.mesh.uv[hf.vertices[1]];
            if (a.x - 0.15).abs() < 1e-6 && (b.x - 0.15).abs() < 1e-6 {
                let mid_y = 0.5 * (a.y + b.y);
                if mid_y > 0.05 && mid_y < 0.15 {
                    shared_vertical += 1;
                    assert!((hf.rest_angle - (-90.0_f64.to_radians())).abs() < 1e-12);
                    assert!(
                        (hf.weight - 10.0 * hp.weight).abs() <= 1e-12 * hp.weight.max(1.0),
                        "21c: shared edge weight must apply 10x once"
                    );
                }
            }
        }
        assert!(shared_vertical >= 1);

        for (label, a2, s2) in [("diff-angle", 270.0, 10.0), ("diff-strength", 90.0, 5.0)] {
            let mut t_diff = base.clone();
            t_diff.line_folds = vec![
                LineFold {
                    panel: "p0".into(),
                    line: "sq_left".into(),
                    angle: 90.0,
                    strength: 10.0,
                },
                LineFold {
                    panel: "p0".into(),
                    line: "sq_right".into(),
                    angle: a2,
                    strength: s2,
                },
            ];
            assert!(
                t_diff.compile().is_err(),
                "21c ({label}): differing folds on shared interior edge of closed shapes must fail"
            );
        }
    }

    // 21d: Two disjoint collinear lines separated by a 2.0 mm unconstrained gap bridging onto the
    // same extension-only hinge: compiles Ok in both orders, averages 90/270 -> 180° (flat) with
    // weight applied once, bit-identical under fold reversal.
    {
        let mut base = base_v2_template();
        let fabric = base.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.lines
            .push(iline("L_left", &[(0.002, 0.15), (0.199, 0.15)], false));
        p.lines
            .push(iline("L_right", &[(0.201, 0.15), (0.398, 0.15)], false));
        base.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        let plain = base.compile().unwrap();
        let f1 = LineFold {
            panel: "p0".into(),
            line: "L_left".into(),
            angle: 90.0,
            strength: 10.0,
        };
        let f2 = LineFold {
            panel: "p0".into(),
            line: "L_right".into(),
            angle: 270.0,
            strength: 10.0,
        };
        let mut t_fwd = base.clone();
        t_fwd.line_folds = vec![f1.clone(), f2.clone()];
        let c_fwd = t_fwd
            .compile()
            .expect("21d fwd: extension-only gap must compile Ok");
        let mut t_rev = base;
        t_rev.line_folds = vec![f2, f1];
        let c_rev = t_rev
            .compile()
            .expect("21d rev: extension-only gap must compile Ok");
        assert_hinges_bit_identical("21d", &c_fwd, &c_rev);
        let mut gap_checked = 0usize;
        for (hp, hf) in plain.mesh.hinges.iter().zip(&c_fwd.mesh.hinges) {
            let a = c_fwd.mesh.uv[hf.vertices[0]];
            let b = c_fwd.mesh.uv[hf.vertices[1]];
            if (a.y - 0.15).abs() < 1e-6 && (b.y - 0.15).abs() < 1e-6 {
                let mid_x = 0.5 * (a.x + b.x);
                if mid_x > 0.199 + 1e-9 && mid_x < 0.201 - 1e-9 {
                    gap_checked += 1;
                    assert!(
                        hf.rest_angle.abs() < 1e-12,
                        "21d: 90/270 extension gap must average to 180° (0 rad)"
                    );
                    assert!(
                        (hf.weight - 10.0 * hp.weight).abs() <= 1e-12 * hp.weight.max(1.0),
                        "21d: extension gap weight must apply 10x once"
                    );
                }
            }
        }
        assert!(gap_checked >= 1, "21d: expected >= 1 gap hinge");
    }

    // 21e: Crossing lines L_h x L_v BOTH carrying LineFolds -> Ok!
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.lines
            .push(iline("L_h", &[(0.0, 0.15), (0.40, 0.15)], false));
        p.lines
            .push(iline("L_v", &[(0.20, 0.0), (0.20, 0.30)], false));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.line_folds = vec![
            LineFold {
                panel: "p0".into(),
                line: "L_h".into(),
                angle: 90.0,
                strength: 10.0,
            },
            LineFold {
                panel: "p0".into(),
                line: "L_v".into(),
                angle: 270.0,
                strength: 8.0,
            },
        ];
        let c = t.compile().expect("21e crossing folds compile Ok");
        assert_global_step3_invariants("21e", &t, &c);
    }

    // 21f: Zero-gap collinear split halves L_a + L_b BOTH folded (90° / 270°) + T-junction both folded.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms.clone());
        p.lines
            .push(iline("L_a", &[(0.0, 0.15), (0.20, 0.15)], false));
        p.lines
            .push(iline("L_b", &[(0.20, 0.15), (0.40, 0.15)], false));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        let c_plain = t.compile().unwrap();
        t.line_folds = vec![
            LineFold {
                panel: "p0".into(),
                line: "L_a".into(),
                angle: 90.0,
                strength: 10.0,
            },
            LineFold {
                panel: "p0".into(),
                line: "L_b".into(),
                angle: 270.0,
                strength: 10.0,
            },
        ];
        let c = t.compile().expect("21f zero-gap split halves compile Ok");
        assert_global_step3_invariants("21f-split", &t, &c);
        for (hp, hf) in c_plain.mesh.hinges.iter().zip(&c.mesh.hinges) {
            let a = c.mesh.uv[hf.vertices[0]];
            let b = c.mesh.uv[hf.vertices[1]];
            if (a.y - 0.15).abs() < 1e-6 && (b.y - 0.15).abs() < 1e-6 {
                let mid_x = 0.5 * (a.x + b.x);
                if mid_x < 0.20 {
                    assert!((hf.rest_angle - (-90.0_f64.to_radians())).abs() < 1e-12);
                } else {
                    assert!((hf.rest_angle - 90.0_f64.to_radians()).abs() < 1e-12);
                }
                assert!(
                    (hf.weight - 10.0 * hp.weight).abs() <= 1e-12 * hp.weight.max(1.0),
                    "21f: weight must be 10x, never 100x"
                );
            }
        }

        // T-junction companion (L_stem ending on L_bar, both folded).
        let mut t2 = base_v2_template();
        let mut p2 = rect_poly_std(0.40, 0.30, ms.clone());
        p2.lines
            .push(iline("L_bar", &[(0.0, 0.15), (0.40, 0.15)], false));
        p2.lines
            .push(iline("L_stem", &[(0.20, 0.15), (0.20, 0.30)], false));
        t2.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p2,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t2.line_folds = vec![
            LineFold {
                panel: "p0".into(),
                line: "L_bar".into(),
                angle: 90.0,
                strength: 10.0,
            },
            LineFold {
                panel: "p0".into(),
                line: "L_stem".into(),
                angle: 270.0,
                strength: 8.0,
            },
        ];
        assert!(
            t2.compile().is_ok(),
            "21f T-junction both folded compiles Ok"
        );
    }

    // 21g: Closed shape sharing an outer boundary segment with an outer-collinear line (0 hinges on outer edge) -> Ok!
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p = rect_poly_std(0.40, 0.30, ms);
        p.lines.push(iline(
            "sq_a",
            &[(0.05, 0.0), (0.25, 0.0), (0.25, 0.10), (0.05, 0.10)],
            true,
        ));
        p.lines
            .push(iline("L_out", &[(0.10, 0.0), (0.20, 0.0)], false));
        t.panels.push(poly_panel(
            "p0",
            &fabric,
            0.40,
            0.30,
            p,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.line_folds = vec![
            LineFold {
                panel: "p0".into(),
                line: "sq_a".into(),
                angle: 90.0,
                strength: 10.0,
            },
            LineFold {
                panel: "p0".into(),
                line: "L_out".into(),
                angle: 270.0,
                strength: 8.0,
            },
        ];
        let c = t
            .compile()
            .expect("21g outer-boundary shared segment has 0 interior hinges -> Ok");
        assert_global_step3_invariants("21g", &t, &c);
    }
}

// ---------------------------------------------------------------------------
// Group F — Rivara / anisotropic quad, grading + .fcraft, 20x20 lattice scale
// ---------------------------------------------------------------------------

#[test]
fn hostile_b3_22_rivara_refine_zone_and_anisotropic_quad_meshing() {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let ms_p = MeshingSettings {
        target_edge_m: 0.03,
        min_angle_degrees: 25.0,
        max_vertices: 20_000,
        anisotropy: 1.8,
        axis_degrees: 33.0,
        quads: true,
        refine: vec![RefineZone {
            triangles: vec![
                [
                    DVec2::new(0.075, 0.075),
                    DVec2::new(0.165, 0.075),
                    DVec2::new(0.165, 0.165),
                ],
                [
                    DVec2::new(0.075, 0.075),
                    DVec2::new(0.165, 0.165),
                    DVec2::new(0.075, 0.165),
                ],
            ],
            edge_m: 0.0105,
        }],
    };
    let ms_strip = MeshingSettings {
        target_edge_m: 0.03,
        ..Default::default()
    };
    let mut p = rect_poly_std(0.24, 0.24, ms_p);
    p.lines
        .push(iline("L1", &[(0.0, 0.12), (0.24, 0.12)], false));
    p.lines
        .push(iline("L2", &[(0.12, 0.0), (0.12, 0.24)], false));

    t.panels = vec![
        poly_panel(
            "P",
            &fabric,
            0.24,
            0.24,
            p,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        poly_panel(
            "Q",
            &fabric,
            0.24,
            0.05,
            rect_poly_std(0.24, 0.05, ms_strip.clone()),
            DVec3::new(0.0, 0.88, 0.006),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        ),
        poly_panel(
            "R",
            &fabric,
            0.05,
            0.24,
            rect_poly_std(0.05, 0.24, ms_strip),
            DVec3::new(0.12, 1.0, -0.006),
            DVec3::new(0.0, 90.0, 0.0),
            vec![],
        ),
    ];
    t.seams = vec![
        seam_spec(
            "s1",
            edge_ref("P", "L1", [0.0, 1.0], false),
            edge_ref("Q", "e_y0", [0.0, 1.0], false),
            false,
            false,
        ),
        seam_spec(
            "s2",
            edge_ref("P", "L2", [0.0, 1.0], false),
            edge_ref("R", "e_x0", [0.0, 1.0], true),
            false,
            false,
        ),
    ];
    t.line_springs.push(LineSpring {
        panel: "P".into(),
        line: "L1".into(),
        kind: LineKind::Elastic,
        ratio: 80.0,
        strength: 48.0,
    });
    t.line_folds.push(LineFold {
        panel: "P".into(),
        line: "L2".into(),
        angle: 90.0,
        strength: 8.0,
    });

    let c = t.compile().expect("hostile_b3_22 compiles");
    assert_global_step3_invariants("hostile_b3_22", &t, &c);
    assert_eq!(c.junction_vertices.len(), 5);
    for pt in [
        DVec2::new(0.12, 0.12),
        DVec2::new(0.0, 0.12),
        DVec2::new(0.24, 0.12),
        DVec2::new(0.12, 0.0),
        DVec2::new(0.12, 0.24),
    ] {
        let v = find_panel_vertex(&c, "P", pt, 1e-12);
        assert!(
            c.junction_vertices.contains(&v),
            "22: missing junction at {pt:?}"
        );
    }
    assert!(
        c.extra_seam_exclusions
            .iter()
            .any(|&p| pair_between(&c, p, "Q", "R"))
    );

    let total_rest: f64 = c.lines.iter().map(|l| l.rest).sum();
    let total_compliance: f64 = c.lines.iter().map(|l| 1.0 / l.stiffness).sum();
    assert!(
        (total_rest - 0.24 * 0.80).abs() < 1e-12,
        "rest={total_rest}"
    );
    assert!(
        (total_compliance - (0.24 / 48.0)).abs() < 1e-12,
        "compliance={total_compliance}"
    );

    let l2_edges: BTreeSet<[usize; 2]> = panel_range(&c, "P").boundaries["L2"]
        .windows(2)
        .map(|w| canon_pair(w[0], w[1]))
        .collect();
    let l1_edges: BTreeSet<[usize; 2]> = panel_range(&c, "P").boundaries["L1"]
        .windows(2)
        .map(|w| canon_pair(w[0], w[1]))
        .collect();
    let mut folded_l2 = 0usize;
    for h in &c.mesh.hinges {
        let e = canon_pair(h.vertices[0], h.vertices[1]);
        if l2_edges.contains(&e) {
            assert!((h.rest_angle - (-90.0_f64.to_radians())).abs() < 1e-12);
            folded_l2 += 1;
        }
        if l1_edges.contains(&e) {
            assert_eq!(h.rest_angle, 0.0);
        }
    }
    assert_eq!(folded_l2, l2_edges.len());
}

#[test]
fn hostile_b3_23_multi_size_graded_curved_armhole_and_fcraft_json_roundtrip() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let mut p_poly = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.22, 0.0),
            DVec2::new(0.22, 0.14),
            DVec2::new(0.18, 0.30),
            DVec2::new(0.0, 0.30),
        ],
        edges: vec![
            "bottom".into(),
            "side".into(),
            "armhole".into(),
            "shoulder".into(),
            "center".into(),
        ],
        subdivisions: 0,
        meshing: Some(ms.clone()),
        curves: BTreeMap::from([(
            "armhole".into(),
            [DVec2::new(0.19, 0.19), DVec2::new(0.17, 0.25)],
        )]),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    let arm_pts = p_poly.edge_points(2).unwrap();
    let v_t_arm = curves::arclength_point(&arm_pts, 0.5);
    p_poly.lines.push(iline(
        "L_yoke",
        &[(0.0, v_t_arm.y), (v_t_arm.x, v_t_arm.y)],
        false,
    ));
    p_poly
        .lines
        .push(iline("L_princess", &[(0.09, 0.0), (0.09, 0.30)], false));

    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    t.panels = vec![
        poly_panel(
            "P",
            &fabric,
            0.30,
            0.38,
            p_poly,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        poly_panel(
            "Sleeve",
            &fabric,
            0.06,
            0.18,
            rect_poly_std(0.06, 0.18, ms.clone()),
            DVec3::new(0.24, 0.86, 0.008),
            DVec3::ZERO,
            vec![],
        ),
        poly_panel(
            "YokeStrip",
            &fabric,
            0.19,
            0.05,
            rect_poly_std(0.19, 0.05, ms.clone()),
            DVec3::new(0.0, 1.0 - v_t_arm.y, 0.006),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        ),
        poly_panel(
            "PrincessStrip",
            &fabric,
            0.05,
            0.30,
            rect_poly_std(0.05, 0.30, ms),
            DVec3::new(0.09, 1.0, -0.006),
            DVec3::new(0.0, 90.0, 0.0),
            vec![],
        ),
    ];
    t.seams = vec![
        seam_spec(
            "s_arm",
            edge_ref("P", "armhole", [0.0, 1.0], false),
            edge_ref("Sleeve", "e_x0", [0.0, 1.0], false),
            false,
            true,
        ),
        seam_spec(
            "s_yoke",
            edge_ref("P", "L_yoke", [0.0, 1.0], false),
            edge_ref("YokeStrip", "e_y0", [0.0, 1.0], false),
            false,
            true,
        ),
        seam_spec(
            "s_prin",
            edge_ref("P", "L_princess", [0.0, 1.0], false),
            edge_ref("PrincessStrip", "e_x0", [0.0, 1.0], true),
            false,
            true,
        ),
    ];

    let mut grading = Grading::new("body", &["S", "M", "L"], 1).unwrap();
    let group_id = grading.groups[0].id.clone();
    grading.assign(&["P".into()], &group_id).unwrap();
    let mut rules = PanelRules::default();
    rules.points.insert(
        "side".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.015, 0.0)),
        },
    );
    rules.points.insert(
        "armhole".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.015, 0.008)),
        },
    );
    rules.points.insert(
        "shoulder".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.012, 0.015)),
        },
    );
    rules.points.insert(
        "center".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(0.0, 0.015)),
        },
    );
    rules.curves.insert(
        "armhole".into(),
        Rule {
            deltas: BTreeMap::new(),
            step: Some(DVec2::new(-0.006, 0.004)),
        },
    );
    grading.panels.insert("P".into(), rules);
    let sizes = grading.groups[0].sizes.clone();
    t.grading = Some(grading);

    for sz in &sizes {
        let sized_tmpl = template_in_size(&t, &group_id, &sz.id)
            .unwrap_or_else(|e| panic!("template_in_size {} failed: {e}", sz.name));
        let c_sized = sized_tmpl
            .compile()
            .unwrap_or_else(|e| panic!("compile sized {} failed: {e}", sz.name));

        let mut t_view = t.clone();
        t_view.grading.as_mut().unwrap().groups[0].active = Some(sz.id.clone());
        let c_view = t_view
            .compile()
            .unwrap_or_else(|e| panic!("compile active view {} failed: {e}", sz.name));
        assert_global_step3_invariants(&format!("23-{}", sz.name), &sized_tmpl, &c_sized);
        assert_eq!(c_sized.junction_vertices, c_view.junction_vertices);
        assert_eq!(
            c_sized.contact_exclusions().collect::<Vec<_>>(),
            c_view.contact_exclusions().collect::<Vec<_>>()
        );
        assert_eq!(
            c_sized.junction_vertices.len(),
            5,
            "size {}: expected 5 junction_vertices (v_cross + 4 outline T-junctions)",
            sz.name
        );
        assert!(
            c_sized.extra_seam_exclusions.iter().any(|&p| pair_between(
                &c_sized,
                p,
                "YokeStrip",
                "PrincessStrip"
            )),
            "size {}: missing (YokeStrip, PrincessStrip) at v_cross",
            sz.name
        );
        assert!(
            c_sized.extra_seam_exclusions.iter().any(|&p| pair_between(
                &c_sized,
                p,
                "Sleeve",
                "YokeStrip"
            )),
            "size {}: missing (Sleeve, YokeStrip) at v_T_arm on graded curved armhole",
            sz.name
        );
    }

    // Persistence & .fcraft round-trip in size L after 10 CPU VBD steps.
    let mut t_l = t.clone();
    let l_id = sizes[2].id.clone();
    t_l.grading.as_mut().unwrap().groups[0].active = Some(l_id);
    let c_l = Arc::new(t_l.compile().unwrap());
    let mut solver = VbdSolver::new(Arc::clone(&c_l), None, &c_l.initial_state).unwrap();
    let mut state = c_l.initial_state.clone();
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 8,
        damping: 2.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    for _ in 0..10 {
        solver.step(&mut state, &settings, None).unwrap();
    }
    let sig = mesh_signature(&t_l, &c_l).unwrap();
    let mut proj = FittingProject::empty(PathBuf::from("assets/makehuman/mannequin.obj"));
    proj.template = t_l.clone();
    proj.state = Some(state.clone());
    proj.mesh_signature = Some(sig.clone());

    let tmp_dir = std::env::temp_dir().join(format!("fc_b3_23_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let json_path = tmp_dir.join("graded_l.json");
    let fcraft_path = tmp_dir.join("graded_l.fcraft");
    let extract_root = tmp_dir.join("extract");
    std::fs::create_dir_all(&extract_root).unwrap();

    proj.save(&json_path).unwrap();
    fcraft::save(&proj, &fcraft_path).unwrap();

    let (reloaded_json, json_warnings) = FittingProject::load_with_warnings(&json_path).unwrap();
    assert!(
        json_warnings.is_empty(),
        "json reload warnings: {json_warnings:?}"
    );
    assert_eq!(reloaded_json.mesh_signature.as_deref(), Some(sig.as_str()));
    let json_state = reloaded_json.state.as_ref().expect("json state preserved");
    for (a, b) in json_state.x.iter().zip(&state.x) {
        assert_eq!(
            [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
            [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()]
        );
    }

    let opened = fcraft::open_in(&fcraft_path, &extract_root).unwrap();
    assert!(
        opened.warnings.is_empty(),
        "fcraft reload warnings: {:?}",
        opened.warnings
    );
    assert_eq!(opened.project.mesh_signature.as_deref(), Some(sig.as_str()));
    let fc_state = opened
        .project
        .state
        .as_ref()
        .expect("fcraft state preserved");
    for (a, b) in fc_state.x.iter().zip(&state.x) {
        assert_eq!(
            [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
            [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()]
        );
    }
    // Check manifest.json format_version == 1 and min_reader_version == 1.
    let file = std::fs::File::open(&fcraft_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let mut manifest_str = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("manifest.json").unwrap(),
        &mut manifest_str,
    )
    .unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest_str).unwrap();
    assert_eq!(manifest["format_version"].as_u64(), Some(1));
    assert_eq!(manifest["min_reader_version"].as_u64(), Some(1));

    // Zero ephemeral crossing vertices persisted in PolygonPattern.lines; recompilation matches identically.
    for reloaded_tmpl in [&reloaded_json.template, &opened.project.template] {
        let p_poly_re = reloaded_tmpl
            .panels
            .iter()
            .find(|p| p.id == "P")
            .unwrap()
            .polygon
            .as_ref()
            .unwrap();
        for l in &p_poly_re.lines {
            assert_eq!(
                l.points.len(),
                2,
                "authored line {} must stay 2 points",
                l.id
            );
        }
        let c_re = reloaded_tmpl.compile().unwrap();
        assert_eq!(c_re.junction_vertices, c_l.junction_vertices);
        assert_eq!(
            c_re.contact_exclusions().collect::<Vec<_>>(),
            c_l.contact_exclusions().collect::<Vec<_>>()
        );
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn hostile_b3_24_dense_20x20_quilting_lattice_scale_and_surgical_selectivity() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let mut p = rect_poly_std(0.42, 0.42, ms.clone());
    for i in 0..20 {
        let c = 0.02 * (i + 1) as f64;
        p.lines
            .push(iline(&format!("h_{i}"), &[(0.0, c), (0.42, c)], false));
        p.lines
            .push(iline(&format!("v_{i}"), &[(c, 0.0), (c, 0.42)], false));
    }
    t.panels = vec![
        poly_panel(
            "P",
            &fabric,
            0.42,
            0.42,
            p,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ),
        poly_panel(
            "Qh5",
            &fabric,
            0.42,
            0.04,
            rect_poly_std(0.42, 0.04, ms.clone()),
            DVec3::new(0.0, 0.88, 0.006),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        ),
        poly_panel(
            "Qh14",
            &fabric,
            0.42,
            0.04,
            rect_poly_std(0.42, 0.04, ms.clone()),
            DVec3::new(0.0, 0.70, 0.006),
            DVec3::new(-90.0, 0.0, 0.0),
            vec![],
        ),
        poly_panel(
            "Qv5",
            &fabric,
            0.04,
            0.42,
            rect_poly_std(0.04, 0.42, ms.clone()),
            DVec3::new(0.12, 1.0, -0.006),
            DVec3::new(0.0, 90.0, 0.0),
            vec![],
        ),
        poly_panel(
            "Qv14",
            &fabric,
            0.04,
            0.42,
            rect_poly_std(0.04, 0.42, ms.clone()),
            DVec3::new(0.30, 1.0, -0.006),
            DVec3::new(0.0, 90.0, 0.0),
            vec![],
        ),
        poly_panel(
            "TopBand",
            &fabric,
            0.42,
            0.04,
            rect_poly_std(0.42, 0.04, ms),
            DVec3::new(0.0, 1.06, 0.006),
            DVec3::ZERO,
            vec![],
        ),
    ];
    t.seams = vec![
        seam_spec(
            "s_h5",
            edge_ref("P", "h_5", [0.0, 1.0], false),
            edge_ref("Qh5", "e_y0", [0.0, 1.0], false),
            false,
            false,
        ),
        seam_spec(
            "s_h14",
            edge_ref("P", "h_14", [0.0, 1.0], false),
            edge_ref("Qh14", "e_y0", [0.0, 1.0], false),
            false,
            false,
        ),
        seam_spec(
            "s_v5",
            edge_ref("P", "v_5", [0.0, 1.0], false),
            edge_ref("Qv5", "e_x0", [0.0, 1.0], true),
            false,
            false,
        ),
        seam_spec(
            "s_v14",
            edge_ref("P", "v_14", [0.0, 1.0], false),
            edge_ref("Qv14", "e_x0", [0.0, 1.0], true),
            false,
            false,
        ),
        seam_spec(
            "s_top",
            edge_ref("P", "e_y0", [0.0, 1.0], false),
            edge_ref("TopBand", "e_yh", [0.0, 1.0], false),
            true,
            false,
        ),
    ];
    t.line_folds = vec![
        LineFold {
            panel: "P".into(),
            line: "h_9".into(),
            angle: 90.0,
            strength: 6.0,
        },
        LineFold {
            panel: "P".into(),
            line: "v_9".into(),
            angle: 270.0,
            strength: 6.0,
        },
    ];

    let t0 = Instant::now();
    let c = t.compile().expect("20x20 quilting lattice compiles");
    let aud = audit::report(&t).unwrap();
    let elapsed = t0.elapsed();
    assert!(aud.valid);
    assert!(
        elapsed < Duration::from_secs(2),
        "20x20 compile+audit exceeded 2s budget: {elapsed:?}"
    );
    assert_global_step3_invariants("hostile_b3_24", &t, &c);
    assert_eq!(c.junction_vertices.len(), 480);
    for corner in [
        DVec2::new(0.0, 0.0),
        DVec2::new(0.42, 0.0),
        DVec2::new(0.42, 0.42),
        DVec2::new(0.0, 0.42),
    ] {
        let v = find_panel_vertex(&c, "P", corner, 1e-12);
        assert!(!c.junction_vertices.contains(&v));
    }

    // Surgical selectivity: only the 6 junctions where two sewn paths meet!
    // Because 0.42 m at target_edge_m 0.025 divides strips into 17 nonmatching edges (~24.7 mm),
    // each of the 4 interior crossings can pair up to 2x2 = 4 EdgeInterior support vertices and
    // each of the 2 outer T-junctions can pair up to 1x2 = 2 vertices (6..=20 pairs total;
    // zero pairs at any of the other 474 junctions!).
    assert!(
        (6..=24).contains(&c.extra_seam_exclusions.len()),
        "expected 6..=24 extra exclusions across 6 sewn junctions, got {} ({:?})",
        c.extra_seam_exclusions.len(),
        c.extra_seam_exclusions
    );
    let allowed_panel_pairs = [
        ("Qh5", "Qv5", 0.12_f64, 0.12_f64),
        ("Qh5", "Qv14", 0.30_f64, 0.12_f64),
        ("Qh14", "Qv5", 0.12_f64, 0.30_f64),
        ("Qh14", "Qv14", 0.30_f64, 0.30_f64),
        ("TopBand", "Qv5", 0.12_f64, 0.0_f64),
        ("TopBand", "Qv14", 0.30_f64, 0.0_f64),
    ];
    for &(pa, pb, _, _) in &allowed_panel_pairs {
        assert!(
            c.extra_seam_exclusions
                .iter()
                .any(|&p| pair_between(&c, p, pa, pb)),
            "missing expected junction exclusion between ({pa}, {pb})"
        );
    }
    for &[u, w] in &c.extra_seam_exclusions {
        let pu = owner_panel_id(&c, u);
        let pw = owner_panel_id(&c, w);
        assert_ne!(pu, "P");
        assert_ne!(pw, "P");
        let matched = allowed_panel_pairs
            .iter()
            .find(|&&(pa, pb, _, _)| pair_between(&c, [u, w], pa, pb))
            .unwrap_or_else(|| panic!("unexpected exclusion pair between ({pu}, {pw})"));
        let (pa, _pb, x_j, y_j) = *matched;
        let (va, vb) = if pu == pa { (u, w) } else { (w, u) };
        // Horizontal strip (Qh5/Qh14/TopBand) x coordinate within 1 strip edge (~25 mm) of x_j,
        // and vertical strip (Qv5/Qv14) y coordinate within 1 strip edge (~25 mm) of y_j.
        assert!(
            (c.mesh.uv[va].x - x_j).abs() <= 0.026,
            "horizontal strip {pa} exclusion far from x={x_j}: uv={:?}",
            c.mesh.uv[va]
        );
        assert!(
            (c.mesh.uv[vb].y - y_j).abs() <= 0.026,
            "vertical strip exclusion far from y={y_j}: uv={:?}",
            c.mesh.uv[vb]
        );
    }

    // Both crossing line_folds (h_9 and v_9) fold all 21 sub-segments each.
    let h9_edges: BTreeSet<[usize; 2]> = panel_range(&c, "P").boundaries["h_9"]
        .windows(2)
        .map(|w| canon_pair(w[0], w[1]))
        .collect();
    let v9_edges: BTreeSet<[usize; 2]> = panel_range(&c, "P").boundaries["v_9"]
        .windows(2)
        .map(|w| canon_pair(w[0], w[1]))
        .collect();
    assert_eq!(h9_edges.len(), 21);
    assert_eq!(v9_edges.len(), 21);
    let mut h9_folded = 0usize;
    let mut v9_folded = 0usize;
    for h in &c.mesh.hinges {
        let e = canon_pair(h.vertices[0], h.vertices[1]);
        if h9_edges.contains(&e) {
            assert!((h.rest_angle - (-90.0_f64.to_radians())).abs() < 1e-12);
            h9_folded += 1;
        } else if v9_edges.contains(&e) {
            assert!((h.rest_angle - 90.0_f64.to_radians()).abs() < 1e-12);
            v9_folded += 1;
        } else {
            assert_eq!(h.rest_angle, 0.0);
        }
    }
    assert_eq!(h9_folded, 21);
    assert_eq!(v9_folded, 21);
}

// ---------------------------------------------------------------------------
// Spec §7.2 named integration tests
// ---------------------------------------------------------------------------

#[test]
fn seams_on_split_lines_folds_and_collinear_double_sewn_rejection() {
    // Runs the exact spec §7.2 contract across split-line seams/FD, fold non-bleed,
    // and collinear distinct-partner vs same-partner/self-sewn ownership.
    hostile_b3_18_seam_quadrature_arclength_fd_gradient_hessian_and_force_torque_balance();
    hostile_b3_13_collinear_open_lines_and_closed_shapes_distinct_partners();
    hostile_b3_14_collinear_curved_armhole_and_hole_rim_distinct_vs_same_and_self();
    hostile_b3_20_fold_non_bleed_across_t_junction_collinear_hole_and_full_crossing();
}

#[test]
fn shared_contact_exclusions_close_opposite_side_x_crossing_t_junction_and_mn_chain() {
    // Spec §7.2 named test: verifies populated `CompiledGarment::junction_vertices`,
    // ordinary-corner invariance on an unsewn internal line, M:N chain joint & depth-3
    // transitive chain, locality, and 30-step CPU VBD closure (< 5 mm) on an opposite-side
    // X-crossing (with Q on +z and R on -z).
    hostile_b3_03_unsewn_quilting_lattice_and_unsewn_guideline_on_ordinary_corner();
    hostile_b3_08_depth_3_transitive_0d_crossing_chain_across_two_panels();
    hostile_b3_09_mn_chain_joint_at_crossing_split_and_shared_apex_dart();
    let t = make_opposite_x_crossing(false, 90.0);
    let c = Arc::new(t.compile().expect("opposite-side X-crossing compiles"));
    assert_global_step3_invariants("spec7.2-x", &t, &c);
    let mut solver = VbdSolver::new(Arc::clone(&c), None, &c.initial_state).unwrap();
    let mut state = c.initial_state.clone();
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 16,
        damping: 2.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    for _ in 0..30 {
        solver.step(&mut state, &settings, None).unwrap();
    }
    assert!(
        c.max_seam_gap(&state.x) < 0.005,
        "spec §7.2: 30-step X-crossing closure expected < 5 mm, got {}",
        c.max_seam_gap(&state.x)
    );
}

// ---------------------------------------------------------------------------
// Step 3 correction (b3c): extension-hinge averaging, authoring commands,
// audit::report OGC retry parity, and canonical quad-grid edge orientation
// ---------------------------------------------------------------------------

fn assert_hinges_bit_identical(label: &str, a: &CompiledGarment, b: &CompiledGarment) {
    assert_eq!(
        a.mesh.hinges.len(),
        b.mesh.hinges.len(),
        "{label}: hinge count mismatch"
    );
    for (idx, (ha, hb)) in a.mesh.hinges.iter().zip(&b.mesh.hinges).enumerate() {
        assert_eq!(ha.vertices, hb.vertices, "{label}: hinge {idx} vertices");
        assert_eq!(
            ha.rest_angle.to_bits(),
            hb.rest_angle.to_bits(),
            "{label}: hinge {idx} rest_angle bits differ ({} vs {})",
            ha.rest_angle,
            hb.rest_angle
        );
        assert_eq!(
            ha.weight.to_bits(),
            hb.weight.to_bits(),
            "{label}: hinge {idx} weight bits differ ({} vs {})",
            ha.weight,
            hb.weight
        );
    }
}

#[test]
fn b3c_owner_24_case_gap_table_and_averaging_order_independent() {
    // Owner's 24-case gap matrix: 0.40 x 0.30 m panel, default meshing, no seams;
    // L1: (0.05, 0.15) -> (0.20 - g/2, 0.15), L2: (0.20 + g/2, 0.15) -> (0.35, 0.15).
    let gaps_mm = [0.5_f64, 1.0, 1.5, 2.0, 5.0, 12.0, 18.0, 30.0];
    let angle_pairs = [(90.0_f64, 90.0_f64), (90.0, 180.0), (90.0, 270.0)];

    for g_mm in gaps_mm {
        let g = g_mm * 1e-3;
        let mut base = base_v2_template();
        let fabric = base.fabrics[0].id.clone();
        let mut poly = rect_poly_std(0.40, 0.30, MeshingSettings::default());
        poly.lines
            .push(iline("L1", &[(0.05, 0.15), (0.20 - 0.5 * g, 0.15)], false));
        poly.lines
            .push(iline("L2", &[(0.20 + 0.5 * g, 0.15), (0.35, 0.15)], false));
        base.panels.push(poly_panel(
            "panel_1",
            &fabric,
            0.40,
            0.30,
            poly,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        let plain = base.compile().expect("unfolded base compiles");

        for (a1, a2) in angle_pairs {
            let f1 = LineFold {
                panel: "panel_1".into(),
                line: "L1".into(),
                angle: a1,
                strength: 10.0,
            };
            let f2 = LineFold {
                panel: "panel_1".into(),
                line: "L2".into(),
                angle: a2,
                strength: 10.0,
            };
            let mut t_fwd = base.clone();
            t_fwd.line_folds = vec![f1.clone(), f2.clone()];
            let c_fwd = t_fwd
                .compile()
                .unwrap_or_else(|e| panic!("g={g_mm}mm {a1}/{a2} fwd failed: {e}"));

            let mut t_rev = base.clone();
            t_rev.line_folds = vec![f2, f1];
            let c_rev = t_rev
                .compile()
                .unwrap_or_else(|e| panic!("g={g_mm}mm {a1}/{a2} rev failed: {e}"));

            assert_hinges_bit_identical(&format!("24-case g={g_mm}mm {a1}/{a2}"), &c_fwd, &c_rev);

            // Check gap hinges in (0.20 - g/2, 0.20 + g/2) when g <= 18 mm (bridged by both).
            let expected_avg_rest = (0.5 * (a1 + a2) - 180.0).to_radians();
            let mut gap_hinges = 0usize;
            for (hp, hf) in plain.mesh.hinges.iter().zip(&c_fwd.mesh.hinges) {
                let pa = c_fwd.mesh.uv[hf.vertices[0]];
                let pb = c_fwd.mesh.uv[hf.vertices[1]];
                if (pa.y - 0.15).abs() < 1e-6 && (pb.y - 0.15).abs() < 1e-6 {
                    let mid_x = 0.5 * (pa.x + pb.x);
                    if mid_x > 0.20 - 0.5 * g + 1e-9 && mid_x < 0.20 + 0.5 * g - 1e-9 {
                        gap_hinges += 1;
                        assert!(
                            (hf.rest_angle - expected_avg_rest).abs() < 1e-12,
                            "g={g_mm}mm {a1}/{a2}: gap hinge rest_angle={} expected={expected_avg_rest}",
                            hf.rest_angle
                        );
                        assert!(
                            (hf.weight - 10.0 * hp.weight).abs() <= 1e-12 * hp.weight.max(1.0),
                            "g={g_mm}mm {a1}/{a2}: gap hinge weight must apply 10x once, got {} vs {}",
                            hf.weight,
                            hp.weight
                        );
                    }
                }
            }
            if g_mm <= 18.0 {
                assert!(
                    gap_hinges >= 1,
                    "g={g_mm}mm {a1}/{a2}: expected at least 1 bridged gap hinge"
                );
            }
        }
    }

    // Explicit owner averaging checks: 90/95 -> 92.5, 90/270 -> 180 (flat),
    // equal angles with different strengths (90/90, 4/10 -> 90, 7),
    // and differing angles + strengths (90/95, 4/10 -> 92.5, 7) — both fold orders bit-identical.
    let mut base = base_v2_template();
    let fabric = base.fabrics[0].id.clone();
    let mut poly = rect_poly_std(0.40, 0.30, MeshingSettings::default());
    poly.lines
        .push(iline("L1", &[(0.05, 0.15), (0.199, 0.15)], false));
    poly.lines
        .push(iline("L2", &[(0.201, 0.15), (0.35, 0.15)], false));
    base.panels.push(poly_panel(
        "panel_1",
        &fabric,
        0.40,
        0.30,
        poly,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    let plain = base.compile().unwrap();

    for (label, a1, s1, a2, s2, exp_angle, exp_strength) in [
        (
            "90_95_same_s",
            90.0_f64,
            10.0_f64,
            95.0_f64,
            10.0_f64,
            92.5_f64,
            10.0_f64,
        ),
        ("90_270_same_s", 90.0, 10.0, 270.0, 10.0, 180.0, 10.0),
        ("90_90_diff_s", 90.0, 4.0, 90.0, 10.0, 90.0, 7.0),
        ("90_95_diff_s", 90.0, 4.0, 95.0, 10.0, 92.5, 7.0),
    ] {
        let f1 = LineFold {
            panel: "panel_1".into(),
            line: "L1".into(),
            angle: a1,
            strength: s1,
        };
        let f2 = LineFold {
            panel: "panel_1".into(),
            line: "L2".into(),
            angle: a2,
            strength: s2,
        };
        let mut t_fwd = base.clone();
        t_fwd.line_folds = vec![f1.clone(), f2.clone()];
        let c_fwd = t_fwd
            .compile()
            .unwrap_or_else(|e| panic!("{label} fwd failed: {e}"));
        let mut t_rev = base.clone();
        t_rev.line_folds = vec![f2, f1];
        let c_rev = t_rev
            .compile()
            .unwrap_or_else(|e| panic!("{label} rev failed: {e}"));
        assert_hinges_bit_identical(label, &c_fwd, &c_rev);

        let exp_rest = (exp_angle - 180.0).to_radians();
        let mut checked_gap = 0usize;
        for (hp, hf) in plain.mesh.hinges.iter().zip(&c_fwd.mesh.hinges) {
            let pa = c_fwd.mesh.uv[hf.vertices[0]];
            let pb = c_fwd.mesh.uv[hf.vertices[1]];
            if (pa.y - 0.15).abs() < 1e-6 && (pb.y - 0.15).abs() < 1e-6 {
                let mid_x = 0.5 * (pa.x + pb.x);
                if mid_x > 0.199 + 1e-9 && mid_x < 0.201 - 1e-9 {
                    checked_gap += 1;
                    assert!(
                        (hf.rest_angle - exp_rest).abs() < 1e-12,
                        "{label}: expected rest_angle={exp_rest}, got {}",
                        hf.rest_angle
                    );
                    assert!(
                        (hf.weight - exp_strength * hp.weight).abs() <= 1e-12 * hp.weight.max(1.0),
                        "{label}: expected weight={}, got {}",
                        exp_strength * hp.weight,
                        hf.weight
                    );
                }
            }
        }
        assert!(checked_gap >= 1, "{label}: expected >= 1 bridged gap hinge");
    }
}

#[test]
fn b3c_reproducer_b_quads_compile_order_independent() {
    // Review Reproducer B: quads: true across 30 mm, 100 mm, 200 mm gaps.
    for g_mm in [30.0_f64, 100.0, 200.0] {
        let g = g_mm * 1e-3;
        let mut base = base_v2_template();
        let fabric = base.fabrics[0].id.clone();
        let ms = MeshingSettings {
            quads: true,
            ..Default::default()
        };
        let mut poly = rect_poly_std(0.40, 0.30, ms);
        poly.lines
            .push(iline("L1", &[(0.02, 0.15), (0.20 - 0.5 * g, 0.15)], false));
        poly.lines
            .push(iline("L2", &[(0.20 + 0.5 * g, 0.15), (0.38, 0.15)], false));
        base.panels.push(poly_panel(
            "panel_1",
            &fabric,
            0.40,
            0.30,
            poly,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        for (a1, a2) in [(90.0, 90.0), (90.0, 270.0)] {
            let f1 = LineFold {
                panel: "panel_1".into(),
                line: "L1".into(),
                angle: a1,
                strength: 10.0,
            };
            let f2 = LineFold {
                panel: "panel_1".into(),
                line: "L2".into(),
                angle: a2,
                strength: 10.0,
            };
            let mut t_fwd = base.clone();
            t_fwd.line_folds = vec![f1.clone(), f2.clone()];
            let c_fwd = t_fwd
                .compile()
                .unwrap_or_else(|e| panic!("Reproducer B g={g_mm}mm {a1}/{a2} fwd failed: {e}"));
            let mut t_rev = base.clone();
            t_rev.line_folds = vec![f2, f1];
            let c_rev = t_rev
                .compile()
                .unwrap_or_else(|e| panic!("Reproducer B g={g_mm}mm {a1}/{a2} rev failed: {e}"));
            assert_hinges_bit_identical(
                &format!("Reproducer B g={g_mm}mm {a1}/{a2}"),
                &c_fwd,
                &c_rev,
            );
        }
    }
}

#[test]
fn b3c_family_a_offset_angled_facing_lines_order_independent() {
    // Review Family A: offset/angled facing lines across 20 mm gap.
    let mut base = base_v2_template();
    let fabric = base.fabrics[0].id.clone();
    let mut poly = rect_poly_std(0.40, 0.30, MeshingSettings::default());
    poly.lines
        .push(iline("L1", &[(0.05, 0.1503), (0.190, 0.1501)], false));
    poly.lines
        .push(iline("L2", &[(0.210, 0.1499), (0.35, 0.1497)], false));
    base.panels.push(poly_panel(
        "panel_1",
        &fabric,
        0.40,
        0.30,
        poly,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    let f1 = LineFold {
        panel: "panel_1".into(),
        line: "L1".into(),
        angle: 90.0,
        strength: 10.0,
    };
    let f2 = LineFold {
        panel: "panel_1".into(),
        line: "L2".into(),
        angle: 270.0,
        strength: 6.0,
    };
    let mut t_fwd = base.clone();
    t_fwd.line_folds = vec![f1.clone(), f2.clone()];
    let c_fwd = t_fwd.compile().expect("Family A fwd compiles");
    let mut t_rev = base;
    t_rev.line_folds = vec![f2, f1];
    let c_rev = t_rev.compile().expect("Family A rev compiles");
    assert_hinges_bit_identical("Family A", &c_fwd, &c_rev);
}

#[test]
fn b3c_family_b_anisotropic_y_merge_order_independent() {
    // Review Family B: anisotropic 4x Y-merge onto shared unconstrained trunk.
    let mut base = base_v2_template();
    let fabric = base.fabrics[0].id.clone();
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        anisotropy: 4.0,
        axis_degrees: 0.0,
        min_angle_degrees: 15.0,
        quads: true,
        ..Default::default()
    };
    let mut poly = rect_poly_std(0.40, 0.30, ms);
    poly.lines
        .push(iline("V1", &[(0.068, 0.1523), (0.188, 0.1505)], false));
    poly.lines
        .push(iline("V2", &[(0.068, 0.1477), (0.188, 0.1495)], false));
    base.panels.push(poly_panel(
        "panel_1",
        &fabric,
        0.40,
        0.30,
        poly,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    let f1 = LineFold {
        panel: "panel_1".into(),
        line: "V1".into(),
        angle: 90.0,
        strength: 10.0,
    };
    let f2 = LineFold {
        panel: "panel_1".into(),
        line: "V2".into(),
        angle: 95.0,
        strength: 4.0,
    };
    let mut t_fwd = base.clone();
    t_fwd.line_folds = vec![f1.clone(), f2.clone()];
    let c_fwd = t_fwd.compile().expect("Family B fwd compiles");
    let mut t_rev = base;
    t_rev.line_folds = vec![f2, f1];
    let c_rev = t_rev.compile().expect("Family B rev compiles");
    assert_hinges_bit_identical("Family B", &c_fwd, &c_rev);
}

fn check_live_and_saved_authoring(label: &str, before: &GarmentTemplate, cmd: authoring::Command) {
    let edit = authoring::apply(before, cmd)
        .unwrap_or_else(|e| panic!("Reproducer C {label} live apply failed: {e}"));
    let json = serde_json::to_string(&edit.template).expect("serialize template");
    let reloaded: GarmentTemplate = serde_json::from_str(&json).expect("deserialize template");
    reloaded
        .compile()
        .unwrap_or_else(|e| panic!("Reproducer C {label} saved JSON compile failed: {e}"));
}

#[test]
fn b3c_reproducer_c_split_line_live_and_saved_json() {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let mut p = rect_poly_std(0.40, 0.30, MeshingSettings::default());
    p.lines.push(iline(
        "crease",
        &[(0.002, 0.15), (0.20, 0.15), (0.398, 0.15)],
        false,
    ));
    t.panels.push(poly_panel(
        "p1",
        &fabric,
        0.40,
        0.30,
        p,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    t.line_folds.push(LineFold::new("p1", "crease"));
    check_live_and_saved_authoring(
        "SplitLine",
        &t,
        authoring::Command::SplitLine {
            panel: "p1".into(),
            line: "crease".into(),
            point: 1,
        },
    );
}

#[test]
fn b3c_reproducer_c_trim_line_live_and_saved_json() {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let mut p = rect_poly_std(0.40, 0.30, MeshingSettings::default());
    p.lines.push(iline(
        "crease",
        &[(0.002, 0.15), (0.199, 0.15), (0.201, 0.15), (0.398, 0.15)],
        false,
    ));
    t.panels.push(poly_panel(
        "p1",
        &fabric,
        0.40,
        0.30,
        p,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    t.line_folds.push(LineFold::new("p1", "crease"));
    check_live_and_saved_authoring(
        "TrimLine",
        &t,
        authoring::Command::TrimLine {
            panel: "p1".into(),
            line: "crease".into(),
            segment: 1,
        },
    );
}

#[test]
fn b3c_reproducer_c_unfold_live_and_saved_json() {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let mut p = rect_poly_std(0.20, 0.30, MeshingSettings::default());
    p.edges = vec!["bottom".into(), "right".into(), "top".into(), "left".into()];
    p.lines
        .push(iline("roll", &[(0.0005, 0.15), (0.1995, 0.15)], false));
    t.panels.push(poly_panel(
        "half",
        &fabric,
        0.20,
        0.30,
        p,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    t.line_folds.push(LineFold::new("half", "roll"));
    check_live_and_saved_authoring(
        "Unfold",
        &t,
        authoring::Command::Unfold {
            panel: "half".into(),
            edge: "left".into(),
        },
    );
}

#[test]
fn b3c_reproducer_c_merge_along_seam_live_and_saved_json() {
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let mut pa = rect_poly_std(0.20, 0.30, MeshingSettings::default());
    pa.edges = vec!["bottom".into(), "right".into(), "top".into(), "left".into()];
    pa.lines
        .push(iline("fold_a", &[(0.0005, 0.15), (0.1995, 0.15)], false));
    let mut pb = rect_poly_std(0.20, 0.30, MeshingSettings::default());
    pb.edges = vec!["bottom".into(), "right".into(), "top".into(), "left".into()];
    pb.lines
        .push(iline("fold_b", &[(0.0005, 0.15), (0.1995, 0.15)], false));
    t.panels.push(poly_panel(
        "pa",
        &fabric,
        0.20,
        0.30,
        pa,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    t.panels.push(poly_panel(
        "pb",
        &fabric,
        0.20,
        0.30,
        pb,
        DVec3::new(0.22, 0.0, 0.0),
        DVec3::ZERO,
        vec![],
    ));
    t.seams.push(SeamSpec {
        id: "join".into(),
        a: edge_ref("pa", "right", [0.0, 1.0], false),
        b: edge_ref("pb", "left", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: true,
        stiffness: 10_000.0,
        allow_ease: false,
        notches: vec![],
    });
    t.line_folds.push(LineFold::new("pa", "fold_a"));
    t.line_folds.push(LineFold::new("pb", "fold_b"));
    check_live_and_saved_authoring(
        "MergeAlongSeam",
        &t,
        authoring::Command::MergeAlongSeam {
            seam: "join".into(),
        },
    );
}

#[test]
fn b3c_audit_report_parity_reproducer_1a_non_ease_retry() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };

    // Reproducer 1A: !allow_ease near-miss Pass-2 legacy retry.
    let mut t = base_v2_template();
    let fabric = t.fabrics[0].id.clone();
    let mut p_rescue = rect_poly_std(0.20, 0.20, ms.clone());
    p_rescue.lines.push(iline(
        "l1",
        &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
        false,
    ));
    p_rescue
        .lines
        .push(iline("l2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
    let mut p_mate2 = rect_poly_std(0.20, 0.20, ms);
    p_mate2
        .lines
        .push(iline("mate2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
    t.panels.push(poly_panel(
        "p_rescue",
        &fabric,
        0.20,
        0.20,
        p_rescue,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    t.panels.push(poly_panel(
        "p_mate2",
        &fabric,
        0.20,
        0.20,
        p_mate2,
        DVec3::new(0.25, 0.0, 0.0),
        DVec3::ZERO,
        vec![],
    ));
    t.seams.push(SeamSpec {
        id: "s_l2".into(),
        a: edge_ref("p_rescue", "l2", [0.0, 1.0], false),
        b: edge_ref("p_mate2", "mate2", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        stiffness: 10_000.0,
        allow_ease: false,
        notches: vec![],
    });
    let compiled = t
        .compile()
        .expect("Reproducer 1A compile() succeeds via Pass 2");
    assert!(
        compiled.junction_vertices.is_empty(),
        "Reproducer 1A must revert p_rescue to legacy"
    );
    let report = audit::report(&t).expect("Reproducer 1A audit::report Ok");
    assert!(
        report.valid,
        "Reproducer 1A audit.valid must match compile().is_ok(): {:?}",
        report.seams
    );
}

#[test]
fn b3c_audit_report_parity_reproducer_1b_allow_ease_collinear_retry() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };

    // Reproducer 1B: allow_ease: true collinear near-miss Pass-2 legacy retry (multi-edge and coarse Q).
    for (label, q_target_edge) in [("multi-edge-Q", 0.05_f64), ("coarse-Q", 0.25_f64)] {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_rescue = rect_poly_std(0.20, 0.20, ms.clone());
        p_rescue.lines.push(iline(
            "l1",
            &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
            false,
        ));
        p_rescue.lines.push(iline(
            "l2",
            &[(0.10, 0.1000005), (0.1000012, 0.1000005), (0.1000012, 0.15)],
            false,
        ));
        let mut q_poly = rect_poly_std(
            0.20,
            0.20,
            MeshingSettings {
                target_edge_m: q_target_edge,
                ..Default::default()
            },
        );
        q_poly.edges = vec!["bottom".into(), "right".into(), "top".into(), "left".into()];
        t.panels.push(poly_panel(
            "p_rescue",
            &fabric,
            0.20,
            0.20,
            p_rescue,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.panels.push(poly_panel(
            "Q",
            &fabric,
            0.20,
            0.20,
            q_poly,
            DVec3::new(0.25, 0.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s1".into(),
            a: edge_ref("p_rescue", "l1", [0.0, 1.0], false),
            b: edge_ref("Q", "top", [0.0, 0.5], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            stiffness: 10_000.0,
            allow_ease: true,
            notches: vec![],
        });
        t.seams.push(SeamSpec {
            id: "s2".into(),
            a: edge_ref("p_rescue", "l2", [0.0, 1.0], false),
            b: edge_ref("Q", "top", [0.5, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            stiffness: 10_000.0,
            allow_ease: true,
            notches: vec![],
        });
        let compiled = t
            .compile()
            .unwrap_or_else(|e| panic!("Reproducer 1B ({label}) compile() failed: {e}"));
        assert!(
            compiled.junction_vertices.is_empty(),
            "Reproducer 1B ({label}) must revert p_rescue to legacy"
        );
        let report = audit::report(&t).expect("Reproducer 1B audit::report Ok");
        assert!(
            report.valid,
            "Reproducer 1B ({label}) audit.valid must match compile().is_ok(): {:?}",
            report.seams
        );
    }

    // Negative control: both Pass 1 and Pass 2 fail -> compile() Err and audit.valid == false.
    {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_rescue = rect_poly_std(0.20, 0.20, ms.clone());
        p_rescue.lines.push(iline(
            "l1",
            &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
            false,
        ));
        p_rescue
            .lines
            .push(iline("l2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
        let mut q_poly = rect_poly_std(0.20, 0.20, ms);
        q_poly.edges = vec!["bottom".into(), "right".into(), "top".into(), "left".into()];
        t.panels.push(poly_panel(
            "p_rescue",
            &fabric,
            0.20,
            0.20,
            p_rescue,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.panels.push(poly_panel(
            "Q",
            &fabric,
            0.20,
            0.20,
            q_poly,
            DVec3::new(0.25, 0.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s_bad".into(),
            a: edge_ref("p_rescue", "l2", [0.0, 1.0], false),
            b: edge_ref("Q", "top", [0.0, 1.0], false), // 0.05 m vs 0.20 m, !allow_ease
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            stiffness: 10_000.0,
            allow_ease: false,
            notches: vec![],
        });
        assert!(t.compile().is_err());
        let report = audit::report(&t).expect("audit::report Ok on both-fail seam");
        assert!(!report.valid);
    }
}

#[test]
fn b3c_quad_arrangement_canonical_under_line_order_and_reversal() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        quads: true,
        ..Default::default()
    };
    let build = |rev_a: bool, rev_b: bool, swap: bool| {
        let mut poly = rect_poly_std(0.40, 0.30, ms.clone());
        let mut la_pts = vec![(0.0, 0.15), (0.40, 0.15)];
        let mut lb_pts = vec![(0.20, 0.0), (0.20, 0.30)];
        if rev_a {
            la_pts.reverse();
        }
        if rev_b {
            lb_pts.reverse();
        }
        let la = iline("la", &la_pts, false);
        let lb = iline("lb", &lb_pts, false);
        if swap {
            poly.lines.push(lb);
            poly.lines.push(la);
        } else {
            poly.lines.push(la);
            poly.lines.push(lb);
        }
        poly.build(&Material::default()).unwrap()
    };
    let baseline = build(false, false, false);
    for (rev_a, rev_b, swap) in [
        (true, false, false),
        (false, true, false),
        (true, true, false),
        (false, false, true),
        (true, true, true),
    ] {
        let other = build(rev_a, rev_b, swap);
        assert_eq!(baseline.mesh.uv.len(), other.mesh.uv.len());
        for (u0, u1) in baseline.mesh.uv.iter().zip(&other.mesh.uv) {
            assert_eq!(u0.x.to_bits(), u1.x.to_bits());
            assert_eq!(u0.y.to_bits(), u1.y.to_bits());
        }
        assert_eq!(baseline.mesh.triangles.len(), other.mesh.triangles.len());
        for (t0, t1) in baseline.mesh.triangles.iter().zip(&other.mesh.triangles) {
            assert_eq!(t0.vertices, t1.vertices);
        }
        assert_eq!(baseline.junction_vertices, other.junction_vertices);
    }
}

// =========================================================================
// Step 3 second correction regressions (review-v029-b3c.md):
// Blocking 1 (Probe C 360-angle sweep), Medium 2 (Probe A1 underflow +
// Probe B 1e-15 reflex-dent sweep), Medium 3 (audit parity for suppressed,
// unzipped, and deactivated seams after OGC retry).
// =========================================================================

#[test]
fn b3d_blocking1_probe_c_360_angle_sweep_splits_encroached_boundary() {
    let mat = Material::default();
    let ms = MeshingSettings::default(); // min_angle_degrees = 25.0
    let mut bad_angles: Vec<String> = Vec::new();
    let mut worst_min_angle = f64::INFINITY;

    for deg_idx in 0..360usize {
        let theta = (0.5 + 0.24 * (deg_idx as f64)).to_radians();
        let (s, c) = theta.sin_cos();
        let dir = DVec2::new(c, s);
        let in_n = DVec2::new(-s, c);
        let a = DVec2::ZERO;
        let b = dir * 0.023;
        let p2 = dir * 0.30;
        let p3 = p2 + in_n * 0.30;
        let p4 = a + in_n * 0.30;
        let mid = 0.5 * (a + b);
        let r = 0.5 * 0.023;
        let phi = 16.0_f64.to_radians();
        let ulp_steps = (deg_idx % 7) as i32 - 2;
        let r_adj = r * (1.0 + (ulp_steps as f64) * f64::EPSILON);
        let p_pt = mid + (dir * phi.cos() + in_n * phi.sin()) * r_adj;
        let q_top = p_pt + in_n * 0.05;
        let l_hit = a + in_n * (q_top - a).dot(in_n);

        let poly = PolygonPattern {
            points: vec![a, b, p2, p3, p4],
            edges: vec!["ab".into(), "b2".into(), "r".into(), "t".into(), "l".into()],
            subdivisions: 0,
            meshing: Some(ms.clone()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![
                InternalLine {
                    id: "stub".into(),
                    points: vec![p_pt, q_top],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
                InternalLine {
                    id: "tie".into(),
                    points: vec![l_hit, q_top],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
            ],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };

        assert_eq!(poly.domain_validation_kind().unwrap(), "arranged");
        let built = poly
            .build(&mat)
            .unwrap_or_else(|e| panic!("Probe C deg_idx={deg_idx} failed: {e}"));
        let q = fashioncraft::garment::meshing::quality(&built.mesh.triangles, &ms);
        worst_min_angle = worst_min_angle.min(q.min_metric_angle_degrees);
        if q.min_metric_angle_degrees < 24.9 {
            bad_angles.push(format!(
                "deg_idx={deg_idx} (ulp={ulp_steps}): min_angle={:.4} deg, ab_len={}",
                q.min_metric_angle_degrees,
                built.boundaries["ab"].len()
            ));
        }
        assert!(
            q.max_metric_triangle_area <= 3.0_f64.sqrt() / 4.0 * (1.0 + 1e-6),
            "Probe C deg_idx={deg_idx} exceeded max metric area: {}",
            q.max_metric_triangle_area
        );
        if matches!(deg_idx, 37 | 121 | 135 | 156 | 205) {
            assert!(
                built.boundaries["ab"].len() > 2,
                "Probe C deg_idx={deg_idx}: encroached boundary 'ab' must be split (got len {})",
                built.boundaries["ab"].len()
            );
            let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
            let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
            OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
                .unwrap_or_else(|e| panic!("Probe C deg_idx={deg_idx} OGC failed: {e}"));
        }
    }

    assert!(
        bad_angles.is_empty(),
        "Probe C 360-angle sweep left sub-25° triangles inside cloth (worst={worst_min_angle:.4}°):\n{}",
        bad_angles.join("\n")
    );
}

#[test]
fn b3d_medium2_probe_a1_underflow_and_probe_b_1e15_dent_sweep() {
    let mat = Material::default();
    let ms = MeshingSettings::default();

    // 1. Probe A1-e-30: midpoint of `stem` has raw x = 1.0e-43 in metric space (< MIN_ALLOWED_VALUE).
    // With underflow mitigation, `stem` must split cleanly instead of silently leaving a 9.09° triangle.
    {
        let poly = PolygonPattern {
            points: vec![
                DVec2::new(-0.15, 0.0),
                DVec2::new(0.15, 0.0),
                DVec2::new(0.15, 0.15),
                DVec2::new(-0.15, 0.15),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(ms.clone()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![
                InternalLine {
                    id: "stem".into(),
                    points: vec![
                        DVec2::new(-2.5e-30, 0.05),
                        DVec2::new(2.5e-30 + 5e-45, 0.075),
                    ],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
                InternalLine {
                    id: "base".into(),
                    points: vec![DVec2::new(-0.10, 0.05), DVec2::new(-2.5e-30, 0.05)],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
                InternalLine {
                    id: "stub".into(),
                    points: vec![DVec2::new(0.002, 0.0625), DVec2::new(0.10, 0.0625)],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
            ],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        assert_eq!(poly.domain_validation_kind().unwrap(), "arranged");
        let built = poly
            .build(&mat)
            .expect("Probe A1-e-30 must recover via underflow mitigation and build cleanly");
        assert!(
            built.boundaries["stem"].len() > 2,
            "Probe A1-e-30 encroached `stem` must be split (got len {})",
            built.boundaries["stem"].len()
        );
        let q = fashioncraft::garment::meshing::quality(&built.mesh.triangles, &ms);
        assert!(
            q.min_metric_angle_degrees >= 24.9,
            "Probe A1-e-30 left sub-25° triangle inside cloth: {:.4}°",
            q.min_metric_angle_degrees
        );
        assert!(
            q.max_metric_triangle_area <= 3.0_f64.sqrt() / 4.0 * (1.0 + 1e-6),
            "Probe A1-e-30 exceeded max metric area: {}",
            q.max_metric_triangle_area
        );
        let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
        let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
        OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
            .expect("Probe A1-e-30 OGC validation must succeed");
    }

    // 2. Probe A1-e-44: sub-MIN_ALLOWED_VALUE input vertices return a clean meshing error.
    {
        let poly = PolygonPattern {
            points: vec![
                DVec2::new(-0.15, 0.0),
                DVec2::new(0.15, 0.0),
                DVec2::new(0.15, 0.15),
                DVec2::new(-0.15, 0.15),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(ms.clone()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![
                InternalLine {
                    id: "stem".into(),
                    points: vec![DVec2::new(-2.5e-44, 0.05), DVec2::new(2.5e-44, 0.075)],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
                InternalLine {
                    id: "base".into(),
                    points: vec![DVec2::new(-0.10, 0.05), DVec2::new(-2.5e-44, 0.05)],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
            ],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        assert!(
            poly.build(&mat).is_err(),
            "Probe A1-e-44 must return a clean error rather than panicking"
        );
    }

    // 3. Probe B: 40-angle reflex-dent `1e-15..5e-15` sweep without acute corners.
    for idx in 0..40usize {
        let theta = (1.3 + 4.37 * (idx as f64)).to_radians();
        let (s, c) = theta.sin_cos();
        let dir = DVec2::new(c, s);
        let in_n = DVec2::new(-s, c);
        let dent = (1.0 + (idx % 5) as f64) * 1e-15;
        let a = DVec2::ZERO;
        let d_pt = dir * 0.15 + in_n * dent; // shallow inward reflex dent (~1e-15..5e-15 m)
        let b = dir * 0.30;
        let p2 = b + in_n * 0.30;
        let p3 = a + in_n * 0.30;

        let mid_l = a + in_n * 0.15;
        let mid_r = b + in_n * 0.15;
        let encroacher_a = dir * 0.15 + in_n * 0.004;
        let encroacher_b = dir * 0.15 + in_n * 0.15;

        let poly = PolygonPattern {
            points: vec![a, d_pt, b, p2, p3],
            edges: vec![
                "bot_l".into(),
                "bot_r".into(),
                "right".into(),
                "top".into(),
                "left".into(),
            ],
            subdivisions: 0,
            meshing: Some(ms.clone()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![
                InternalLine {
                    id: "horiz".into(),
                    points: vec![mid_l, mid_r],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
                InternalLine {
                    id: "encroach".into(),
                    points: vec![encroacher_a, encroacher_b],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: None,
                },
            ],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        assert_eq!(poly.domain_validation_kind().unwrap(), "arranged");
        let built = poly
            .build(&mat)
            .unwrap_or_else(|e| panic!("Probe B idx={idx} (dent={dent:.1e}) failed: {e}"));
        let q = fashioncraft::garment::meshing::quality(&built.mesh.triangles, &ms);
        assert!(
            q.min_metric_angle_degrees >= 24.9,
            "Probe B idx={idx} (dent={dent:.1e}) dropped below 25°: {:.4}°",
            q.min_metric_angle_degrees
        );
        assert!(
            q.max_metric_triangle_area <= 3.0_f64.sqrt() / 4.0 * (1.0 + 1e-6),
            "Probe B idx={idx} exceeded max metric area: {}",
            q.max_metric_triangle_area
        );
        let x: Vec<DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
        let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
        OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
            .unwrap_or_else(|e| panic!("Probe B idx={idx} OGC failed: {e}"));
    }
}

#[test]
fn b3d_medium3_audit_parity_suppressed_unzipped_and_deactivated_seams() {
    let ms = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };

    let build_1a = || {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_rescue = rect_poly_std(0.20, 0.20, ms.clone());
        p_rescue.lines.push(iline(
            "l1",
            &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
            false,
        ));
        p_rescue
            .lines
            .push(iline("l2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
        let mut p_mate2 = rect_poly_std(0.20, 0.20, ms.clone());
        p_mate2
            .lines
            .push(iline("mate2", &[(0.10, 0.1000005), (0.10, 0.15)], false));
        t.panels.push(poly_panel(
            "p_rescue",
            &fabric,
            0.20,
            0.20,
            p_rescue,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.panels.push(poly_panel(
            "p_mate2",
            &fabric,
            0.20,
            0.20,
            p_mate2,
            DVec3::new(0.25, 0.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s_l2".into(),
            a: edge_ref("p_rescue", "l2", [0.0, 1.0], false),
            b: edge_ref("p_mate2", "mate2", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            stiffness: 10_000.0,
            allow_ease: false,
            notches: vec![],
        });
        t
    };

    // Baseline active 1A: Pass-2 retry (`jv == 0`), equal lengths (`0.0499995` m each).
    let active_1a = build_1a();
    let active_compiled = active_1a.compile().expect("active 1A compiles via Pass 2");
    assert!(active_compiled.junction_vertices.is_empty());
    let active_report = audit::report(&active_1a).expect("active 1A audit Ok");
    assert!(active_report.valid);
    let legacy_l2_len = active_report.seams[0].lengths_m.unwrap()[0];

    // 1. Reproducer 1A with SeamZipper { closed: 0.0 } -> compile keeps Pass 1 (`jv == 1`),
    // audit must also return valid == true on Pass 1 without triggering Pass-2 retry differently.
    {
        let mut t = build_1a();
        t.seam_zippers.insert(
            "s_l2".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.01,
            },
        );
        let compiled = t.compile().expect("1A closed=0.0 compiles on Pass 1");
        assert_eq!(compiled.junction_vertices.len(), 1);
        let report = audit::report(&t).expect("1A closed=0.0 audit Ok");
        assert!(
            report.valid,
            "1A closed=0.0 audit.valid must match compile().is_ok(): {:?}",
            report.seams
        );
        let pass1_l2_len = report.seams[0].lengths_m.unwrap()[0];
        assert!(
            (pass1_l2_len - legacy_l2_len).abs() > 1e-7,
            "1A closed=0.0 audit must stay on Pass-1 arranged mesh (got {pass1_l2_len} vs legacy {legacy_l2_len})"
        );
    }

    // 2. Reproducer 1A with SeamZipper { closed: 0.01 } -> active seam triggers Pass 2 (`jv == 0`).
    {
        let mut t = build_1a();
        t.seam_zippers.insert(
            "s_l2".into(),
            SeamZipper {
                closed: 0.01,
                width_m: 0.01,
            },
        );
        let compiled = t.compile().expect("1A closed=0.01 compiles via Pass 2");
        assert!(compiled.junction_vertices.is_empty());
        let report = audit::report(&t).expect("1A closed=0.01 audit Ok");
        assert!(report.valid);
        let got_l2_len = report.seams[0].lengths_m.unwrap()[0];
        assert!(
            (got_l2_len - legacy_l2_len).abs() < 1e-12,
            "1A closed=0.01 audit must retry Pass 2 matching compile"
        );
    }

    // 3. Reproducer 1A with s_l2 in inactive_seams -> Pass 1 (`jv == 1`) in both compile and audit.
    {
        let mut t = build_1a();
        t.inactive_seams.insert("s_l2".into());
        let compiled = t.compile().expect("1A inactive compiles on Pass 1");
        assert_eq!(compiled.junction_vertices.len(), 1);
        let report = audit::report(&t).expect("1A inactive audit Ok");
        assert!(
            report.valid,
            "1A inactive audit.valid must match compile().is_ok(): {:?}",
            report.seams
        );
        let pass1_l2_len = report.seams[0].lengths_m.unwrap()[0];
        assert!(
            (pass1_l2_len - legacy_l2_len).abs() > 1e-7,
            "1A inactive audit must stay on Pass-1 arranged mesh"
        );
    }

    // 4. Reproducer 1A with p_mate2 deactivated (sewing: true) -> Pass 1 (`jv == 1`) in both.
    {
        let mut geom = build_1a();
        geom.seams.clear();
        let geom_compiled = geom.compile().unwrap();
        let (deact, _) = authoring::prepare_deactivate_edit(
            &geom,
            &geom_compiled,
            &geom_compiled.initial_state,
            &["p_mate2".to_string()],
            true,
            true,
        )
        .unwrap();
        let mut t = build_1a();
        t.deactivated_panels = deact.template.deactivated_panels;
        let compiled = t
            .compile()
            .expect("1A deactivated(sewing=true) compiles on Pass 1");
        assert_eq!(compiled.junction_vertices.len(), 1);
        let report = audit::report(&t).expect("1A deactivated(sewing=true) audit Ok");
        assert!(
            report.valid,
            "1A deactivated(sewing=true) audit.valid must match compile().is_ok(): {:?}",
            report.seams
        );
        let pass1_l2_len = report.seams[0].lengths_m.unwrap()[0];
        assert!(
            (pass1_l2_len - legacy_l2_len).abs() > 1e-7,
            "1A deactivated(sewing=true) audit must stay on Pass-1 arranged mesh"
        );
    }

    // 5. Reproducer 1A with p_mate2 deactivated (sewing: false) -> seam stays active -> Pass 2 (`jv == 0`).
    {
        let mut geom = build_1a();
        geom.seams.clear();
        let geom_compiled = geom.compile().unwrap();
        let (deact, _) = authoring::prepare_deactivate_edit(
            &geom,
            &geom_compiled,
            &geom_compiled.initial_state,
            &["p_mate2".to_string()],
            true,
            false,
        )
        .unwrap();
        let mut t = build_1a();
        t.deactivated_panels = deact.template.deactivated_panels;
        let compiled = t
            .compile()
            .expect("1A deactivated(sewing=false) retries Pass 2");
        assert!(compiled.junction_vertices.is_empty());
        let report = audit::report(&t).expect("1A deactivated(sewing=false) audit Ok");
        assert!(report.valid);
        let got_l2_len = report.seams[0].lengths_m.unwrap()[0];
        assert!(
            (got_l2_len - legacy_l2_len).abs() < 1e-12,
            "1A deactivated(sewing=false) audit must retry Pass 2 matching compile"
        );
    }

    // 6. Reproducer 1B with SeamZipper { closed: 0.0 } on s2 -> ownership still active, so both
    // compile and audit retry Pass 2 (`jv == 0`, valid == true).
    // 7. Reproducer 1B with s2 in inactive_seams -> ownership suppressed, so both compile and
    // audit stay on Pass 1 (`jv == 1`, valid == true, inactive_overlapping_ownership warning).
    let build_1b = || {
        let mut t = base_v2_template();
        let fabric = t.fabrics[0].id.clone();
        let mut p_rescue = rect_poly_std(0.20, 0.20, ms.clone());
        p_rescue.lines.push(iline(
            "l1",
            &[(0.05, 0.10), (0.10, 0.10), (0.1000012, 0.10), (0.15, 0.10)],
            false,
        ));
        p_rescue.lines.push(iline(
            "l2",
            &[(0.10, 0.1000005), (0.1000012, 0.1000005), (0.1000012, 0.15)],
            false,
        ));
        let mut q_poly = rect_poly_std(
            0.20,
            0.20,
            MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            },
        );
        q_poly.edges = vec!["bottom".into(), "right".into(), "top".into(), "left".into()];
        t.panels.push(poly_panel(
            "p_rescue",
            &fabric,
            0.20,
            0.20,
            p_rescue,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t.panels.push(poly_panel(
            "Q",
            &fabric,
            0.20,
            0.20,
            q_poly,
            DVec3::new(0.25, 0.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s1".into(),
            a: edge_ref("p_rescue", "l1", [0.0, 1.0], false),
            b: edge_ref("Q", "top", [0.0, 0.5], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            stiffness: 10_000.0,
            allow_ease: true,
            notches: vec![],
        });
        t.seams.push(SeamSpec {
            id: "s2".into(),
            a: edge_ref("p_rescue", "l2", [0.0, 1.0], false),
            b: edge_ref("Q", "top", [0.5, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            stiffness: 10_000.0,
            allow_ease: true,
            notches: vec![],
        });
        t
    };
    {
        let mut t = build_1b();
        t.seam_zippers.insert(
            "s2".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.01,
            },
        );
        let compiled = t.compile().expect("1B closed=0.0 compiles via Pass 2");
        assert!(compiled.junction_vertices.is_empty());
        let report = audit::report(&t).expect("1B closed=0.0 audit Ok");
        assert!(report.valid);
    }
    {
        let mut t = build_1b();
        t.inactive_seams.insert("s2".into());
        let compiled = t.compile().expect("1B inactive s2 compiles on Pass 1");
        assert!(!compiled.junction_vertices.is_empty());
        let report = audit::report(&t).expect("1B inactive s2 audit Ok");
        assert!(report.valid);
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.code == "inactive_overlapping_ownership"),
            "1B inactive s2 on Pass-1 arranged mesh must warn about inactive_overlapping_ownership"
        );
    }
}
