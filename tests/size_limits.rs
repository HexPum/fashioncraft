//! Tests for lifted garment size limits, garment-wide hostile-file budgets,
//! and importer cap consistency (v0.2.9).

use fashioncraft::{
    authoring,
    garment::{
        GarmentTemplate,
        domain::{
            self, Hole, InternalLine, MAX_HOLES_PER_PANEL, MAX_INTERNAL_LINE_POINTS,
            MAX_INTERNAL_LINES_PER_PANEL,
        },
        meshing::{MeshingSettings, RefineZone},
        polygon::PolygonPattern,
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side, audit},
        spec_json_import, svg_import,
        template::{
            Fabric, FabricProperties, MAX_PANELS, MAX_SEAMS, MAX_TOTAL_SAMPLE_POINTS,
            MAX_TOTAL_SEAM_SEGMENTS, MAX_TOTAL_TRIANGLES, MAX_TOTAL_VERTICES, Panel, Placement,
            TEMPLATE_FORMAT,
        },
    },
    model::Pattern,
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DVec2, DVec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn empty_template(name: &str) -> GarmentTemplate {
    GarmentTemplate {
        format: TEMPLATE_FORMAT.into(),
        version: 2,
        name: name.into(),
        fabrics: vec![Fabric {
            id: "cotton".into(),
            name: "Cotton".into(),
            properties: FabricProperties::default(),
            provenance: None,
        }],
        fabric_appearance: BTreeMap::new(),
        panels: vec![],
        seams: vec![],
        mirror_links: vec![],
        pin_targets: vec![],
        frozen_panels: vec![],
        deactivated_panels: vec![],
        solidified_panels: vec![],
        panel_layers: BTreeMap::new(),
        strengthened_panels: BTreeSet::new(),
        panel_pressure: BTreeMap::new(),
        panel_shrink: BTreeMap::new(),
        line_folds: vec![],
        line_springs: vec![],
        tacks: vec![],
        seam_zippers: BTreeMap::new(),
        seam_folds: BTreeMap::new(),
        inactive_seams: BTreeSet::new(),
        steam: vec![],
        seam_strengths: BTreeMap::new(),
        seam_tears: BTreeMap::new(),
        uv_layout: BTreeMap::new(),
        texture_offsets: BTreeMap::new(),
        flipped_panels: BTreeSet::new(),
        panel_wraps: BTreeMap::new(),
        locked_panels: BTreeSet::new(),
        internal_lines_locked: false,
        pins_attached: false,
        graphics: vec![],
        trims: vec![],
        archive: vec![],
        grading: None,
    }
}

fn split_square_panel(
    id: String,
    size_m: f64,
    splits: usize,
    edge_m: f64,
    placement: Placement,
    pin_top: bool,
) -> Panel {
    let mut points = Vec::with_capacity(splits * 4);
    let mut edges = Vec::with_capacity(splits * 4);
    let step = size_m / splits as f64;
    for k in 0..splits {
        points.push(DVec2::new(k as f64 * step, 0.0));
        edges.push(format!("top_{k}"));
    }
    for k in 0..splits {
        points.push(DVec2::new(size_m, k as f64 * step));
        edges.push(format!("right_{k}"));
    }
    for k in 0..splits {
        points.push(DVec2::new(size_m - k as f64 * step, size_m));
        edges.push(format!("bottom_{k}"));
    }
    for k in 0..splits {
        points.push(DVec2::new(0.0, size_m - k as f64 * step));
        edges.push(format!("left_{k}"));
    }
    let pin_points = if pin_top {
        vec![DVec2::new(0.0, 0.0), DVec2::new(size_m, 0.0)]
    } else {
        vec![]
    };
    Panel {
        id: id.clone(),
        name: id,
        pattern: Pattern {
            width: size_m,
            height: size_m,
            nx: 1,
            ny: 1,
        },
        polygon: Some(PolygonPattern {
            points,
            edges,
            subdivisions: 1,
            meshing: Some(MeshingSettings {
                target_edge_m: edge_m,
                ..Default::default()
            }),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        }),
        fabric: "cotton".into(),
        grain_degrees: 0.0,
        placement,
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points,
        cutting: Default::default(),
    }
}

