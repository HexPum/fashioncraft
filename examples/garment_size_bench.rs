//! Synthetic large-garment generator and CPU stage benchmark for v0.2.9 size limits.
//!
//! Generates two synthetic large stress garments:
//! - `grid200`: 200 polygon panels in a 10x20 grid with 1000 seams (3 segments per shared side).
//! - `quilted`: a quilted panel carrying >64 internal lines (default 80) and >32 holes
//!   (default 40), plus a small sewn patch.
//!
//! Stages:
//! - `write-json`: generate the synthetic template and write it to `--json <path>`.
//! - `load`: read `--json <path>` and parse JSON (`serde_json::from_str`).
//! - `mesh`: load `--json <path>` and run per-panel `PolygonPattern::build` (validation + CDT).
//! - `compile`: load `--json <path>` and run `GarmentTemplate::compile` (full validate + mesh + seams).
//! - `sim`: load `--json <path>`, compile, and run `--steps` CPU VBD + OGC steps.
//! - `all`: generate in memory, round-trip JSON, compile, and run `--steps` CPU VBD + OGC steps.
//!
//! Run with `/usr/bin/time -l` on individual stages to record wall time and peak RSS.

use clap::{Parser, ValueEnum};
use fashioncraft::{
    garment::{
        GarmentTemplate,
        domain::{Hole, InternalLine},
        meshing::MeshingSettings,
        polygon::PolygonPattern,
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
        template::{Fabric, FabricProperties, Panel, Placement, TEMPLATE_FORMAT},
    },
    model::Pattern,
    vbd::{VbdSettings, VbdSolver},
};
use glam::{DVec2, DVec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Case {
    Grid200,
    Quilted,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Stage {
    WriteJson,
    Load,
    Mesh,
    Compile,
    Sim,
    All,
}

#[derive(Parser, Debug)]
struct Args {
    #[arg(long, value_enum, default_value_t = Case::Grid200)]
    case: Case,
    #[arg(long, value_enum, default_value_t = Stage::All)]
    stage: Stage,
    #[arg(long)]
    json: Option<PathBuf>,
    #[arg(long, default_value_t = 200)]
    panels: usize,
    #[arg(long, default_value_t = 1000)]
    seams: usize,
    #[arg(long, default_value_t = 80)]
    lines: usize,
    #[arg(long, default_value_t = 40)]
    holes: usize,
    #[arg(long, default_value_t = 3)]
    steps: usize,
    #[arg(long, default_value_t = 0.03)]
    edge_m: f64,
}

fn default_fabric() -> Fabric {
    Fabric {
        id: "cotton".into(),
        name: "Synthetic Cotton".into(),
        properties: FabricProperties::default(),
        provenance: None,
    }
}

fn square_panel(
    id: String,
    size_m: f64,
    splits_per_side: usize,
    meshing: MeshingSettings,
    placement: Placement,
    layout_2d: DVec2,
    pin_top: bool,
) -> Panel {
    let mut points = Vec::with_capacity(splits_per_side * 4);
    let mut edges = Vec::with_capacity(splits_per_side * 4);
    let step = size_m / splits_per_side as f64;
    // CCW in (u, v) where +v is down: top (L->R), right (T->B), bottom (R->L), left (B->T).
    for k in 0..splits_per_side {
        points.push(DVec2::new(k as f64 * step, 0.0));
        edges.push(format!("top_{k}"));
    }
    for k in 0..splits_per_side {
        points.push(DVec2::new(size_m, k as f64 * step));
        edges.push(format!("right_{k}"));
    }
    for k in 0..splits_per_side {
        points.push(DVec2::new(size_m - k as f64 * step, size_m));
        edges.push(format!("bottom_{k}"));
    }
    for k in 0..splits_per_side {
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
            meshing: Some(meshing),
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
        layout_2d: Some(layout_2d),
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points,
        cutting: Default::default(),
    }
}

fn build_grid(panel_count: usize, seam_count: usize, edge_m: f64) -> GarmentTemplate {
    let cols = 10usize.min(panel_count.max(1));
    let rows = panel_count.div_ceil(cols);
    let size_m = 0.12;
    let gap_m = 0.01;
    let splits = 3;
    let meshing = MeshingSettings {
        target_edge_m: edge_m,
        ..Default::default()
    };

    let mut panels = Vec::with_capacity(panel_count);
    for idx in 0..panel_count {
        let r = idx / cols;
        let c = idx % cols;
        let id = format!("p_{r:02}_{c:02}");
        let placement = Placement {
            translation: DVec3::new(
                c as f64 * (size_m + gap_m),
                2.0 - r as f64 * (size_m + gap_m),
                0.0,
            ),
            rotation_degrees: DVec3::ZERO,
        };
        let layout_2d = DVec2::new(c as f64 * (size_m + 0.02), r as f64 * (size_m + 0.02));
        panels.push(square_panel(
            id,
            size_m,
            splits,
            meshing.clone(),
            placement,
            layout_2d,
            r == 0,
        ));
    }

    let mut seams = Vec::with_capacity(seam_count);
    let mut push_seam = |pa: &str, ea: String, pb: &str, eb: String| {
        if seams.len() >= seam_count {
            return;
        }
        let id = format!("s_{:04}", seams.len());
        seams.push(SeamSpec {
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

    GarmentTemplate {
        format: TEMPLATE_FORMAT.into(),
        version: 2,
        name: format!("synthetic-grid-{panel_count}p-{}s", seams.len()),
        fabrics: vec![default_fabric()],
        fabric_appearance: BTreeMap::new(),
        panels,
        seams,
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

fn build_quilted(line_count: usize, hole_count: usize, edge_m: f64) -> GarmentTemplate {
    // 1.20 m x 1.20 m panel: left zone holds horizontal quilting lines, right zone holds square holes.
    let w = 1.20;
    let h = 1.20;
    let meshing = MeshingSettings {
        target_edge_m: edge_m,
        max_vertices: 50_000,
        ..Default::default()
    };

    let mut lines = Vec::with_capacity(line_count);
    let y_start = 0.04;
    let y_span = 1.12;
    let dy = y_span / line_count.max(1) as f64;
    for i in 0..line_count {
        let y = y_start + i as f64 * dy;
        lines.push(InternalLine {
            id: format!("quilt_{i:03}"),
            points: vec![
                DVec2::new(0.04, y),
                DVec2::new(0.22, y),
                DVec2::new(0.40, y),
                DVec2::new(0.56, y),
            ],
            tangents: vec![DVec2::ZERO; 4],
            closed: false,
            group: Some("quilting".into()),
        });
    }

    let mut holes = Vec::with_capacity(hole_count);
    let h_cols = 5usize;
    let h_rows = hole_count.div_ceil(h_cols);
    let hx0 = 0.64;
    let hy0 = 0.04;
    let h_dx = 0.50 / h_cols as f64;
    let h_dy = 1.12 / h_rows.max(1) as f64;
    let hs = (h_dx.min(h_dy) * 0.45).min(0.025);
    for i in 0..hole_count {
        let r = i / h_cols;
        let c = i % h_cols;
        let x0 = hx0 + c as f64 * h_dx;
        let y0 = hy0 + r as f64 * h_dy;
        // CW in (u, v) for negative signed area.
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

    let main_panel = Panel {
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
            meshing: Some(meshing.clone()),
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
        layout_2d: Some(DVec2::ZERO),
        layout_rotation_degrees: 0.0,
        pins: vec![],
        pin_points: vec![DVec2::new(0.0, 0.0), DVec2::new(w, 0.0)],
        cutting: Default::default(),
    };

    let patch = square_panel(
        "patch".into(),
        0.10,
        1,
        MeshingSettings {
            target_edge_m: edge_m,
            ..Default::default()
        },
        Placement {
            translation: DVec3::new(0.04, 1.5 - 0.04, 0.02),
            rotation_degrees: DVec3::ZERO,
        },
        DVec2::new(w + 0.05, 0.0),
        false,
    );

    let mut seams = vec![];
    if line_count > 0 {
        seams.push(SeamSpec {
            id: "s_quilt".into(),
            a: BoundaryRef {
                panel: "quilted_main".into(),
                side: Side::Top,
                edge: Some("quilt_000".into()),
                range: [0.0, 0.10 / 0.52],
                reversed: false,
            },
            a_tail: vec![],
            b: BoundaryRef {
                panel: "patch".into(),
                side: Side::Top,
                edge: Some("top_0".into()),
                range: [0.0, 1.0],
                reversed: false,
            },
            b_tail: vec![],
            reverse_b: false,
            allow_ease: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
        });
    }

    GarmentTemplate {
        format: TEMPLATE_FORMAT.into(),
        version: 2,
        name: format!("synthetic-quilted-{line_count}l-{hole_count}h"),
        fabrics: vec![default_fabric()],
        fabric_appearance: BTreeMap::new(),
        panels: vec![main_panel, patch],
        seams,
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

fn generate(args: &Args) -> GarmentTemplate {
    match args.case {
        Case::Grid200 => build_grid(args.panels, args.seams, args.edge_m),
        Case::Quilted => build_quilted(args.lines, args.holes, args.edge_m),
    }
}

fn load_or_generate(args: &Args) -> Result<(GarmentTemplate, f64, usize), String> {
    if let Some(path) = &args.json {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let bytes = text.len();
        let t0 = Instant::now();
        let tpl: GarmentTemplate = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok((tpl, t0.elapsed().as_secs_f64() * 1000.0, bytes))
    } else {
        let tpl = generate(args);
        let text = serde_json::to_string(&tpl).map_err(|e| e.to_string())?;
        let bytes = text.len();
        let t0 = Instant::now();
        let tpl: GarmentTemplate = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok((tpl, t0.elapsed().as_secs_f64() * 1000.0, bytes))
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    match args.stage {
        Stage::WriteJson => {
            let path = args
                .json
                .as_ref()
                .ok_or("--json <path> is required for write-json")?;
            let tpl = generate(&args);
            let text = serde_json::to_string(&tpl)?;
            fs::write(path, &text)?;
            println!(
                "wrote {} ({} bytes, panels={}, seams={})",
                path.display(),
                text.len(),
                tpl.panels.len(),
                tpl.seams.len()
            );
        }
        Stage::Load => {
            let (tpl, ms, bytes) = load_or_generate(&args)?;
            println!(
                "stage=load case={:?} bytes={} panels={} seams={} ms={:.2}",
                args.case,
                bytes,
                tpl.panels.len(),
                tpl.seams.len(),
                ms
            );
        }
        Stage::Mesh => {
            let (tpl, load_ms, _) = load_or_generate(&args)?;
            let t_val = Instant::now();
            for p in &tpl.panels {
                if let Some(poly) = &p.polygon {
                    let outer = poly.outer_points()?;
                    fashioncraft::garment::domain::validate(poly, &outer)?;
                }
            }
            let domain_val_ms = t_val.elapsed().as_secs_f64() * 1000.0;
            let mat = tpl.fabrics[0].properties.bind(0.0);
            let t0 = Instant::now();
            let mut verts = 0usize;
            let mut tris = 0usize;
            for p in &tpl.panels {
                if let Some(poly) = &p.polygon {
                    let built = poly.build(&mat)?;
                    verts += built.mesh.uv.len();
                    tris += built.mesh.triangles.len();
                }
            }
            let mesh_ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!(
                "stage=mesh case={:?} panels={} verts={} tris={} load_ms={:.2} domain_val_ms={:.2} mesh_ms={:.2}",
                args.case,
                tpl.panels.len(),
                verts,
                tris,
                load_ms,
                domain_val_ms,
                mesh_ms
            );
        }
        Stage::Compile => {
            let (tpl, load_ms, _) = load_or_generate(&args)?;
            let t0 = Instant::now();
            let g = tpl.compile()?;
            let compile_ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!(
                "stage=compile case={:?} panels={} seams={} verts={} tris={} load_ms={:.2} compile_ms={:.2}",
                args.case,
                g.panels.len(),
                g.seams.len(),
                g.mesh.uv.len(),
                g.mesh.triangles.len(),
                load_ms,
                compile_ms
            );
        }
        Stage::Sim => {
            let (tpl, load_ms, _) = load_or_generate(&args)?;
            let t0 = Instant::now();
            let g = tpl.compile()?;
            let compile_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let mut state = g.initial_state.clone();
            let t_init = Instant::now();
            let mut solver = VbdSolver::new(Arc::new(g.clone()), None, &state)?;
            let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;
            let settings = VbdSettings {
                dt: 1.0 / 60.0,
                iterations: 8,
                ..Default::default()
            };
            let t_sim = Instant::now();
            for _ in 0..args.steps {
                solver.step(&mut state, &settings, None)?;
            }
            let sim_ms = t_sim.elapsed().as_secs_f64() * 1000.0;
            println!(
                "stage=sim case={:?} panels={} seams={} verts={} tris={} steps={} load_ms={:.2} compile_ms={:.2} vbd_init_ms={:.2} sim_ms={:.2}",
                args.case,
                g.panels.len(),
                g.seams.len(),
                g.mesh.uv.len(),
                g.mesh.triangles.len(),
                args.steps,
                load_ms,
                compile_ms,
                init_ms,
                sim_ms
            );
        }
        Stage::All => {
            let (tpl, load_ms, bytes) = load_or_generate(&args)?;
            let mat = tpl.fabrics[0].properties.bind(0.0);
            let t_mesh = Instant::now();
            for p in &tpl.panels {
                if let Some(poly) = &p.polygon {
                    let _ = poly.build(&mat)?;
                }
            }
            let mesh_ms = t_mesh.elapsed().as_secs_f64() * 1000.0;
            let t_compile = Instant::now();
            let g = tpl.compile()?;
            let compile_ms = t_compile.elapsed().as_secs_f64() * 1000.0;
            let mut state = g.initial_state.clone();
            let t_init = Instant::now();
            let mut solver = VbdSolver::new(Arc::new(g.clone()), None, &state)?;
            let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;
            let settings = VbdSettings {
                dt: 1.0 / 60.0,
                iterations: 8,
                ..Default::default()
            };
            let t_sim = Instant::now();
            for _ in 0..args.steps {
                solver.step(&mut state, &settings, None)?;
            }
            let sim_ms = t_sim.elapsed().as_secs_f64() * 1000.0;
            println!(
                "case={:?} bytes={} panels={} seams={} verts={} tris={} steps={} load_ms={:.2} mesh_ms={:.2} compile_ms={:.2} vbd_init_ms={:.2} sim_ms={:.2}",
                args.case,
                bytes,
                g.panels.len(),
                g.seams.len(),
                g.mesh.uv.len(),
                g.mesh.triangles.len(),
                args.steps,
                load_ms,
                mesh_ms,
                compile_ms,
                init_ms,
                sim_ms
            );
        }
    }
    Ok(())
}
