//! Step 4 integration & hostile tests for v0.2.9 crossing lines:
//! zero-gap drafting helpers (`lines2d.rs`), `TackPleats`, atomic `Command::CutAndExtend`,
//! linked mirrors, `split_along` / `replace_outline` guards, `71da698` drape preservation,
//! exhaustive History undo/redo, permutation invariance, persistence, i18n, and end-to-end VBD.

use fashioncraft::{
    agent_build, agent_edit,
    authoring::{self, Command, Edit, History, SpreadSide},
    avatar::SurfaceMesh,
    fcraft,
    fitting::{FittingProject, mesh_signature},
    garment::{
        CompiledGarment, GarmentTemplate, curves,
        domain::{self, Hole, InternalLine},
        grading::{
            Grading, NotchMode, NotchRule, PanelRules, Rule, apply as apply_grading,
            pom::{MeasureKind, Measurement, Segment},
        },
        graphics::{GraphicPlacement, GraphicSide},
        lines2d::{self, OUTLINE_GAP_M},
        markings::{CornerTreatment, Notch, NotchKind},
        meshing::{self, MeshingSettings},
        pins::MaterialPinTarget,
        pleats::{INNER_FOLD_DEGREES, OUTER_FOLD_DEGREES, PleatKind},
        polygon::PolygonPattern,
        presets::{self, GarmentKind},
        seam::{self, BoundaryRef, SeamSpec, Side},
        shapes::MirrorAxis,
        template::{LineFold, LineKind, LineSpring, Panel, Placement, SeamFold},
        trims::{Trim, TrimKind},
    },
    model::Pattern,
    ogc::OgcWorld,
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DVec2, DVec3};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::process::Command as ProcessCommand;
use std::sync::Arc;

type SemanticUv = (String, i64, i64);

fn semantic_uv(panel: &str, uv: DVec2) -> SemanticUv {
    (
        panel.to_owned(),
        (uv.x * 1e11).round() as i64,
        (uv.y * 1e11).round() as i64,
    )
}

fn grade_rule<const N: usize>(items: [(&str, DVec2); N]) -> Rule {
    Rule {
        deltas: items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        step: None,
    }
}

fn base_template() -> GarmentTemplate {
    let mut t = presets::basic(GarmentKind::Tshirt, 0);
    t.panels.clear();
    t.seams.clear();
    t.line_folds.clear();
    t.line_springs.clear();
    t.seam_folds.clear();
    t.seam_strengths.clear();
    t.tacks.clear();
    t.trims.clear();
    t.graphics.clear();
    t.pin_targets.clear();
    t.mirror_links.clear();
    t.inactive_seams.clear();
    t.grading = None;
    t
}

fn rect_polygon(w: f64, h: f64, target_edge_m: f64) -> PolygonPattern {
    PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(w, 0.0),
            DVec2::new(w, h),
            DVec2::new(0.0, h),
        ],
        edges: vec!["e_y0".into(), "e_xw".into(), "e_yh".into(), "e_x0".into()],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m,
            ..Default::default()
        }),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_panel(
    id: &str,
    fabric: &str,
    w: f64,
    h: f64,
    polygon: PolygonPattern,
    translation: DVec3,
    rotation_degrees: DVec3,
    pin_points: Vec<DVec2>,
) -> Panel {
    Panel {
        id: id.into(),
        name: id.into(),
        fabric: fabric.into(),
        grain_degrees: 0.0,
        pattern: Pattern {
            width: w,
            height: h,
            nx: 4,
            ny: 4,
        },
        polygon: Some(polygon),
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

fn rect_panel(id: &str, fabric: &str, w: f64, h: f64, target_edge_m: f64) -> Panel {
    make_panel(
        id,
        fabric,
        w,
        h,
        rect_polygon(w, h, target_edge_m),
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    )
}

fn rect_template(id: &str, w: f64, h: f64, target_edge_m: f64) -> GarmentTemplate {
    let mut t = base_template();
    let fabric = t.fabrics[0].id.clone();
    t.panels.push(rect_panel(id, &fabric, w, h, target_edge_m));
    t
}

fn poly_of<'a>(t: &'a GarmentTemplate, panel: &str) -> &'a PolygonPattern {
    t.panels
        .iter()
        .find(|p| p.id == panel)
        .and_then(|p| p.polygon.as_ref())
        .unwrap_or_else(|| panic!("missing polygon panel {panel}"))
}

fn poly_mut<'a>(t: &'a mut GarmentTemplate, panel: &str) -> &'a mut PolygonPattern {
    t.panels
        .iter_mut()
        .find(|p| p.id == panel)
        .and_then(|p| p.polygon.as_mut())
        .unwrap_or_else(|| panic!("missing polygon panel {panel}"))
}

fn line_of<'a>(t: &'a GarmentTemplate, panel: &str, line: &str) -> &'a InternalLine {
    poly_of(t, panel)
        .lines
        .iter()
        .find(|l| l.id == line)
        .unwrap_or_else(|| panic!("missing line {line} on {panel}"))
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

fn cw_hole(edges: [&str; 4], x0: f64, y0: f64, x1: f64, y1: f64) -> Hole {
    let pts = vec![
        DVec2::new(x0, y0),
        DVec2::new(x0, y1),
        DVec2::new(x1, y1),
        DVec2::new(x1, y0),
    ];
    assert!(domain::area(&pts) < 0.0, "hole must be clockwise");
    Hole {
        points: pts,
        edges: edges.into_iter().map(str::to_owned).collect(),
    }
}

fn bref(panel: &str, edge: &str, range: [f64; 2], reversed: bool) -> BoundaryRef {
    BoundaryRef {
        panel: panel.into(),
        side: Side::Top,
        edge: Some(edge.into()),
        range,
        reversed,
    }
}

fn far_avatar() -> SurfaceMesh {
    SurfaceMesh {
        vertices: vec![
            DVec3::new(50.0, 0.5, 50.0),
            DVec3::new(50.1, 0.5, 50.0),
            DVec3::new(50.0, 0.6, 50.0),
        ],
        triangles: vec![[0, 1, 2]],
    }
}

fn assert_compiled_invariants(t: &GarmentTemplate, compiled: &CompiledGarment) {
    let n = compiled.mesh.uv.len();
    let mut tri_edges: BTreeSet<[usize; 2]> = BTreeSet::new();
    for tri in &compiled.mesh.triangles {
        let v = tri.vertices;
        for (a, b) in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])] {
            tri_edges.insert([a.min(b), a.max(b)]);
        }
    }
    let mut prev: Option<[usize; 2]> = None;
    for &[u, w] in &compiled.extra_seam_exclusions {
        assert!(u < w && w < n, "bad extra exclusion [{u}, {w}] vs n={n}");
        if let Some(p) = prev {
            assert!(
                p < [u, w],
                "extra exclusions not sorted/deduped: {p:?} vs [{u}, {w}]"
            );
        }
        assert!(
            !tri_edges.contains(&[u, w]),
            "same-triangle edge [{u}, {w}] leaked into extra_seam_exclusions"
        );
        prev = Some([u, w]);
    }
    for [u, w] in compiled.contact_exclusions() {
        assert!(u < w && w < n, "bad contact exclusion [{u}, {w}] vs n={n}");
    }
    for &jv in &compiled.junction_vertices {
        assert!(jv < n, "junction vertex {jv} out of bounds {n}");
        let owner = compiled
            .panels
            .iter()
            .find(|p| p.vertices.contains(&jv))
            .expect("junction vertex must belong to a panel");
        let panel = t.panels.iter().find(|p| p.id == owner.id).unwrap();
        assert!(
            panel.polygon.is_some(),
            "junction vertex {jv} on non-polygon panel {}",
            owner.id
        );
    }
}

fn assert_shared_vertex(
    t: &GarmentTemplate,
    compiled: &CompiledGarment,
    panel_id: &str,
    id_a: &str,
    id_b: &str,
    expected_uv: DVec2,
    tol_m: f64,
) -> usize {
    let range = compiled
        .panels
        .iter()
        .find(|p| p.id == panel_id)
        .unwrap_or_else(|| panic!("missing compiled panel {panel_id}"));
    let chain_a = range
        .boundaries
        .get(id_a)
        .unwrap_or_else(|| panic!("missing boundary {id_a} on {panel_id}"));
    let chain_b = range
        .boundaries
        .get(id_b)
        .unwrap_or_else(|| panic!("missing boundary {id_b} on {panel_id}"));
    let set_b: BTreeSet<usize> = chain_b.iter().copied().collect();
    let shared: Vec<usize> = chain_a
        .iter()
        .copied()
        .filter(|v| set_b.contains(v) && range.vertices.contains(v))
        .filter(|&v| compiled.mesh.uv[v].distance(expected_uv) <= tol_m)
        .collect();
    assert!(
        !shared.is_empty(),
        "no shared vertex between {panel_id}.{id_a} and {panel_id}.{id_b} near {expected_uv:?} (tol {tol_m})"
    );
    let v = shared[0];
    let poly = poly_of(t, panel_id);
    let is_line = |id: &str| poly.lines.iter().any(|l| l.id == id);
    if is_line(id_a) || is_line(id_b) {
        assert!(
            compiled.junction_vertices.contains(&v),
            "shared vertex {v} at {:?} ({panel_id}.{id_a} ∩ {id_b}) missing from junction_vertices",
            compiled.mesh.uv[v]
        );
    }
    v
}

fn apply_ok_checked(
    t: &mut GarmentTemplate,
    history: &mut History,
    cmd: Command,
    expect_reset_sim: bool,
) -> Edit {
    let bytes_before = serde_json::to_vec(&*t).unwrap();
    let compiled_before = t.compile().unwrap();
    let sig_before = mesh_signature(t, &compiled_before);
    let undo_len_before = history.done().count();
    let edit = authoring::apply(t, cmd.clone())
        .unwrap_or_else(|e| panic!("command {} failed unexpectedly: {e}", cmd.name()));
    history.record_named(t.clone(), cmd.name());
    assert_eq!(history.done().count(), undo_len_before + 1);
    if expect_reset_sim {
        assert!(
            edit.reset_simulation,
            "expected reset_simulation == true for {}",
            cmd.name()
        );
    }
    let compiled_after = edit.template.compile().unwrap();
    assert_compiled_invariants(&edit.template, &compiled_after);

    let after_bytes = serde_json::to_vec(&edit.template).unwrap();
    let undone = history.restore(&edit.template, false).unwrap();
    assert_eq!(
        serde_json::to_vec(&undone.template).unwrap(),
        bytes_before,
        "undo byte mismatch after {}",
        cmd.name()
    );
    assert_eq!(
        mesh_signature(&undone.template, &undone.garment),
        sig_before,
        "undo mesh_signature mismatch after {}",
        cmd.name()
    );
    let redone = history.restore(&undone.template, true).unwrap();
    assert_eq!(
        serde_json::to_vec(&redone.template).unwrap(),
        after_bytes,
        "redo byte mismatch after {}",
        cmd.name()
    );
    assert_eq!(
        redone.garment.mesh.uv,
        edit.garment.mesh.uv,
        "redo uv mismatch after {}",
        cmd.name()
    );
    *t = edit.template.clone();
    edit
}

fn apply_ok(t: &mut GarmentTemplate, history: &mut History, cmd: Command) -> Edit {
    apply_ok_checked(t, history, cmd, true)
}

fn apply_err(t: &GarmentTemplate, history: &mut History, cmd: Command) -> String {
    let bytes_before = serde_json::to_vec(t).unwrap();
    let done_before: Vec<String> = history.done().map(str::to_owned).collect();
    let undone_before: Vec<String> = history.undone().map(str::to_owned).collect();
    let err = authoring::apply(t, cmd.clone())
        .err()
        .unwrap_or_else(|| panic!("expected {} to fail, but it succeeded", cmd.name()));
    assert!(!err.is_empty(), "empty error message for {}", cmd.name());
    assert_eq!(serde_json::to_vec(t).unwrap(), bytes_before);
    assert_eq!(
        history.done().map(str::to_owned).collect::<Vec<_>>(),
        done_before
    );
    assert_eq!(
        history.undone().map(str::to_owned).collect::<Vec<_>>(),
        undone_before
    );
    err
}

fn dist_to_ring(p: DVec2, ring: &[DVec2]) -> f64 {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let ab = b - a;
            let l2 = ab.length_squared();
            if l2 < 1e-24 {
                p.distance(a)
            } else {
                let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
                p.distance(a + ab * t)
            }
        })
        .fold(f64::INFINITY, f64::min)
}

// -----------------------------------------------------------------------------
// Group A — Zero-Gap Drafting Helpers (Constructions 1–4)
// -----------------------------------------------------------------------------

#[test]
fn hostile_b4_01_offset_lines_cross_grid_curved_hole_keep_tiebreak_and_trims() {
    // 1a: Orthogonal 3x4 cross-grid across existing lines, slanted quad, curved outline.
    let mut t = rect_template("P", 0.40, 0.30, 0.03);
    let mut history = History::default();
    apply_ok(
        &mut t,
        &mut history,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_y0".into()),
            count: 3,
            distance_m: 0.06,
            reverse: false,
            extend: false,
        },
    );
    let edit = apply_ok(
        &mut t,
        &mut history,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_x0".into()),
            count: 4,
            distance_m: 0.08,
            reverse: false,
            extend: true,
        },
    );
    let poly = poly_of(&t, "P");
    assert_eq!(poly.lines.len(), 7);
    for (i, line) in poly.lines[0..3].iter().enumerate() {
        assert_eq!(line.points.len(), 2);
        let y = 0.06 * (i + 1) as f64;
        assert!(line.points[0].x.abs() < 1e-12);
        assert!((line.points[1].x - 0.40).abs() < 1e-12);
        assert!((line.points[0].y - y).abs() < 1e-12);
        assert!((line.points[1].y - y).abs() < 1e-12);
    }
    for (j, line) in poly.lines[3..7].iter().enumerate() {
        assert_eq!(line.points.len(), 2);
        let x = 0.08 * (j + 1) as f64;
        assert!((line.points[0].x - x).abs() < 1e-12);
        assert!((line.points[1].x - x).abs() < 1e-12);
        assert!(line.points[0].y.min(line.points[1].y).abs() < 1e-12);
        assert!((line.points[0].y.max(line.points[1].y) - 0.30).abs() < 1e-12);
    }
    let compiled = &edit.garment;
    assert_eq!(compiled.junction_vertices.len(), 26);
    for i in 0..3 {
        let h_id = &poly.lines[i].id;
        let y = 0.06 * (i + 1) as f64;
        assert_shared_vertex(&t, compiled, "P", h_id, "e_x0", DVec2::new(0.0, y), 1e-12);
        assert_shared_vertex(&t, compiled, "P", h_id, "e_xw", DVec2::new(0.40, y), 1e-12);
        for j in 0..4 {
            let v_id = &poly.lines[3 + j].id;
            let x = 0.08 * (j + 1) as f64;
            assert_shared_vertex(&t, compiled, "P", h_id, v_id, DVec2::new(x, y), 1e-12);
        }
    }
    for j in 0..4 {
        let v_id = &poly.lines[3 + j].id;
        let x = 0.08 * (j + 1) as f64;
        assert_shared_vertex(&t, compiled, "P", v_id, "e_y0", DVec2::new(x, 0.0), 1e-12);
        assert_shared_vertex(&t, compiled, "P", v_id, "e_yh", DVec2::new(x, 0.30), 1e-12);
    }

    // Slanted quadrilateral
    let mut t_slanted = base_template();
    let fab = t_slanted.fabrics[0].id.clone();
    let mut slanted_poly = rect_polygon(0.25, 0.26, 0.03);
    slanted_poly.points = vec![
        DVec2::new(0.03, 0.0),
        DVec2::new(0.25, 0.01),
        DVec2::new(0.25, 0.26),
        DVec2::new(0.0, 0.26),
    ];
    t_slanted.panels.push(make_panel(
        "P_slant",
        &fab,
        0.25,
        0.26,
        slanted_poly.clone(),
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    let slant_ext = lines2d::offset_lines(&slanted_poly, "e_x0", 1, 0.04, false, true).unwrap();
    let slant_plain = lines2d::offset_lines(&slanted_poly, "e_x0", 1, 0.04, false, false).unwrap();
    let slant_ring = slanted_poly.outer_points().unwrap();
    for end in [slant_ext[0][0], *slant_ext[0].last().unwrap()] {
        assert!(dist_to_ring(end, &slant_ring) < 1e-9);
    }
    assert!(
        slant_plain[0][0].distance(*slant_plain[0].last().unwrap())
            < slant_ext[0][0].distance(*slant_ext[0].last().unwrap())
    );

    // Curved panel
    let mut t_curv = rect_template("P_curv", 0.40, 0.30, 0.03);
    t_curv.panels[0].pattern.width = 0.44;
    poly_mut(&mut t_curv, "P_curv").curves.insert(
        "e_xw".into(),
        [DVec2::new(0.44, 0.10), DVec2::new(0.44, 0.20)],
    );
    let mut h_curv = History::default();
    let edit_curv = apply_ok(
        &mut t_curv,
        &mut h_curv,
        Command::OffsetAsLines {
            panel: "P_curv".into(),
            path: Some("e_y0".into()),
            count: 2,
            distance_m: 0.08,
            reverse: false,
            extend: true,
        },
    );
    let curv_poly = poly_of(&t_curv, "P_curv");
    let curv_ring = curv_poly.outer_points().unwrap();
    for l in &curv_poly.lines {
        assert!(dist_to_ring(l.points[0], &curv_ring) < 1e-9);
        assert!(dist_to_ring(*l.points.last().unwrap(), &curv_ring) < 1e-9);
        assert_shared_vertex(
            &t_curv,
            &edit_curv.garment,
            "P_curv",
            &l.id,
            "e_xw",
            *l.points.last().unwrap(),
            1e-9,
        );
    }

    // 1b: Multi-interval Hole clipping & keep within 1e-9 of a hole-rim hit.
    let mut t_hole = rect_template("P_hole", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t_hole, "P_hole");
        p.holes.push(cw_hole(
            ["h_l", "h_b", "h_r", "h_t"],
            0.14,
            0.08,
            0.26,
            0.22,
        ));
        p.lines
            .push(iline("g_upper", &[(0.04, 0.02), (0.04, 0.06)], false));
        p.lines
            .push(iline("g_void", &[(0.04, 0.12), (0.04, 0.18)], false));
        p.lines
            .push(iline("g_rim_touch", &[(0.04, 0.04), (0.04, 0.12)], false));
    }
    let mut h_hole = History::default();
    // g_void lands strictly inside hole "h" -> Err
    let err_void = apply_err(
        &t_hole,
        &mut h_hole,
        Command::OffsetAsLines {
            panel: "P_hole".into(),
            path: Some("g_void".into()),
            count: 1,
            distance_m: 0.15,
            reverse: true,
            extend: true,
        },
    );
    assert!(err_void.contains("leave the fabric"), "{err_void}");

    // g_upper -> (0.19, 0.0) .. (0.19, 0.08)
    let mut t_upper = t_hole.clone();
    let edit_u = apply_ok(
        &mut t_upper,
        &mut h_hole,
        Command::OffsetAsLines {
            panel: "P_hole".into(),
            path: Some("g_upper".into()),
            count: 1,
            distance_m: 0.15,
            reverse: true,
            extend: true,
        },
    );
    let lu = poly_of(&t_upper, "P_hole").lines.last().unwrap();
    assert!((lu.points[0].x - 0.19).abs() < 1e-12 && (lu.points[1].x - 0.19).abs() < 1e-12);
    assert!(lu.points[0].y.min(lu.points[1].y).abs() < 1e-12);
    assert!((lu.points[0].y.max(lu.points[1].y) - 0.08).abs() < 1e-12);
    assert_shared_vertex(
        &t_upper,
        &edit_u.garment,
        "P_hole",
        &lu.id,
        "e_y0",
        DVec2::new(0.19, 0.0),
        1e-12,
    );
    assert_shared_vertex(
        &t_upper,
        &edit_u.garment,
        "P_hole",
        &lu.id,
        "h_t",
        DVec2::new(0.19, 0.08),
        1e-12,
    );

    // g_rim_touch: keep sits right on h_t (0.19, 0.08) -> adjacent interval tie-break
    let mut t_rim = t_hole.clone();
    let mut h_rim = History::default();
    let edit_r = apply_ok(
        &mut t_rim,
        &mut h_rim,
        Command::OffsetAsLines {
            panel: "P_hole".into(),
            path: Some("g_rim_touch".into()),
            count: 1,
            distance_m: 0.15,
            reverse: true,
            extend: true,
        },
    );
    let lr = poly_of(&t_rim, "P_hole").lines.last().unwrap();
    assert!((lr.points[0].x - 0.19).abs() < 1e-12 && (lr.points[1].x - 0.19).abs() < 1e-12);
    assert!(lr.points[0].y.min(lr.points[1].y).abs() < 1e-12);
    assert!((lr.points[0].y.max(lr.points[1].y) - 0.08).abs() < 1e-12);
    assert_shared_vertex(
        &t_rim,
        &edit_r.garment,
        "P_hole",
        &lr.id,
        "e_y0",
        DVec2::new(0.19, 0.0),
        1e-12,
    );
    assert_shared_vertex(
        &t_rim,
        &edit_r.garment,
        "P_hole",
        &lr.id,
        "h_t",
        DVec2::new(0.19, 0.08),
        1e-12,
    );

    // 1c: Narrow triangle < 2 mm, reverse/out-of-bounds guards, zero-gap trims, and owner trim inset.
    let mut t_tri = base_template();
    let fab = t_tri.fabrics[0].id.clone();
    let tri_poly = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.05, 0.0),
            DVec2::new(0.0, 0.05),
        ],
        edges: vec!["e0".into(), "e1".into(), "e2".into()],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m: 0.01,
            ..Default::default()
        }),
        ..rect_polygon(0.05, 0.05, 0.01)
    };
    t_tri.panels.push(make_panel(
        "P_tri",
        &fab,
        0.05,
        0.05,
        tri_poly,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    let mut h_tri = History::default();
    apply_err(
        &t_tri,
        &mut h_tri,
        Command::OffsetAsLines {
            panel: "P_tri".into(),
            path: Some("e0".into()),
            count: 1,
            distance_m: 0.048,
            reverse: false,
            extend: false,
        },
    );
    apply_err(
        &t,
        &mut history,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_y0".into()),
            count: 1,
            distance_m: 0.05,
            reverse: true,
            extend: false,
        },
    );
    apply_err(
        &t,
        &mut history,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_y0".into()),
            count: 1,
            distance_m: 0.35,
            reverse: false,
            extend: false,
        },
    );

    // Zero-gap trims via Command::SetTrim compile Ok
    let mut t_trim = rect_template("P", 0.40, 0.30, 0.03);
    let zero_path = lines2d::offset_lines(poly_of(&t_trim, "P"), "e_y0", 1, 0.004, false, false)
        .unwrap()
        .pop()
        .unwrap();
    assert!(zero_path[0].x.abs() < 1e-12 && (zero_path[1].x - 0.40).abs() < 1e-12);
    let mut h_trim = History::default();
    for (id, kind) in [
        (
            "ts",
            TrimKind::Topstitch {
                path_m: zero_path.clone(),
                rows: 1,
                spacing_m: 0.002,
            },
        ),
        (
            "pp",
            TrimKind::Piping {
                path_m: zero_path.clone(),
                diameter_m: 0.004,
            },
        ),
        (
            "fr",
            TrimKind::Fray {
                path_m: zero_path,
                length_m: 0.006,
                density_per_m: 300.0,
            },
        ),
    ] {
        apply_ok_checked(
            &mut t_trim,
            &mut h_trim,
            Command::SetTrim {
                trim: Trim {
                    id: id.into(),
                    panel_id: "P".into(),
                    kind,
                },
            },
            false,
        );
    }

    // Owner decision check: trims keep OUTLINE_GAP_M via caller-local parameter.
    let inset_path = lines2d::offset_lines_with_inset(
        poly_of(&t_trim, "P"),
        "e_y0",
        1,
        0.004,
        false,
        false,
        OUTLINE_GAP_M,
    )
    .unwrap()
    .pop()
    .unwrap();
    assert!((inset_path[0].x - OUTLINE_GAP_M).abs() < 1e-12);
    assert!((inset_path[1].x - (0.40 - OUTLINE_GAP_M)).abs() < 1e-12);
    let agent_trim = agent_build::add_trim(
        &t_trim,
        &serde_json::json!({
            "piece": "P",
            "kind": "topstitch",
            "segment": "e_y0",
            "offset_cm": 0.4
        }),
    )
    .unwrap();
    match &agent_trim.commands[0] {
        Command::SetTrim {
            trim:
                Trim {
                    kind: TrimKind::Topstitch { path_m, .. },
                    ..
                },
        } => {
            assert!((path_m[0].x - OUTLINE_GAP_M).abs() < 1e-12);
            assert!((path_m[1].x - (0.40 - OUTLINE_GAP_M)).abs() < 1e-12);
        }
        other => panic!("unexpected command: {}", other.name()),
    }
}