fn synthetic_grid(panel_count: usize, seam_count: usize, edge_m: f64) -> GarmentTemplate {
    let mut t = empty_template("synthetic-grid");
    let cols = 10usize.min(panel_count.max(1));
    let rows = panel_count.div_ceil(cols);
    let size_m = 0.12;
    let gap_m = 0.01;
    let splits = 3;

    for idx in 0..panel_count {
        let r = idx / cols;
        let c = idx % cols;
        t.panels.push(split_square_panel(
            format!("p_{r:02}_{c:02}"),
            size_m,
            splits,
            edge_m,
            Placement {
                translation: DVec3::new(
                    c as f64 * (size_m + gap_m),
                    2.0 - r as f64 * (size_m + gap_m),
                    0.0,
                ),
                rotation_degrees: DVec3::ZERO,
            },
            r == 0,
        ));
    }

    let mut push_seam = |pa: &str, ea: String, pb: &str, eb: String| {
        if t.seams.len() >= seam_count {
            return;
        }
        let id = format!("s_{:04}", t.seams.len());
        t.seams.push(SeamSpec {
            id,
            a: BoundaryRef {
                panel: pa.into(),
                side: Side::Right,
                edge: Some(ea),
                range: [0.0, 1.0],
                reversed: false,
            },
            a_tail: vec![],
            b: BoundaryRef {
                panel: pb.into(),
                side: Side::Left,
                edge: Some(eb),
                range: [0.0, 1.0],
                reversed: false,
            },
            b_tail: vec![],
            reverse_b: true,
            allow_ease: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
        });
    };

    for r in 0..rows {
        for c in 0..cols {
            let idx = r * cols + c;
            if idx >= panel_count {
                break;
            }
            let pa = format!("p_{r:02}_{c:02}");
            if c + 1 < cols && idx + 1 < panel_count {
                let pb = format!("p_{r:02}_{:02}", c + 1);
                for k in 0..splits {
                    push_seam(
                        &pa,
                        format!("right_{k}"),
                        &pb,
                        format!("left_{}", splits - 1 - k),
                    );
                }
            }
            if r + 1 < rows && idx + cols < panel_count {
                let pb = format!("p_{:02}_{c:02}", r + 1);
                for k in 0..splits {
                    push_seam(
                        &pa,
                        format!("bottom_{k}"),
                        &pb,
                        format!("top_{}", splits - 1 - k),
                    );
                }
            }
        }
    }
    t
}

fn synthetic_quilted(
    line_count: usize,
    hole_count: usize,
    points_per_first_line: usize,
    edge_m: f64,
) -> GarmentTemplate {
    let mut t = empty_template("synthetic-quilted");
    let w = 1.20;
    let h = 1.20;

    let mut lines = Vec::with_capacity(line_count);
    let dy = 1.12 / line_count.max(1) as f64;
    for i in 0..line_count {
        let y = 0.04 + i as f64 * dy;
        let npts = if i == 0 {
            points_per_first_line.max(2)
        } else {
            2
        };
        let pts: Vec<DVec2> = (0..npts)
            .map(|k| {
                let u = k as f64 / (npts - 1) as f64;
                DVec2::new(0.04 + 0.52 * u, y)
            })
            .collect();
        lines.push(InternalLine {
            id: format!("quilt_{i:03}"),
            tangents: vec![DVec2::ZERO; pts.len()],
            points: pts,
            closed: false,
            group: Some("quilting".into()),
        });
    }

    let mut holes = Vec::with_capacity(hole_count);
    let h_cols = 5usize;
    let h_rows = hole_count.div_ceil(h_cols);
    let h_dx = 0.50 / h_cols as f64;
    let h_dy = 1.12 / h_rows.max(1) as f64;
    let hs = (h_dx.min(h_dy) * 0.45).min(0.025);
    for i in 0..hole_count {
        let r = i / h_cols;
        let c = i % h_cols;
        let x0 = 0.64 + c as f64 * h_dx;
        let y0 = 0.04 + r as f64 * h_dy;
        holes.push(Hole {
            points: vec![
                DVec2::new(x0, y0),
                DVec2::new(x0, y0 + hs),
                DVec2::new(x0 + hs, y0 + hs),
                DVec2::new(x0 + hs, y0),
            ],
            edges: vec![
                format!("h{i:03}_l"),
                format!("h{i:03}_b"),
                format!("h{i:03}_r"),
                format!("h{i:03}_t"),
            ],
        });
    }

    t.panels.push(Panel {
        id: "quilted_main".into(),
        name: "Quilted Main".into(),
        pattern: Pattern {
            width: w,
            height: h,
            nx: 1,
            ny: 1,
        },
        polygon: Some(PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(w, 0.0),
                DVec2::new(w, h),
                DVec2::new(0.0, h),
            ],
            edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
            subdivisions: 1,
            meshing: Some(MeshingSettings {
                target_edge_m: edge_m,
                max_vertices: 50_000,
                ..Default::default()
            }),
            curves: BTreeMap::new(),
            holes,
            lines,
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        }),
        fabric: "cotton".into(),
        grain_degrees: 0.0,
        placement: Placement {
            translation: DVec3::new(0.0, 1.5, 0.0),
            rotation_degrees: DVec3::ZERO,
        },
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points: vec![DVec2::new(0.0, 0.0), DVec2::new(w, 0.0)],
        cutting: Default::default(),
    });
    t
}

#[test]
fn garment_above_old_panel_and_seam_caps_validates_compiles_meshes_and_audits() {
    // 160 panels (> old 128) and 600 seams (> old 512), coarse mesh to keep default CPU suite fast.
    let template = synthetic_grid(160, 600, 0.06);
    assert!(template.panels.len() > 128);
    assert!(template.seams.len() > 512);

    let compiled = template
        .compile()
        .expect("160-panel / 600-seam garment must compile");
    assert_eq!(compiled.panels.len(), 160);
    assert_eq!(compiled.seams.len(), 600);
    assert!(compiled.mesh.uv.len() > 160 * 4);
    assert!(compiled.mesh.triangles.len() > 160 * 4);

    let report = audit::report(&template).expect("sewing audit must accept >512 seams");
    assert!(
        report.valid,
        "sewing audit must be valid: {:?}",
        report.seams
    );
    assert_eq!(report.seams.len(), 600);
}

#[test]
fn panel_above_old_hole_internal_line_and_anchor_caps_compiles_and_meshes() {
    // 40 holes (> old 32), 80 internal lines (> old 64), and 80 anchors on one line (> old 64).
    let template = synthetic_quilted(80, 40, 80, 0.05);
    let poly = template.panels[0].polygon.as_ref().unwrap();
    assert!(poly.holes.len() > 32);
    assert!(poly.lines.len() > 64);
    assert!(poly.lines[0].points.len() > 64);

    let compiled = template
        .compile()
        .expect("panel with 40 holes, 80 internal lines, and 80-anchor line must compile");
    assert_eq!(compiled.panels.len(), 1);
    assert!(compiled.panels[0].boundaries.contains_key("quilt_079"));
    assert!(compiled.panels[0].boundaries.contains_key("h039_t"));
    assert!(compiled.mesh.triangles.len() > 1000);
}