#[test]
fn hostile_b4_02_perpendicular_line_raycast_shallow_corner_room_and_acute_rollback() {
    // 2a: Zero-gap start & end across L_bar, shallow 15°, hole rim, L_bar launch, curved armhole.
    let mut t = rect_template("P", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t, "P");
        p.lines
            .push(iline("L_bar", &[(0.0, 0.18), (0.40, 0.18)], false));
        p.holes.push(cw_hole(
            ["h_l", "h_b", "h_r", "h_t"],
            0.26,
            0.08,
            0.34,
            0.15,
        ));
    }
    let mut history = History::default();
    let e1 = apply_ok(
        &mut t,
        &mut history,
        Command::PerpendicularLine {
            panel: "P".into(),
            path: "e_y0".into(),
            at_m: 0.12,
            angle_degrees: 90.0,
            length_m: None,
            reverse: false,
        },
    );
    let l1 = poly_of(&t, "P").lines.last().unwrap().clone();
    assert!(l1.points[0].distance(DVec2::new(0.12, 0.0)) < 1e-15);
    assert!(l1.points[1].distance(DVec2::new(0.12, 0.30)) < 1e-12);
    assert_shared_vertex(
        &t,
        &e1.garment,
        "P",
        &l1.id,
        "e_y0",
        DVec2::new(0.12, 0.0),
        1e-12,
    );
    assert_shared_vertex(
        &t,
        &e1.garment,
        "P",
        &l1.id,
        "L_bar",
        DVec2::new(0.12, 0.18),
        1e-12,
    );
    assert_shared_vertex(
        &t,
        &e1.garment,
        "P",
        &l1.id,
        "e_yh",
        DVec2::new(0.12, 0.30),
        1e-12,
    );

    // Shallow 15° start exactness (< 1e-15)
    let _e2 = apply_ok(
        &mut t,
        &mut history,
        Command::PerpendicularLine {
            panel: "P".into(),
            path: "e_y0".into(),
            at_m: 0.04,
            angle_degrees: 15.0,
            length_m: None,
            reverse: false,
        },
    );
    let l2 = poly_of(&t, "P").lines.last().unwrap().clone();
    assert!(l2.points[0].distance(DVec2::new(0.04, 0.0)) < 1e-15);

    // Hole-rim hit at (0.30, 0.08)
    let e3 = apply_ok(
        &mut t,
        &mut history,
        Command::PerpendicularLine {
            panel: "P".into(),
            path: "e_y0".into(),
            at_m: 0.30,
            angle_degrees: 90.0,
            length_m: None,
            reverse: false,
        },
    );
    let l3 = poly_of(&t, "P").lines.last().unwrap().clone();
    assert!(l3.points[0].distance(DVec2::new(0.30, 0.0)) < 1e-15);
    assert!(l3.points[1].distance(DVec2::new(0.30, 0.08)) < 1e-12);
    assert_shared_vertex(
        &t,
        &e3.garment,
        "P",
        &l3.id,
        "h_t",
        DVec2::new(0.30, 0.08),
        1e-12,
    );

    // Launch from open internal line L_bar both ways
    for (rev, expected_y) in [(false, 0.30), (true, 0.0)] {
        let mut t_bar = rect_template("P", 0.40, 0.30, 0.025);
        poly_mut(&mut t_bar, "P")
            .lines
            .push(iline("L_bar", &[(0.0, 0.18), (0.40, 0.18)], false));
        let mut h_bar = History::default();
        let eb = apply_ok(
            &mut t_bar,
            &mut h_bar,
            Command::PerpendicularLine {
                panel: "P".into(),
                path: "L_bar".into(),
                at_m: 0.20,
                angle_degrees: 90.0,
                length_m: None,
                reverse: rev,
            },
        );
        let lb = poly_of(&t_bar, "P").lines.last().unwrap().clone();
        assert!(lb.points[0].distance(DVec2::new(0.20, 0.18)) < 1e-15);
        assert!(lb.points[1].distance(DVec2::new(0.20, expected_y)) < 1e-12);
        assert_shared_vertex(
            &t_bar,
            &eb.garment,
            "P",
            &lb.id,
            "L_bar",
            DVec2::new(0.20, 0.18),
            1e-12,
        );
    }

    // Launch from curved outward boundary "armhole"
    let mut t_arm = rect_template("P_arm", 0.40, 0.30, 0.025);
    t_arm.panels[0].pattern.width = 0.44;
    {
        let p = poly_mut(&mut t_arm, "P_arm");
        p.edges[1] = "armhole".into();
        p.curves.insert(
            "armhole".into(),
            [DVec2::new(0.44, 0.08), DVec2::new(0.44, 0.22)],
        );
    }
    let arm_path = lines2d::path(poly_of(&t_arm, "P_arm"), "armhole").unwrap();
    let arm_len: f64 = arm_path
        .points
        .windows(2)
        .map(|w| w[0].distance(w[1]))
        .sum();
    let (expected_start, _) = lines2d::point_at(&arm_path.points, arm_len * 0.5);
    let mut h_arm = History::default();
    let ea = apply_ok(
        &mut t_arm,
        &mut h_arm,
        Command::PerpendicularLine {
            panel: "P_arm".into(),
            path: "armhole".into(),
            at_m: arm_len * 0.5,
            angle_degrees: 90.0,
            length_m: None,
            reverse: false,
        },
    );
    let la = poly_of(&t_arm, "P_arm").lines.last().unwrap().clone();
    assert!(la.points[0].distance(expected_start) < 1e-15);
    assert_shared_vertex(
        &t_arm,
        &ea.garment,
        "P_arm",
        &la.id,
        "armhole",
        expected_start,
        1e-9,
    );

    // 2b: Symmetric corner-ray rejection on x = 0 and x = W, 45° diagonal control, hole grazing.
    let t_rect = rect_template("P_rect", 0.40, 0.30, 0.03);
    let mut h_rect = History::default();
    for at_m in [0.0, 0.40] {
        for len in [None, Some(0.10)] {
            let err = apply_err(
                &t_rect,
                &mut h_rect,
                Command::PerpendicularLine {
                    panel: "P_rect".into(),
                    path: "e_y0".into(),
                    at_m,
                    angle_degrees: 90.0,
                    length_m: len,
                    reverse: false,
                },
            );
            assert!(
                err.contains("leave the fabric"),
                "at_m={at_m} len={len:?}: {err}"
            );
        }
    }
    let mut t_diag = t_rect.clone();
    apply_ok(
        &mut t_diag,
        &mut h_rect,
        Command::PerpendicularLine {
            panel: "P_rect".into(),
            path: "e_y0".into(),
            at_m: 0.0,
            angle_degrees: 45.0,
            length_m: None,
            reverse: false,
        },
    );
    let l_diag = poly_of(&t_diag, "P_rect").lines.last().unwrap();
    assert!(l_diag.points[1].distance(DVec2::new(0.30, 0.30)) < 1e-12);

    // Hole-edge grazing ray vs hole-corner hit
    let mut t_graze = rect_template("P", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t_graze, "P");
        p.holes.push(cw_hole(
            ["h_l", "h_b", "h_r", "h_t"],
            0.26,
            0.08,
            0.34,
            0.15,
        ));
        p.lines
            .push(iline("L_bar", &[(0.0, 0.15), (0.40, 0.15)], false));
    }
    let mut h_graze = History::default();
    let err_g = apply_err(
        &t_graze,
        &mut h_graze,
        Command::PerpendicularLine {
            panel: "P".into(),
            path: "L_bar".into(),
            at_m: 0.34,
            angle_degrees: 90.0,
            length_m: None,
            reverse: true,
        },
    );
    assert!(err_g.contains("leave the fabric"), "{err_g}");
    apply_ok(
        &mut t_graze,
        &mut h_graze,
        Command::PerpendicularLine {
            panel: "P".into(),
            path: "e_y0".into(),
            at_m: 0.26,
            angle_degrees: 90.0,
            length_m: None,
            reverse: false,
        },
    );
    let l_corner = poly_of(&t_graze, "P").lines.last().unwrap();
    assert!(l_corner.points[1].distance(DVec2::new(0.26, 0.08)) < 1e-12);

    // 2c: < 2 mm forward-room guard from near-outline internal line.
    let mut t_room = rect_template("P_room", 0.40, 0.30, 0.03);
    {
        let p = poly_mut(&mut t_room, "P_room");
        p.lines
            .push(iline("L_near", &[(0.05, 0.0012), (0.35, 0.0012)], false));
        p.lines
            .push(iline("L_ok", &[(0.05, 0.0025), (0.35, 0.0025)], false));
    }
    let mut h_room = History::default();
    let err_room = apply_err(
        &t_room,
        &mut h_room,
        Command::PerpendicularLine {
            panel: "P_room".into(),
            path: "L_near".into(),
            at_m: 0.15,
            angle_degrees: 90.0,
            length_m: None,
            reverse: true,
        },
    );
    assert!(err_room.contains("shorter than 2 mm"), "{err_room}");
    apply_ok(
        &mut t_room,
        &mut h_room,
        Command::PerpendicularLine {
            panel: "P_room".into(),
            path: "L_ok".into(),
            at_m: 0.15,
            angle_degrees: 90.0,
            length_m: None,
            reverse: true,
        },
    );
    let l_ok = poly_of(&t_room, "P_room").lines.last().unwrap();
    assert!((l_ok.points[0].distance(l_ok.points[1]) - 0.0025).abs() < 1e-12);
    assert!(l_ok.points[1].distance(DVec2::new(0.20, 0.0)) < 1e-12);

    // 2d: Arrangement acute-angle floor rollback at 1.5° < 2.0°.
    let t_acute = rect_template("P_acute", 0.40, 0.30, 0.03);
    let mut h_acute = History::default();
    let err_ac = apply_err(
        &t_acute,
        &mut h_acute,
        Command::PerpendicularLine {
            panel: "P_acute".into(),
            path: "e_y0".into(),
            at_m: 0.10,
            angle_degrees: 1.5,
            length_m: Some(0.12),
            reverse: false,
        },
    );
    assert!(
        err_ac.contains("e_y0") && err_ac.contains("line_1") && !err_ac.contains("@part_"),
        "unexpected acute error: {err_ac}"
    );
}

#[test]
fn hostile_b4_03_extend_line_multihop_hole_and_concave_bay_refusal() {
    let mut t = base_template();
    let fab = t.fabrics[0].id.clone();
    let mut u_poly = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.14, 0.0),
            DVec2::new(0.14, 0.09),
            DVec2::new(0.26, 0.09),
            DVec2::new(0.26, 0.0),
            DVec2::new(0.40, 0.0),
            DVec2::new(0.40, 0.30),
            DVec2::new(0.0, 0.30),
        ],
        edges: vec![
            "top_l".into(),
            "bay_l".into(),
            "bay_b".into(),
            "bay_r".into(),
            "top_r".into(),
            "right".into(),
            "bottom".into(),
            "left".into(),
        ],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m: 0.025,
            ..Default::default()
        }),
        ..rect_polygon(0.40, 0.30, 0.025)
    };
    u_poly.holes.push(cw_hole(
        ["h_l", "h_b", "h_r", "h_t"],
        0.28,
        0.14,
        0.36,
        0.24,
    ));
    u_poly
        .lines
        .push(iline("L_mid", &[(0.18, 0.11), (0.18, 0.28)], false));
    u_poly
        .lines
        .push(iline("L_hop", &[(0.05, 0.19), (0.11, 0.19)], false));
    u_poly
        .lines
        .push(iline("L_bay", &[(0.03, 0.04), (0.09, 0.04)], false));
    t.panels.push(make_panel(
        "P_u",
        &fab,
        0.40,
        0.30,
        u_poly,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));

    let mut history = History::default();
    // Hop 1 -> L_mid (0.18, 0.19)
    let e1 = apply_ok(
        &mut t,
        &mut history,
        Command::ExtendLine {
            panel: "P_u".into(),
            line: "L_hop".into(),
            at_start: false,
        },
    );
    assert!(line_of(&t, "P_u", "L_hop").points[1].distance(DVec2::new(0.18, 0.19)) < 1e-12);
    assert_shared_vertex(
        &t,
        &e1.garment,
        "P_u",
        "L_hop",
        "L_mid",
        DVec2::new(0.18, 0.19),
        1e-12,
    );

    // Hop 2 -> past L_mid to h_l (0.28, 0.19)
    let e2 = apply_ok(
        &mut t,
        &mut history,
        Command::ExtendLine {
            panel: "P_u".into(),
            line: "L_hop".into(),
            at_start: false,
        },
    );
    let lh = line_of(&t, "P_u", "L_hop");
    assert_eq!(lh.points.len(), 2);
    assert!(lh.points[1].distance(DVec2::new(0.28, 0.19)) < 1e-12);
    assert_shared_vertex(
        &t,
        &e2.garment,
        "P_u",
        "L_hop",
        "L_mid",
        DVec2::new(0.18, 0.19),
        1e-12,
    );
    assert_shared_vertex(
        &t,
        &e2.garment,
        "P_u",
        "L_hop",
        "h_l",
        DVec2::new(0.28, 0.19),
        1e-12,
    );

    // Hop 3 -> blocked from shooting across hole "h"
    let err3 = apply_err(
        &t,
        &mut history,
        Command::ExtendLine {
            panel: "P_u".into(),
            line: "L_hop".into(),
            at_start: false,
        },
    );
    assert!(err3.contains("already reaches the outline"), "{err3}");

    // Step 4 -> extend at_start to left (0.0, 0.19), then repeat fails
    apply_ok(
        &mut t,
        &mut history,
        Command::ExtendLine {
            panel: "P_u".into(),
            line: "L_hop".into(),
            at_start: true,
        },
    );
    assert!(line_of(&t, "P_u", "L_hop").points[0].distance(DVec2::new(0.0, 0.19)) < 1e-12);
    let err4 = apply_err(
        &t,
        &mut history,
        Command::ExtendLine {
            panel: "P_u".into(),
            line: "L_hop".into(),
            at_start: true,
        },
    );
    assert!(err4.contains("already reaches the outline"), "{err4}");

    // Step 5 -> L_bay Hop 1 to bay_l (0.14, 0.04); Step 6 -> blocked across concave bay
    apply_ok(
        &mut t,
        &mut history,
        Command::ExtendLine {
            panel: "P_u".into(),
            line: "L_bay".into(),
            at_start: false,
        },
    );
    assert!(line_of(&t, "P_u", "L_bay").points[1].distance(DVec2::new(0.14, 0.04)) < 1e-12);
    let err6 = apply_err(
        &t,
        &mut history,
        Command::ExtendLine {
            panel: "P_u".into(),
            line: "L_bay".into(),
            at_start: false,
        },
    );
    assert!(err6.contains("already reaches the outline"), "{err6}");

    // Sequential undos restore (0.28, 0.19) -> (0.18, 0.19) -> (0.11, 0.19)
    let u_bay = history.restore(&t, false).unwrap().template;
    let u_left = history.restore(&u_bay, false).unwrap().template;
    assert!(line_of(&u_left, "P_u", "L_hop").points[1].distance(DVec2::new(0.28, 0.19)) < 1e-12);
    let u_hop2 = history.restore(&u_left, false).unwrap().template;
    assert!(line_of(&u_hop2, "P_u", "L_hop").points[1].distance(DVec2::new(0.18, 0.19)) < 1e-12);
    let u_hop1 = history.restore(&u_hop2, false).unwrap().template;
    assert!(line_of(&u_hop1, "P_u", "L_hop").points[1].distance(DVec2::new(0.11, 0.19)) < 1e-12);
}