#[test]
fn hostile_total_budgets_and_hard_caps_reject_with_clear_errors() {
    // 1. High meshing density across panels exceeds MAX_TOTAL_VERTICES / MAX_TOTAL_TRIANGLES
    //    and must be rejected BEFORE meshing runs, naming the top 3 dominating panels in order.
    let mut dense = empty_template("hostile-density");
    for i in 0..12 {
        dense.panels.push(split_square_panel(
            format!("med_{i}"),
            1.5,
            1,
            0.005, // ~94k estimated vertices per panel -> ~1.13M subtotal
            Placement::default(),
            false,
        ));
    }
    // Place the three largest panels last (with dom_c before equal-sized dom_b) to verify top-3
    // selection sorts by descending count with deterministic lexicographic tie-breaking.
    for (id, side) in [("dom_c", 2.8), ("dom_a", 3.0), ("dom_b", 2.8)] {
        dense.panels.push(split_square_panel(
            id.into(),
            side,
            1,
            0.005,
            Placement::default(),
            false,
        ));
    }
    let err = dense
        .compile()
        .expect_err("hostile meshing density must fail");
    assert!(
        err.contains("budget")
            && err.contains("vertex")
            && err.contains(&MAX_TOTAL_VERTICES.to_string())
            && err.contains("target_edge_m"),
        "expected clear total mesh budget error, got: {err}"
    );
    let pos_a = err
        .find("dom_a (")
        .unwrap_or_else(|| panic!("expected dom_a in error: {err}"));
    let pos_b = err
        .find("dom_b (")
        .unwrap_or_else(|| panic!("expected dom_b in error: {err}"));
    let pos_c = err
        .find("dom_c (")
        .unwrap_or_else(|| panic!("expected dom_c in error: {err}"));
    assert!(
        pos_a < pos_b && pos_b < pos_c,
        "expected deterministic descending top-3 order dom_a, dom_b, dom_c in: {err}"
    );
    assert!(
        !err.contains("med_0"),
        "non-dominating panel should not appear in top 3: {err}"
    );

    // 2. Single panel with absurd density (10 m x 10 m at 3 mm) is rejected immediately.
    let mut single_dense = empty_template("hostile-single-density");
    single_dense.panels.push(split_square_panel(
        "giant".into(),
        10.0,
        1,
        0.003,
        Placement::default(),
        false,
    ));
    let err = single_dense
        .compile()
        .expect_err("10m x 10m panel at 3mm must fail immediately");
    assert!(
        err.contains("budget")
            && err.contains("giant")
            && err.contains(&MAX_TOTAL_TRIANGLES.to_string())
            && err.contains("target_edge_m"),
        "expected actionable density error naming giant, got: {err}"
    );

    // 3. Total sample points across panels exceeding MAX_TOTAL_SAMPLE_POINTS fails pre-mesh.
    let mut sample_flood = empty_template("hostile-samples");
    // 70 panels x 3,700 outer points = 259,000 > MAX_TOTAL_SAMPLE_POINTS (250,000).
    let n = 3_700usize;
    let ring: Vec<DVec2> = (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            DVec2::new(0.5 + 0.4 * a.cos(), 0.5 + 0.4 * a.sin())
        })
        .collect();
    let edge_names: Vec<String> = (0..n).map(|k| format!("e_{k}")).collect();
    let proto = Panel {
        id: "p0".into(),
        name: "p0".into(),
        pattern: Pattern {
            width: 1.0,
            height: 1.0,
            nx: 1,
            ny: 1,
        },
        polygon: Some(PolygonPattern {
            points: ring,
            edges: edge_names,
            subdivisions: 1,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.2,
                ..Default::default()
            }),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        }),
        fabric: "cotton".into(),
        grain_degrees: 0.0,
        placement: Placement::default(),
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points: vec![],
        cutting: Default::default(),
    };
    let count = MAX_TOTAL_SAMPLE_POINTS / n + 2;
    for i in 0..count {
        let mut p = proto.clone();
        p.id = format!("p_{i}");
        p.name = p.id.clone();
        sample_flood.panels.push(p);
    }
    let err = sample_flood
        .compile()
        .expect_err("sample-point flood must fail");
    assert!(
        err.contains("sampling budget") && err.contains(&MAX_TOTAL_SAMPLE_POINTS.to_string()),
        "expected total sampling budget error, got: {err}"
    );

    // 4. Total seam segment budget rejects seam-chain amplification.
    let mut seam_flood = synthetic_grid(2, 0, 0.06);
    let base_ref = BoundaryRef {
        panel: "p_00_00".into(),
        side: Side::Top,
        edge: Some("top_0".into()),
        range: [0.0, 1.0],
        reversed: false,
    };
    let segs_per_seam = 100usize;
    let seams_needed = MAX_TOTAL_SEAM_SEGMENTS / segs_per_seam + 2;
    for i in 0..seams_needed {
        seam_flood.seams.push(SeamSpec {
            id: format!("sf_{i}"),
            a: base_ref.clone(),
            a_tail: vec![base_ref.clone(); segs_per_seam / 2 - 1],
            b: base_ref.clone(),
            b_tail: vec![base_ref.clone(); segs_per_seam / 2 - 1],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
        });
    }
    let err = seam_flood
        .compile()
        .expect_err("seam segment flood must fail");
    assert!(
        err.contains("seam segment budget"),
        "expected seam segment budget error, got: {err}"
    );

    // 5. Hard cap checks: > MAX_PANELS, > MAX_SEAMS, > MAX_HOLES_PER_PANEL, > MAX_INTERNAL_LINES_PER_PANEL, > MAX_INTERNAL_LINE_POINTS.
    let mut too_many_panels = empty_template("too-many-panels");
    for i in 0..=MAX_PANELS {
        too_many_panels.panels.push(split_square_panel(
            format!("p_{i}"),
            0.1,
            1,
            0.05,
            Placement::default(),
            false,
        ));
    }
    let err = too_many_panels.compile().err().unwrap();
    assert!(err.contains(&MAX_PANELS.to_string()), "{err}");

    let mut too_many_seams = synthetic_grid(2, 0, 0.06);
    for i in 0..=MAX_SEAMS {
        too_many_seams.seams.push(SeamSpec {
            id: format!("s_{i}"),
            a: base_ref.clone(),
            a_tail: vec![],
            b: base_ref.clone(),
            b_tail: vec![],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
        });
    }
    let err = too_many_seams.compile().err().unwrap();
    assert!(err.contains(&MAX_SEAMS.to_string()), "{err}");

    let too_many_lines = synthetic_quilted(MAX_INTERNAL_LINES_PER_PANEL + 1, 0, 2, 0.05);
    assert!(too_many_lines.compile().is_err());

    let too_many_holes = synthetic_quilted(0, MAX_HOLES_PER_PANEL + 1, 2, 0.05);
    assert!(too_many_holes.compile().is_err());

    let too_many_anchors = synthetic_quilted(1, 0, MAX_INTERNAL_LINE_POINTS + 1, 0.05);
    assert!(too_many_anchors.compile().is_err());

    // Sanity check constants remain aligned.
    const _: () = assert!(MAX_TOTAL_VERTICES >= 2_000_000 && MAX_TOTAL_TRIANGLES >= 4_000_000);
}

#[test]
fn hostile_overlong_curved_panels_are_rejected_quickly() {
    // 512 panels, each with 256 curved edges whose Bézier flattening would produce >4096 points
    // per panel if `check_garment_budget` flattened the whole contour and skipped charging it.
    let mut t = empty_template("hostile-curved-panels");
    let mut base_panel = split_square_panel(
        "p_0".into(),
        1.0,
        64, // 256 edges -> >4096 flattened points per panel
        0.1,
        Placement::default(),
        false,
    );
    {
        let poly = base_panel.polygon.as_mut().unwrap();
        let n = poly.points.len();
        for i in 0..n {
            let a = poly.points[i];
            let b = poly.points[(i + 1) % n];
            let d = b - a;
            let perp = DVec2::new(-d.y, d.x).normalize_or_zero();
            // Strong S-curve so each edge flattens to hundreds of segments (~10k+ total if unstopped).
            poly.curves.insert(
                poly.edges[i].clone(),
                [a + d * 0.33 + perp * 0.4, a + d * 0.67 - perp * 0.4],
            );
        }
    }
    for i in 0..512usize {
        let mut p = base_panel.clone();
        p.id = format!("p_{i}");
        p.name = p.id.clone();
        t.panels.push(p);
    }

    let start = std::time::Instant::now();
    let err = t
        .compile()
        .expect_err("hostile over-long curved garment must fail");
    let elapsed = start.elapsed();
    assert!(
        err.contains("Contour subdivision budget exceeded"),
        "expected per-panel contour subdivision budget error, got: {err}"
    );
    assert!(
        elapsed.as_secs_f64() < 0.5,
        "hostile curved panels took too long to reject: {elapsed:?}"
    );

    // Also verify excessive internal line count and invalid internal lines are rejected cleanly
    // without unbounded pre-allocation or silent budget skipping.
    let mut excess_lines = empty_template("excess-lines");
    let mut p = split_square_panel("p0".into(), 0.2, 1, 0.05, Placement::default(), false);
    p.polygon.as_mut().unwrap().lines = (0..=MAX_INTERNAL_LINES_PER_PANEL)
        .map(|i| InternalLine {
            id: format!("l_{i}"),
            points: vec![DVec2::new(0.02, 0.02), DVec2::new(0.18, 0.02)],
            tangents: vec![DVec2::ZERO, DVec2::ZERO],
            closed: false,
            group: None,
        })
        .collect();
    excess_lines.panels.push(p);
    assert!(excess_lines.compile().is_err());

    let mut invalid_line = empty_template("invalid-line");
    let mut p = split_square_panel("p0".into(), 0.2, 1, 0.05, Placement::default(), false);
    p.polygon.as_mut().unwrap().lines.push(InternalLine {
        id: "bad".into(),
        points: vec![DVec2::new(0.05, 0.05)],
        tangents: vec![DVec2::ZERO],
        closed: false,
        group: None,
    });
    invalid_line.panels.push(p);
    assert!(invalid_line.compile().is_err());
}

#[test]
fn sewing_audit_enforces_max_total_seam_segments_matching_compile() {
    let mut t = GarmentTemplate::two_panel_demo();
    t.seams.clear();
    // 82 seams × 100 segments per side = 16,400 total seam segments (> MAX_TOTAL_SEAM_SEGMENTS = 16,384),
    // all disjoint and valid in isolation so audit must fail on the total segment cap like compile().
    let segs_per_side = 100usize;
    let seam_count = MAX_TOTAL_SEAM_SEGMENTS / (segs_per_side * 2) + 1;
    let total_intervals = seam_count * segs_per_side;
    assert!(seam_count <= MAX_SEAMS);
    assert!(seam_count * segs_per_side * 2 > MAX_TOTAL_SEAM_SEGMENTS);

    let mut idx = 0usize;
    for s in 0..seam_count {
        let mut a_refs = Vec::with_capacity(segs_per_side);
        let mut b_refs = Vec::with_capacity(segs_per_side);
        for _ in 0..segs_per_side {
            let lo = idx as f64 / total_intervals as f64;
            let hi = (idx + 1) as f64 / total_intervals as f64;
            idx += 1;
            a_refs.push(BoundaryRef {
                panel: t.panels[0].id.clone(),
                side: Side::Right,
                edge: None,
                range: [lo, hi],
                reversed: false,
            });
            b_refs.push(BoundaryRef {
                panel: t.panels[1].id.clone(),
                side: Side::Left,
                edge: None,
                range: [lo, hi],
                reversed: false,
            });
        }
        t.seams.push(SeamSpec {
            id: format!("seg_{s}"),
            a: a_refs.remove(0),
            a_tail: a_refs,
            b: b_refs.remove(0),
            b_tail: b_refs,
            reverse_b: false,
            allow_ease: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
        });
    }

    let compile_err = t
        .compile()
        .expect_err("compile must reject > MAX_TOTAL_SEAM_SEGMENTS");
    assert!(
        compile_err.contains(&MAX_TOTAL_SEAM_SEGMENTS.to_string()),
        "unexpected compile error: {compile_err}"
    );
    let audit_err = audit::report(&t)
        .expect_err("sewing audit must reject > MAX_TOTAL_SEAM_SEGMENTS matching compile");
    assert!(
        audit_err.contains(&MAX_TOTAL_SEAM_SEGMENTS.to_string()),
        "unexpected audit error: {audit_err}"
    );
}