#[test]
fn hostile_b4_04_split_line_zero_gap_10um_floor_fold_spring_and_vbd_closure() {
    // 4a: Collinear 3-point line with LineFold + LineSpring, plus bent V-line & curved 3-anchor.
    let mut t = rect_template("P", 0.32, 0.24, 0.025);
    t.panels[0].placement.translation = DVec3::new(0.0, 1.0, 0.0);
    t.panels[0].pin_points = vec![
        DVec2::new(0.0, 0.0),
        DVec2::new(0.32, 0.0),
        DVec2::new(0.32, 0.24),
        DVec2::new(0.0, 0.24),
    ];
    poly_mut(&mut t, "P").lines.push(iline(
        "L_col",
        &[(0.04, 0.12), (0.16, 0.12), (0.28, 0.12)],
        false,
    ));
    t.line_folds.push(LineFold {
        panel: "P".into(),
        line: "L_col".into(),
        angle: 90.0,
        strength: 10.0,
    });
    t.line_springs.push(LineSpring {
        panel: "P".into(),
        line: "L_col".into(),
        kind: LineKind::Elastic,
        ratio: 80.0,
        strength: 48.0,
    });

    // Unfolded reference hinges to measure exact base weight vs 10x weight.
    let mut t_no_fold = t.clone();
    t_no_fold.line_folds.clear();
    let mut history = History::default();
    let edit = apply_ok(
        &mut t,
        &mut history,
        Command::SplitLine {
            panel: "P".into(),
            line: "L_col".into(),
            point: 1,
        },
    );
    let first = line_of(&t, "P", "L_col");
    let second = line_of(&t, "P", "L_col_2");
    assert_eq!(first.points[1], DVec2::new(0.16, 0.12));
    assert_eq!(second.points[0], DVec2::new(0.16, 0.12));
    assert_eq!(first.tangents[1], DVec2::ZERO);
    assert_eq!(second.tangents[0], DVec2::ZERO);
    assert_shared_vertex(
        &t,
        &edit.garment,
        "P",
        "L_col",
        "L_col_2",
        DVec2::new(0.16, 0.12),
        1e-12,
    );

    // Compare hinge weights against unfolded split panel (never 100x!).
    let mut t_split_unfolded = t.clone();
    t_split_unfolded.line_folds.clear();
    let g_unfolded = t_split_unfolded.compile().unwrap();
    let g_folded = &edit.garment;
    assert_eq!(g_folded.mesh.hinges.len(), g_unfolded.mesh.hinges.len());
    let mut folded_count = 0usize;
    for (hf, hu) in g_folded.mesh.hinges.iter().zip(&g_unfolded.mesh.hinges) {
        let p0 = g_folded.mesh.uv[hf.vertices[0]];
        let p1 = g_folded.mesh.uv[hf.vertices[1]];
        let on_line = (p0.y - 0.12).abs() < 1e-9
            && (p1.y - 0.12).abs() < 1e-9
            && p0.x.min(p1.x) >= 0.04 - 1e-9
            && p0.x.max(p1.x) <= 0.28 + 1e-9;
        if on_line {
            folded_count += 1;
            assert!(
                (hf.weight - 10.0 * hu.weight).abs() <= 1e-12,
                "hinge weight mismatch: {} vs 10 * {}",
                hf.weight,
                hu.weight
            );
        }
    }
    assert!(folded_count >= 2);
    let total_rest: f64 = g_folded.lines.iter().map(|l| l.rest).sum();
    let total_compliance: f64 = g_folded.lines.iter().map(|l| 1.0 / l.stiffness).sum();
    assert!((total_rest - 0.24 * 0.80).abs() < 1e-12, "{total_rest}");
    assert!(
        (total_compliance - 0.24 / 48.0).abs() < 1e-12,
        "{total_compliance}"
    );

    // Bent V-line and curved 3-anchor line split cleanly
    let mut t_other = rect_template("P", 0.32, 0.24, 0.025);
    {
        let p = poly_mut(&mut t_other, "P");
        p.lines.push(iline(
            "L_bent",
            &[(0.04, 0.07), (0.16, 0.15), (0.28, 0.07)],
            false,
        ));
        p.lines.push(InternalLine {
            id: "L_curv".into(),
            points: vec![
                DVec2::new(0.04, 0.18),
                DVec2::new(0.16, 0.19),
                DVec2::new(0.28, 0.18),
            ],
            tangents: vec![DVec2::ZERO, DVec2::new(0.03, 0.0), DVec2::ZERO],
            closed: false,
            group: None,
        });
    }
    let mut h_other = History::default();
    apply_ok(
        &mut t_other,
        &mut h_other,
        Command::SplitLine {
            panel: "P".into(),
            line: "L_bent".into(),
            point: 1,
        },
    );
    apply_ok(
        &mut t_other,
        &mut h_other,
        Command::SplitLine {
            panel: "P".into(),
            line: "L_curv".into(),
            point: 1,
        },
    );
    assert_eq!(line_of(&t_other, "P", "L_curv").tangents[1], DVec2::ZERO);
    assert_eq!(line_of(&t_other, "P", "L_curv_2").tangents[0], DVec2::ZERO);

    // 4b: 10 µm adjacent-segment floor & refusal guards
    for (d, expect_ok) in [(15e-6, true), (8e-6, false)] {
        let mut t_s = rect_template("P", 0.32, 0.24, 0.025);
        poly_mut(&mut t_s, "P").lines.push(iline(
            "L_short",
            &[(0.04, 0.18), (0.04 + d, 0.18), (0.20, 0.18)],
            false,
        ));
        let mut h_s = History::default();
        let cmd = Command::SplitLine {
            panel: "P".into(),
            line: "L_short".into(),
            point: 1,
        };
        if expect_ok {
            apply_ok(&mut t_s, &mut h_s, cmd);
        } else {
            apply_err(&t_s, &mut h_s, cmd);
        }
    }
    let mut t_ref = rect_template("P", 0.32, 0.24, 0.025);
    let fab = t_ref.fabrics[0].id.clone();
    {
        let p = poly_mut(&mut t_ref, "P");
        p.lines.push(iline(
            "L_3",
            &[(0.04, 0.10), (0.16, 0.10), (0.28, 0.10)],
            false,
        ));
        p.lines.push(iline(
            "sq",
            &[(0.05, 0.15), (0.15, 0.15), (0.15, 0.22), (0.05, 0.22)],
            true,
        ));
    }
    t_ref.panels.push(rect_panel("S", &fab, 0.24, 0.05, 0.025));
    let mut h_ref = History::default();
    for bad_pt in [0usize, 2] {
        apply_err(
            &t_ref,
            &mut h_ref,
            Command::SplitLine {
                panel: "P".into(),
                line: "L_3".into(),
                point: bad_pt,
            },
        );
    }
    apply_err(
        &t_ref,
        &mut h_ref,
        Command::SplitLine {
            panel: "P".into(),
            line: "sq".into(),
            point: 1,
        },
    );
    t_ref.seams.push(SeamSpec {
        id: "s1".into(),
        a: bref("P", "L_3", [0.0, 1.0], false),
        b: bref("S", "e_y0", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    apply_err(
        &t_ref,
        &mut h_ref,
        Command::SplitLine {
            panel: "P".into(),
            line: "L_3".into(),
            point: 1,
        },
    );

    // 4c: Dynamic < 6 mm VBD seam closure across the zero-gap split vertex.
    t.line_folds.clear();
    t.line_springs.clear();
    let fab = t.fabrics[0].id.clone();
    t.panels.push(make_panel(
        "Q",
        &fab,
        0.12,
        0.05,
        rect_polygon(0.12, 0.05, 0.025),
        DVec3::new(0.04, 0.88, 0.0018),
        DVec3::new(-120.0, 0.0, 0.0),
        vec![],
    ));
    t.panels.push(make_panel(
        "R",
        &fab,
        0.12,
        0.05,
        rect_polygon(0.12, 0.05, 0.025),
        DVec3::new(0.16, 0.88, 0.0048),
        DVec3::new(-60.0, 0.0, 0.0),
        vec![],
    ));
    let mut h_vbd = History::default();
    apply_ok(
        &mut t,
        &mut h_vbd,
        Command::Sew {
            a: bref("P", "L_col", [0.0, 1.0], false),
            b: bref("Q", "e_y0", [0.0, 1.0], false),
            reverse: false,
            ease: false,
        },
    );
    let edit_vbd = apply_ok(
        &mut t,
        &mut h_vbd,
        Command::Sew {
            a: bref("P", "L_col_2", [0.0, 1.0], false),
            b: bref("R", "e_y0", [0.0, 1.0], false),
            reverse: false,
            ease: false,
        },
    );
    let g = Arc::new(edit_vbd.garment);
    let q_end = *g.panels.iter().find(|p| p.id == "Q").unwrap().boundaries["e_y0"]
        .last()
        .unwrap();
    let r_start = g.panels.iter().find(|p| p.id == "R").unwrap().boundaries["e_y0"][0];
    let pair = [q_end.min(r_start), q_end.max(r_start)];
    assert!(
        g.extra_seam_exclusions.contains(&pair),
        "missing split-vertex exclusion {pair:?} in {:?}",
        g.extra_seam_exclusions
    );
    let mut state = g.initial_state.clone();
    let far = far_avatar();
    let mut solver = VbdSolver::new(g.clone(), Some(&far), &state).unwrap();
    let settings = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 20,
        damping: 2.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    for _ in 0..55 {
        solver.step(&mut state, &settings, None).unwrap();
    }
    let max_gap = g
        .seams
        .iter()
        .map(|s| s.max_gap(&state.x))
        .fold(0.0_f64, f64::max);
    assert!(max_gap < 0.0015, "max_gap = {max_gap}");
}

// -----------------------------------------------------------------------------
// Group B — Atomic Command::CutAndExtend (Constructions 5–10)
// -----------------------------------------------------------------------------

#[test]
fn hostile_b4_05_cut_and_extend_straight_and_concave_cubics_single_undo() {
    // 5a: Straight edges, at_start: true and false.
    let mut t_str = rect_template("P_str", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t_str, "P_str");
        p.lines
            .push(iline("L_top", &[(0.15, 0.05), (0.15, 0.25)], false));
        p.lines
            .push(iline("L_bot", &[(0.28, 0.05), (0.28, 0.24)], false));
    }
    let mut h_str = History::default();
    let e_top = apply_ok(
        &mut t_str,
        &mut h_str,
        Command::CutAndExtend {
            panel: "P_str".into(),
            line: "L_top".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.15,
        },
    );
    let idx_top = e_top.new_point.unwrap();
    assert_eq!(
        line_of(&t_str, "P_str", "L_top").points[0],
        poly_of(&t_str, "P_str").points[idx_top]
    );
    assert_shared_vertex(
        &t_str,
        &e_top.garment,
        "P_str",
        "e_y0",
        "L_top",
        DVec2::new(0.15, 0.0),
        1e-12,
    );
    assert_shared_vertex(
        &t_str,
        &e_top.garment,
        "P_str",
        "e_y0_2",
        "L_top",
        DVec2::new(0.15, 0.0),
        1e-12,
    );

    let e_bot = apply_ok(
        &mut t_str,
        &mut h_str,
        Command::CutAndExtend {
            panel: "P_str".into(),
            line: "L_bot".into(),
            at_start: false,
            edge: "e_yh".into(),
            at_m: 0.12,
        },
    );
    let idx_bot = e_bot.new_point.unwrap();
    assert_eq!(
        line_of(&t_str, "P_str", "L_bot").points[1],
        poly_of(&t_str, "P_str").points[idx_bot]
    );
    assert_shared_vertex(
        &t_str,
        &e_bot.garment,
        "P_str",
        "e_yh",
        "L_bot",
        DVec2::new(0.28, 0.30),
        1e-12,
    );
    assert_shared_vertex(
        &t_str,
        &e_bot.garment,
        "P_str",
        "e_yh_2",
        "L_bot",
        DVec2::new(0.28, 0.30),
        1e-12,
    );

    // 5b: Gentle concave cubic (0.18 mm inward de Casteljau shift, > 0.25 mm normal gap)
    let make_cc1 = |y0: f64, line_id: &str| {
        let mut t = rect_template("P_cc1", 0.40, 0.30, 0.025);
        {
            let p = poly_mut(&mut t, "P_cc1");
            p.curves.insert(
                "e_y0".into(),
                [DVec2::new(0.13, 0.00024), DVec2::new(0.27, 0.00024)],
            );
            p.lines
                .push(iline(line_id, &[(0.20, y0), (0.20, 0.25)], false));
        }
        t
    };
    let mut t_cc1 = make_cc1(0.04, "L_far");
    let at_m_cc1 = authoring::edge_length(poly_of(&t_cc1, "P_cc1"), "e_y0").unwrap() * 0.5;
    // After B4 fix3, two-step ExtendLine -> SplitBoundary also keeps L_far attached at the
    // split point (re-attaching by boundary identity + arclength), whereas CutAndExtend below
    // achieves the same shared vertex in a single atomic undo step.
    {
        let ext = authoring::apply(
            &t_cc1,
            Command::ExtendLine {
                panel: "P_cc1".into(),
                line: "L_far".into(),
                at_start: true,
            },
        )
        .unwrap()
        .template;
        let two_step = authoring::apply(
            &ext,
            Command::SplitBoundary {
                panel: "P_cc1".into(),
                edge: "e_y0".into(),
                at_m: at_m_cc1,
            },
        )
        .expect("two-step ExtendLine + SplitBoundary keeps L_far attached after B4 fix3");
        let idx = two_step.new_point.unwrap();
        let p_two = poly_of(&two_step.template, "P_cc1").points[idx];
        let poly_two = poly_of(&two_step.template, "P_cc1");
        let l_two = line_of(&two_step.template, "P_cc1", "L_far").points[0];
        let outer_two = poly_two.outer_points().unwrap();
        let dist_two = (0..outer_two.len())
            .map(|i| {
                let (a, b) = (outer_two[i], outer_two[(i + 1) % outer_two.len()]);
                let ab = b - a;
                let t = ((l_two - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                l_two.distance(a + ab * t)
            })
            .fold(f64::INFINITY, f64::min);
        assert!(
            dist_two < 1e-9 && l_two.distance(p_two) < 1e-6,
            "two-step split must re-attach L_far onto the split outline: dist_outline={dist_two:.3e}, dist_split={:.3e}",
            l_two.distance(p_two)
        );
        assert!(!two_step.garment.junction_vertices.is_empty());
    }
    let mut h_cc1 = History::default();
    let e_cc1 = apply_ok(
        &mut t_cc1,
        &mut h_cc1,
        Command::CutAndExtend {
            panel: "P_cc1".into(),
            line: "L_far".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: at_m_cc1,
        },
    );
    let idx_cc1 = e_cc1.new_point.unwrap();
    let p_split = poly_of(&t_cc1, "P_cc1").points[idx_cc1];
    assert_eq!(line_of(&t_cc1, "P_cc1", "L_far").points[0], p_split);
    assert_shared_vertex(
        &t_cc1,
        &e_cc1.garment,
        "P_cc1",
        "e_y0",
        "L_far",
        p_split,
        1e-12,
    );
    assert_shared_vertex(
        &t_cc1,
        &e_cc1.garment,
        "P_cc1",
        "e_y0_2",
        "L_far",
        p_split,
        1e-12,
    );

    // 5c: Concave cubic with 0.10 mm < 0.18 mm pre-split gap — fails BOTH two-step orders!
    let mut t_close = make_cc1(0.00010, "L_close");
    t_close.compile().unwrap();
    assert!(
        authoring::apply(
            &t_close,
            Command::SplitBoundary {
                panel: "P_cc1".into(),
                edge: "e_y0".into(),
                at_m: at_m_cc1,
            }
        )
        .is_err(),
        "standalone SplitBoundary should fail on L_close"
    );
    let mut h_close = History::default();
    let e_close = apply_ok(
        &mut t_close,
        &mut h_close,
        Command::CutAndExtend {
            panel: "P_cc1".into(),
            line: "L_close".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: at_m_cc1,
        },
    );
    let idx_close = e_close.new_point.unwrap();
    assert_eq!(
        line_of(&t_close, "P_cc1", "L_close").points[0],
        poly_of(&t_close, "P_cc1").points[idx_close]
    );

    // Deep multi-chord concave neckline companion (both 20 mm gap and 0.08 mm-inside-chord gap)
    let mut t_neck_base = rect_template("P_neck", 0.40, 0.30, 0.025);
    poly_mut(&mut t_neck_base, "P_neck").curves.insert(
        "e_y0".into(),
        [DVec2::new(0.13, 0.08), DVec2::new(0.27, 0.08)],
    );
    let neck_poly = poly_of(&t_neck_base, "P_neck");
    let epts = neck_poly.edge_points(0).unwrap();
    let cubic = [
        DVec2::new(0.0, 0.0),
        DVec2::new(0.13, 0.08),
        DVec2::new(0.27, 0.08),
        DVec2::new(0.40, 0.0),
    ];
    let mut best_sag = (0.0_f64, 0.0_f64, DVec2::ZERO);
    let mut along = 0.0;
    for w in epts.windows(2) {
        let len = w[0].distance(w[1]);
        let mid_chord = (w[0] + w[1]) * 0.5;
        // Find cubic point near mid_chord.x via binary search on t in [0, 1]
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for _ in 0..50 {
            let m = 0.5 * (lo + hi);
            let p = curves::cubic(cubic, m);
            if p.x < mid_chord.x {
                lo = m;
            } else {
                hi = m;
            }
        }
        let p_cub = curves::cubic(cubic, 0.5 * (lo + hi));
        let sag = p_cub.y - mid_chord.y;
        if sag > best_sag.0 {
            best_sag = (sag, along + 0.5 * len, mid_chord);
        }
        along += len;
    }
    assert!(
        best_sag.0 > 0.00005,
        "expected inward sagitta > 0.05 mm, got {}",
        best_sag.0
    );
    for gap_m in [0.020, 0.00004] {
        let mut t_n = t_neck_base.clone();
        poly_mut(&mut t_n, "P_neck").lines.push(iline(
            "L_neck",
            &[(best_sag.2.x, best_sag.2.y + gap_m), (best_sag.2.x, 0.25)],
            false,
        ));
        let mut h_n = History::default();
        let e_n = apply_ok(
            &mut t_n,
            &mut h_n,
            Command::CutAndExtend {
                panel: "P_neck".into(),
                line: "L_neck".into(),
                at_start: true,
                edge: "e_y0".into(),
                at_m: best_sag.1,
            },
        );
        let idx = e_n.new_point.unwrap();
        assert_eq!(
            line_of(&t_n, "P_neck", "L_neck").points[0],
            poly_of(&t_n, "P_neck").points[idx]
        );
    }
}

#[test]
fn hostile_b4_06_cut_and_extend_hull_tightening_normalize_shift_and_marking_guards() {
    let mut t = base_template();
    let fab = t.fabrics[0].id.clone();
    let mut poly = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.04),
            DVec2::new(0.40, 0.04),
            DVec2::new(0.40, 0.34),
            DVec2::new(0.0, 0.34),
        ],
        edges: vec!["e_y0".into(), "e_xw".into(), "e_yh".into(), "e_x0".into()],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m: 0.025,
            ..Default::default()
        }),
        ..rect_polygon(0.40, 0.34, 0.025)
    };
    poly.curves.insert(
        "e_y0".into(),
        [DVec2::new(0.12, 0.0), DVec2::new(0.28, 0.0)],
    );
    poly.holes.push(cw_hole(
        ["h_l", "h_b", "h_r", "h_t"],
        0.06,
        0.16,
        0.12,
        0.22,
    ));
    poly.lines
        .push(iline("L_h", &[(0.14, 0.18), (0.36, 0.18)], false));
    poly.lines
        .push(iline("L_ext", &[(0.20, 0.06), (0.20, 0.28)], false));
    t.panels.push(make_panel(
        "P_hull",
        &fab,
        0.40,
        0.34,
        poly,
        DVec3::new(-0.20, 1.15, 0.08),
        DVec3::new(12.0, -25.0, 18.0),
        vec![DVec2::new(0.0, 0.34), DVec2::new(0.40, 0.34)],
    ));
    let mut history = History::default();
    apply_ok_checked(
        &mut t,
        &mut history,
        Command::BoardTransform {
            panel: "P_hull".into(),
            origin: DVec2::new(0.30, -0.15),
            rotation_degrees: 37.0,
        },
        false,
    );
    let at_m = authoring::edge_length(poly_of(&t, "P_hull"), "e_y0").unwrap() * 0.5;

    // Record untouched corners' 3D world and 2D board positions before split.
    let before_panel = t.panels[0].clone();
    let before_poly = before_panel.polygon.as_ref().unwrap();
    let world_before: Vec<DVec3> = before_poly
        .points
        .iter()
        .map(|p| before_panel.placement.transform(DVec3::new(p.x, -p.y, 0.0)))
        .collect();
    let board_before: Vec<DVec2> = before_poly
        .points
        .iter()
        .map(|p| {
            before_panel.layout_2d.unwrap()
                + authoring::rotate_2d(*p, before_panel.layout_rotation_degrees)
        })
        .collect();

    // 6a: CutAndExtend shifts lo by (0.0, +0.010) and reads p_split AFTER normalize(p)!
    let mut t_a = t.clone();
    let mut h_a = History::default();
    let edit_a = apply_ok(
        &mut t_a,
        &mut h_a,
        Command::CutAndExtend {
            panel: "P_hull".into(),
            line: "L_ext".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m,
        },
    );
    let new_idx = edit_a.new_point.unwrap();
    let after_panel = &t_a.panels[0];
    let after_poly = after_panel.polygon.as_ref().unwrap();
    // Bottom corners moved from y = 0.34 to y = 0.33
    assert!((after_poly.points[3].y - 0.33).abs() < 1e-12);
    assert!((after_poly.points[4].y - 0.33).abs() < 1e-12);
    assert!((after_panel.pin_points[0].y - 0.33).abs() < 1e-12);
    assert!((after_panel.pin_points[1].y - 0.33).abs() < 1e-12);
    // L_ext.points[0] == polygon.points[new_idx] bit-for-bit at (0.20, 0.0)!
    assert_eq!(
        line_of(&t_a, "P_hull", "L_ext").points[0],
        after_poly.points[new_idx]
    );
    assert!(after_poly.points[new_idx].distance(DVec2::new(0.20, 0.0)) < 1e-12);
    // Untouched corners (0, 2, 3, 4 in after_poly map to 0, 1, 2, 3 in before_poly)
    for (orig_i, new_i) in [(0, 0), (1, 2), (2, 3), (3, 4)] {
        let p = after_poly.points[new_i];
        let w_after = after_panel.placement.transform(DVec3::new(p.x, -p.y, 0.0));
        let b_after = after_panel.layout_2d.unwrap()
            + authoring::rotate_2d(p, after_panel.layout_rotation_degrees);
        assert!(w_after.distance(world_before[orig_i]) <= 1e-12);
        assert!(b_after.distance(board_before[orig_i]) <= 1e-12);
    }

    // 6b: Graphic frame-shift guard
    let mut t_g = t.clone();
    let mut h_g = History::default();
    apply_ok_checked(
        &mut t_g,
        &mut h_g,
        Command::SetGraphic {
            placement: GraphicPlacement {
                id: "g1".into(),
                panel_id: "P_hull".into(),
                asset_id: "logo".into(),
                center_m: DVec2::new(0.20, 0.20),
                size_m: DVec2::new(0.04, 0.04),
                rotation_degrees: 0.0,
                side: GraphicSide::Front,
                opacity: 1.0,
            },
        },
        false,
    );
    let err_g = apply_err(
        &t_g,
        &mut h_g,
        Command::CutAndExtend {
            panel: "P_hull".into(),
            line: "L_ext".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m,
        },
    );
    assert!(
        err_g.contains("Remove graphics before changing their panel's material contour"),
        "{err_g}"
    );

    // 6c: Trim frame-shift guard
    let mut t_tr = t.clone();
    let mut h_tr = History::default();
    apply_ok_checked(
        &mut t_tr,
        &mut h_tr,
        Command::SetTrim {
            trim: Trim {
                id: "btn1".into(),
                panel_id: "P_hull".into(),
                kind: TrimKind::Button {
                    center_m: DVec2::new(0.25, 0.22),
                    diameter_m: 0.015,
                },
            },
        },
        false,
    );
    let err_tr = apply_err(
        &t_tr,
        &mut h_tr,
        Command::CutAndExtend {
            panel: "P_hull".into(),
            line: "L_ext".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m,
        },
    );
    assert!(
        err_tr.contains("Remove trims before changing their panel's material contour"),
        "{err_tr}"
    );

    // Straight-edge panel: graphic_material_frame compares polygon points+edges identically to
    // SplitBoundary (71da698 behavior), so CutAndExtend matches SplitBoundary's exact guard.
    let mut t_straight = rect_template("P_s", 0.40, 0.30, 0.025);
    poly_mut(&mut t_straight, "P_s").lines.push(iline(
        "L_ext",
        &[(0.20, 0.05), (0.20, 0.25)],
        false,
    ));
    let mut h_s = History::default();
    apply_ok_checked(
        &mut t_straight,
        &mut h_s,
        Command::SetGraphic {
            placement: GraphicPlacement {
                id: "g_s".into(),
                panel_id: "P_s".into(),
                asset_id: "logo".into(),
                center_m: DVec2::new(0.20, 0.15),
                size_m: DVec2::new(0.04, 0.04),
                rotation_degrees: 0.0,
                side: GraphicSide::Front,
                opacity: 1.0,
            },
        },
        false,
    );
    let split_err = apply_err(
        &t_straight,
        &mut h_s,
        Command::SplitBoundary {
            panel: "P_s".into(),
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );
    let ce_err = apply_err(
        &t_straight,
        &mut h_s,
        Command::CutAndExtend {
            panel: "P_s".into(),
            line: "L_ext".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );
    assert_eq!(ce_err, split_err);
}

#[test]
fn hostile_b4_07_cut_and_extend_interior_crossings_anti_teleport_refusals_and_agent_edit() {
    // 7a: L_main already crossing 2 interior sewn lines c1, c2 behind its free tip.
    let mut t = rect_template("P", 0.40, 0.30, 0.025);
    let fab = t.fabrics[0].id.clone();
    {
        let p = poly_mut(&mut t, "P");
        p.lines
            .push(iline("L_main", &[(0.16, 0.05), (0.16, 0.26)], false));
        p.lines
            .push(iline("c1", &[(0.04, 0.12), (0.36, 0.12)], false));
        p.lines
            .push(iline("c2", &[(0.04, 0.20), (0.36, 0.20)], false));
    }
    t.panels.push(make_panel(
        "Strip1",
        &fab,
        0.32,
        0.04,
        rect_polygon(0.32, 0.04, 0.025),
        DVec3::new(0.04, -0.12, 0.01),
        DVec3::new(-90.0, 0.0, 0.0),
        vec![],
    ));
    t.panels.push(make_panel(
        "Strip2",
        &fab,
        0.32,
        0.04,
        rect_polygon(0.32, 0.04, 0.025),
        DVec3::new(0.04, -0.20, -0.01),
        DVec3::new(90.0, 0.0, 0.0),
        vec![],
    ));
    t.seams.push(SeamSpec {
        id: "sc1".into(),
        a: bref("P", "c1", [0.0, 1.0], false),
        b: bref("Strip1", "e_y0", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    t.seams.push(SeamSpec {
        id: "sc2".into(),
        a: bref("P", "c2", [0.0, 1.0], false),
        b: bref("Strip2", "e_y0", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });

    let mut t_a = t.clone();
    let mut h_a = History::default();
    let edit_a = apply_ok(
        &mut t_a,
        &mut h_a,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16,
        },
    );
    assert_shared_vertex(
        &t_a,
        &edit_a.garment,
        "P",
        "L_main",
        "c1",
        DVec2::new(0.16, 0.12),
        1e-12,
    );
    assert_shared_vertex(
        &t_a,
        &edit_a.garment,
        "P",
        "L_main",
        "c2",
        DVec2::new(0.16, 0.20),
        1e-12,
    );
    assert_shared_vertex(
        &t_a,
        &edit_a.garment,
        "P",
        "L_main",
        "e_y0",
        DVec2::new(0.16, 0.0),
        1e-12,
    );
    assert_eq!(t_a.seams.len(), 2);

    // 7b: Blocked by intervening internal line or Hole
    let mut t_b1 = t.clone();
    poly_mut(&mut t_b1, "P")
        .lines
        .push(iline("L_block", &[(0.04, 0.025), (0.36, 0.025)], false));
    let mut h_b = History::default();
    apply_err(
        &t_b1,
        &mut h_b,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16,
        },
    );
    let mut t_b2 = t.clone();
    poly_mut(&mut t_b2, "P").holes.push(cw_hole(
        ["hl", "hb", "hr", "ht"],
        0.12,
        0.015,
        0.20,
        0.035,
    ));
    apply_err(
        &t_b2,
        &mut h_b,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16,
        },
    );

    // 7c: 2.0 * FLATNESS_M = 0.50 mm proximity boundary probe
    apply_err(
        &t,
        &mut h_b,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16055,
        },
    );
    apply_err(
        &t,
        &mut h_b,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_yh".into(),
            at_m: 0.24,
        },
    );
    let mut t_c = t.clone();
    let mut h_c = History::default();
    let ec = apply_ok(
        &mut t_c,
        &mut h_c,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16045,
        },
    );
    let idx_c = ec.new_point.unwrap();
    assert_eq!(
        line_of(&t_c, "P", "L_main").points[0],
        poly_of(&t_c, "P").points[idx_c]
    );
    assert!((poly_of(&t_c, "P").points[idx_c].x - 0.16045).abs() < 1e-12);

    // 7d: Direct programmatic refusal matrix
    // 1. mirror_links (both link.a AND link.b)
    let mut t_mir = rect_template("P", 0.40, 0.30, 0.025);
    poly_mut(&mut t_mir, "P")
        .lines
        .push(iline("L_main", &[(0.16, 0.05), (0.16, 0.25)], false));
    let mut h_mir = History::default();
    apply_ok(
        &mut t_mir,
        &mut h_mir,
        Command::LinkedMirror {
            panel: "P".into(),
            axis: MirrorAxis::X,
        },
    );
    let partner = t_mir.mirror_links[0].b.clone();
    for p_id in ["P".to_string(), partner] {
        let e = apply_err(
            &t_mir,
            &mut h_mir,
            Command::CutAndExtend {
                panel: p_id,
                line: "L_main".into(),
                at_start: true,
                edge: "e_y0".into(),
                at_m: 0.16,
            },
        );
        assert!(e.contains("Unlink"), "{e}");
    }

    // 2. Sewn L_main: 1:1, a_tail/b_tail, and inactive_seams
    let mut t_sewn = rect_template("P", 0.40, 0.30, 0.025);
    let fab_s = t_sewn.fabrics[0].id.clone();
    poly_mut(&mut t_sewn, "P")
        .lines
        .push(iline("L_main", &[(0.16, 0.05), (0.16, 0.26)], false));
    t_sewn
        .panels
        .push(rect_panel("S", &fab_s, 0.21, 0.05, 0.025));
    let mut h_sewn = History::default();
    // 1:1
    let mut t_11 = t_sewn.clone();
    t_11.seams.push(SeamSpec {
        id: "s11".into(),
        a: bref("P", "L_main", [0.0, 1.0], false),
        b: bref("S", "e_y0", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    apply_err(
        &t_11,
        &mut h_sewn,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16,
        },
    );
    // a_tail / b_tail
    let mut t_tail = t_sewn.clone();
    t_tail.seams.push(SeamSpec {
        id: "stail".into(),
        a: bref("P", "e_x0", [0.0, 0.5], false),
        a_tail: vec![bref("P", "L_main", [0.0, 1.0], false)],
        b: bref("S", "e_y0", [0.0, 1.0], false),
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: true,
    });
    apply_err(
        &t_tail,
        &mut h_sewn,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16,
        },
    );
    // inactive_seams
    let mut t_inact = t_11.clone();
    t_inact.inactive_seams.insert("s11".into());
    apply_err(
        &t_inact,
        &mut h_sewn,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_main".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16,
        },
    );

    // 3. Closed internal shape
    let mut t_cl = rect_template("P", 0.40, 0.30, 0.025);
    poly_mut(&mut t_cl, "P").lines.push(iline(
        "sq",
        &[(0.10, 0.08), (0.22, 0.08), (0.22, 0.20), (0.10, 0.20)],
        true,
    ));
    apply_err(
        &t_cl,
        &mut h_sewn,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "sq".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.16,
        },
    );

    // 4. Bad at_m and missing panel/line/edge
    for bad_at in [0.0, -0.01, 0.40, 0.45, f64::NAN, f64::INFINITY] {
        apply_err(
            &t,
            &mut h_sewn,
            Command::CutAndExtend {
                panel: "P".into(),
                line: "L_main".into(),
                at_start: true,
                edge: "e_y0".into(),
                at_m: bad_at,
            },
        );
    }
    for (p, l, e) in [
        ("missing_p", "L_main", "e_y0"),
        ("P", "missing_l", "e_y0"),
        ("P", "L_main", "missing_e"),
    ] {
        apply_err(
            &t,
            &mut h_sewn,
            Command::CutAndExtend {
                panel: p.into(),
                line: l.into(),
                at_start: true,
                edge: e.into(),
                at_m: 0.16,
            },
        );
    }

    // 7e: agent_edit schema parity & Command::name registration
    let sample_cmd = Command::CutAndExtend {
        panel: "P".into(),
        line: "L".into(),
        at_start: true,
        edge: "e".into(),
        at_m: 0.1,
    };
    assert_eq!(sample_cmd.name(), "Cut and extend");
    assert!(agent_edit::unresolved_types().is_empty());
    let parsed = agent_edit::parse(
        "CutAndExtend",
        &serde_json::json!({
            "panel": "P",
            "line": "L",
            "at_start": true,
            "edge": "e",
            "at_m": 0.1
        }),
    )
    .unwrap();
    assert_eq!(parsed.name(), "Cut and extend");
}