#[test]
fn group_freeze_deactivate_solidify_and_pin_work_for_176_panels() {
    let t = synthetic_grid(176, 0, 0.06);
    assert_eq!(t.panels.len(), 176);
    let g = t.compile().expect("176-panel template must compile");
    let all_ids: Vec<String> = t.panels.iter().map(|p| p.id.clone()).collect();

    // Freeze all 176 panels as a group, compile, then thaw.
    let (frozen, frozen_state) =
        authoring::prepare_freeze_group_edit(&t, &g, &g.initial_state, &all_ids, true)
            .expect("group freeze of 176 panels must succeed");
    assert_eq!(frozen.template.frozen_panels.len(), 176);
    let frozen_compiled = frozen
        .template
        .compile()
        .expect("176 frozen panels must compile");
    assert!(frozen_compiled.authored_holds.iter().all(|&h| h));

    let (thawed, _) = authoring::prepare_freeze_group_edit(
        &frozen.template,
        &frozen.garment,
        &frozen_state,
        &all_ids,
        false,
    )
    .expect("group thaw of 176 panels must succeed");
    assert!(thawed.template.frozen_panels.is_empty());

    // Deactivate all 176 panels as a group, compile, then activate.
    let (deactivated, deactivated_state) =
        authoring::prepare_deactivate_edit(&t, &g, &g.initial_state, &all_ids, true, true)
            .expect("group deactivate of 176 panels must succeed");
    assert_eq!(deactivated.template.deactivated_panels.len(), 176);
    let deactivated_compiled = deactivated
        .template
        .compile()
        .expect("176 deactivated panels must compile");
    assert!(deactivated_compiled.inert.iter().all(|&i| i));

    let (activated, _) = authoring::prepare_deactivate_edit(
        &deactivated.template,
        &deactivated.garment,
        &deactivated_state,
        &all_ids,
        false,
        false,
    )
    .expect("group activate of 176 panels must succeed");
    assert!(activated.template.deactivated_panels.is_empty());

    // Solidify all 176 panels as a group and compile.
    let (solidified, _) =
        authoring::prepare_solidify_edit(&t, &g, &g.initial_state, &all_ids, true)
            .expect("group solidify of 176 panels must succeed");
    assert_eq!(solidified.template.solidified_panels.len(), 176);
    assert_eq!(
        solidified
            .template
            .compile()
            .expect("176 solidified panels must compile")
            .solid
            .len(),
        176
    );

    // Pin 1 vertex per panel across all 176 panels as a group and compile.
    let selections: BTreeMap<String, Vec<DVec2>> = g
        .panels
        .iter()
        .map(|p| (p.id.clone(), vec![g.mesh.uv[p.vertices.start]]))
        .collect();
    let (pinned, _) =
        authoring::prepare_pin_group_edit(&t, &g, &g.initial_state, &selections, true)
            .expect("group pin across 176 panels must succeed");
    assert_eq!(pinned.template.pin_targets.len(), 176);
    pinned
        .template
        .compile()
        .expect("176 pinned panels must compile");
}

#[test]
// Heavy ~1.1 GiB RSS 2M-vertex post-meshing test; run explicitly with:
// cargo test --locked --no-default-features -j 2 --test size_limits -- --ignored --test-threads=2
#[ignore = "heavy 2M-vertex post-meshing budget test: cargo test --locked --no-default-features -j 2 --test size_limits -- --ignored --test-threads=2"]
fn post_meshing_cumulative_budget_rejects_refined_garment() {
    // 121 legacy rectangular panels (119 at 127×127 = 16,384 verts, rect_beta at 128×127 = 16,512,
    // rect_alpha at 128×128 = 16,641 -> 1,982,849 vertices / 3,904,644 triangles total, passing the
    // pre-mesh lower bound) plus 1 coarse polygon panel whose RefineZone (~33k verts) pushes
    // the compiled total over MAX_TOTAL_VERTICES after meshing.
    let mut t = empty_template("post-mesh-budget");
    let make_rect = |id: String, nx: usize, ny: usize, idx: usize| Panel {
        id: id.clone(),
        name: id,
        pattern: Pattern {
            width: 0.4,
            height: 0.4,
            nx,
            ny,
        },
        polygon: None,
        fabric: "cotton".into(),
        grain_degrees: 0.0,
        placement: Placement {
            translation: DVec3::new((idx % 16) as f64 * 0.5, (idx / 16) as f64 * 0.5, 0.0),
            rotation_degrees: DVec3::ZERO,
        },
        layout_2d: None,
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points: vec![],
        cutting: Default::default(),
    };
    for i in 0..119usize {
        t.panels.push(make_rect(format!("rect_{i}"), 127, 127, i));
    }
    t.panels.push(make_rect("rect_beta".into(), 128, 127, 119));
    t.panels.push(make_rect("rect_alpha".into(), 128, 128, 120));

    let mut refined = split_square_panel(
        "refined_poly".into(),
        0.4,
        1,
        0.4,
        Placement {
            translation: DVec3::new(0.0, 5.0, 0.0),
            rotation_degrees: DVec3::ZERO,
        },
        false,
    );
    {
        let settings = refined.polygon.as_mut().unwrap().meshing.as_mut().unwrap();
        settings.max_vertices = 60_000;
        settings.refine.push(RefineZone {
            triangles: vec![
                [
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.4, 0.0),
                    DVec2::new(0.4, 0.4),
                ],
                [
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.4, 0.4),
                    DVec2::new(0.0, 0.4),
                ],
            ],
            edge_m: 0.004,
        });
    }
    t.panels.push(refined);

    let err = match t.compile() {
        Err(err) => err,
        Ok(g) => panic!(
            "refined panel pushing cumulative mesh over budget must fail (compiled {} verts / {} tris)",
            g.mesh.uv.len(),
            g.mesh.triangles.len()
        ),
    };
    assert!(
        err.contains("Garment exceeds total mesh budget")
            && err.contains(&MAX_TOTAL_VERTICES.to_string())
            && err.contains(&MAX_TOTAL_TRIANGLES.to_string())
            && err.contains("target_edge_m"),
        "expected post-meshing cumulative budget error, got: {err}"
    );
    let pos_ref = err
        .find("refined_poly (")
        .unwrap_or_else(|| panic!("expected refined_poly in error: {err}"));
    let pos_alpha = err
        .find("rect_alpha (16641 vertices)")
        .unwrap_or_else(|| panic!("expected rect_alpha (16641 vertices) in error: {err}"));
    let pos_beta = err
        .find("rect_beta (16512 vertices)")
        .unwrap_or_else(|| panic!("expected rect_beta (16512 vertices) in error: {err}"));
    assert!(
        pos_ref < pos_alpha && pos_alpha < pos_beta,
        "expected deterministic top-3 order refined_poly, rect_alpha, rect_beta in: {err}"
    );
}

#[test]
fn three_100k_density_panels_compile_within_raised_budget() {
    // Regression for main compatibility: main allowed per-panel max_vertices up to 100,000, so
    // three panels each near 100k vertices (~270k–290k total) compiled on main and must still
    // compile under the raised garment-wide budget.
    let mut t = empty_template("three-100k-panels");
    for i in 0..3usize {
        let mut p = split_square_panel(
            format!("fine_{i}"),
            2.3,
            1,
            0.01,
            Placement {
                translation: DVec3::new(i as f64 * 2.5, 0.0, 0.0),
                rotation_degrees: DVec3::ZERO,
            },
            false,
        );
        let settings = p.polygon.as_mut().unwrap().meshing.as_mut().unwrap();
        settings.max_vertices = 100_000;
        t.panels.push(p);
    }
    let compiled = t
        .compile()
        .expect("three ~90k-vertex panels (allowed on main) must compile");
    assert_eq!(compiled.panels.len(), 3);
    for panel in &compiled.panels {
        assert!(
            (85_000..=100_000).contains(&panel.vertices.len()),
            "expected ~90k–100k vertices for {}, got {}",
            panel.id,
            panel.vertices.len()
        );
    }
    assert!(
        compiled.mesh.uv.len() > 250_000,
        "expected >250k compiled vertices to exceed old budget, got {}",
        compiled.mesh.uv.len()
    );
    assert!(
        compiled.mesh.triangles.len() > 500_000,
        "expected >500k compiled triangles to exceed old budget, got {}",
        compiled.mesh.triangles.len()
    );
}