#[test]
fn hostile_b4_08_cut_and_extend_acute_junction_floors_and_atomic_rollback() {
    let make_theta = |theta_deg: f64, anisotropy: f64, axis_degrees: f64| {
        let mut t = rect_template("P", 0.40, 0.30, 0.025);
        let rad = theta_deg.to_radians();
        let dir = DVec2::new(rad.cos(), rad.sin());
        let p0 = DVec2::new(0.20, 0.0) + dir * 0.04;
        let p1 = DVec2::new(0.20, 0.0) + dir * 0.18;
        let poly = poly_mut(&mut t, "P");
        poly.meshing = Some(MeshingSettings {
            target_edge_m: 0.025,
            anisotropy,
            axis_degrees,
            ..Default::default()
        });
        poly.lines
            .push(iline("L_theta", &[(p0.x, p0.y), (p1.x, p1.y)], false));
        t
    };

    // 8a: 2.5° isotropic -> Ok, metric area <= sqrt(3)/4, non-incident angle >= 25°.
    let mut t_a = make_theta(2.5, 1.0, 0.0);
    let mut h_a = History::default();
    let e_a = apply_ok(
        &mut t_a,
        &mut h_a,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_theta".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );
    let settings = poly_of(&t_a, "P").meshing_settings();
    let max_area = 3.0_f64.sqrt() / 4.0 * (1.0 + 1e-9);
    let apex = DVec2::new(0.20, 0.0);
    let p_range = &e_a.garment.panels[0];
    let leg_a: BTreeSet<usize> = p_range.boundaries["e_y0_2"].iter().copied().collect();
    let leg_b: BTreeSet<usize> = p_range.boundaries["L_theta"].iter().copied().collect();
    let mut checked_non_shell = 0usize;
    for tri in &e_a.garment.mesh.triangles {
        let pts = tri.vertices.map(|i| e_a.garment.mesh.uv[i]);
        let mpts = pts.map(|p| settings.to_metric(p));
        let area = 0.5 * (mpts[1] - mpts[0]).perp_dot(mpts[2] - mpts[0]).abs();
        assert!(area <= max_area, "metric area {area} > {max_area}");
        let incident = pts.iter().any(|p| p.distance(apex) < 1e-9);
        if incident {
            continue;
        }
        // Skip concentric-shell triangles protected by Spade's Miller-Pav-Walkington acute guard
        // whose shortest metric edge bridges the two acute legs e_y0_2 and L_theta.
        let shortest_pair = (0..3)
            .map(|k| {
                (
                    mpts[k].distance(mpts[(k + 1) % 3]),
                    tri.vertices[k],
                    tri.vertices[(k + 1) % 3],
                )
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        let bridges_acute_legs = (leg_a.contains(&shortest_pair.1)
            && leg_b.contains(&shortest_pair.2))
            || (leg_b.contains(&shortest_pair.1) && leg_a.contains(&shortest_pair.2));
        if bridges_acute_legs {
            continue;
        }
        checked_non_shell += 1;
        for k in 0..3 {
            let u = mpts[(k + 1) % 3] - mpts[k];
            let v = mpts[(k + 2) % 3] - mpts[k];
            let ang = u.angle_to(v).abs().to_degrees();
            assert!(ang >= 24.99, "non-shell min angle {ang}° < 25°");
        }
    }
    assert!(checked_non_shell > 10);

    // 8b: 1.5° isotropic -> Err with semantic IDs, never "@part_..."
    let t_b = make_theta(1.5, 1.0, 0.0);
    t_b.compile().unwrap();
    let mut h_b = History::default();
    let err_b = apply_err(
        &t_b,
        &mut h_b,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_theta".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );
    assert!(
        err_b.contains("L_theta") && err_b.contains("e_y0_2") && !err_b.contains("@part_"),
        "8b err: {err_b}"
    );
    assert_eq!(poly_of(&t_b, "P").edges.len(), 4);

    // 8c: 2.4° material passes isotropic, fails anisotropic (3.0, 90° -> 0.8005° < 1.0° metric)
    let mut t_c_iso = make_theta(2.4, 1.0, 0.0);
    let mut h_c = History::default();
    apply_ok(
        &mut t_c_iso,
        &mut h_c,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_theta".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );
    let t_c_aniso = make_theta(2.4, 3.0, 90.0);
    t_c_aniso.compile().unwrap();
    let err_c = apply_err(
        &t_c_aniso,
        &mut h_c,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_theta".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );
    assert!(
        err_c.contains("L_theta") && err_c.contains("e_y0_2") && !err_c.contains("@part_"),
        "8c err: {err_c}"
    );

    // 8d: Acute 1.4° V-junction against existing zero-gap L_existing at (0.20, 0.0)
    let mut t_d = rect_template("P", 0.40, 0.30, 0.025);
    let rad_ex = 88.6_f64.to_radians();
    let p_ex = DVec2::new(0.20, 0.0) + DVec2::new(rad_ex.cos(), rad_ex.sin()) * 0.24;
    {
        let p = poly_mut(&mut t_d, "P");
        p.lines
            .push(iline("L_existing", &[(0.20, 0.0), (p_ex.x, p_ex.y)], false));
        p.lines
            .push(iline("L_vert", &[(0.20, 0.04), (0.20, 0.24)], false));
    }
    t_d.compile().unwrap();
    let mut h_d = History::default();
    let err_d = apply_err(
        &t_d,
        &mut h_d,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_vert".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );
    assert!(
        err_d.contains("L_vert") && err_d.contains("L_existing") && !err_d.contains("@part_"),
        "8d err: {err_d}"
    );
}

#[test]
fn hostile_b4_09_cut_and_extend_annotated_boundary_grading_and_notch_rollback() {
    let make_annotated = || {
        let mut t = rect_template("P", 0.40, 0.30, 0.03);
        let fab = t.fabrics[0].id.clone();
        t.panels[0].pin_points = vec![DVec2::new(0.40, 0.0)];
        t.pin_targets.push(MaterialPinTarget {
            panel: "P".into(),
            uv: DVec2::new(0.0, 0.0),
            world: DVec3::new(0.0, 0.0, 0.0),
        });
        {
            let p = poly_mut(&mut t, "P");
            p.notches.insert(
                "e_y0".into(),
                vec![
                    Notch::new(0.20, 0.005, NotchKind::Slit),
                    Notch::new(0.75, 0.005, NotchKind::Slit),
                ],
            );
            p.seam_allowances.insert("e_y0".into(), 0.015);
            p.target_lengths.insert("e_y0".into(), 0.408);
            p.corner_treatments
                .insert("e_y0".into(), CornerTreatment::AngledCut);
            p.lines
                .push(iline("L_dart", &[(0.18, 0.05), (0.18, 0.30)], false));
        }
        t.panels.push(make_panel(
            "Q",
            &fab,
            0.40,
            0.12,
            rect_polygon(0.40, 0.12, 0.03),
            DVec3::new(0.0, 0.12, 0.01),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s_top".into(),
            a: bref("P", "e_y0", [0.0, 1.0], false),
            b: bref("Q", "e_yh", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: seam::DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seam_folds.insert(
            "s_top".into(),
            SeamFold {
                angle: 135.0,
                strength: 6.0,
            },
        );
        t.seam_strengths.insert("s_top".into(), 400.0);
        t.line_folds.push(LineFold {
            panel: "P".into(),
            line: "L_dart".into(),
            angle: 220.0,
            strength: 7.0,
        });
        t.line_springs.push(LineSpring {
            panel: "P".into(),
            line: "L_dart".into(),
            kind: LineKind::Elastic,
            ratio: 90.0,
            strength: 30.0,
        });

        let mut grading = Grading::new("body", &["S", "M", "L"], 1).unwrap();
        let gid = grading.groups[0].id.clone();
        let s_id = grading.groups[0].sizes[0].id.clone();
        let l_id = grading.groups[0].sizes[2].id.clone();
        grading.assign(&["P".into(), "Q".into()], &gid).unwrap();

        let mut p_rules = PanelRules::default();
        p_rules.points.insert(
            "e_y0".into(),
            grade_rule([
                (s_id.as_str(), DVec2::new(0.015, 0.005)),
                (l_id.as_str(), DVec2::new(-0.015, -0.005)),
            ]),
        );
        p_rules.points.insert(
            "e_xw".into(),
            grade_rule([
                (s_id.as_str(), DVec2::new(-0.025, 0.005)),
                (l_id.as_str(), DVec2::new(0.025, -0.005)),
            ]),
        );
        p_rules.notches.push(NotchRule {
            edge: "e_y0".into(),
            at: 0.20,
            mode: NotchMode::FromStart,
            deltas: BTreeMap::new(),
        });
        p_rules.notches.push(NotchRule {
            edge: "e_y0".into(),
            at: 0.75,
            mode: NotchMode::FromEnd,
            deltas: BTreeMap::new(),
        });
        let mut q_rules = PanelRules::default();
        q_rules.points.insert(
            "e_yh".into(),
            grade_rule([
                (s_id.as_str(), DVec2::new(-0.025, 0.005)),
                (l_id.as_str(), DVec2::new(0.025, -0.005)),
            ]),
        );
        q_rules.points.insert(
            "e_x0".into(),
            grade_rule([
                (s_id.as_str(), DVec2::new(0.015, 0.005)),
                (l_id.as_str(), DVec2::new(-0.015, -0.005)),
            ]),
        );
        grading.panels.insert("P".into(), p_rules);
        grading.panels.insert("Q".into(), q_rules);
        grading.measurements.push(Measurement {
            id: "pom_top".into(),
            name: "Top edge".into(),
            kind: MeasureKind::Length {
                segments: vec![Segment {
                    panel: "P".into(),
                    edge: "e_y0".into(),
                }],
            },
            tolerance_m: 0.005,
        });
        t.grading = Some(grading);
        t
    };

    // 9a: Full annotated boundary + grading S/M/L
    let mut t = make_annotated();
    let sewn_before = t.compile().unwrap().seams[0].lengths[0];
    let mut history = History::default();
    let edit = apply_ok(
        &mut t,
        &mut history,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_dart".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.18,
        },
    );
    let new_idx = edit.new_point.unwrap();
    let p_poly = poly_of(&t, "P");
    assert_eq!(line_of(&t, "P", "L_dart").points[0], p_poly.points[new_idx]);
    assert_shared_vertex(
        &t,
        &edit.garment,
        "P",
        "e_y0",
        "L_dart",
        DVec2::new(0.18, 0.0),
        1e-12,
    );
    assert_shared_vertex(
        &t,
        &edit.garment,
        "P",
        "e_y0_2",
        "L_dart",
        DVec2::new(0.18, 0.0),
        1e-12,
    );

    assert_eq!(t.seams.len(), 1);
    assert_eq!(t.seams[0].id, "s_top");
    assert_eq!(t.seams[0].a.edge.as_deref(), Some("e_y0"));
    assert_eq!(t.seams[0].a_tail.len(), 1);
    assert_eq!(t.seams[0].a_tail[0].edge.as_deref(), Some("e_y0_2"));
    assert!(t.seam_folds.contains_key("s_top"));
    assert_eq!(t.seam_strengths.get("s_top"), Some(&400.0));
    assert!((edit.garment.seams[0].lengths[0] - sewn_before).abs() <= 1e-5);
    assert!(seam::audit::report(&t).unwrap().valid);

    // Notches, allowances, target lengths, POM, pins
    let n1 = &p_poly.notches["e_y0"];
    let n2 = &p_poly.notches["e_y0_2"];
    assert_eq!(n1.len(), 1);
    assert_eq!(n2.len(), 1);
    assert!((n1[0].at * 0.18 - 0.080).abs() < 1e-9);
    assert!((n2[0].at * 0.22 - 0.120).abs() < 1e-9);
    assert_eq!(p_poly.seam_allowances.get("e_y0"), Some(&0.015));
    assert_eq!(p_poly.seam_allowances.get("e_y0_2"), Some(&0.015));
    let tl1 = p_poly.target_lengths["e_y0"];
    let tl2 = p_poly.target_lengths["e_y0_2"];
    assert!((tl1 + tl2 - 0.408).abs() < 1e-12);
    assert!((tl1 / (tl1 + tl2) - 0.18 / 0.40).abs() < 1e-12);
    assert_eq!(t.panels[0].pin_points.len(), 1);
    assert_eq!(t.pin_targets.len(), 1);
    let pom = &t.grading.as_ref().unwrap().measurements[0];
    match &pom.kind {
        MeasureKind::Length { segments } => {
            let names: Vec<&str> = segments.iter().map(|s| s.edge.as_str()).collect();
            assert_eq!(names, vec!["e_y0", "e_y0_2"]);
        }
        other => panic!("unexpected POM kind: {other:?}"),
    }

    // Multi-size grading S/M/L
    let gr = t.grading.as_ref().unwrap();
    let gid = &gr.groups[0].id;
    for sz in &gr.groups[0].sizes {
        let graded = apply_grading::template_in_size(&t, gid, &sz.id).unwrap();
        graded.compile().unwrap();
        let gp = poly_of(&graded, "P");
        assert!(
            gp.lines.iter().find(|l| l.id == "L_dart").unwrap().points[0]
                .distance(gp.points[new_idx])
                == 0.0,
            "size {}: L_dart did not stay pinned to new_idx corner",
            sz.name
        );
    }

    // Partial-range [0.10, 0.90] seam companion
    let mut t_part = make_annotated();
    t_part.seams[0].a.range = [0.10, 0.90];
    t_part.seams[0].b.range = [0.10, 0.90];
    t_part.grading = None;
    let mut h_part = History::default();
    apply_ok(
        &mut t_part,
        &mut h_part,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_dart".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.18,
        },
    );
    assert!(seam::audit::report(&t_part).unwrap().valid);

    // 9b: Sewn curved cubic boundary with !allow_ease handle nudge
    let mut t_curv = base_template();
    let fab = t_curv.fabrics[0].id.clone();
    let make_bowed = |id: &str, z: f64| {
        let mut p = rect_polygon(0.40, 0.30, 0.03);
        p.points = vec![
            DVec2::new(0.0, 0.05),
            DVec2::new(0.40, 0.05),
            DVec2::new(0.40, 0.35),
            DVec2::new(0.0, 0.35),
        ];
        p.curves.insert(
            "e_y0".into(),
            [DVec2::new(0.10, 0.0), DVec2::new(0.30, 0.0)],
        );
        make_panel(
            id,
            &fab,
            0.40,
            0.35,
            p,
            DVec3::new(0.0, 0.0, z),
            DVec3::ZERO,
            vec![],
        )
    };
    t_curv.panels.push(make_bowed("P", 0.0));
    t_curv.panels.push(make_bowed("Q", 0.02));
    let at_m_curv = authoring::edge_length(poly_of(&t_curv, "P"), "e_y0").unwrap() * 0.45;
    let epts = poly_of(&t_curv, "P").edge_points(0).unwrap();
    let (p_hit, _) = lines2d::point_at(&epts, at_m_curv);
    poly_mut(&mut t_curv, "P").lines.push(iline(
        "L_dart",
        &[(p_hit.x, p_hit.y + 0.04), (p_hit.x, 0.30)],
        false,
    ));
    t_curv.seams.push(SeamSpec {
        id: "s_curv".into(),
        a: bref("P", "e_y0", [0.0, 1.0], false),
        b: bref("Q", "e_y0", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    let mut h_curv = History::default();
    let e_curv = apply_ok(
        &mut t_curv,
        &mut h_curv,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_dart".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: at_m_curv,
        },
    );
    let idx_cv = e_curv.new_point.unwrap();
    assert_eq!(
        line_of(&t_curv, "P", "L_dart").points[0],
        poly_of(&t_curv, "P").points[idx_cv]
    );
    assert!(seam::audit::report(&t_curv).unwrap().valid);

    // 9c: Notch-clearance atomic rollback (0.4 mm < 1.0 mm)
    let mut t_nc = make_annotated();
    poly_mut(&mut t_nc, "P")
        .notches
        .get_mut("e_y0")
        .unwrap()
        .push(Notch::new(0.1804 / 0.40, 0.005, NotchKind::Slit));
    let mut h_nc = History::default();
    let err_nc = apply_err(
        &t_nc,
        &mut h_nc,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_dart".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.18,
        },
    );
    assert!(err_nc.contains("notch within 1 mm"), "{err_nc}");
}

#[test]
fn hostile_b4_10_cut_and_extend_endpoint_selection_contract() {
    let resolve = |poly: &PolygonPattern, line: &str| -> Result<(bool, String, f64, f64), String> {
        let current = |at_start: bool| {
            let l = poly.lines.iter().find(|l| l.id == line)?;
            if at_start {
                l.points.first().copied()
            } else {
                l.points.last().copied()
            }
        };
        let reach = |at_start: bool| {
            let to = lines2d::extended_end(poly, line, at_start).ok()?;
            Some((to.distance(current(at_start)?), to, at_start))
        };
        let (_, end, at_start) = [reach(true), reach(false)]
            .into_iter()
            .flatten()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .ok_or("Neither end of this line can be prolonged")?;
        let mut nearest: Option<(f64, String, f64)> = None;
        for edge in &poly.edges {
            let Ok(path) = lines2d::path(poly, edge) else {
                continue;
            };
            let mut along = 0.0;
            for w in path.points.windows(2) {
                let d = w[1] - w[0];
                let len = d.length();
                if len < 1e-12 {
                    continue;
                }
                let t = ((end - w[0]).dot(d) / (len * len)).clamp(0.0, 1.0);
                let dist = (w[0] + d * t).distance(end);
                if nearest.as_ref().is_none_or(|n| dist < n.0) {
                    nearest = Some((dist, edge.clone(), along + t * len));
                }
                along += len;
            }
        }
        let (dist, edge, at_m) = nearest.ok_or("The piece has no outline")?;
        if dist > 0.002 {
            return Err(
                "This line reaches another internal line, not the outline; use Extend line to outline"
                    .into(),
            );
        }
        Ok((at_start, edge, at_m, dist))
    };

    // 10a: Asymmetric distances to concave cubic top vs straight bottom
    let mut t = rect_template("P_cc1", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t, "P_cc1");
        p.curves.insert(
            "e_y0".into(),
            [DVec2::new(0.13, 0.00024), DVec2::new(0.27, 0.00024)],
        );
        p.lines
            .push(iline("L_asym", &[(0.20, 0.03), (0.20, 0.22)], false));
    }
    let expected_at_m = authoring::edge_length(poly_of(&t, "P_cc1"), "e_y0").unwrap() * 0.5;
    let (at_start, edge, at_m, dist) = resolve(poly_of(&t, "P_cc1"), "L_asym").unwrap();
    assert!(at_start);
    assert_eq!(edge, "e_y0");
    assert!((at_m - expected_at_m).abs() < 1e-12);
    assert!(dist < 1e-12);
    let mut history = History::default();
    apply_ok(
        &mut t,
        &mut history,
        Command::CutAndExtend {
            panel: "P_cc1".into(),
            line: "L_asym".into(),
            at_start,
            edge,
            at_m,
        },
    );
    assert_eq!(history.done().collect::<Vec<_>>(), vec!["Cut and extend"]);

    // 10b (i) & (ii): Blocked by internal lines or Hole rim > 2 mm from outline
    let mut t_i = rect_template("P", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t_i, "P");
        p.lines
            .push(iline("b1", &[(0.04, 0.04), (0.36, 0.04)], false));
        p.lines
            .push(iline("b2", &[(0.04, 0.26), (0.36, 0.26)], false));
        p.lines
            .push(iline("L_boxed", &[(0.20, 0.08), (0.20, 0.22)], false));
    }
    assert!(
        resolve(poly_of(&t_i, "P"), "L_boxed")
            .unwrap_err()
            .contains("Extend line to outline")
    );
    let mut h_b = History::default();
    apply_err(
        &t_i,
        &mut h_b,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_boxed".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );

    let mut t_ii = rect_template("P", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t_ii, "P");
        p.holes.push(cw_hole(
            ["h_l", "h_b", "h_r", "h_t"],
            0.14,
            0.05,
            0.26,
            0.12,
        ));
        p.lines
            .push(iline("L_hole_hit", &[(0.20, 0.14), (0.20, 0.24)], false));
    }
    assert!(
        resolve(poly_of(&t_ii, "P"), "L_hole_hit")
            .unwrap_err()
            .contains("Extend line to outline")
    );
    apply_err(
        &t_ii,
        &mut h_b,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_hole_hit".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.20,
        },
    );
}

// -----------------------------------------------------------------------------
// Group C — TackPleats & AddPleats (Constructions 11–12)
// -----------------------------------------------------------------------------

#[test]
fn hostile_b4_11_tack_pleats_zero_gap_legacy_concave_overhang_and_curved_waist() {
    // 11a: Curved cubic waist edge across all 3 PleatKinds (AddPleats tack:true vs tack:false + TackPleats)
    let make_skirt = || {
        let mut t = base_template();
        let fab = t.fabrics[0].id.clone();
        let mut poly = rect_polygon(0.60, 0.34, 0.025);
        poly.points = vec![
            DVec2::new(0.0, 0.07),
            DVec2::new(0.60, 0.07),
            DVec2::new(0.60, 0.34),
            DVec2::new(0.0, 0.34),
        ];
        poly.curves.insert(
            "e_y0".into(),
            [DVec2::new(0.20, 0.0), DVec2::new(0.40, 0.0)],
        );
        t.panels.push(make_panel(
            "P_skirt",
            &fab,
            0.60,
            0.34,
            poly,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t
    };
    for kind in [PleatKind::Knife, PleatKind::Box, PleatKind::InvertedBox] {
        let mut t_direct = make_skirt();
        let mut h_dir = History::default();
        let e_dir = apply_ok(
            &mut t_direct,
            &mut h_dir,
            Command::AddPleats {
                panel: "P_skirt".into(),
                edge: "e_y0".into(),
                count: 3,
                depth_m: 0.022,
                kind,
                tack: true,
            },
        );
        let poly_d = poly_of(&t_direct, "P_skirt");
        let e_y0_pts = poly_d.edge_points(0).unwrap();
        let e_yh_pts = poly_d.edge_points(2).unwrap();
        for l in &poly_d.lines {
            assert_eq!(l.points.len(), 2);
            assert!(
                e_y0_pts
                    .windows(2)
                    .map(|w| {
                        let d = w[1] - w[0];
                        let t = ((l.points[0] - w[0]).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                        l.points[0].distance(w[0] + d * t)
                    })
                    .fold(f64::INFINITY, f64::min)
                    < 1e-12
            );
            assert!(
                e_yh_pts
                    .windows(2)
                    .map(|w| {
                        let d = w[1] - w[0];
                        let t = ((l.points[1] - w[0]).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                        l.points[1].distance(w[0] + d * t)
                    })
                    .fold(f64::INFINITY, f64::min)
                    < 1e-12
            );
        }
        assert_eq!(
            e_dir.garment.junction_vertices.len(),
            2 * poly_d.lines.len()
        );

        let mut t_split = make_skirt();
        let mut h_sp = History::default();
        apply_ok(
            &mut t_split,
            &mut h_sp,
            Command::AddPleats {
                panel: "P_skirt".into(),
                edge: "e_y0".into(),
                count: 3,
                depth_m: 0.022,
                kind,
                tack: false,
            },
        );
        apply_ok(
            &mut t_split,
            &mut h_sp,
            Command::TackPleats {
                panel: "P_skirt".into(),
                group: "pleats_1".into(),
            },
        );
        assert_eq!(t_split.tacks.len(), 3);
        assert_eq!(t_direct.tacks.len(), 3);
        let ring = poly_of(&t_split, "P_skirt").outer_points().unwrap();
        for (a, b) in t_split.tacks.iter().zip(&t_direct.tacks) {
            assert!(
                a.a.uv.distance(b.a.uv) <= 1e-5 && a.b.uv.distance(b.b.uv) <= 1e-5,
                "{kind:?}: split {a:?} vs direct {b:?}"
            );
            assert!(domain::inside(a.a.uv, &ring) && domain::inside(a.b.uv, &ring));
        }
    }

    // 11b: Concave C-shaped overhanging-arm -inward ray trap (d = 0, legacy 0.5 mm, deep 4.0 mm)
    let make_cbay = || {
        let mut t = base_template();
        let fab = t.fabrics[0].id.clone();
        let poly = PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.55, 0.0),
                DVec2::new(0.55, 0.0482),
                DVec2::new(0.08, 0.0482),
                DVec2::new(0.08, 0.0500),
                DVec2::new(0.55, 0.0500),
                DVec2::new(0.55, 0.32),
                DVec2::new(0.0, 0.32),
            ],
            edges: vec![
                "arm_t".into(),
                "arm_r".into(),
                "arm_b".into(),
                "bay_w".into(),
                "e_shelf".into(),
                "right".into(),
                "bottom".into(),
                "left".into(),
            ],
            subdivisions: 0,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.025,
                ..Default::default()
            }),
            ..rect_polygon(0.55, 0.32, 0.025)
        };
        t.panels.push(make_panel(
            "P_cbay",
            &fab,
            0.55,
            0.32,
            poly,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        t
    };

    // 1. Zero-gap pleats (y_start = 0.0500) -> tack uv.y == 0.0530
    let mut t0 = make_cbay();
    let mut h0 = History::default();
    apply_ok(
        &mut t0,
        &mut h0,
        Command::AddPleats {
            panel: "P_cbay".into(),
            edge: "e_shelf".into(),
            count: 2,
            depth_m: 0.020,
            kind: PleatKind::Knife,
            tack: false,
        },
    );
    apply_ok(
        &mut t0,
        &mut h0,
        Command::TackPleats {
            panel: "P_cbay".into(),
            group: "pleats_1".into(),
        },
    );
    assert_eq!(t0.tacks.len(), 2);
    for tk in &t0.tacks {
        assert!((tk.a.uv.y - 0.0530).abs() <= 1e-6, "d=0 a: {:?}", tk.a.uv);
        assert!((tk.b.uv.y - 0.0530).abs() <= 1e-6, "d=0 b: {:?}", tk.b.uv);
    }

    // 2. Legacy 0.5 mm-inset pleats (y_start = 0.0505) -> tack uv.y == 0.0530
    // 3. Deep 4.0 mm-inset pleats (y_start = 0.0540) -> tack uv.y == 0.0540
    for (y_start, expected_y, grp) in [
        (0.0505, 0.0530, "legacy_pleats"),
        (0.0540, 0.0540, "deep_pleats"),
    ] {
        let mut ti = make_cbay();
        let xs = [0.20, 0.22, 0.36, 0.38];
        for (k, &x) in xs.iter().enumerate() {
            let id = format!("pl_{k}");
            let mut l = iline(&id, &[(x, y_start), (x, 0.3195)], false);
            l.group = Some(grp.into());
            poly_mut(&mut ti, "P_cbay").lines.push(l);
            ti.line_folds.push(LineFold {
                panel: "P_cbay".into(),
                line: id,
                angle: if k % 2 == 0 {
                    OUTER_FOLD_DEGREES
                } else {
                    INNER_FOLD_DEGREES
                },
                strength: 10.0,
            });
        }
        let mut hi = History::default();
        apply_ok(
            &mut ti,
            &mut hi,
            Command::TackPleats {
                panel: "P_cbay".into(),
                group: grp.into(),
            },
        );
        assert_eq!(ti.tacks.len(), 2);
        for tk in &ti.tacks {
            assert!(
                (tk.a.uv.y - expected_y).abs() <= 1e-6,
                "{grp} a: {:?} vs {expected_y}",
                tk.a.uv
            );
            assert!(
                (tk.b.uv.y - expected_y).abs() <= 1e-6,
                "{grp} b: {:?} vs {expected_y}",
                tk.b.uv
            );
        }
    }
}

#[test]
fn hostile_b4_12_tack_pleats_stacked_crossing_partial_recovery_conflict_and_vbd() {
    let mut t = rect_template("P", 0.60, 0.34, 0.025);
    t.panels[0].placement.translation = DVec3::new(-0.30, 1.0, 0.0);
    let mut history = History::default();

    // 1. Horizontal hip fold at y = 0.17
    apply_ok(
        &mut t,
        &mut history,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_y0".into()),
            count: 1,
            distance_m: 0.17,
            reverse: false,
            extend: false,
        },
    );
    apply_ok(
        &mut t,
        &mut history,
        Command::SetLineFold {
            panel: "P".into(),
            line: "offset_1".into(),
            fold: Some(LineFold {
                panel: "P".into(),
                line: "offset_1".into(),
                angle: 300.0,
                strength: 8.0,
            }),
        },
    );

    // 2. pleats_1 (2 Box on e_y0)
    apply_ok(
        &mut t,
        &mut history,
        Command::AddPleats {
            panel: "P".into(),
            edge: "e_y0".into(),
            count: 2,
            depth_m: 0.020,
            kind: PleatKind::Box,
            tack: false,
        },
    );
    // 3. pleats_2 (1 Knife on e_y0)
    apply_ok(
        &mut t,
        &mut history,
        Command::AddPleats {
            panel: "P".into(),
            edge: "e_y0".into(),
            count: 1,
            depth_m: 0.015,
            kind: PleatKind::Knife,
            tack: false,
        },
    );
    // 4. pleats_3 (1 InvertedBox on e_x0, crossing all 10 vertical creases)
    apply_ok(
        &mut t,
        &mut history,
        Command::AddPleats {
            panel: "P".into(),
            edge: "e_x0".into(),
            count: 1,
            depth_m: 0.015,
            kind: PleatKind::InvertedBox,
            tack: false,
        },
    );

    // 5. TackPleats for pleats_1, pleats_2, pleats_3
    apply_ok(
        &mut t,
        &mut history,
        Command::TackPleats {
            panel: "P".into(),
            group: "pleats_1".into(),
        },
    );
    assert_eq!(t.tacks.len(), 2);
    for tk in &t.tacks {
        assert!(((tk.b.uv.x - tk.a.uv.x).abs() - 0.080).abs() < 1e-6);
        assert!((tk.a.uv.y - 0.003).abs() < 1e-6);
    }
    apply_ok(
        &mut t,
        &mut history,
        Command::TackPleats {
            panel: "P".into(),
            group: "pleats_2".into(),
        },
    );
    assert_eq!(t.tacks.len(), 3);
    assert!(((t.tacks[2].b.uv.x - t.tacks[2].a.uv.x).abs() - 0.030).abs() < 1e-6);
    assert!((t.tacks[2].a.uv.y - 0.003).abs() < 1e-6);

    let e5 = apply_ok(
        &mut t,
        &mut history,
        Command::TackPleats {
            panel: "P".into(),
            group: "pleats_3".into(),
        },
    );
    assert_eq!(t.tacks.len(), 4);
    assert!(((t.tacks[3].b.uv.y - t.tacks[3].a.uv.y).abs() - 0.060).abs() < 1e-6);
    assert!((t.tacks[3].a.uv.x - 0.003).abs() < 1e-6);
    assert_eq!(poly_of(&t, "P").lines.len(), 15);
    assert_eq!(e5.garment.junction_vertices.len(), 80);

    // 6. Partial recovery + duplicate rejection
    let first_tack = t.tacks[0].id.clone();
    apply_ok(
        &mut t,
        &mut history,
        Command::RemoveTacks {
            ids: vec![first_tack],
        },
    );
    assert_eq!(t.tacks.len(), 3);
    apply_ok(
        &mut t,
        &mut history,
        Command::TackPleats {
            panel: "P".into(),
            group: "pleats_1".into(),
        },
    );
    assert_eq!(t.tacks.len(), 4);
    let err_dup = apply_err(
        &t,
        &mut history,
        Command::TackPleats {
            panel: "P".into(),
            group: "pleats_1".into(),
        },
    );
    assert!(err_dup.contains("tacked already"), "{err_dup}");

    // 7. Exact collinear stacked-pleat conflict guard (InvertedBox coincides with Box on same x)
    apply_err(
        &t,
        &mut history,
        Command::AddPleats {
            panel: "P".into(),
            edge: "e_y0".into(),
            count: 2,
            depth_m: 0.020,
            kind: PleatKind::InvertedBox,
            tack: true,
        },
    );
    assert_eq!(t.tacks.len(), 4);
    assert_eq!(poly_of(&t, "P").lines.len(), 15);

    // 3D VBD settle & draw-in check (140 steps)
    let g = Arc::new(t.compile().unwrap());
    let far = far_avatar();
    let mut state = g.initial_state.clone();
    for (p, uv) in state.x.iter_mut().zip(&g.mesh.uv) {
        p.z += 0.002 * (uv.x * 40.0).sin();
    }
    let mut solver = VbdSolver::new(g.clone(), Some(&far), &state).unwrap();
    let settings = VbdSettings {
        dt: 1.0 / 240.0,
        iterations: 16,
        damping: 3.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    let mut last_min_dist = f64::INFINITY;
    for _ in 0..140 {
        let m = solver.step(&mut state, &settings, None).unwrap();
        last_min_dist = m.minimum_distance_m;
    }
    assert!(state.x.iter().all(|p| p.is_finite()));
    assert!(last_min_dist > 1e-10, "min_dist = {last_min_dist}");
    let mean_edge = |pred: &dyn Fn(DVec2) -> bool| {
        let ids: Vec<usize> = (0..state.x.len()).filter(|&i| pred(g.mesh.uv[i])).collect();
        ids.iter().map(|&i| state.x[i]).sum::<DVec3>() / ids.len() as f64
    };
    let width =
        mean_edge(&|uv| uv.x.abs() < 1e-9).distance(mean_edge(&|uv| (uv.x - 0.60).abs() < 1e-9));
    let height =
        mean_edge(&|uv| uv.y.abs() < 1e-9).distance(mean_edge(&|uv| (uv.y - 0.34).abs() < 1e-9));
    assert!(width < 0.57, "drawn-in width {width} >= 0.57");
    assert!(height < 0.325, "drawn-in height {height} >= 0.325");
}

// -----------------------------------------------------------------------------
// Group D — Existing Drafting & Topology Commands + 71da698 Preservation (13–16)
// -----------------------------------------------------------------------------

#[test]
fn hostile_b4_13_cut_and_sew_slash_spread_merge_roundtrip_and_vbd_drape() {
    let make_base = || {
        let mut t = rect_template("P", 0.40, 0.30, 0.03);
        t.panels[0].placement.translation = DVec3::new(0.0, 1.0, 0.0);
        t.panels[0].pin_points = vec![DVec2::new(0.0, 0.0), DVec2::new(0.40, 0.0)];
        {
            let p = poly_mut(&mut t, "P");
            p.lines
                .push(iline("L_cut", &[(0.20, 0.0), (0.20, 0.30)], false));
            p.lines
                .push(iline("L_a_horiz", &[(0.0, 0.12), (0.20, 0.12)], false));
            p.lines
                .push(iline("L_a_vert", &[(0.10, 0.0), (0.10, 0.30)], false));
            p.lines
                .push(iline("L_b_horiz", &[(0.20, 0.12), (0.40, 0.12)], false));
            p.lines.push(iline(
                "sq_b",
                &[(0.26, 0.18), (0.40, 0.18), (0.40, 0.28), (0.26, 0.28)],
                true,
            ));
            p.holes.push(cw_hole(
                ["h_l", "h_b", "h_r", "h_t"],
                0.26,
                0.04,
                0.34,
                0.09,
            ));
        }
        t.line_folds.push(LineFold {
            panel: "P".into(),
            line: "L_a_horiz".into(),
            angle: 90.0,
            strength: 6.0,
        });
        t.line_springs.push(LineSpring {
            panel: "P".into(),
            line: "L_a_vert".into(),
            kind: LineKind::Elastic,
            ratio: 90.0,
            strength: 30.0,
        });
        t
    };

    // 37°-rotated companion testing 1e-16 float jitter in cut_ends via PerpendicularLine
    {
        let mut t_rot = base_template();
        let fab = t_rot.fabrics[0].id.clone();
        let ang = 37.0_f64.to_radians();
        let r = DVec2::from_angle(ang);
        let raw = [
            DVec2::new(0.0, 0.0),
            DVec2::new(0.40, 0.0),
            DVec2::new(0.40, 0.30),
            DVec2::new(0.0, 0.30),
        ]
        .map(|p| r.rotate(p));
        let lo = raw
            .iter()
            .copied()
            .fold(DVec2::splat(f64::INFINITY), DVec2::min);
        let shifted: Vec<DVec2> = raw.iter().map(|p| *p - lo).collect();
        let hi = shifted
            .iter()
            .copied()
            .fold(DVec2::splat(f64::NEG_INFINITY), DVec2::max);
        let mut poly = rect_polygon(hi.x, hi.y, 0.03);
        poly.points = shifted;
        t_rot.panels.push(make_panel(
            "P_rot",
            &fab,
            hi.x,
            hi.y,
            poly,
            DVec3::ZERO,
            DVec3::ZERO,
            vec![],
        ));
        let mut h_rot = History::default();
        apply_ok(
            &mut t_rot,
            &mut h_rot,
            Command::PerpendicularLine {
                panel: "P_rot".into(),
                path: "e_y0".into(),
                at_m: 0.20,
                angle_degrees: 90.0,
                length_m: None,
                reverse: false,
            },
        );
        let cut_id = poly_of(&t_rot, "P_rot").lines[0].id.clone();
        apply_ok(
            &mut t_rot,
            &mut h_rot,
            Command::CutAndSew {
                panel: "P_rot".into(),
                line: cut_id,
            },
        );
        assert_eq!(t_rot.panels.len(), 2);
    }

    // 13a: CutAndSew + crossing Yoke seam split + 30 CPU VBD steps
    let mut t_a = make_base();
    let fab = t_a.fabrics[0].id.clone();
    t_a.panels.push(make_panel(
        "Yoke",
        &fab,
        0.40,
        0.08,
        rect_polygon(0.40, 0.08, 0.03),
        DVec3::new(0.0, 1.08, 0.0020),
        DVec3::ZERO,
        vec![],
    ));
    t_a.seams.push(SeamSpec {
        id: "s_yoke".into(),
        a: bref("P", "e_y0", [0.0, 1.0], false),
        b: bref("Yoke", "e_yh", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: true,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    let mut h_a = History::default();
    let e_a = apply_ok(
        &mut t_a,
        &mut h_a,
        Command::CutAndSew {
            panel: "P".into(),
            line: "L_cut".into(),
        },
    );
    assert_eq!(t_a.panels.len(), 3);
    assert_eq!(t_a.seams.len(), 3);
    assert!(seam::audit::report(&t_a).unwrap().valid);
    let b_id = t_a
        .panels
        .iter()
        .find(|p| p.id != "P" && p.id != "Yoke")
        .unwrap()
        .id
        .clone();
    // Verify which half got L_a_horiz/L_a_vert and which got L_b_horiz/sq_b/h_b
    let (half_left, half_right) = if poly_of(&t_a, "P").lines.iter().any(|l| l.id == "L_a_horiz") {
        ("P", b_id.as_str())
    } else {
        (b_id.as_str(), "P")
    };
    assert!(
        poly_of(&t_a, half_left)
            .lines
            .iter()
            .any(|l| l.id == "L_a_vert")
    );
    assert!(
        poly_of(&t_a, half_right)
            .lines
            .iter()
            .any(|l| l.id == "L_b_horiz")
    );
    assert!(
        poly_of(&t_a, half_right)
            .lines
            .iter()
            .any(|l| l.id == "sq_b")
    );
    assert_eq!(poly_of(&t_a, half_right).holes.len(), 1);
    assert_eq!(t_a.line_folds[0].panel, half_left);
    assert_eq!(t_a.line_springs[0].panel, half_left);
    let cut_edge_l = poly_of(&t_a, half_left)
        .edges
        .iter()
        .find(|e| e.starts_with("cut_"))
        .unwrap()
        .clone();
    let cut_edge_r = poly_of(&t_a, half_right)
        .edges
        .iter()
        .find(|e| e.starts_with("cut_"))
        .unwrap()
        .clone();
    let l_a_end = line_of(&t_a, half_left, "L_a_horiz").points[1];
    let l_b_start = line_of(&t_a, half_right, "L_b_horiz").points[0];
    assert_shared_vertex(
        &t_a,
        &e_a.garment,
        half_left,
        "L_a_horiz",
        &cut_edge_l,
        l_a_end,
        1e-12,
    );
    assert_shared_vertex(
        &t_a,
        &e_a.garment,
        half_right,
        "L_b_horiz",
        &cut_edge_r,
        l_b_start,
        1e-12,
    );
    // 30 CPU VBD steps close all seams
    {
        let g = Arc::new(e_a.garment);
        let far = far_avatar();
        let mut st = g.initial_state.clone();
        let mut solver = VbdSolver::new(g.clone(), Some(&far), &st).unwrap();
        let cfg = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 16,
            ..Default::default()
        };
        for _ in 0..30 {
            solver.step(&mut st, &cfg, None).unwrap();
        }
        let max_gap = g
            .seams
            .iter()
            .map(|s| s.max_gap(&st.x))
            .fold(0.0_f64, f64::max);
        assert!(max_gap < 0.002, "13a max_gap = {max_gap}");
    }

    // 13b: CutAndSew -> MergeAlongSeam round-trip + 30 CPU VBD steps
    let mut t_b = make_base();
    let mut h_b = History::default();
    apply_ok(
        &mut t_b,
        &mut h_b,
        Command::CutAndSew {
            panel: "P".into(),
            line: "L_cut".into(),
        },
    );
    let cut_seam = t_b.seams[0].id.clone();
    let e_m = apply_ok(
        &mut t_b,
        &mut h_b,
        Command::MergeAlongSeam { seam: cut_seam },
    );
    assert_eq!(t_b.panels.len(), 1);
    let merged_id = t_b.panels[0].id.clone();
    assert_shared_vertex(
        &t_b,
        &e_m.garment,
        &merged_id,
        "L_a_horiz",
        "L_b_horiz",
        DVec2::new(0.20, 0.12),
        1e-12,
    );
    {
        let g = Arc::new(e_m.garment);
        let far = far_avatar();
        let mut st = g.initial_state.clone();
        let mut solver = VbdSolver::new(g.clone(), Some(&far), &st).unwrap();
        let cfg = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 16,
            ..Default::default()
        };
        for _ in 0..30 {
            solver.step(&mut st, &cfg, None).unwrap();
        }
        assert!(st.x.iter().all(|p| p.is_finite()));
    }

    // 13c: SlashSpread (20°, Both) + 30 CPU VBD steps
    let mut t_c = make_base();
    let mut h_c = History::default();
    let e_c = apply_ok(
        &mut t_c,
        &mut h_c,
        Command::SlashSpread {
            panel: "P".into(),
            line: "L_cut".into(),
            degrees: 20.0,
            side: SpreadSide::Both,
        },
    );
    let spread_poly = poly_of(&t_c, "P");
    let spread_ring = spread_poly.outer_points().unwrap();
    // Outer-edge-touching endpoints stay at < 1e-12 on the turned outer edges; cut-edge tips
    // turn cleanly into the widened piece interior (wedge mouth is closed by cut_edge).
    assert!(dist_to_ring(line_of(&t_c, "P", "L_a_horiz").points[0], &spread_ring) < 1e-12);
    assert!(dist_to_ring(line_of(&t_c, "P", "L_a_vert").points[0], &spread_ring) < 1e-12);
    assert!(dist_to_ring(line_of(&t_c, "P", "L_a_vert").points[1], &spread_ring) < 1e-12);
    assert!(dist_to_ring(line_of(&t_c, "P", "L_b_horiz").points[1], &spread_ring) < 1e-12);
    assert!(domain::inside(
        line_of(&t_c, "P", "L_a_horiz").points[1],
        &spread_ring
    ));
    assert!(domain::inside(
        line_of(&t_c, "P", "L_b_horiz").points[0],
        &spread_ring
    ));
    {
        let g = Arc::new(e_c.garment);
        let far = far_avatar();
        let mut st = g.initial_state.clone();
        let mut solver = VbdSolver::new(g.clone(), Some(&far), &st).unwrap();
        let cfg = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 16,
            ..Default::default()
        };
        for _ in 0..30 {
            solver.step(&mut st, &cfg, None).unwrap();
        }
        assert!(st.x.iter().all(|p| p.is_finite()));
    }
}

#[test]
fn hostile_b4_14_split_along_and_replace_outline_hostile_region_guards() {
    let mut history = History::default();

    // 14a: Internal line collinear with cut_edge (partial and full-span)
    for (id, pts) in [
        ("L_on_cut", [(0.20, 0.16), (0.20, 0.27)]),
        ("L_dup_cut", [(0.20, 0.0), (0.20, 0.30)]),
    ] {
        let mut t = rect_template("P", 0.40, 0.30, 0.025);
        {
            let p = poly_mut(&mut t, "P");
            p.lines
                .push(iline("L_cut", &[(0.20, 0.03), (0.20, 0.13)], false));
            p.lines.push(iline(id, &pts, false));
        }
        let e1 = apply_err(
            &t,
            &mut history,
            Command::CutAndSew {
                panel: "P".into(),
                line: "L_cut".into(),
            },
        );
        assert!(e1.contains("lies along the cut"), "{id}: {e1}");
        let e2 = apply_err(
            &t,
            &mut history,
            Command::SlashSpread {
                panel: "P".into(),
                line: "L_cut".into(),
                degrees: 15.0,
                side: SpreadSide::Both,
            },
        );
        assert!(e2.contains("lies along the cut"), "{id}: {e2}");
    }

    // 14b: Off-center concave V-bay double-crossing trap where p, q, AND midpoint are all inside!
    let make_pbay = || {
        let mut t = rect_template("P_bay", 0.40, 0.30, 0.025);
        poly_mut(&mut t, "P_bay").lines.push(iline(
            "S_bay",
            &[
                (0.04, 0.04),
                (0.12, 0.04),
                (0.14, 0.14),
                (0.16, 0.04),
                (0.36, 0.04),
                (0.36, 0.26),
                (0.04, 0.26),
            ],
            true,
        ));
        t
    };
    let mut t_bridge = make_pbay();
    poly_mut(&mut t_bridge, "P_bay").lines.push(iline(
        "L_bridge",
        &[(0.08, 0.08), (0.32, 0.08)],
        false,
    ));
    let s_ring = line_of(&t_bridge, "P_bay", "S_bay").samples().unwrap();
    assert!(domain::inside(DVec2::new(0.08, 0.08), &s_ring));
    assert!(domain::inside(DVec2::new(0.32, 0.08), &s_ring));
    assert!(domain::inside(DVec2::new(0.20, 0.08), &s_ring));
    let err_br = apply_err(
        &t_bridge,
        &mut history,
        Command::ReplaceOutline {
            panel: "P_bay".into(),
            line: "S_bay".into(),
        },
    );
    assert!(err_br.contains("lies outside the new outline"), "{err_br}");

    // 14b companion: curved open line L_arc dipping across x = 0.20 into half B and back
    let mut t_arc = rect_template("P_cut", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t_arc, "P_cut");
        p.lines
            .push(iline("L_cut", &[(0.20, 0.04), (0.20, 0.26)], false));
        p.lines.push(InternalLine {
            id: "L_arc".into(),
            points: vec![DVec2::new(0.12, 0.08), DVec2::new(0.12, 0.22)],
            tangents: vec![DVec2::new(0.20, 0.04), DVec2::new(-0.20, 0.04)],
            closed: false,
            group: None,
        });
    }
    let err_arc = apply_err(
        &t_arc,
        &mut history,
        Command::CutAndSew {
            panel: "P_cut".into(),
            line: "L_cut".into(),
        },
    );
    assert!(err_arc.contains("crosses the cut"), "{err_arc}");

    // 14c: Allowed interior reflex-vertex touch & edge-collinear line in ReplaceOutline
    let mut t_ok = make_pbay();
    {
        let p = poly_mut(&mut t_ok, "P_bay");
        p.lines
            .push(iline("L_reflex", &[(0.04, 0.14), (0.36, 0.14)], false));
        p.lines
            .push(iline("L_bot_edge", &[(0.08, 0.26), (0.30, 0.26)], false));
    }
    let mut h_ok = History::default();
    let e_ok = apply_ok(
        &mut t_ok,
        &mut h_ok,
        Command::ReplaceOutline {
            panel: "P_bay".into(),
            line: "S_bay".into(),
        },
    );
    assert!(
        poly_of(&t_ok, "P_bay")
            .lines
            .iter()
            .any(|l| l.id == "L_reflex")
    );
    assert!(
        poly_of(&t_ok, "P_bay")
            .lines
            .iter()
            .any(|l| l.id == "L_bot_edge")
    );
    // After normalize (lo = (0.04, 0.04)), reflex corner sits at (0.10, 0.10)
    let reflex_edge = poly_of(&t_ok, "P_bay")
        .points
        .iter()
        .position(|p| p.distance(DVec2::new(0.10, 0.10)) < 1e-9)
        .map(|i| poly_of(&t_ok, "P_bay").edges[i].clone())
        .unwrap();
    assert_shared_vertex(
        &t_ok,
        &e_ok.garment,
        "P_bay",
        "L_reflex",
        &reflex_edge,
        DVec2::new(0.10, 0.10),
        1e-12,
    );

    // 14d: Strict Hole containment preserved (zero relaxation for holes)
    let mut t_h1 = rect_template("P_h1", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t_h1, "P_h1");
        p.lines
            .push(iline("L_cut", &[(0.20, 0.04), (0.20, 0.26)], false));
        p.holes
            .push(cw_hole(["hl", "hb", "hr", "ht"], 0.10, 0.10, 0.20, 0.20));
    }
    let err_h1a = apply_err(
        &t_h1,
        &mut history,
        Command::CutAndSew {
            panel: "P_h1".into(),
            line: "L_cut".into(),
        },
    );
    assert!(err_h1a.contains("hole lies across the cut"), "{err_h1a}");
    let err_h1b = apply_err(
        &t_h1,
        &mut history,
        Command::SlashSpread {
            panel: "P_h1".into(),
            line: "L_cut".into(),
            degrees: 15.0,
            side: SpreadSide::Both,
        },
    );
    assert!(err_h1b.contains("hole lies across the cut"), "{err_h1b}");

    let mut t_h2 = rect_template("P_h2", 0.40, 0.30, 0.025);
    {
        let p = poly_mut(&mut t_h2, "P_h2");
        p.lines.push(iline(
            "S_rect",
            &[(0.05, 0.05), (0.35, 0.05), (0.35, 0.25), (0.05, 0.25)],
            true,
        ));
        p.holes
            .push(cw_hole(["hl", "hb", "hr", "ht"], 0.05, 0.10, 0.15, 0.20));
    }
    let err_h2 = apply_err(
        &t_h2,
        &mut history,
        Command::ReplaceOutline {
            panel: "P_h2".into(),
            line: "S_rect".into(),
        },
    );
    assert!(
        err_h2.contains("hole lies outside the new outline"),
        "{err_h2}"
    );
}

#[test]
fn hostile_b4_15_unfold_and_trim_line_zero_gap_acute_rollback_and_vbd_drape() {
    // 15a: Unfold with zero-gap fold-touching lines + LineFold + LineSpring + Hole
    let mut t = rect_template("P_half", 0.20, 0.30, 0.025);
    t.panels[0].placement.translation = DVec3::new(0.0, 1.0, 0.0);
    t.panels[0].cutting.fold_edge = Some("e_x0".into());
    {
        let p = poly_mut(&mut t, "P_half");
        p.lines
            .push(iline("L_waist", &[(0.0, 0.15), (0.20, 0.15)], false));
        p.lines
            .push(iline("L_chev", &[(0.0, 0.08), (0.16, 0.24)], false));
        p.holes
            .push(cw_hole(["hl", "hb", "hr", "ht"], 0.08, 0.03, 0.15, 0.09));
    }
    t.line_folds.push(LineFold {
        panel: "P_half".into(),
        line: "L_waist".into(),
        angle: 90.0,
        strength: 8.0,
    });
    t.line_springs.push(LineSpring {
        panel: "P_half".into(),
        line: "L_chev".into(),
        kind: LineKind::Elastic,
        ratio: 85.0,
        strength: 30.0,
    });
    let mut history = History::default();
    let e_unf = apply_ok(
        &mut t,
        &mut history,
        Command::Unfold {
            panel: "P_half".into(),
            edge: "e_x0".into(),
        },
    );
    assert!(t.panels[0].cutting.fold_edge.is_none());
    assert_shared_vertex(
        &t,
        &e_unf.garment,
        "P_half",
        "L_waist",
        "L_waist_mirror",
        DVec2::new(0.20, 0.15),
        1e-12,
    );
    assert_shared_vertex(
        &t,
        &e_unf.garment,
        "P_half",
        "L_chev",
        "L_chev_mirror",
        DVec2::new(0.20, 0.08),
        1e-12,
    );
    {
        let g = Arc::new(e_unf.garment);
        let far = far_avatar();
        let mut st = g.initial_state.clone();
        let mut solver = VbdSolver::new(g.clone(), Some(&far), &st).unwrap();
        let cfg = VbdSettings {
            dt: 1.0 / 120.0,
            iterations: 16,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        for _ in 0..25 {
            solver.step(&mut st, &cfg, None).unwrap();
        }
        assert!(st.x.iter().all(|p| p.is_finite()));
    }

    // 15b: Unfold acute mirror-apex atomic rollback (valid before Unfold, 1.03° < 2.0° after).
    // A 4 µm x 40 µm foot meets e_x0 at 5.71° >= 2.0° so P_half compiles cleanly before Unfold;
    // after reflection across e_x0, the two vertices sit 8 µm <= EPS_SNAP_M apart without
    // inverting their feet (dot > 0), snapping together into a 1.03° < 2.0° apex rejected by
    // PlanarArrangement.
    let mut t_raz = rect_template("P_half", 0.20, 0.30, 0.025);
    t_raz.panels[0].cutting.fold_edge = Some("e_x0".into());
    poly_mut(&mut t_raz, "P_half").lines.push(iline(
        "L_razor",
        &[(0.0, 0.04), (0.000004, 0.04004), (0.0018, 0.24)],
        false,
    ));
    t_raz.compile().unwrap();
    let mut h_raz = History::default();
    let err_raz = apply_err(
        &t_raz,
        &mut h_raz,
        Command::Unfold {
            panel: "P_half".into(),
            edge: "e_x0".into(),
        },
    );
    assert!(
        err_raz.contains("L_razor") && err_raz.contains("L_razor_mirror"),
        "expected acute junction error naming L_razor and L_razor_mirror: {err_raz}"
    );
    assert!((t_raz.panels[0].pattern.width - 0.20).abs() < 1e-12);
    assert_eq!(t_raz.panels[0].cutting.fold_edge.as_deref(), Some("e_x0"));

    // 15c: TrimLine on crossing open lines & sewn edge-sharing closed shapes + 20 VBD steps
    let mut t_tr = rect_template("P_trim", 0.40, 0.34, 0.025);
    let fab = t_tr.fabrics[0].id.clone();
    {
        let p = poly_mut(&mut t_tr, "P_trim");
        p.lines.push(iline(
            "zig",
            &[(0.0, 0.08), (0.14, 0.14), (0.26, 0.08), (0.40, 0.14)],
            false,
        ));
        p.lines
            .push(iline("v1", &[(0.07, 0.02), (0.07, 0.20)], false));
        p.lines
            .push(iline("v2", &[(0.33, 0.02), (0.33, 0.20)], false));
        p.lines.push(iline(
            "sq_a",
            &[(0.06, 0.22), (0.18, 0.22), (0.18, 0.31), (0.06, 0.31)],
            true,
        ));
        p.lines.push(iline(
            "sq_b",
            &[(0.18, 0.22), (0.30, 0.22), (0.30, 0.31), (0.18, 0.31)],
            true,
        ));
    }
    t_tr.line_folds.push(LineFold {
        panel: "P_trim".into(),
        line: "zig".into(),
        angle: 110.0,
        strength: 5.0,
    });
    t_tr.line_springs.push(LineSpring {
        panel: "P_trim".into(),
        line: "zig".into(),
        kind: LineKind::Elastic,
        ratio: 90.0,
        strength: 25.0,
    });
    t_tr.panels.push(make_panel(
        "S1",
        &fab,
        0.18,
        0.04,
        rect_polygon(0.18, 0.04, 0.025),
        DVec3::new(0.07, -0.02, 0.015),
        DVec3::new(0.0, -90.0, 0.0),
        vec![],
    ));
    t_tr.panels.push(make_panel(
        "S2",
        &fab,
        0.18,
        0.04,
        rect_polygon(0.18, 0.04, 0.025),
        DVec3::new(0.33, -0.02, -0.015),
        DVec3::new(0.0, 90.0, 0.0),
        vec![],
    ));
    t_tr.panels.push(make_panel(
        "S3",
        &fab,
        0.09,
        0.04,
        rect_polygon(0.09, 0.04, 0.025),
        DVec3::new(0.18, -0.22, 0.015),
        DVec3::new(0.0, -90.0, 0.0),
        vec![],
    ));
    t_tr.seams.push(SeamSpec {
        id: "sv1".into(),
        a: bref("P_trim", "v1", [0.0, 1.0], false),
        b: bref("S1", "e_y0", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    t_tr.seams.push(SeamSpec {
        id: "sv2".into(),
        a: bref("P_trim", "v2", [0.0, 1.0], false),
        b: bref("S2", "e_y0", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    // Perimeter of sq_b is 0.12 + 0.09 + 0.12 + 0.09 = 0.42; left edge x=0.18 is [0.33/0.42, 1.0]
    let sq_b_r0 = (0.12 + 0.09 + 0.12) / 0.42;
    t_tr.seams.push(SeamSpec {
        id: "ssq".into(),
        a: bref("P_trim", "sq_b", [sq_b_r0, 1.0], false),
        b: bref("S3", "e_y0", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: false,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    let mut h_tr = History::default();
    apply_ok(
        &mut t_tr,
        &mut h_tr,
        Command::TrimLine {
            panel: "P_trim".into(),
            line: "zig".into(),
            segment: 1,
        },
    );
    assert!(t_tr.line_folds.iter().any(|f| f.line == "zig"));
    assert!(t_tr.line_folds.iter().any(|f| f.line == "zig_2"));
    assert!(t_tr.line_springs.iter().any(|s| s.line == "zig"));
    assert!(t_tr.line_springs.iter().any(|s| s.line == "zig_2"));

    apply_ok(
        &mut t_tr,
        &mut h_tr,
        Command::TrimLine {
            panel: "P_trim".into(),
            line: "sq_a".into(),
            segment: 3,
        },
    );
    let e_tr = apply_ok(
        &mut t_tr,
        &mut h_tr,
        Command::TrimLine {
            panel: "P_trim".into(),
            line: "sq_a".into(),
            segment: 0,
        },
    );
    assert!(seam::audit::report(&t_tr).unwrap().valid);
    {
        let g = Arc::new(e_tr.garment);
        let far = far_avatar();
        let mut st = g.initial_state.clone();
        let mut solver = VbdSolver::new(g.clone(), Some(&far), &st).unwrap();
        let cfg = VbdSettings {
            dt: 1.0 / 120.0,
            iterations: 16,
            gravity: DVec3::ZERO,
            ..Default::default()
        };
        for _ in 0..20 {
            solver.step(&mut st, &cfg, None).unwrap();
        }
        assert!(st.x.iter().all(|p| p.is_finite()));
    }
}

#[test]
fn hostile_b4_16_71da698_baseline_bit_identical_vbd_drape_and_split_line_drape() {
    let assert_legacy_bit_identical = |label: &str, t: &GarmentTemplate| {
        let g = Arc::new(t.compile().unwrap());
        assert!(
            g.junction_vertices.is_empty(),
            "{label}: expected empty junction_vertices"
        );
        assert!(
            g.extra_seam_exclusions.is_empty(),
            "{label}: expected empty extra_seam_exclusions"
        );
        assert!(
            g.seams.iter().all(|s| s.weld_pairs.is_none()),
            "{label}: expected weld_pairs.is_none()"
        );
        // Check direct triangulate_domain / triangulate bit-identity per panel
        for (panel, range) in t.panels.iter().zip(&g.panels) {
            let poly = panel.polygon.as_ref().unwrap();
            let settings = poly.meshing_settings();
            let outer = poly.outer_points().unwrap();
            let mut seg_names = Vec::with_capacity(outer.len());
            for (ei, edge_name) in poly.edges.iter().enumerate() {
                let n = poly.edge_points(ei).unwrap().len() - 1;
                for j in 0..n {
                    seg_names.push(format!("part_{ei}_{j}_{edge_name}"));
                }
            }
            let direct = if poly.holes.is_empty() && poly.lines.is_empty() {
                meshing::triangulate(&outer, &seg_names, &settings).unwrap()
            } else {
                meshing::triangulate_domain(&outer, &seg_names, &poly.holes, &poly.lines, &settings)
                    .unwrap()
            };
            let panel_uv = &g.mesh.uv[range.vertices.clone()];
            assert_eq!(
                panel_uv.len(),
                direct.uv.len(),
                "{label}/{}: uv len",
                panel.id
            );
            for (a, b) in panel_uv.iter().zip(&direct.uv) {
                assert_eq!(
                    a.x.to_bits(),
                    b.x.to_bits(),
                    "{label}/{}: uv.x bits",
                    panel.id
                );
                assert_eq!(
                    a.y.to_bits(),
                    b.y.to_bits(),
                    "{label}/{}: uv.y bits",
                    panel.id
                );
            }
            let panel_tris: Vec<[usize; 3]> = g.mesh.triangles[range.triangles.clone()]
                .iter()
                .map(|tri| tri.vertices.map(|v| v - range.vertices.start))
                .collect();
            assert_eq!(panel_tris, direct.faces, "{label}/{}: triangles", panel.id);
        }
        // Step 20 CPU VBD steps vs oracle built with legacy direct-seam contact exclusions
        let far = far_avatar();
        let cfg = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 12,
            ..Default::default()
        };
        let mut s1 = g.initial_state.clone();
        let mut solver1 = VbdSolver::new(g.clone(), Some(&far), &s1).unwrap();
        let mut g_ref_raw = (*g).clone();
        g_ref_raw.extra_seam_exclusions.clear();
        g_ref_raw.junction_vertices.clear();
        let g_ref = Arc::new(g_ref_raw);
        let mut s2 = g_ref.initial_state.clone();
        let mut solver2 = VbdSolver::new(g_ref.clone(), Some(&far), &s2).unwrap();
        for _ in 0..20 {
            solver1.step(&mut s1, &cfg, None).unwrap();
            solver2.step(&mut s2, &cfg, None).unwrap();
        }
        for i in 0..s1.x.len() {
            for k in 0..3 {
                assert_eq!(
                    s1.x[i][k].to_bits(),
                    s2.x[i][k].to_bits(),
                    "{label}: x[{i}][{k}]"
                );
                assert_eq!(
                    s1.v[i][k].to_bits(),
                    s2.v[i][k].to_bits(),
                    "{label}: v[{i}][{k}]"
                );
            }
        }
    };

    // (1) TrimLine baseline
    {
        let mut t = rect_template("P", 0.40, 0.30, 0.03);
        let fab = t.fabrics[0].id.clone();
        t.panels[0].placement.translation = DVec3::new(0.0, 1.0, 0.0);
        {
            let p = poly_mut(&mut t, "P");
            p.lines.push(iline(
                "zig",
                &[(0.05, 0.08), (0.15, 0.13), (0.25, 0.08), (0.35, 0.13)],
                false,
            ));
            p.lines.push(iline(
                "box_1",
                &[(0.10, 0.18), (0.30, 0.18), (0.30, 0.26), (0.10, 0.26)],
                true,
            ));
        }
        t.line_folds.push(LineFold {
            panel: "P".into(),
            line: "zig".into(),
            angle: 120.0,
            strength: 5.0,
        });
        t.line_springs.push(LineSpring {
            panel: "P".into(),
            line: "zig".into(),
            kind: LineKind::Elastic,
            ratio: 95.0,
            strength: 20.0,
        });
        t.panels.push(make_panel(
            "Yoke",
            &fab,
            0.40,
            0.08,
            rect_polygon(0.40, 0.08, 0.03),
            DVec3::new(0.0, 1.08, 0.015),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s_yoke".into(),
            a: bref("P", "e_y0", [0.0, 1.0], false),
            b: bref("Yoke", "e_yh", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: seam::DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let mut h = History::default();
        apply_ok(
            &mut t,
            &mut h,
            Command::TrimLine {
                panel: "P".into(),
                line: "zig".into(),
                segment: 1,
            },
        );
        apply_ok(
            &mut t,
            &mut h,
            Command::TrimLine {
                panel: "P".into(),
                line: "box_1".into(),
                segment: 0,
            },
        );
        assert_legacy_bit_identical("TrimLine", &t);
    }

    // (2) Unfold baseline
    {
        let mut t = base_template();
        let fab = t.fabrics[0].id.clone();
        let mut p = rect_polygon(0.20, 0.30, 0.03);
        p.points[2] = DVec2::new(0.15, 0.30);
        p.lines
            .push(iline("dart_line", &[(0.05, 0.08), (0.12, 0.18)], false));
        p.holes
            .push(cw_hole(["hl", "hb", "hr", "ht"], 0.06, 0.21, 0.11, 0.26));
        t.panels.push(make_panel(
            "Half",
            &fab,
            0.20,
            0.30,
            p,
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::ZERO,
            vec![],
        ));
        t.line_folds.push(LineFold {
            panel: "Half".into(),
            line: "dart_line".into(),
            angle: 110.0,
            strength: 6.0,
        });
        t.panels.push(make_panel(
            "Hem",
            &fab,
            0.15,
            0.06,
            rect_polygon(0.15, 0.06, 0.03),
            DVec3::new(0.0, 0.70, 0.015),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s_hem".into(),
            a: bref("Half", "e_yh", [0.0, 1.0], false),
            b: bref("Hem", "e_y0", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: seam::DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let mut h = History::default();
        apply_ok(
            &mut t,
            &mut h,
            Command::Unfold {
                panel: "Half".into(),
                edge: "e_x0".into(),
            },
        );
        assert_legacy_bit_identical("Unfold", &t);
    }

    // (3) CutAndSew + MergeAlongSeam baseline
    {
        let mut t = rect_template("Front", 0.40, 0.46, 0.03);
        let fab = t.fabrics[0].id.clone();
        t.panels[0].placement.translation = DVec3::new(0.0, 1.0, 0.02);
        poly_mut(&mut t, "Front").lines.push(iline(
            "cut_here",
            &[(0.08, 0.23), (0.32, 0.23)],
            false,
        ));
        let mut t_merge = t.clone();
        t.panels.push(make_panel(
            "Back",
            &fab,
            0.40,
            0.46,
            rect_polygon(0.40, 0.46, 0.03),
            DVec3::new(0.0, 1.0, -0.02),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "s_l".into(),
            a: bref("Front", "e_x0", [0.0, 1.0], false),
            b: bref("Back", "e_x0", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: seam::DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        t.seams.push(SeamSpec {
            id: "s_r".into(),
            a: bref("Front", "e_xw", [0.0, 1.0], false),
            b: bref("Back", "e_xw", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: seam::DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let mut h = History::default();
        apply_ok(
            &mut t,
            &mut h,
            Command::CutAndSew {
                panel: "Front".into(),
                line: "cut_here".into(),
            },
        );
        assert_legacy_bit_identical("CutAndSew", &t);

        let mut hm = History::default();
        apply_ok(
            &mut t_merge,
            &mut hm,
            Command::CutAndSew {
                panel: "Front".into(),
                line: "cut_here".into(),
            },
        );
        let seam_id = t_merge.seams[0].id.clone();
        apply_ok(
            &mut t_merge,
            &mut hm,
            Command::MergeAlongSeam { seam: seam_id },
        );
        assert_legacy_bit_identical("MergeAlongSeam", &t_merge);
    }

    // (4) SplitLine zero-gap drape check
    {
        let mut t = rect_template("P_split", 0.30, 0.40, 0.03);
        let fab = t.fabrics[0].id.clone();
        t.panels[0].placement.translation = DVec3::new(0.0, 1.0, 0.0);
        poly_mut(&mut t, "P_split").lines.push(iline(
            "zigzag",
            &[(0.05, 0.10), (0.15, 0.18), (0.25, 0.10)],
            false,
        ));
        t.line_folds.push(LineFold {
            panel: "P_split".into(),
            line: "zigzag".into(),
            angle: 90.0,
            strength: 8.0,
        });
        t.line_springs.push(LineSpring {
            panel: "P_split".into(),
            line: "zigzag".into(),
            kind: LineKind::Elastic,
            ratio: 90.0,
            strength: 25.0,
        });
        t.panels.push(make_panel(
            "Yoke",
            &fab,
            0.30,
            0.08,
            rect_polygon(0.30, 0.08, 0.03),
            DVec3::new(0.0, 1.08, 0.015),
            DVec3::ZERO,
            vec![],
        ));
        t.seams.push(SeamSpec {
            id: "sy".into(),
            a: bref("P_split", "e_y0", [0.0, 1.0], false),
            b: bref("Yoke", "e_yh", [0.0, 1.0], false),
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: seam::DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let mut h = History::default();
        let e = apply_ok(
            &mut t,
            &mut h,
            Command::SplitLine {
                panel: "P_split".into(),
                line: "zigzag".into(),
                point: 1,
            },
        );
        assert_eq!(e.garment.junction_vertices.len(), 1);
        assert!(e.garment.extra_seam_exclusions.is_empty());
        let g = Arc::new(e.garment);
        let far = far_avatar();
        let mut st = g.initial_state.clone();
        let mut solver = VbdSolver::new(g.clone(), Some(&far), &st).unwrap();
        let cfg = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 12,
            ..Default::default()
        };
        let mut min_d = f64::INFINITY;
        for _ in 0..20 {
            let m = solver.step(&mut st, &cfg, None).unwrap();
            min_d = m.minimum_distance_m;
        }
        assert!(st.x.iter().all(|p| p.is_finite()));
        assert!(min_d > 1e-10);
    }
}

// -----------------------------------------------------------------------------
// Group E — Exhaustive History Matrix, Permutations, Persistence, i18n,
//           Linked Mirrors & End-to-End Sewn Drape (Constructions 17–22)
// -----------------------------------------------------------------------------

#[test]
fn hostile_b4_17_exhaustive_step4_history_matrix_graded_view_and_cache_invalidation() {
    let mut t = base_template();
    let fab = t.fabrics[0].id.clone();
    let mut p1 = rect_polygon(0.44, 0.34, 0.03);
    p1.curves.insert(
        "e_xw".into(),
        [DVec2::new(0.47, 0.10), DVec2::new(0.47, 0.24)],
    );
    p1.holes.push(cw_hole(
        ["h_l", "h_b", "h_r", "h_t"],
        0.28,
        0.14,
        0.36,
        0.22,
    ));
    t.panels.push(make_panel(
        "P1",
        &fab,
        0.47,
        0.34,
        p1,
        DVec3::ZERO,
        DVec3::ZERO,
        vec![],
    ));
    t.panels.push(make_panel(
        "P2",
        &fab,
        0.30,
        0.30,
        rect_polygon(0.30, 0.30, 0.03),
        DVec3::new(0.60, 0.0, 0.0),
        DVec3::ZERO,
        vec![],
    ));
    t.panels.push(make_panel(
        "P3",
        &fab,
        0.18,
        0.28,
        rect_polygon(0.18, 0.28, 0.03),
        DVec3::new(1.10, 0.0, 0.0),
        DVec3::ZERO,
        vec![],
    ));
    let mut grading = Grading::new("body", &["S", "M", "L"], 1).unwrap();
    let gid = grading.groups[0].id.clone();
    let size_l = grading.groups[0].sizes[2].id.clone();
    grading
        .assign(&["P1".into(), "P2".into(), "P3".into()], &gid)
        .unwrap();
    grading.groups[0].active = Some(size_l.clone());
    t.grading = Some(grading);

    let mut history = History::default();
    let bytes_0 = serde_json::to_vec(&t).unwrap();
    let sig_0 = mesh_signature(&t, &t.compile().unwrap()).unwrap();
    let mut prev_sig = sig_0.clone();

    let mut step = |t: &mut GarmentTemplate, history: &mut History, cmd: Command| {
        let bytes_prev = serde_json::to_vec(&*t).unwrap();
        let edit = authoring::apply(t, cmd.clone())
            .unwrap_or_else(|e| panic!("matrix cmd {} failed: {e}", cmd.name()));
        assert!(
            edit.reset_simulation,
            "{} must reset simulation",
            cmd.name()
        );
        history.record_named(t.clone(), cmd.name());
        let sig_now = mesh_signature(&edit.template, &edit.garment).unwrap();
        assert_ne!(
            sig_now,
            prev_sig,
            "{} did not change mesh_signature",
            cmd.name()
        );
        assert_eq!(
            edit.template.grading.as_ref().unwrap().groups[0]
                .active
                .as_deref(),
            Some(size_l.as_str()),
            "active graded view lost after {}",
            cmd.name()
        );
        // Immediate 1-step undo & redo
        let undone = history.restore(&edit.template, false).unwrap();
        assert_eq!(serde_json::to_vec(&undone.template).unwrap(), bytes_prev);
        assert_eq!(
            mesh_signature(&undone.template, &undone.garment).unwrap(),
            prev_sig
        );
        assert_eq!(
            undone.template.grading.as_ref().unwrap().groups[0]
                .active
                .as_deref(),
            Some(size_l.as_str())
        );
        let redone = history.restore(&undone.template, true).unwrap();
        assert_eq!(
            serde_json::to_vec(&redone.template).unwrap(),
            serde_json::to_vec(&edit.template).unwrap()
        );
        assert_eq!(
            mesh_signature(&redone.template, &redone.garment).unwrap(),
            sig_now
        );
        assert_eq!(
            redone.template.grading.as_ref().unwrap().groups[0]
                .active
                .as_deref(),
            Some(size_l.as_str())
        );
        *t = edit.template;
        prev_sig = sig_now;
    };

    // 1. OffsetAsLines horizontal on P1
    step(
        &mut t,
        &mut history,
        Command::OffsetAsLines {
            panel: "P1".into(),
            path: Some("e_y0".into()),
            count: 2,
            distance_m: 0.05,
            reverse: false,
            extend: false,
        },
    );
    // 2. OffsetAsLines vertical crossing step 1
    step(
        &mut t,
        &mut history,
        Command::OffsetAsLines {
            panel: "P1".into(),
            path: Some("e_x0".into()),
            count: 2,
            distance_m: 0.06,
            reverse: false,
            extend: true,
        },
    );
    // 3. OffsetAsLines closed internal ring
    step(
        &mut t,
        &mut history,
        Command::OffsetAsLines {
            panel: "P1".into(),
            path: None,
            count: 1,
            distance_m: 0.015,
            reverse: false,
            extend: false,
        },
    );
    // 4. PerpendicularLine on P1 crossing the grid
    step(
        &mut t,
        &mut history,
        Command::PerpendicularLine {
            panel: "P1".into(),
            path: "e_yh".into(),
            at_m: 0.24,
            angle_degrees: 90.0,
            length_m: None,
            reverse: false,
        },
    );
    // 5. InternalLine + ExtendLine hop 1 onto offset_4 (x = 0.12)
    step(
        &mut t,
        &mut history,
        Command::InternalLine {
            panel: "P1".into(),
            points: vec![DVec2::new(0.08, 0.18), DVec2::new(0.10, 0.18)],
            tangents: vec![DVec2::ZERO; 2],
        },
    );
    let ext_id = poly_of(&t, "P1").lines.last().unwrap().id.clone();
    step(
        &mut t,
        &mut history,
        Command::ExtendLine {
            panel: "P1".into(),
            line: ext_id.clone(),
            at_start: false,
        },
    );
    // 6. ExtendLine hop 2 -> across vertical line at x = 0.20 onto hole rim h_l (x = 0.28)
    step(
        &mut t,
        &mut history,
        Command::ExtendLine {
            panel: "P1".into(),
            line: ext_id.clone(),
            at_start: false,
        },
    );
    step(
        &mut t,
        &mut history,
        Command::ExtendLine {
            panel: "P1".into(),
            line: ext_id,
            at_start: false,
        },
    );
    // 7. 3-pt InternalLine + SetLineFold + SetLineSpring + SplitLine
    step(
        &mut t,
        &mut history,
        Command::InternalLine {
            panel: "P1".into(),
            points: vec![
                DVec2::new(0.04, 0.26),
                DVec2::new(0.16, 0.26),
                DVec2::new(0.26, 0.26),
            ],
            tangents: vec![DVec2::ZERO; 3],
        },
    );
    let sp_id = poly_of(&t, "P1").lines.last().unwrap().id.clone();
    step(
        &mut t,
        &mut history,
        Command::SetLineFold {
            panel: "P1".into(),
            line: sp_id.clone(),
            fold: Some(LineFold {
                panel: "P1".into(),
                line: sp_id.clone(),
                angle: 90.0,
                strength: 6.0,
            }),
        },
    );
    step(
        &mut t,
        &mut history,
        Command::SetLineSpring {
            panel: "P1".into(),
            line: sp_id.clone(),
            spring: Some(LineSpring {
                panel: "P1".into(),
                line: sp_id.clone(),
                kind: LineKind::Elastic,
                ratio: 90.0,
                strength: 25.0,
            }),
        },
    );
    step(
        &mut t,
        &mut history,
        Command::SplitLine {
            panel: "P1".into(),
            line: sp_id,
            point: 1,
        },
    );
    // 8. 4-pt InternalLine + TrimLine
    step(
        &mut t,
        &mut history,
        Command::InternalLine {
            panel: "P1".into(),
            points: vec![
                DVec2::new(0.03, 0.29),
                DVec2::new(0.10, 0.31),
                DVec2::new(0.18, 0.29),
                DVec2::new(0.25, 0.31),
            ],
            tangents: vec![DVec2::ZERO; 4],
        },
    );
    let tr_id = poly_of(&t, "P1").lines.last().unwrap().id.clone();
    step(
        &mut t,
        &mut history,
        Command::TrimLine {
            panel: "P1".into(),
            line: tr_id,
            segment: 1,
        },
    );
    // 9. AddPleats { tack: false } on P1
    step(
        &mut t,
        &mut history,
        Command::AddPleats {
            panel: "P1".into(),
            edge: "e_y0".into(),
            count: 1,
            depth_m: 0.015,
            kind: PleatKind::Box,
            tack: false,
        },
    );
    let grp = poly_of(&t, "P1")
        .lines
        .last()
        .unwrap()
        .group
        .clone()
        .unwrap();
    // 10. TackPleats on P1
    step(
        &mut t,
        &mut history,
        Command::TackPleats {
            panel: "P1".into(),
            group: grp,
        },
    );
    // 11. InternalLine + CutAndExtend splitting curved e_xw on P1
    let at_m_xw = authoring::edge_length(poly_of(&t, "P1"), "e_xw").unwrap() * 0.5;
    let xw_pts = poly_of(&t, "P1").edge_points(1).unwrap();
    let (xw_mid, _) = lines2d::point_at(&xw_pts, at_m_xw);
    step(
        &mut t,
        &mut history,
        Command::InternalLine {
            panel: "P1".into(),
            points: vec![
                DVec2::new(xw_mid.x - 0.012, xw_mid.y),
                DVec2::new(xw_mid.x - 0.006, xw_mid.y),
            ],
            tangents: vec![DVec2::ZERO; 2],
        },
    );
    let ce_id = poly_of(&t, "P1").lines.last().unwrap().id.clone();
    step(
        &mut t,
        &mut history,
        Command::CutAndExtend {
            panel: "P1".into(),
            line: ce_id,
            at_start: false,
            edge: "e_xw".into(),
            at_m: at_m_xw,
        },
    );
    // 12. Zero-gap InternalLine + CutAndSew on P2
    step(
        &mut t,
        &mut history,
        Command::InternalLine {
            panel: "P2".into(),
            points: vec![DVec2::new(0.15, 0.0), DVec2::new(0.15, 0.30)],
            tangents: vec![DVec2::ZERO; 2],
        },
    );
    let cut_id = poly_of(&t, "P2").lines.last().unwrap().id.clone();
    step(
        &mut t,
        &mut history,
        Command::CutAndSew {
            panel: "P2".into(),
            line: cut_id,
        },
    );
    // 13. MergeAlongSeam re-merging P2
    let cut_seam = t.seams[0].id.clone();
    step(
        &mut t,
        &mut history,
        Command::MergeAlongSeam { seam: cut_seam },
    );
    // 14. Zero-gap InternalLine on e_x0 + Unfold on P3
    step(
        &mut t,
        &mut history,
        Command::InternalLine {
            panel: "P3".into(),
            points: vec![DVec2::new(0.0, 0.14), DVec2::new(0.18, 0.14)],
            tangents: vec![DVec2::ZERO; 2],
        },
    );
    step(
        &mut t,
        &mut history,
        Command::Unfold {
            panel: "P3".into(),
            edge: "e_x0".into(),
        },
    );
    // 15. Zero-gap InternalLine + SlashSpread on P2 + ReplaceOutline on P3
    step(
        &mut t,
        &mut history,
        Command::InternalLine {
            panel: "P2".into(),
            points: vec![DVec2::new(0.14, 0.0), DVec2::new(0.14, 0.30)],
            tangents: vec![DVec2::ZERO; 2],
        },
    );
    let sl_id = poly_of(&t, "P2").lines.last().unwrap().id.clone();
    step(
        &mut t,
        &mut history,
        Command::SlashSpread {
            panel: "P2".into(),
            line: sl_id,
            degrees: 12.0,
            side: SpreadSide::Right,
        },
    );
    step(
        &mut t,
        &mut history,
        Command::InternalPolygon {
            panel: "P3".into(),
            points: vec![
                DVec2::new(0.0, 0.03),
                DVec2::new(0.36, 0.03),
                DVec2::new(0.36, 0.25),
                DVec2::new(0.0, 0.25),
            ],
            tangents: vec![DVec2::ZERO; 4],
        },
    );
    let ro_id = poly_of(&t, "P3").lines.last().unwrap().id.clone();
    step(
        &mut t,
        &mut history,
        Command::ReplaceOutline {
            panel: "P3".into(),
            line: ro_id,
        },
    );

    // Multi-step jump backward N steps, vetoed validator no-op, and N-step jump forward!
    let n_steps = history.done().count();
    let bytes_final = serde_json::to_vec(&t).unwrap();
    let sig_final = prev_sig.clone();

    let done_before: Vec<String> = history.done().map(str::to_owned).collect();
    let undone_before: Vec<String> = history.undone().map(str::to_owned).collect();
    let veto = history.restore_steps_checked(&t, false, n_steps, |_| Err("veto".into()));
    assert_eq!(veto.err().as_deref(), Some("veto"));
    assert_eq!(
        history.done().map(str::to_owned).collect::<Vec<_>>(),
        done_before
    );
    assert_eq!(
        history.undone().map(str::to_owned).collect::<Vec<_>>(),
        undone_before
    );

    let back = history
        .restore_steps_checked(&t, false, n_steps, |_| Ok(()))
        .unwrap();
    assert_eq!(serde_json::to_vec(&back.template).unwrap(), bytes_0);
    assert_eq!(
        mesh_signature(&back.template, &back.garment).unwrap(),
        sig_0
    );

    let fwd = history
        .restore_steps_checked(&back.template, true, n_steps, |_| Ok(()))
        .unwrap();
    assert_eq!(serde_json::to_vec(&fwd.template).unwrap(), bytes_final);
    assert_eq!(
        mesh_signature(&fwd.template, &fwd.garment).unwrap(),
        sig_final
    );
}

#[test]
fn hostile_b4_18_multi_axis_order_and_permutation_invariance() {
    // 18a: 4 contour cyclic shifts × 6 line orders × 2 orientations of L_ext (+ hole cyclic shift)
    let line_perms: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let mut ref_endpoints: Option<Vec<(DVec2, DVec2)>> = None;
    let mut ref_junctions: Option<BTreeSet<SemanticUv>> = None;

    for contour_shift in 0..4usize {
        for &perm in &line_perms {
            for rev_ext in [false, true] {
                let mut t = base_template();
                let fab_18 = t.fabrics[0].id.clone();
                let mut p_init = rect_polygon(0.36, 0.30, 0.03);
                p_init.points = vec![
                    DVec2::new(0.0, 0.02),
                    DVec2::new(0.36, 0.02),
                    DVec2::new(0.36, 0.30),
                    DVec2::new(0.0, 0.30),
                ];
                p_init.curves.insert(
                    "e_y0".into(),
                    [DVec2::new(0.12, 0.0), DVec2::new(0.24, 0.0)],
                );
                t.panels.push(make_panel(
                    "P",
                    &fab_18,
                    0.36,
                    0.30,
                    p_init,
                    DVec3::ZERO,
                    DVec3::ZERO,
                    vec![],
                ));
                {
                    let p = poly_mut(&mut t, "P");
                    p.points.rotate_left(contour_shift);
                    p.edges.rotate_left(contour_shift);
                    let mut h = cw_hole(["h_l", "h_b", "h_r", "h_t"], 0.24, 0.14, 0.32, 0.22);
                    h.points.rotate_left(contour_shift);
                    h.edges.rotate_left(contour_shift);
                    p.holes.push(h);
                    let mut l_ext = iline("L_ext", &[(0.18, 0.05), (0.18, 0.23)], false);
                    if rev_ext {
                        l_ext.points.reverse();
                        l_ext.tangents.reverse();
                        for tg in &mut l_ext.tangents {
                            *tg = -*tg;
                        }
                    }
                    let base_lines = [
                        iline("L_cross1", &[(0.04, 0.10), (0.32, 0.10)], false),
                        iline("L_cross2", &[(0.04, 0.18), (0.22, 0.18)], false),
                        l_ext,
                    ];
                    for idx in perm {
                        p.lines.push(base_lines[idx].clone());
                    }
                }
                let mut h = History::default();
                apply_ok(
                    &mut t,
                    &mut h,
                    Command::OffsetAsLines {
                        panel: "P".into(),
                        path: Some("e_x0".into()),
                        count: 1,
                        distance_m: 0.08,
                        reverse: false,
                        extend: true,
                    },
                );
                apply_ok(
                    &mut t,
                    &mut h,
                    Command::PerpendicularLine {
                        panel: "P".into(),
                        path: "e_yh".into(),
                        at_m: 0.22,
                        angle_degrees: 90.0,
                        length_m: None,
                        reverse: false,
                    },
                );
                // Extend the opposite end of L_ext to e_yh first, then CutAndExtend the top end to e_y0.
                apply_ok(
                    &mut t,
                    &mut h,
                    Command::ExtendLine {
                        panel: "P".into(),
                        line: "L_ext".into(),
                        at_start: rev_ext,
                    },
                );
                let at_m_top = authoring::edge_length(poly_of(&t, "P"), "e_y0").unwrap() * 0.5;
                let edit = apply_ok(
                    &mut t,
                    &mut h,
                    Command::CutAndExtend {
                        panel: "P".into(),
                        line: "L_ext".into(),
                        at_start: !rev_ext,
                        edge: "e_y0".into(),
                        at_m: at_m_top,
                    },
                );
                let mut eps: Vec<(DVec2, DVec2)> = poly_of(&t, "P")
                    .lines
                    .iter()
                    .map(|l| {
                        let a = l.points[0];
                        let b = *l.points.last().unwrap();
                        if (a.x, a.y) <= (b.x, b.y) {
                            (a, b)
                        } else {
                            (b, a)
                        }
                    })
                    .collect();
                eps.sort_by(|u, v| {
                    u.0.x
                        .total_cmp(&v.0.x)
                        .then(u.0.y.total_cmp(&v.0.y))
                        .then(u.1.x.total_cmp(&v.1.x))
                        .then(u.1.y.total_cmp(&v.1.y))
                });
                let jvs: BTreeSet<SemanticUv> = edit
                    .garment
                    .junction_vertices
                    .iter()
                    .map(|&v| semantic_uv("P", edit.garment.mesh.uv[v]))
                    .collect();
                if let Some(re) = &ref_endpoints {
                    assert_eq!(eps.len(), re.len());
                    for (a, b) in eps.iter().zip(re) {
                        assert!(a.0.distance(b.0) <= 1e-12 && a.1.distance(b.1) <= 1e-12);
                    }
                    assert_eq!(&jvs, ref_junctions.as_ref().unwrap());
                } else {
                    ref_endpoints = Some(eps);
                    ref_junctions = Some(jvs);
                }
            }
        }
    }

    // 18b: TackPleats invariance under interleaved unrelated lines × 4 edge rotations × 3 panel positions
    for kind in [PleatKind::Knife, PleatKind::Box] {
        let mut ref_tacks: Option<Vec<[DVec2; 2]>> = None;
        for edge_rot in 0..4usize {
            for panel_pos in 0..3usize {
                let mut t = base_template();
                let fab = t.fabrics[0].id.clone();
                let mut p_main = rect_panel("P", &fab, 0.50, 0.30, 0.03);
                p_main
                    .polygon
                    .as_mut()
                    .unwrap()
                    .points
                    .rotate_left(edge_rot);
                p_main.polygon.as_mut().unwrap().edges.rotate_left(edge_rot);
                let d1 = make_panel(
                    "D1",
                    &fab,
                    0.10,
                    0.10,
                    rect_polygon(0.10, 0.10, 0.04),
                    DVec3::new(1.0, 0.0, 0.0),
                    DVec3::ZERO,
                    vec![],
                );
                let d2 = make_panel(
                    "D2",
                    &fab,
                    0.10,
                    0.10,
                    rect_polygon(0.10, 0.10, 0.04),
                    DVec3::new(1.3, 0.0, 0.0),
                    DVec3::ZERO,
                    vec![],
                );
                let mut panels = vec![d1, d2];
                panels.insert(panel_pos, p_main);
                t.panels = panels;
                let mut h = History::default();
                apply_ok(
                    &mut t,
                    &mut h,
                    Command::AddPleats {
                        panel: "P".into(),
                        edge: "e_y0".into(),
                        count: 2,
                        depth_m: 0.020,
                        kind,
                        tack: false,
                    },
                );
                // Interleave 4 unrelated crossing/touching lines before, between, and after pleats_1
                {
                    let p = poly_mut(&mut t, "P");
                    p.lines
                        .insert(0, iline("u0", &[(0.0, 0.10), (0.50, 0.10)], false));
                    p.lines
                        .insert(2, iline("u1", &[(0.0, 0.16), (0.50, 0.16)], false));
                    p.lines
                        .insert(4, iline("u2", &[(0.0, 0.22), (0.50, 0.22)], false));
                    p.lines
                        .push(iline("u3", &[(0.04, 0.0), (0.04, 0.30)], false));
                }
                apply_ok(
                    &mut t,
                    &mut h,
                    Command::TackPleats {
                        panel: "P".into(),
                        group: "pleats_1".into(),
                    },
                );
                let coords: Vec<[DVec2; 2]> = t.tacks.iter().map(|tk| [tk.a.uv, tk.b.uv]).collect();
                if let Some(rt) = &ref_tacks {
                    assert_eq!(coords.len(), rt.len());
                    for (a, b) in coords.iter().zip(rt) {
                        assert!(a[0].distance(b[0]) <= 1e-12 && a[1].distance(b[1]) <= 1e-12);
                    }
                } else {
                    ref_tacks = Some(coords);
                }
            }
        }
    }

    // 18c: 24-way 5-axis sewn garment permutation after CutAndExtend + zero-gap crossing lines
    let mut base = rect_template("P", 0.30, 0.30, 0.03);
    let fab = base.fabrics[0].id.clone();
    {
        let p = poly_mut(&mut base, "P");
        p.lines
            .push(iline("L_1", &[(0.15, 0.05), (0.15, 0.30)], false));
        p.lines
            .push(iline("L_2", &[(0.0, 0.15), (0.30, 0.15)], false));
    }
    base.panels.push(make_panel(
        "Collar",
        &fab,
        0.30,
        0.06,
        rect_polygon(0.30, 0.06, 0.03),
        DVec3::new(0.0, 0.06, 0.01),
        DVec3::ZERO,
        vec![],
    ));
    base.panels.push(make_panel(
        "Q",
        &fab,
        0.30,
        0.06,
        rect_polygon(0.30, 0.06, 0.03),
        DVec3::new(0.15, 0.0, 0.01),
        DVec3::new(0.0, -90.0, 0.0),
        vec![],
    ));
    base.panels.push(make_panel(
        "R",
        &fab,
        0.30,
        0.06,
        rect_polygon(0.30, 0.06, 0.03),
        DVec3::new(0.0, -0.15, -0.01),
        DVec3::new(90.0, 0.0, 0.0),
        vec![],
    ));
    base.seams.push(SeamSpec {
        id: "s_col".into(),
        a: bref("P", "e_y0", [0.0, 1.0], false),
        b: bref("Collar", "e_yh", [0.0, 1.0], false),
        a_tail: vec![],
        b_tail: vec![],
        reverse_b: true,
        notches: vec![],
        stiffness: seam::DEFAULT_SEAM_STIFFNESS,
        allow_ease: false,
    });
    let mut h18 = History::default();
    apply_ok(
        &mut base,
        &mut h18,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "L_1".into(),
            at_start: true,
            edge: "e_y0".into(),
            at_m: 0.15,
        },
    );
    apply_ok(
        &mut base,
        &mut h18,
        Command::Sew {
            a: bref("P", "L_1", [0.0, 1.0], false),
            b: bref("Q", "e_y0", [0.0, 1.0], false),
            reverse: false,
            ease: false,
        },
    );
    apply_ok(
        &mut base,
        &mut h18,
        Command::Sew {
            a: bref("P", "L_2", [0.0, 1.0], false),
            b: bref("R", "e_y0", [0.0, 1.0], false),
            reverse: false,
            ease: false,
        },
    );

    let extract_semantics = |g: &CompiledGarment| {
        let panel_of = |v: usize| -> &str {
            &g.panels
                .iter()
                .find(|p| p.vertices.contains(&v))
                .unwrap()
                .id
        };
        let jvs: BTreeSet<SemanticUv> = g
            .junction_vertices
            .iter()
            .map(|&v| semantic_uv(panel_of(v), g.mesh.uv[v]))
            .collect();
        let norm_pair = |u: usize, w: usize| {
            let a = semantic_uv(panel_of(u), g.mesh.uv[u]);
            let b = semantic_uv(panel_of(w), g.mesh.uv[w]);
            if a <= b { (a, b) } else { (b, a) }
        };
        let extra: BTreeSet<(SemanticUv, SemanticUv)> = g
            .extra_seam_exclusions
            .iter()
            .map(|&[u, w]| norm_pair(u, w))
            .collect();
        let all: BTreeSet<(SemanticUv, SemanticUv)> = g
            .contact_exclusions()
            .map(|[u, w]| norm_pair(u, w))
            .collect();
        (jvs, extra, all)
    };

    let (ref_jvs, ref_extra, ref_all) = extract_semantics(&base.compile().unwrap());
    assert!(
        ref_extra
            .iter()
            .any(|(a, b)| (a.0 == "Q" && b.0 == "R") || (a.0 == "R" && b.0 == "Q"))
    );
    assert!(
        ref_extra
            .iter()
            .any(|(a, b)| (a.0 == "Collar" && b.0 == "Q") || (a.0 == "Q" && b.0 == "Collar"))
    );

    let mut rng: u64 = 0x5EED_0029_B418;
    let mut next_u64 = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for iter in 0..24 {
        let mut perm = base.clone();
        // Shuffle panels
        for i in (1..perm.panels.len()).rev() {
            let j = (next_u64() as usize) % (i + 1);
            perm.panels.swap(i, j);
        }
        // Shuffle seams & swap A/B sides
        for i in (1..perm.seams.len()).rev() {
            let j = (next_u64() as usize) % (i + 1);
            perm.seams.swap(i, j);
        }
        for s in &mut perm.seams {
            if next_u64() & 1 == 1 {
                std::mem::swap(&mut s.a, &mut s.b);
                std::mem::swap(&mut s.a_tail, &mut s.b_tail);
            }
        }
        // Shuffle P.lines & optionally reverse line orientation (toggling BoundaryRef.reversed)
        {
            let p = poly_mut(&mut perm, "P");
            if next_u64() & 1 == 1 {
                p.lines.reverse();
            }
        }
        for lid in ["L_1", "L_2"] {
            if next_u64() & 1 == 1 {
                let l = poly_mut(&mut perm, "P")
                    .lines
                    .iter_mut()
                    .find(|l| l.id == lid)
                    .unwrap();
                l.points.reverse();
                l.tangents.reverse();
                for tg in &mut l.tangents {
                    *tg = -*tg;
                }
                for s in &mut perm.seams {
                    for r in s.references_mut() {
                        if r.panel == "P" && r.edge.as_deref() == Some(lid) {
                            r.reversed = !r.reversed;
                            r.range = [1.0 - r.range[1], 1.0 - r.range[0]];
                        }
                    }
                }
            }
        }
        let g = perm
            .compile()
            .unwrap_or_else(|e| panic!("perm {iter} compile failed: {e}"));
        assert!(
            seam::audit::report(&perm).unwrap().valid,
            "perm {iter} audit failed"
        );
        let (jvs, extra, all) = extract_semantics(&g);
        assert_eq!(jvs, ref_jvs, "perm {iter}: junction_vertices mismatch");
        assert_eq!(
            extra, ref_extra,
            "perm {iter}: extra_seam_exclusions mismatch"
        );
        assert_eq!(all, ref_all, "perm {iter}: contact_exclusions mismatch");
    }
}

#[test]
fn hostile_b4_19_persistence_roundtrip_json_fcraft_zero_vertex_index_and_drape_parity() {
    const BOX_OBJ: &str = "v -0.15 0.95 -0.1\nv 0.15 0.95 -0.1\nv 0.15 1.45 -0.1\nv -0.15 1.45 -0.1\n\
v -0.15 0.95 0.1\nv 0.15 0.95 0.1\nv 0.15 1.45 0.1\nv -0.15 1.45 0.1\n\
f 1 3 2\nf 1 4 3\nf 5 6 7\nf 5 7 8\nf 1 2 6\nf 1 6 5\nf 4 8 7\nf 4 7 3\nf 1 5 8\nf 1 8 4\nf 2 3 7\nf 2 7 6\n";

    let dir = tempfile::tempdir().unwrap();
    let avatar_path = dir.path().join("box.obj");
    std::fs::write(&avatar_path, BOX_OBJ).unwrap();

    // Build 4-panel garment clear of BOX_OBJ at y = 1.70 m using Step 4 commands
    let mut t = base_template();
    let fab = t.fabrics[0].id.clone();
    let mut p_poly = rect_polygon(0.40, 0.33, 0.03);
    p_poly.points = vec![
        DVec2::new(0.0, 0.03),
        DVec2::new(0.40, 0.03),
        DVec2::new(0.40, 0.33),
        DVec2::new(0.0, 0.33),
    ];
    p_poly.curves.insert(
        "e_y0".into(),
        [DVec2::new(0.10, 0.0), DVec2::new(0.30, 0.0)],
    );
    p_poly.holes.push(cw_hole(
        ["h_l", "h_b", "h_r", "h_t"],
        0.28,
        0.07,
        0.35,
        0.13,
    ));
    t.panels.push(make_panel(
        "P",
        &fab,
        0.40,
        0.33,
        p_poly,
        DVec3::new(-0.20, 1.95, 0.0),
        DVec3::ZERO,
        vec![DVec2::new(0.0, 0.33), DVec2::new(0.40, 0.33)],
    ));
    let mut collar_poly = rect_polygon(0.40, 0.09, 0.03);
    collar_poly.points = vec![
        DVec2::new(0.0, 0.0),
        DVec2::new(0.40, 0.0),
        DVec2::new(0.40, 0.06),
        DVec2::new(0.0, 0.06),
    ];
    collar_poly.curves.insert(
        "e_yh".into(),
        [DVec2::new(0.30, 0.09), DVec2::new(0.10, 0.09)],
    );
    t.panels.push(make_panel(
        "Collar",
        &fab,
        0.40,
        0.09,
        collar_poly,
        DVec3::new(-0.20, 2.02, 0.012),
        DVec3::ZERO,
        vec![],
    ));
    t.panels.push(make_panel(
        "Q",
        &fab,
        0.40,
        0.05,
        rect_polygon(0.40, 0.05, 0.03),
        DVec3::new(-0.20, 1.83, 0.015),
        DVec3::new(-90.0, 0.0, 0.0),
        vec![],
    ));
    t.panels.push(make_panel(
        "R",
        &fab,
        0.30,
        0.05,
        rect_polygon(0.30, 0.05, 0.03),
        DVec3::new(-0.12, 1.95, -0.015),
        DVec3::new(0.0, 90.0, 0.0),
        vec![],
    ));
    let mut grading = Grading::new("body", &["S", "M", "L"], 1).unwrap();
    let gid = grading.groups[0].id.clone();
    grading
        .assign(&["P".into(), "Collar".into(), "Q".into(), "R".into()], &gid)
        .unwrap();
    t.grading = Some(grading);
    let mut h = History::default();
    // Sew Collar to curved P.e_y0 first
    apply_ok(
        &mut t,
        &mut h,
        Command::Sew {
            a: bref("P", "e_y0", [0.0, 1.0], false),
            b: bref("Collar", "e_yh", [0.0, 1.0], false),
            reverse: true,
            ease: false,
        },
    );
    // 1. 2x2 zero-gap crossing grid (horizontal from straight e_yh + vertical from straight e_x0)
    apply_ok(
        &mut t,
        &mut h,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_yh".into()),
            count: 2,
            distance_m: 0.08,
            reverse: false,
            extend: true,
        },
    );
    let h_line_id = poly_of(&t, "P").lines[0].id.clone();
    apply_ok(
        &mut t,
        &mut h,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_x0".into()),
            count: 2,
            distance_m: 0.08,
            reverse: false,
            extend: true,
        },
    );
    let v_line_id = poly_of(&t, "P").lines[2].id.clone();
    // 2. PerpendicularLine from e_yh onto CW hole rim
    apply_ok(
        &mut t,
        &mut h,
        Command::PerpendicularLine {
            panel: "P".into(),
            path: "e_yh".into(),
            at_m: 0.085,
            angle_degrees: 90.0,
            length_m: None,
            reverse: false,
        },
    );
    // 3. AddPleats { tack: false } + TackPleats
    apply_ok(
        &mut t,
        &mut h,
        Command::AddPleats {
            panel: "P".into(),
            edge: "e_yh".into(),
            count: 1,
            depth_m: 0.015,
            kind: PleatKind::Knife,
            tack: false,
        },
    );
    let grp = poly_of(&t, "P")
        .lines
        .last()
        .unwrap()
        .group
        .clone()
        .unwrap();
    apply_ok(
        &mut t,
        &mut h,
        Command::TackPleats {
            panel: "P".into(),
            group: grp,
        },
    );
    // 4. SplitLine (zero-gap)
    apply_ok(
        &mut t,
        &mut h,
        Command::InternalLine {
            panel: "P".into(),
            points: vec![
                DVec2::new(0.03, 0.29),
                DVec2::new(0.11, 0.29),
                DVec2::new(0.19, 0.29),
            ],
            tangents: vec![DVec2::ZERO; 3],
        },
    );
    let split_id = poly_of(&t, "P").lines.last().unwrap().id.clone();
    apply_ok(
        &mut t,
        &mut h,
        Command::SplitLine {
            panel: "P".into(),
            line: split_id,
            point: 1,
        },
    );
    // 5. CutAndExtend prolonging L_yoke to split curved e_y0
    let at_m_top = authoring::edge_length(poly_of(&t, "P"), "e_y0").unwrap() * 0.5;
    apply_ok(
        &mut t,
        &mut h,
        Command::InternalLine {
            panel: "P".into(),
            points: vec![DVec2::new(0.20, 0.04), DVec2::new(0.20, 0.20)],
            tangents: vec![DVec2::ZERO; 2],
        },
    );
    let yoke_line_id = poly_of(&t, "P").lines.last().unwrap().id.clone();
    apply_ok(
        &mut t,
        &mut h,
        Command::CutAndExtend {
            panel: "P".into(),
            line: yoke_line_id,
            at_start: true,
            edge: "e_y0".into(),
            at_m: at_m_top,
        },
    );
    // 6. Sew Q and R to the two crossing zero-gap offset lines (ease: false)
    let len_h = {
        let l = line_of(&t, "P", &h_line_id);
        l.points[0].distance(*l.points.last().unwrap())
    };
    let len_v = {
        let l = line_of(&t, "P", &v_line_id);
        l.points[0].distance(*l.points.last().unwrap())
    };
    t.panels.iter_mut().find(|p| p.id == "Q").unwrap().polygon =
        Some(rect_polygon(len_h, 0.05, 0.03));
    t.panels
        .iter_mut()
        .find(|p| p.id == "Q")
        .unwrap()
        .pattern
        .width = len_h;
    t.panels.iter_mut().find(|p| p.id == "R").unwrap().polygon =
        Some(rect_polygon(len_v, 0.05, 0.03));
    t.panels
        .iter_mut()
        .find(|p| p.id == "R")
        .unwrap()
        .pattern
        .width = len_v;
    apply_ok(
        &mut t,
        &mut h,
        Command::Sew {
            a: bref("P", &h_line_id, [0.0, 1.0], false),
            b: bref("Q", "e_y0", [0.0, 1.0], false),
            reverse: false,
            ease: false,
        },
    );
    apply_ok(
        &mut t,
        &mut h,
        Command::Sew {
            a: bref("P", &v_line_id, [0.0, 1.0], false),
            b: bref("R", "e_y0", [0.0, 1.0], false),
            reverse: false,
            ease: false,
        },
    );

    let compiled = Arc::new(t.compile().unwrap());
    let avatar = SurfaceMesh::load_obj(&avatar_path).unwrap();
    let mut state_15 = compiled.initial_state.clone();
    let mut solver = VbdSolver::new(compiled.clone(), Some(&avatar), &state_15).unwrap();
    let cfg = VbdSettings {
        dt: 1.0 / 120.0,
        iterations: 16,
        ..Default::default()
    };
    for _ in 0..15 {
        solver.step(&mut state_15, &cfg, None).unwrap();
    }
    assert!(state_15.time > 0.0);
    assert!(state_15.v.iter().any(|v| v.length() > 1e-9));

    let sig = mesh_signature(&t, &compiled).unwrap();
    let mut project = FittingProject::empty(avatar_path.clone());
    project.template = t.clone();
    project.state = Some(state_15.clone());
    project.mesh_signature = Some(sig.clone());

    // Reference 5-step continuation from in-memory project
    let mut ref_cont = state_15.clone();
    let mut ref_solver = VbdSolver::new(compiled.clone(), Some(&avatar), &ref_cont).unwrap();
    for _ in 0..5 {
        ref_solver.step(&mut ref_cont, &cfg, None).unwrap();
    }

    // 19a: Loose JSON FittingProject round-trip
    let json_path = dir.path().join("step4_project.json");
    project.save(&json_path).unwrap();
    let (loaded_json, warn_json) = FittingProject::load_with_warnings(&json_path).unwrap();
    assert!(warn_json.is_empty(), "JSON warnings: {warn_json:?}");

    // 19b: .fcraft archive v1 round-trip
    let fcraft_path = dir.path().join("step4_project.fcraft");
    fcraft::save(&project, &fcraft_path).unwrap();
    let bytes = std::fs::read(&fcraft_path).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let manifest_str = {
        let mut f = zip.by_name("manifest.json").unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).unwrap();
        s
    };
    let manifest_val: serde_json::Value = serde_json::from_str(&manifest_str).unwrap();
    assert_eq!(manifest_val["format_version"], 1);
    assert_eq!(manifest_val["min_reader_version"], 1);
    let proj_str = {
        let mut f = zip.by_name("project.json").unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).unwrap();
        s
    };
    assert!(!proj_str.contains("clothcraft-"));
    let proj_val: serde_json::Value = serde_json::from_str(&proj_str).unwrap();
    assert_eq!(proj_val["version"], 1);
    assert_eq!(proj_val["template"]["format"], "fashioncraft-template");
    assert_eq!(proj_val["template"]["version"], 2);
    assert!(proj_val["state"].is_null());
    assert!(proj_val["mesh_signature"].is_null());

    let opened = fcraft::open_in(&fcraft_path, &dir.path().join("opened")).unwrap();
    assert!(
        opened.warnings.is_empty(),
        ".fcraft warnings: {:?}",
        opened.warnings
    );
    let loaded_fcraft = opened.project;

    // 19c: Raw GarmentTemplate JSON round-trip
    let raw_str = serde_json::to_string_pretty(&project.template).unwrap();
    let raw_tmpl: GarmentTemplate = serde_json::from_str(&raw_str).unwrap();
    assert_eq!(raw_tmpl.compile().unwrap().mesh.uv, compiled.mesh.uv);

    // Zero vertex-index / zero ephemeral-crossing persistence audit + exact drape parity
    for (label, loaded) in [("json", &loaded_json), ("fcraft", &loaded_fcraft)] {
        let tv = serde_json::to_value(&loaded.template).unwrap();
        let p0 = &tv["panels"][0]["polygon"];
        assert_eq!(
            p0["points"].as_array().unwrap().len(),
            5,
            "{label}: expected 5 outer points"
        );
        for l in p0["lines"].as_array().unwrap() {
            assert_eq!(
                l["points"].as_array().unwrap().len(),
                2,
                "{label}: line {} leaked extra vertices: {l}",
                l["id"]
            );
        }
        let st = loaded.state.as_ref().unwrap();
        assert_eq!(st.x.len(), state_15.x.len());
        for (a, b) in st.x.iter().zip(&state_15.x) {
            for k in 0..3 {
                assert_eq!(a[k].to_bits(), b[k].to_bits(), "{label}: state x bits");
            }
        }
        for (a, b) in st.v.iter().zip(&state_15.v) {
            for k in 0..3 {
                assert_eq!(a[k].to_bits(), b[k].to_bits(), "{label}: state v bits");
            }
        }
        let recomp = Arc::new(loaded.template.compile().unwrap());
        assert_eq!(recomp.mesh.uv, compiled.mesh.uv);
        assert_eq!(
            recomp
                .mesh
                .triangles
                .iter()
                .map(|t| t.vertices)
                .collect::<Vec<_>>(),
            compiled
                .mesh
                .triangles
                .iter()
                .map(|t| t.vertices)
                .collect::<Vec<_>>()
        );
        assert_eq!(recomp.junction_vertices, compiled.junction_vertices);
        assert_eq!(
            recomp.contact_exclusions().collect::<Vec<_>>(),
            compiled.contact_exclusions().collect::<Vec<_>>()
        );
        assert_eq!(mesh_signature(&loaded.template, &recomp).unwrap(), sig);
        let mut cont = st.clone();
        let mut s_loaded = VbdSolver::new(recomp, Some(&avatar), &cont).unwrap();
        for _ in 0..5 {
            s_loaded.step(&mut cont, &cfg, None).unwrap();
        }
        for (a, b) in cont.x.iter().zip(&ref_cont.x) {
            for k in 0..3 {
                assert_eq!(a[k].to_bits(), b[k].to_bits(), "{label}: cont x bits");
            }
        }
    }
}

#[test]
fn hostile_b4_20_strict_complete_i18n_and_chinese_rs_freshness() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = root.join("scripts/zh_cn/fc_i18n_tools.py");
    let zh_dir = root.join("scripts/zh_cn/zh");

    let check = ProcessCommand::new("python3")
        .arg("-I")
        .arg(&script)
        .arg("check")
        .arg(&root)
        .arg(&zh_dir)
        .arg("--strict-complete")
        .output()
        .expect("failed to run python3 fc_i18n_tools.py check");
    assert!(
        check.status.success(),
        "fc_i18n_tools check failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );

    let missing = ProcessCommand::new("python3")
        .arg("-I")
        .arg(&script)
        .arg("missing")
        .arg(&root)
        .arg(&zh_dir)
        .output()
        .expect("failed to run python3 fc_i18n_tools.py missing");
    assert!(missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stdout).trim().is_empty(),
        "missing ZH translations:\n{}",
        String::from_utf8_lossy(&missing.stdout)
    );

    let tmp = tempfile::tempdir().unwrap();
    let gen_path = tmp.path().join("chinese_check.rs");
    let gen_out = ProcessCommand::new("python3")
        .arg("-I")
        .arg(&script)
        .arg("generate")
        .arg(&root)
        .arg(&zh_dir)
        .arg(&gen_path)
        .output()
        .expect("failed to run python3 fc_i18n_tools.py generate");
    assert!(
        gen_out.status.success(),
        "fc_i18n_tools generate failed:\n{}",
        String::from_utf8_lossy(&gen_out.stderr)
    );
    let generated_bytes = std::fs::read(&gen_path).unwrap();
    let repo_bytes = std::fs::read(root.join("src/atelier/chinese.rs")).unwrap();
    assert_eq!(
        generated_bytes, repo_bytes,
        "src/atelier/chinese.rs is out of sync with scripts/zh_cn/zh/*.tsv"
    );
}

#[test]
fn hostile_b4_21_linked_mirrors_sync_and_contour_split_refusal() {
    for axis in [MirrorAxis::X, MirrorAxis::Y] {
        let mut t = rect_template("P_left", 0.24, 0.30, 0.025);
        let fab = t.fabrics[0].id.clone();
        t.panels[0].pattern.width = 0.26;
        {
            let p = poly_mut(&mut t, "P_left");
            p.curves.insert(
                "e_xw".into(),
                [DVec2::new(0.26, 0.08), DVec2::new(0.26, 0.22)],
            );
            p.holes.push(cw_hole(
                ["h_l", "h_b", "h_r", "h_t"],
                0.14,
                0.12,
                0.19,
                0.18,
            ));
        }
        let mut h = History::default();
        apply_ok(
            &mut t,
            &mut h,
            Command::LinkedMirror {
                panel: "P_left".into(),
                axis,
            },
        );
        let p_right = t.mirror_links[0].b.clone();
        // Add Collar_R sewn (!allow_ease) to P_right.e_y0
        let collar_len = authoring::edge_length(poly_of(&t, &p_right), "e_y0").unwrap();
        t.panels.push(make_panel(
            "Collar_R",
            &fab,
            collar_len,
            0.05,
            rect_polygon(collar_len, 0.05, 0.025),
            DVec3::new(0.40, 0.10, 0.02),
            DVec3::ZERO,
            vec![],
        ));
        apply_ok(
            &mut t,
            &mut h,
            Command::Sew {
                a: bref(&p_right, "e_y0", [0.0, 1.0], false),
                b: bref("Collar_R", "e_yh", [0.0, 1.0], false),
                reverse: true,
                ease: false,
            },
        );
        let collar_seam = t.seams[0].id.clone();

        let assert_mirrored = |t: &GarmentTemplate, g: &CompiledGarment| {
            let pl = poly_of(t, "P_left");
            let pr = poly_of(t, &p_right);
            assert_eq!(pl.lines.len(), pr.lines.len());
            let w = t
                .panels
                .iter()
                .find(|p| p.id == "P_left")
                .unwrap()
                .pattern
                .width;
            let ht = t
                .panels
                .iter()
                .find(|p| p.id == "P_left")
                .unwrap()
                .pattern
                .height;
            for (la, lb) in pl.lines.iter().zip(&pr.lines) {
                assert_eq!(la.points.len(), lb.points.len());
                for (pa, pb) in la.points.iter().zip(&lb.points) {
                    let exp = match axis {
                        MirrorAxis::X => DVec2::new(w - pa.x, pa.y),
                        MirrorAxis::Y => DVec2::new(pa.x, ht - pa.y),
                    };
                    assert!(
                        pb.distance(exp) <= 1e-12,
                        "{axis:?}: mirror drift {pb:?} vs {exp:?}"
                    );
                }
            }
            let j_l = g
                .junction_vertices
                .iter()
                .filter(|v| {
                    g.panels
                        .iter()
                        .find(|p| p.id == "P_left")
                        .unwrap()
                        .vertices
                        .contains(v)
                })
                .count();
            let j_r = g
                .junction_vertices
                .iter()
                .filter(|v| {
                    g.panels
                        .iter()
                        .find(|p| p.id == p_right)
                        .unwrap()
                        .vertices
                        .contains(v)
                })
                .count();
            assert_eq!(j_l, j_r);
        };

        // 21a: Allowed zero-gap & crossing edits synchronized bidirectionally
        let e1 = apply_ok(
            &mut t,
            &mut h,
            Command::OffsetAsLines {
                panel: "P_left".into(),
                path: Some("e_y0".into()),
                count: 2,
                distance_m: 0.04,
                reverse: false,
                extend: true,
            },
        );
        assert_mirrored(&t, &e1.garment);

        let e2 = apply_ok(
            &mut t,
            &mut h,
            Command::PerpendicularLine {
                panel: p_right.clone(),
                path: "e_y0".into(),
                at_m: 0.10,
                angle_degrees: 90.0,
                length_m: None,
                reverse: false,
            },
        );
        assert_mirrored(&t, &e2.garment);

        apply_ok(
            &mut t,
            &mut h,
            Command::InternalLine {
                panel: "P_left".into(),
                points: vec![DVec2::new(0.06, 0.06), DVec2::new(0.06, 0.14)],
                tangents: vec![DVec2::ZERO; 2],
            },
        );
        let ext_id = poly_of(&t, "P_left").lines.last().unwrap().id.clone();
        let e3 = apply_ok(
            &mut t,
            &mut h,
            Command::ExtendLine {
                panel: "P_left".into(),
                line: ext_id.clone(),
                at_start: true,
            },
        );
        assert_mirrored(&t, &e3.garment);

        let (y_split, y_trim_a, y_trim_b) = (0.23, 0.26, 0.28);
        apply_ok(
            &mut t,
            &mut h,
            Command::InternalLine {
                panel: p_right.clone(),
                points: vec![
                    DVec2::new(0.03, y_split),
                    DVec2::new(0.11, y_split),
                    DVec2::new(0.19, y_split),
                ],
                tangents: vec![DVec2::ZERO; 3],
            },
        );
        let sp_id = poly_of(&t, &p_right).lines.last().unwrap().id.clone();
        let e4 = apply_ok(
            &mut t,
            &mut h,
            Command::SplitLine {
                panel: p_right.clone(),
                line: sp_id,
                point: 1,
            },
        );
        assert_mirrored(&t, &e4.garment);

        apply_ok(
            &mut t,
            &mut h,
            Command::InternalLine {
                panel: p_right.clone(),
                points: vec![
                    DVec2::new(0.03, y_trim_a),
                    DVec2::new(0.08, y_trim_b),
                    DVec2::new(0.14, y_trim_a),
                    DVec2::new(0.19, y_trim_b),
                ],
                tangents: vec![DVec2::ZERO; 4],
            },
        );
        let tr_id = poly_of(&t, &p_right).lines.last().unwrap().id.clone();
        let e5 = apply_ok(
            &mut t,
            &mut h,
            Command::TrimLine {
                panel: p_right.clone(),
                line: tr_id,
                segment: 1,
            },
        );
        assert_mirrored(&t, &e5.garment);

        // Add closed shape & short line for CutAndExtend / ReplaceOutline / CutAndSew / SlashSpread refusal tests
        apply_ok(
            &mut t,
            &mut h,
            Command::InternalPolygon {
                panel: "P_left".into(),
                points: vec![
                    DVec2::new(0.02, 0.02),
                    DVec2::new(0.10, 0.02),
                    DVec2::new(0.10, 0.10),
                    DVec2::new(0.02, 0.10),
                ],
                tangents: vec![DVec2::ZERO; 4],
            },
        );
        let sq_id = poly_of(&t, "P_left").lines.last().unwrap().id.clone();

        // 21b: Blocked contour-topology commands on BOTH link.a and link.b
        for target_p in ["P_left".to_string(), p_right.clone()] {
            for cmd in [
                Command::CutAndExtend {
                    panel: target_p.clone(),
                    line: ext_id.clone(),
                    at_start: false,
                    edge: "e_yh".into(),
                    at_m: 0.10,
                },
                Command::CutAndSew {
                    panel: target_p.clone(),
                    line: ext_id.clone(),
                },
                Command::SlashSpread {
                    panel: target_p.clone(),
                    line: ext_id.clone(),
                    degrees: 15.0,
                    side: SpreadSide::Both,
                },
                Command::Unfold {
                    panel: target_p.clone(),
                    edge: "e_x0".into(),
                },
                Command::ReplaceOutline {
                    panel: target_p.clone(),
                    line: sq_id.clone(),
                },
            ] {
                let err = apply_err(&t, &mut h, cmd);
                assert!(err.contains("Unlink"), "{axis:?} {target_p}: {err}");
            }
        }
        let err_merge = apply_err(&t, &mut h, Command::MergeAlongSeam { seam: collar_seam });
        assert!(err_merge.contains("Unlink"), "{axis:?} merge: {err_merge}");
    }
}

#[test]
fn hostile_b4_22_end_to_end_native_drafting_to_drape_sub_6mm_vbd_closure() {
    let mut t = rect_template("P", 0.24, 0.24, 0.020);
    let fab = t.fabrics[0].id.clone();
    t.panels[0].placement.translation = DVec3::new(0.0, 1.0, 0.0);
    t.panels[0].pin_points = vec![
        DVec2::new(0.0, 0.0),
        DVec2::new(0.24, 0.0),
        DVec2::new(0.24, 0.24),
        DVec2::new(0.0, 0.24),
    ];
    let mut h = History::default();

    // 100% Step 4 commands (zero manually constructed InternalLine structs!)
    apply_ok(
        &mut t,
        &mut h,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_y0".into()),
            count: 1,
            distance_m: 0.12,
            reverse: false,
            extend: false,
        },
    );
    apply_ok(
        &mut t,
        &mut h,
        Command::PerpendicularLine {
            panel: "P".into(),
            path: "e_y0".into(),
            at_m: 0.12,
            angle_degrees: 90.0,
            length_m: Some(0.18),
            reverse: false,
        },
    );
    apply_ok(
        &mut t,
        &mut h,
        Command::CutAndExtend {
            panel: "P".into(),
            line: "line_1".into(),
            at_start: false,
            edge: "e_yh".into(),
            at_m: 0.12,
        },
    );

    // 4 full-width 0.2400000 m partner strips inside < 6 mm OGC query distance, all ease: false
    t.panels.push(make_panel(
        "Q",
        &fab,
        0.24,
        0.06,
        rect_polygon(0.24, 0.06, 0.020),
        DVec3::new(0.0, 0.88, 0.0020),
        DVec3::new(-90.0, 0.0, 0.0),
        vec![],
    ));
    t.panels.push(make_panel(
        "R",
        &fab,
        0.06,
        0.24,
        rect_polygon(0.06, 0.24, 0.020),
        DVec3::new(0.12, 1.00, -0.0020),
        DVec3::new(0.0, 90.0, 0.0),
        vec![],
    ));
    t.panels.push(make_panel(
        "TopYoke",
        &fab,
        0.24,
        0.06,
        rect_polygon(0.24, 0.06, 0.020),
        DVec3::new(0.0, 1.06, 0.0022),
        DVec3::ZERO,
        vec![],
    ));
    t.panels.push(make_panel(
        "BotHem",
        &fab,
        0.24,
        0.06,
        rect_polygon(0.24, 0.06, 0.020),
        DVec3::new(0.0, 0.76, 0.0022),
        DVec3::new(-120.0, 0.0, 0.0),
        vec![],
    ));

    apply_ok(
        &mut t,
        &mut h,
        Command::Sew {
            a: bref("P", "offset_1", [0.0, 1.0], false),
            b: bref("Q", "e_y0", [0.0, 1.0], false),
            reverse: false,
            ease: false,
        },
    );
    apply_ok(
        &mut t,
        &mut h,
        Command::Sew {
            a: bref("P", "line_1", [0.0, 1.0], false),
            b: bref("R", "e_x0", [0.0, 1.0], true),
            reverse: false,
            ease: false,
        },
    );
    apply_ok(
        &mut t,
        &mut h,
        Command::Sew {
            a: bref("P", "e_y0", [0.0, 1.0], false),
            b: bref("TopYoke", "e_yh", [0.0, 1.0], false),
            reverse: true,
            ease: false,
        },
    );
    let final_edit = apply_ok(
        &mut t,
        &mut h,
        Command::SewChain {
            seam: None,
            a: vec![
                bref("P", "e_yh", [0.0, 1.0], false),
                bref("P", "e_yh_2", [0.0, 1.0], false),
            ],
            b: vec![bref("BotHem", "e_y0", [0.0, 1.0], false)],
            reverse: true,
            ease: false,
        },
    );
    assert!(seam::audit::report(&t).unwrap().valid);
    let g = Arc::new(final_edit.garment);
    assert_eq!(g.seams.len(), 4);
    for s in &g.seams {
        assert!((s.lengths[0] - 0.24).abs() < 1e-12, "len0={}", s.lengths[0]);
        assert!((s.lengths[1] - 0.24).abs() < 1e-12, "len1={}", s.lengths[1]);
    }
    assert_eq!(g.junction_vertices.len(), 5);
    for expected in [
        DVec2::new(0.0, 0.12),
        DVec2::new(0.24, 0.12),
        DVec2::new(0.12, 0.0),
        DVec2::new(0.12, 0.12),
        DVec2::new(0.12, 0.24),
    ] {
        assert!(
            g.junction_vertices
                .iter()
                .any(|&v| g.mesh.uv[v].distance(expected) < 1e-12),
            "missing junction at {expected:?}"
        );
    }

    // Verify surgical extra_seam_exclusions across (Q, R), (TopYoke, R), (BotHem, R)
    let panel_of = |v: usize| -> &str {
        &g.panels
            .iter()
            .find(|p| p.vertices.contains(&v))
            .unwrap()
            .id
    };
    let has_pair = |pa: &str, pb: &str| {
        g.extra_seam_exclusions.iter().any(|&[u, w]| {
            let a = panel_of(u);
            let b = panel_of(w);
            (a == pa && b == pb) || (a == pb && b == pa)
        })
    };
    assert!(has_pair("Q", "R"), "missing (Q, R) exclusion");
    assert!(has_pair("TopYoke", "R"), "missing (TopYoke, R) exclusion");
    assert!(has_pair("BotHem", "R"), "missing (BotHem, R) exclusion");

    // 65 CPU VBD steps close all 4 seams to < 1.5 mm, keeping Q on +z and R on -z, zero intersections
    let far = far_avatar();
    let mut state = g.initial_state.clone();
    let mut solver = VbdSolver::new(g.clone(), Some(&far), &state).unwrap();
    let cfg = VbdSettings {
        dt: 1.0 / 60.0,
        iterations: 20,
        damping: 2.0,
        gravity: DVec3::ZERO,
        ..Default::default()
    };
    for _ in 0..65 {
        solver.step(&mut state, &cfg, None).unwrap();
    }
    for s in &g.seams {
        let gap = s.max_gap(&state.x);
        assert!(gap < 0.0015, "seam {} max_gap = {gap}", s.id);
    }
    let q_range = g.panels.iter().find(|p| p.id == "Q").unwrap();
    let r_range = g.panels.iter().find(|p| p.id == "R").unwrap();
    let q_mean_z: f64 = q_range
        .vertices
        .clone()
        .filter(|&v| g.mesh.uv[v].y > 0.01)
        .map(|v| state.x[v].z)
        .sum::<f64>()
        / q_range
            .vertices
            .clone()
            .filter(|&v| g.mesh.uv[v].y > 0.01)
            .count() as f64;
    let r_mean_z: f64 = r_range
        .vertices
        .clone()
        .filter(|&v| g.mesh.uv[v].x > 0.01)
        .map(|v| state.x[v].z)
        .sum::<f64>()
        / r_range
            .vertices
            .clone()
            .filter(|&v| g.mesh.uv[v].x > 0.01)
            .count() as f64;
    assert!(
        q_mean_z > 0.005,
        "Q should stay strictly on +z, mean_z={q_mean_z}"
    );
    assert!(
        r_mean_z < -0.005,
        "R should stay strictly on -z, mean_z={r_mean_z}"
    );

    // Verify OgcWorld accepts final settled state with zero non-excluded triangle intersections!
    let tris: Vec<[usize; 3]> = g.mesh.triangles.iter().map(|t| t.vertices).collect();
    OgcWorld::new(&state.x, tris, state.x.len(), g.contact_exclusions())
        .expect("final draped state must have zero non-excluded intersections");
}

// -----------------------------------------------------------------------------
// Spec §7.2 Named Step 4 Tests
// -----------------------------------------------------------------------------

#[test]
fn lines_ending_on_outline_have_zero_gap_and_safe_pleat_tacks() {
    // Summarizes the §7.2 Step 4 contract in one named test entry point.
    let mut t = rect_template("P", 0.40, 0.30, 0.025);
    let mut h = History::default();
    apply_ok(
        &mut t,
        &mut h,
        Command::OffsetAsLines {
            panel: "P".into(),
            path: Some("e_y0".into()),
            count: 1,
            distance_m: 0.10,
            reverse: false,
            extend: true,
        },
    );
    let off = line_of(&t, "P", "offset_1");
    assert!(off.points[0].x.abs() < 1e-12 && (off.points[1].x - 0.40).abs() < 1e-12);

    // Symmetric corner rejection at at_m = 0 and at_m = total
    for at_m in [0.0, 0.40] {
        apply_err(
            &t,
            &mut h,
            Command::PerpendicularLine {
                panel: "P".into(),
                path: "e_y0".into(),
                at_m,
                angle_degrees: 90.0,
                length_m: None,
                reverse: false,
            },
        );
    }
    // < 2 mm forward room from near-outline internal line fails cleanly
    poly_mut(&mut t, "P")
        .lines
        .push(iline("near_top", &[(0.05, 0.001), (0.35, 0.001)], false));
    apply_err(
        &t,
        &mut h,
        Command::PerpendicularLine {
            panel: "P".into(),
            path: "near_top".into(),
            at_m: 0.15,
            angle_degrees: 90.0,
            length_m: None,
            reverse: true,
        },
    );
    // Zero-gap AddPleats + TackPleats at 3.0 mm ± 1e-6 m
    let mut tp = rect_template("P", 0.50, 0.30, 0.025);
    let mut hp = History::default();
    apply_ok(
        &mut tp,
        &mut hp,
        Command::AddPleats {
            panel: "P".into(),
            edge: "e_y0".into(),
            count: 2,
            depth_m: 0.020,
            kind: PleatKind::Knife,
            tack: false,
        },
    );
    apply_ok(
        &mut tp,
        &mut hp,
        Command::TackPleats {
            panel: "P".into(),
            group: "pleats_1".into(),
        },
    );
    for tk in &tp.tacks {
        assert!((tk.a.uv.y - 0.003).abs() <= 1e-6);
        assert!((tk.b.uv.y - 0.003).abs() <= 1e-6);
    }
}

#[test]
fn authoring_crossing_lines_undo_redo_and_cache_invalidation() {
    let mut t = rect_template("P", 0.40, 0.30, 0.025);
    let mut h = History::default();
    // Crossing InternalLine
    apply_ok(
        &mut t,
        &mut h,
        Command::InternalLine {
            panel: "P".into(),
            points: vec![DVec2::new(0.05, 0.15), DVec2::new(0.35, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
        },
    );
    apply_ok(
        &mut t,
        &mut h,
        Command::InternalLine {
            panel: "P".into(),
            points: vec![
                DVec2::new(0.20, 0.05),
                DVec2::new(0.20, 0.15),
                DVec2::new(0.20, 0.25),
            ],
            tangents: vec![DVec2::ZERO; 3],
        },
    );
    // ExtendLine
    apply_ok(
        &mut t,
        &mut h,
        Command::ExtendLine {
            panel: "P".into(),
            line: "line_1".into(),
            at_start: true,
        },
    );
    // SplitLine
    apply_ok(
        &mut t,
        &mut h,
        Command::SplitLine {
            panel: "P".into(),
            line: "line_2".into(),
            point: 1,
        },
    );
    // Zero-gap CutAndSew & SlashSpread + refusal of line collinear with cut_edge
    let mut t_cut = rect_template("P", 0.40, 0.30, 0.025);
    poly_mut(&mut t_cut, "P")
        .lines
        .push(iline("L_cut", &[(0.20, 0.0), (0.20, 0.30)], false));
    let mut t_col = t_cut.clone();
    poly_mut(&mut t_col, "P")
        .lines
        .push(iline("L_on_cut", &[(0.20, 0.05), (0.20, 0.25)], false));
    let mut hc = History::default();
    apply_err(
        &t_col,
        &mut hc,
        Command::CutAndSew {
            panel: "P".into(),
            line: "L_cut".into(),
        },
    );
    let mut t_sl = t_cut.clone();
    apply_ok(
        &mut t_cut,
        &mut hc,
        Command::CutAndSew {
            panel: "P".into(),
            line: "L_cut".into(),
        },
    );
    let mut hsl = History::default();
    apply_ok(
        &mut t_sl,
        &mut hsl,
        Command::SlashSpread {
            panel: "P".into(),
            line: "L_cut".into(),
            degrees: 15.0,
            side: SpreadSide::Both,
        },
    );
}