#[test]
fn domain_validate_does_not_panic_on_empty_outer() {
    let base = split_square_panel("p0".into(), 0.2, 1, 0.05, Placement::default(), false)
        .polygon
        .unwrap();
    assert!(
        domain::validate(&base, &[]).is_ok(),
        "empty outer with no holes or lines matches main and returns Ok"
    );

    let mut with_hole = base.clone();
    with_hole.holes.push(Hole {
        points: vec![
            DVec2::new(0.05, 0.05),
            DVec2::new(0.05, 0.10),
            DVec2::new(0.10, 0.10),
            DVec2::new(0.10, 0.05),
        ],
        edges: vec!["h0".into(), "h1".into(), "h2".into(), "h3".into()],
    });
    let hole_err =
        domain::validate(&with_hole, &[]).expect_err("hole against empty outer must fail");
    assert!(
        hole_err.contains("Hole lies outside the panel"),
        "unexpected hole error: {hole_err}"
    );

    let mut with_line = base;
    with_line.lines.push(InternalLine {
        id: "l0".into(),
        points: vec![DVec2::new(0.05, 0.05), DVec2::new(0.15, 0.05)],
        tangents: vec![DVec2::ZERO, DVec2::ZERO],
        closed: false,
        group: None,
    });
    let line_err =
        domain::validate(&with_line, &[]).expect_err("internal line against empty outer must fail");
    assert!(
        line_err.contains("must stay inside the fabric"),
        "unexpected line error: {line_err}"
    );
}

#[test]
fn importers_accept_garments_above_old_128_panel_and_512_seam_caps() {
    // SVG importer accepts >128 outlines.
    let body = "<rect width='10' height='10'/>".repeat(140);
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='100mm' height='100mm' viewBox='0 0 100 100'>{body}</svg>"
    );
    let drawing = svg_import::read_svg(&svg, svg_import::Options::default())
        .expect("SVG importer must accept 140 outlines (> old 128)");
    assert_eq!(drawing.outlines.len(), 140);

    // Spec JSON importer accepts >128 panels and >512 seams.
    let mut panels_map = serde_json::Map::new();
    for idx in 0..150usize {
        let r = idx / 10;
        let c = idx % 10;
        panels_map.insert(
            format!("p_{r}_{c}"),
            serde_json::json!({
                "translation": [c as f64 * 12.0, -(r as f64 * 12.0), 0.0],
                "rotation": [0.0, 0.0, 0.0],
                "vertices": [
                    [0.0, 0.0], [5.0, 0.0], [10.0, 0.0],
                    [10.0, 5.0], [10.0, 10.0],
                    [5.0, 10.0], [0.0, 10.0], [0.0, 5.0]
                ],
                "edges": [
                    {"endpoints": [0, 1]}, {"endpoints": [1, 2]},
                    {"endpoints": [2, 3]}, {"endpoints": [3, 4]},
                    {"endpoints": [4, 5]}, {"endpoints": [5, 6]},
                    {"endpoints": [6, 7]}, {"endpoints": [7, 0]}
                ]
            }),
        );
    }
    let mut stitches = Vec::new();
    for r in 0..15usize {
        for c in 0..10usize {
            let pa = format!("p_{r}_{c}");
            if c + 1 < 10 {
                let pb = format!("p_{r}_{}", c + 1);
                stitches
                    .push(serde_json::json!([{"panel": pa, "edge": 2}, {"panel": pb, "edge": 7}]));
                stitches
                    .push(serde_json::json!([{"panel": pa, "edge": 3}, {"panel": pb, "edge": 6}]));
            }
            if r + 1 < 15 {
                let pb = format!("p_{}_{c}", r + 1);
                stitches
                    .push(serde_json::json!([{"panel": pa, "edge": 4}, {"panel": pb, "edge": 1}]));
                stitches
                    .push(serde_json::json!([{"panel": pa, "edge": 5}, {"panel": pb, "edge": 0}]));
            }
        }
    }
    assert!(
        stitches.len() > 512,
        "expected >512 stitches, got {}",
        stitches.len()
    );
    let spec = serde_json::json!({
        "pattern": {
            "panels": panels_map,
            "stitches": stitches
        },
        "properties": {
            "units_in_meter": 100.0
        }
    });
    let tpl = spec_json_import::from_str(&spec.to_string())
        .expect("spec JSON importer must accept 150 panels and >512 seams");
    assert_eq!(tpl.panels.len(), 150);
    assert!(tpl.seams.len() > 512);
}

#[test]
#[ignore = "heavy benchmark run: cargo test --locked --no-default-features -j 2 --test size_limits -- --ignored --test-threads=2"]
fn synthetic_200_panel_1000_seam_and_quilted_cpu_simulation_smoke() {
    for tpl in [
        synthetic_grid(200, 1000, 0.03),
        synthetic_quilted(80, 40, 80, 0.03),
    ] {
        let g = tpl.compile().expect("stress garment must compile");
        let mut state = g.initial_state.clone();
        let mut solver = VbdSolver::new(Arc::new(g), None, &state).expect("VBD init");
        let settings = VbdSettings {
            dt: 1.0 / 60.0,
            iterations: 8,
            ..Default::default()
        };
        for _ in 0..3 {
            solver
                .step(&mut state, &settings, None)
                .expect("CPU VBD step");
        }
        assert!(state.x.iter().all(|p| p.is_finite()));
    }
}
