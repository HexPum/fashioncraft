//! Welded seams: every seam's two edges become one, vertex to vertex, by adding each side's
//! vertices to the other side's edge and merging what is sewn together.
use fashioncraft::{
    fitting::FittingProject,
    garment::presets::GarmentKind,
    gltf_export::front_triangles,
    obj_export::{self, ObjOptions, ObjScene},
    weld::{Welded, weld},
};
use glam::{DVec2, DVec3};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
};

fn mannequin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj")
}

/// The basic shirt with its back meshed finer than its front, so no seam has the same
/// vertices on both sides.
fn shirt() -> FittingProject {
    let mut project = FittingProject::basic(GarmentKind::Tshirt, 1, mannequin());
    let back = project.template.panels[1].polygon.as_mut().unwrap();
    back.meshing.as_mut().unwrap().target_edge_m = 0.037;
    project
}

/// How many triangles use each edge between groups.
fn edge_uses(w: &Welded, pieces: impl Iterator<Item = usize>) -> HashMap<(usize, usize), usize> {
    let mut uses = HashMap::new();
    for k in pieces {
        for t in &w.triangles[k] {
            for i in 0..3 {
                let (a, b) = (w.group[t[i]], w.group[t[(i + 1) % 3]]);
                *uses.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
    }
    uses
}

/// Signed area of a triangle in the pattern (material coordinates).
fn area(uv: &[DVec2], t: &[usize; 3]) -> f64 {
    (uv[t[1]] - uv[t[0]]).perp_dot(uv[t[2]] - uv[t[0]]) / 2.
}

#[test]
fn every_seam_point_is_merged_with_its_partner_into_one_closed_surface() {
    let project = shirt();
    let scene = project.compile().unwrap();
    let garment = &scene.garment;
    let triangles = front_triangles(&project.template, garment);
    let all = vec![true; garment.panels.len()];
    let w = weld(garment, &triangles, &all);
    // The pieces' meshes do not match along the seams: vertices had to be added.
    assert!(!w.added.is_empty());
    let seams: Vec<_> = garment
        .seams
        .iter()
        .filter(|s| !s.id.starts_with("tack:"))
        .collect();
    assert!(!seams.is_empty());
    for seam in &seams {
        assert!(seam.pairs.len() >= 2, "{}", seam.id);
        for [a, b] in &seam.pairs {
            let (a, b) = (w.vertex_at(*a).unwrap(), w.vertex_at(*b).unwrap());
            assert_eq!(w.group[a], w.group[b], "{}", seam.id);
        }
    }
    // Nothing is lost or turned over: each piece covers the same pattern area, with every
    // triangle facing as before.
    let uv = w.extend(&garment.mesh.uv, |a, b, t| a.lerp(b, t));
    for (k, piece) in garment.panels.iter().enumerate() {
        let before: f64 = triangles[piece.triangles.clone()]
            .iter()
            .map(|t| area(&uv, t))
            .sum();
        let turn = if w.flipped[k] { -1. } else { 1. };
        let after: f64 = turn * w.triangles[k].iter().map(|t| area(&uv, t)).sum::<f64>();
        assert!(
            (before - after).abs() < 1e-9 * before.abs(),
            "{}: {before} {after}",
            piece.id
        );
        for t in &w.triangles[k] {
            assert!(
                turn * area(&uv, t) * before.signum() > 1e-12,
                "{}",
                piece.id
            );
        }
        // Every added vertex is a corner of the piece's triangles.
        for v in &w.piece_added[k] {
            assert!(w.triangles[k].iter().any(|t| t.contains(v)));
        }
    }
    // One surface: no edge has more than two triangles, and its Euler characteristic and
    // open outlines are a shirt's (a sphere with neck, hem and two cuffs cut out).
    let uses = edge_uses(&w, 0..garment.panels.len());
    assert!(uses.values().all(|u| *u <= 2));
    let faces: usize = w.triangles.iter().map(Vec::len).sum();
    let corners: BTreeSet<usize> = w
        .triangles
        .iter()
        .flatten()
        .flat_map(|t| t.map(|i| w.group[i]))
        .collect();
    let euler = corners.len() as i64 - uses.len() as i64 + faces as i64;
    let open: Vec<(usize, usize)> = uses
        .iter()
        .filter(|(_, u)| **u == 1)
        .map(|(e, _)| *e)
        .collect();
    let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
    for (a, b) in &open {
        next.entry(*a).or_default().push(*b);
        next.entry(*b).or_default().push(*a);
    }
    assert!(next.values().all(|n| n.len() == 2), "outlines cross");
    let mut seen = BTreeSet::new();
    let mut outlines = 0;
    for start in next.keys() {
        if seen.insert(*start) {
            outlines += 1;
            let mut stack = vec![*start];
            while let Some(v) = stack.pop() {
                for n in &next[&v] {
                    if seen.insert(*n) {
                        stack.push(*n);
                    }
                }
            }
        }
    }
    assert_eq!(outlines, 4);
    assert_eq!(euler, 2 - outlines);
    // One outside: the basic shirt's back is drawn like its front, facing the body, so it
    // is turned over, and then every welded edge runs opposite ways in its two triangles.
    assert_eq!(w.flipped, [false, true]);
    let mut directed = BTreeSet::new();
    for t in w.triangles.iter().flatten() {
        for i in 0..3 {
            assert!(directed.insert((w.group[t[i]], w.group[t[(i + 1) % 3]])));
        }
    }
}

#[test]
fn only_seams_between_exported_pieces_are_welded() {
    let project = shirt();
    let scene = project.compile().unwrap();
    let garment = &scene.garment;
    let triangles = front_triangles(&project.template, garment);
    let piece = |v: usize| {
        garment
            .panels
            .iter()
            .position(|p| p.vertices.contains(&v))
            .unwrap()
    };
    // The front alone.
    let kept: Vec<bool> = (0..garment.panels.len()).map(|k| k == 0).collect();
    let w = weld(garment, &triangles, &kept);
    assert!(w.added.is_empty());
    for (k, keep) in kept.iter().enumerate() {
        assert_eq!(w.triangles[k].is_empty(), !keep);
    }
    for seam in &garment.seams {
        for [a, b] in &seam.pairs {
            let both = kept[piece(a[0].0)] && kept[piece(b[0].0)];
            let merged = match (w.vertex_at(*a), w.vertex_at(*b)) {
                (Some(a), Some(b)) => w.group[a] == w.group[b],
                _ => false,
            };
            assert_eq!(merged, both, "{}", seam.id);
        }
    }
    // Nothing welded leaves every vertex on its own.
    let none = Welded::none(garment, &triangles);
    assert!(none.added.is_empty());
    assert_eq!(none.groups, garment.mesh.uv.len());
    assert!(none.group.iter().enumerate().all(|(i, g)| i == *g));
}

#[test]
fn a_welded_obj_shares_its_seam_vertices_between_pieces() {
    let project = shirt();
    let scene = project.compile().unwrap();
    let garment = &scene.garment;
    let triangles = front_triangles(&project.template, garment);
    let w = weld(garment, &triangles, &vec![true; garment.panels.len()]);
    let dir = tempfile::tempdir().unwrap();
    let export = ObjScene {
        template: &project.template,
        garment,
        state: &scene.state,
        images: &[],
        avatar: None,
        atlas: None,
    };
    let path = dir.path().join("welded.obj");
    let options = ObjOptions {
        weld: true,
        ..Default::default()
    };
    let summary = obj_export::write(&export, &options, &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let faces: usize = w.triangles.iter().map(Vec::len).sum();
    assert_eq!(summary.faces, faces);
    assert_eq!(summary.vertices, w.groups);
    // Position indices used by more than one piece: the welded seams.
    let mut piece_of: HashMap<usize, BTreeSet<String>> = HashMap::new();
    let mut piece = String::new();
    let mut texture = 0;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("g ") {
            piece = name.to_string();
        } else if line.starts_with("vt ") {
            texture += 1;
        } else if let Some(face) = line.strip_prefix("f ") {
            for corner in face.split_whitespace() {
                let v: usize = corner.split('/').next().unwrap().parse().unwrap();
                assert!((1..=w.groups).contains(&v));
                piece_of.entry(v).or_default().insert(piece.clone());
            }
        }
    }
    // Texture coordinates stay per piece: one per vertex, added ones too.
    assert_eq!(texture, garment.mesh.uv.len() + w.added.len());
    assert!(piece_of.values().filter(|p| p.len() > 1).count() > 50);
    // Sewn points are written once, where both sides met.
    let x = w.extend(&scene.state.x, |a, b, t| a.lerp(b, t));
    let position = w.positions(&x);
    let [a, b] = garment.seams[0].pairs[1];
    let (a, b) = (w.vertex_at(a).unwrap(), w.vertex_at(b).unwrap());
    let members: Vec<DVec3> = (0..x.len())
        .filter(|i| w.group[*i] == w.group[a])
        .map(|i| x[i])
        .collect();
    assert!(members.len() >= 2 && w.group[a] == w.group[b]);
    let mean = members.iter().sum::<DVec3>() / members.len() as f64;
    assert!(position[w.group[a]].distance(mean) < 1e-12);
    let p = position[w.group[a]] * 100.;
    assert!(text.contains(&format!("v {:.6} {:.6} {:.6}", p.x, p.y, p.z)));

    // Thick: the rim runs only along the open outlines, not along the welded seams.
    let options = ObjOptions {
        weld: true,
        thick: true,
        ..Default::default()
    };
    let summary = obj_export::write(&export, &options, &path).unwrap();
    let open = edge_uses(&w, 0..garment.panels.len())
        .values()
        .filter(|u| **u == 1)
        .count();
    assert_eq!(summary.faces, 2 * faces + 2 * open);
    assert_eq!(summary.vertices, 2 * w.groups);
}

// ============================================================================
// Step 3 — Sub-Interval 2-Manifold Export Welding (Constructions 1–11 & 24b)
// ============================================================================

mod step3_multilayer_weld {
    use super::*;
    use fashioncraft::{
        avatar::SurfaceMesh,
        avatar_rig::Rig,
        fbx_export::{self, FbxOptions, FbxScene},
        garment::{
            CompiledGarment, GarmentTemplate,
            arrangement::load_sidecar,
            domain::Hole,
            meshing::MeshingSettings,
            polygon::PolygonPattern,
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
            shapes::MirrorAxis,
            template::{
                Fabric, FabricProperties, MirrorLink, Panel, Placement, SeamZipper, TEMPLATE_FORMAT,
            },
        },
        gltf_export::{self, GltfOptions, GltfScene},
        model::Pattern,
    };
    use serde_json::Value;
    use std::collections::{BTreeMap, VecDeque};

    fn base_v2_template() -> GarmentTemplate {
        GarmentTemplate {
            format: TEMPLATE_FORMAT.into(),
            version: 2,
            name: "step3-weld-test".into(),
            fabrics: vec![Fabric {
                id: "woven".into(),
                name: "Woven".into(),
                properties: FabricProperties::default(),
                provenance: None,
            }],
            fabric_appearance: BTreeMap::new(),
            graphics: vec![],
            trims: vec![],
            panels: vec![],
            seams: vec![],
            mirror_links: vec![],
            pin_targets: vec![],
            frozen_panels: vec![],
            deactivated_panels: vec![],
            flipped_panels: BTreeSet::new(),
            archive: vec![],
            seam_folds: BTreeMap::new(),
            seam_zippers: BTreeMap::new(),
            texture_offsets: BTreeMap::new(),
            uv_layout: BTreeMap::new(),
            steam: vec![],
            seam_tears: BTreeMap::new(),
            seam_strengths: BTreeMap::new(),
            inactive_seams: BTreeSet::new(),
            tacks: vec![],
            line_folds: vec![],
            line_springs: vec![],
            panel_shrink: BTreeMap::new(),
            panel_pressure: BTreeMap::new(),
            strengthened_panels: BTreeSet::new(),
            solidified_panels: vec![],
            panel_layers: BTreeMap::new(),
            panel_wraps: BTreeMap::new(),
            locked_panels: BTreeSet::new(),
            internal_lines_locked: false,
            pins_attached: false,
            grading: None,
        }
    }

    fn rect_panel(
        id: &str,
        width: f64,
        height: f64,
        nx: usize,
        ny: usize,
        translation: DVec3,
    ) -> Panel {
        Panel {
            id: id.into(),
            name: id.into(),
            pattern: Pattern {
                width,
                height,
                nx,
                ny,
            },
            polygon: None,
            fabric: "woven".into(),
            grain_degrees: 90.0,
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

    fn poly_rect_panel(
        id: &str,
        width: f64,
        height: f64,
        target_edge_m: f64,
        translation: DVec3,
        holes: Vec<Hole>,
    ) -> Panel {
        let polygon = PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(width, 0.0),
                DVec2::new(width, height),
                DVec2::new(0.0, height),
            ],
            edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
            subdivisions: 1,
            meshing: Some(MeshingSettings {
                target_edge_m,
                ..Default::default()
            }),
            curves: BTreeMap::new(),
            holes,
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: Default::default(),
        };
        Panel {
            id: id.into(),
            name: id.into(),
            pattern: Pattern {
                width,
                height,
                nx: 1,
                ny: 1,
            },
            polygon: Some(polygon),
            fabric: "woven".into(),
            grain_degrees: 90.0,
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

    fn side_ref(panel: &str, side: Side, range: [f64; 2]) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side,
            edge: None,
            range,
            reversed: false,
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

    fn make_seam(
        id: &str,
        a: BoundaryRef,
        b: BoundaryRef,
        reverse_b: bool,
        allow_ease: bool,
    ) -> SeamSpec {
        SeamSpec {
            id: id.into(),
            a,
            b,
            a_tail: vec![],
            b_tail: vec![],
            reverse_b,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease,
        }
    }

    fn piece_of_vertex(garment: &CompiledGarment, v: usize) -> usize {
        garment
            .panels
            .iter()
            .position(|p| p.vertices.contains(&v))
            .expect("vertex must belong to a panel")
    }

    /// Unified 2-manifold, orientation, vertex-link, and 2-layer completeness invariant
    /// asserted on every outer/hole-boundary Step 3 construction. (Pre-existing `weld::weld`
    /// exceptions outside these constructions: an internal line sewn to another piece's edge
    /// or internal line produces a two-sided seam edge with 3–4 incident faces, and
    /// multi-piece corners with very short unsewn mesh edges can produce edges with 3–4
    /// incident faces; multi-layer seams add none.)
    fn assert_welded_2_manifold(
        tag: &str,
        template: &GarmentTemplate,
        garment: &CompiledGarment,
        kept: &[bool],
        w: &Welded,
    ) {
        let triangles = front_triangles(template, garment);
        let uv = w.extend(&garment.mesh.uv, |a, b, t| a.lerp(b, t));

        // 1. Non-degeneracy, area preservation, and added-vertex participation.
        for (k, piece) in garment.panels.iter().enumerate() {
            if !kept[k] {
                assert!(
                    w.triangles[k].is_empty(),
                    "{tag}: excluded panel {} must have zero triangles",
                    piece.id
                );
                continue;
            }
            let before: f64 = triangles[piece.triangles.clone()]
                .iter()
                .map(|t| area(&uv, t))
                .sum();
            let turn = if w.flipped[k] { -1.0 } else { 1.0 };
            let after: f64 = turn * w.triangles[k].iter().map(|t| area(&uv, t)).sum::<f64>();
            assert!(
                (before - after).abs() < 1e-9 * before.abs().max(1.0),
                "{tag}: panel {} area drift before={before:.12} after={after:.12}",
                piece.id
            );
            for t in &w.triangles[k] {
                let g = t.map(|i| w.group[i]);
                assert!(
                    g[0] != g[1] && g[1] != g[2] && g[2] != g[0],
                    "{tag}: degenerate triangle {t:?} -> groups {g:?} on {}",
                    piece.id
                );
                assert!(
                    turn * area(&uv, t) * before.signum() > 1e-12,
                    "{tag}: inverted or degenerate split triangle {t:?} on {}",
                    piece.id
                );
            }
            for v in &w.piece_added[k] {
                assert!(
                    w.triangles[k].iter().any(|t| t.contains(v)),
                    "{tag}: orphan added vertex {v} on {}",
                    piece.id
                );
            }
        }

        // 2. Edge 2-manifoldness (1 <= uses <= 2) and consistent global surface orientation.
        let uses = edge_uses(w, (0..garment.panels.len()).filter(|&k| kept[k]));
        for (&edge, &count) in &uses {
            assert!(
                count == 1 || count == 2,
                "{tag}: non-manifold edge {edge:?} has {count} incident triangles"
            );
        }
        let mut directed = BTreeSet::<(usize, usize)>::new();
        for (k, tris) in w.triangles.iter().enumerate() {
            if !kept[k] {
                continue;
            }
            for t in tris {
                for i in 0..3 {
                    let he = (w.group[t[i]], w.group[t[(i + 1) % 3]]);
                    assert!(
                        directed.insert(he),
                        "{tag}: inconsistent orientation on directed half-edge {he:?}"
                    );
                }
            }
        }

        // 3. Vertex-link 2-manifoldness (zero pinched bow-tie vertices):
        //    every referenced group vertex has exactly 1 connected triangle fan, and every
        //    open-boundary vertex has open-edge degree == 2.
        let mut tri_list: Vec<[usize; 3]> = Vec::new();
        let mut group_tris: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (k, tris) in w.triangles.iter().enumerate() {
            if !kept[k] {
                continue;
            }
            for t in tris {
                let tid = tri_list.len();
                let gt = t.map(|i| w.group[i]);
                tri_list.push(gt);
                for &g in &gt {
                    group_tris.entry(g).or_default().push(tid);
                }
            }
        }
        for (&g, incident) in &group_tris {
            // Two triangles incident to `g` are adjacent around `g` iff they share an edge (g, o).
            let mut by_spoke: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for &tid in incident {
                for &v in &tri_list[tid] {
                    if v != g {
                        by_spoke.entry(v).or_default().push(tid);
                    }
                }
            }
            let mut visited = BTreeSet::new();
            let mut components = 0usize;
            for &start in incident {
                if !visited.insert(start) {
                    continue;
                }
                components += 1;
                let mut q = VecDeque::new();
                q.push_back(start);
                while let Some(cur) = q.pop_front() {
                    for &v in &tri_list[cur] {
                        if v == g {
                            continue;
                        }
                        for &nbr in &by_spoke[&v] {
                            if visited.insert(nbr) {
                                q.push_back(nbr);
                            }
                        }
                    }
                }
            }
            assert_eq!(
                components, 1,
                "{tag}: pinched non-manifold vertex group {g} has {components} disconnected fans"
            );
        }

        let mut open_nbrs: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (&(a, b), &count) in &uses {
            if count == 1 {
                open_nbrs.entry(a).or_default().push(b);
                open_nbrs.entry(b).or_default().push(a);
            }
        }
        for (&g, nbrs) in &open_nbrs {
            assert_eq!(
                nbrs.len(),
                2,
                "{tag}: open-boundary vertex group {g} has degree {} (expected 2)",
                nbrs.len()
            );
        }

        // 4. Every weld_pair between kept pieces resolves to merged vertices.
        for seam in &garment.seams {
            for [a, b] in seam.weld_pairs() {
                if kept[piece_of_vertex(garment, a[0].0)] && kept[piece_of_vertex(garment, b[0].0)]
                {
                    let va = w.vertex_at(*a).unwrap_or_else(|| {
                        panic!("{tag}: seam {} side A pair unresolvable", seam.id)
                    });
                    let vb = w.vertex_at(*b).unwrap_or_else(|| {
                        panic!("{tag}: seam {} side B pair unresolvable", seam.id)
                    });
                    assert_eq!(
                        w.group[va], w.group[vb],
                        "{tag}: seam {} weld_pair not merged ({va} -> {}, {vb} -> {})",
                        seam.id, w.group[va], w.group[vb]
                    );
                }
            }
        }
    }

    /// Collect all welded-mesh vertices (original + added) belonging to `panel_idx` lying on
    /// the line segment `(p0, p1)` in local UV space, sorted by parameter `t ∈ [0, 1]`.
    fn boundary_chain_on_segment(
        garment: &CompiledGarment,
        w: &Welded,
        panel_idx: usize,
        p0: DVec2,
        p1: DVec2,
    ) -> Vec<(f64, usize)> {
        let uv = w.extend(&garment.mesh.uv, |a, b, t| a.lerp(b, t));
        let dir = p1 - p0;
        let len_sq = dir.length_squared();
        let len = len_sq.sqrt();
        let mut verts = BTreeSet::new();
        for t in &w.triangles[panel_idx] {
            for &v in t {
                verts.insert(v);
            }
        }
        let mut out = Vec::new();
        for v in verts {
            let d = uv[v] - p0;
            let perp = (d.perp_dot(dir) / len).abs();
            let t = d.dot(dir) / len_sq;
            if perp < 1e-9 && (-1e-9..=1.0 + 1e-9).contains(&t) {
                out.push((t.clamp(0.0, 1.0), v));
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    /// Assert that along `[t_lo, t_hi]` of `panel_a`'s segment `(a0, a1)` and `panel_b`'s
    /// segment `(b0, b1)` (traversing side B from `bt_lo` to `bt_hi`), both chains have the
    /// exact same vertex count `>= 2`, every pair shares `w.group`, and every sub-edge has
    /// `uses == 2`.
    #[allow(clippy::too_many_arguments)]
    fn assert_stretch_completely_welded(
        tag: &str,
        garment: &CompiledGarment,
        w: &Welded,
        uses: &HashMap<(usize, usize), usize>,
        panel_a: usize,
        a0: DVec2,
        a1: DVec2,
        a_lo: f64,
        a_hi: f64,
        panel_b: usize,
        b0: DVec2,
        b1: DVec2,
        b_start: f64,
        b_end: f64,
    ) {
        let mut chain_a: Vec<(f64, usize)> = boundary_chain_on_segment(garment, w, panel_a, a0, a1)
            .into_iter()
            .filter(|&(t, _)| t >= a_lo - 1e-7 && t <= a_hi + 1e-7)
            .collect();
        chain_a.sort_by(|x, y| x.0.total_cmp(&y.0));

        let b_lo = b_start.min(b_end);
        let b_hi = b_start.max(b_end);
        let mut chain_b: Vec<(f64, usize)> = boundary_chain_on_segment(garment, w, panel_b, b0, b1)
            .into_iter()
            .filter(|&(t, _)| t >= b_lo - 1e-7 && t <= b_hi + 1e-7)
            .collect();
        if b_start <= b_end {
            chain_b.sort_by(|x, y| x.0.total_cmp(&y.0));
        } else {
            chain_b.sort_by(|x, y| y.0.total_cmp(&x.0));
        }
        assert!(
            chain_a.len() >= 2,
            "{tag}: expected >= 2 vertices on welded stretch A, got {}",
            chain_a.len()
        );
        assert_eq!(
            chain_a.len(),
            chain_b.len(),
            "{tag}: T-crack mismatch along welded stretch (len A={} vs len B={})",
            chain_a.len(),
            chain_b.len()
        );
        for i in 0..chain_a.len() {
            assert_eq!(
                w.group[chain_a[i].1], w.group[chain_b[i].1],
                "{tag}: mismatch at chain idx {i} (t_a={:.6}, t_b={:.6})",
                chain_a[i].0, chain_b[i].0
            );
        }
        for pair in chain_a.windows(2) {
            let g0 = w.group[pair[0].1];
            let g1 = w.group[pair[1].1];
            assert_eq!(
                uses.get(&(g0.min(g1), g0.max(g1))).copied(),
                Some(2),
                "{tag}: welded sub-edge ({g0}, {g1}) at [{:.6}, {:.6}] is not shared by 2 faces",
                pair[0].0,
                pair[1].0
            );
        }
    }

    fn panel_group_set(w: &Welded, panel_idx: usize) -> BTreeSet<usize> {
        w.triangles[panel_idx]
            .iter()
            .flatten()
            .map(|&v| w.group[v])
            .collect()
    }

    fn export_all_welded_formats(
        template: &GarmentTemplate,
        garment: &CompiledGarment,
        w: &Welded,
    ) -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let obj_path = dir.path().join("out.obj");
        let obj_scene = ObjScene {
            template,
            garment,
            state: &garment.initial_state,
            images: &[],
            avatar: None,
            atlas: None,
        };
        obj_export::write(
            &obj_scene,
            &ObjOptions {
                weld: true,
                ..Default::default()
            },
            &obj_path,
        )
        .unwrap();
        let obj_bytes = std::fs::read(&obj_path).unwrap();
        let mtl_bytes = std::fs::read(obj_path.with_extension("mtl")).unwrap();

        let thick_path = dir.path().join("thick.obj");
        let thick_summary = obj_export::write(
            &obj_scene,
            &ObjOptions {
                weld: true,
                thick: true,
                ..Default::default()
            },
            &thick_path,
        )
        .unwrap();
        let faces: usize = w.triangles.iter().map(Vec::len).sum();
        let open = edge_uses(w, 0..garment.panels.len())
            .values()
            .filter(|u| **u == 1)
            .count();
        assert_eq!(thick_summary.faces, 2 * faces + 2 * open);
        assert_eq!(thick_summary.vertices, 2 * w.groups);

        let gltf_scene = GltfScene {
            template,
            garment,
            state: &garment.initial_state,
            images: &[],
            avatar: None,
            take: None,
        };
        let glb_bytes = gltf_export::glb_with_options(
            &gltf_scene,
            &GltfOptions {
                weld: true,
                ..Default::default()
            },
        )
        .unwrap();

        let fbx_path = dir.path().join("out.fbx");
        let fbx_scene = FbxScene {
            template,
            garment,
            state: &garment.initial_state,
            images: &[],
            avatar: None,
            take: None,
        };
        fbx_export::write_with_options(
            &fbx_scene,
            &FbxOptions {
                weld: true,
                quads: false,
                ..Default::default()
            },
            &fbx_path,
        )
        .unwrap();
        let fbx_bytes = std::fs::read(&fbx_path).unwrap();
        (obj_bytes, mtl_bytes, glb_bytes, fbx_bytes)
    }

    fn glb_chunks(bytes: &[u8]) -> (Value, Vec<u8>) {
        assert_eq!(&bytes[..4], b"glTF");
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let json_len = word(12);
        let json = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
        let at = 20 + json_len;
        (json, bytes[at + 8..at + 8 + word(at)].to_vec())
    }

    fn accessor_slice<'a>(json: &Value, bin: &'a [u8], accessor_idx: usize) -> &'a [u8] {
        let acc = &json["accessors"][accessor_idx];
        let view = &json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap() as usize;
        let len = view["byteLength"].as_u64().unwrap() as usize;
        &bin[start..start + len]
    }

    fn read_f32s(bytes: &[u8]) -> Vec<f32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect()
    }

    fn belt_loop_template(front_ny: usize, loop_ny: usize) -> GarmentTemplate {
        let mut t = base_v2_template();
        t.panels = vec![
            rect_panel("front", 0.20, 0.40, 2, front_ny, DVec3::new(0.0, 1.0, 0.0)),
            rect_panel("back", 0.20, 0.40, 2, 5, DVec3::new(0.0, 1.0, -0.004)),
            rect_panel(
                "belt_loop",
                0.06,
                0.02,
                2,
                loop_ny,
                DVec3::new(0.14, 0.82, 0.004),
            ),
        ];
        t.seams = vec![
            make_seam(
                "side",
                side_ref("front", Side::Right, [0.0, 1.0]),
                side_ref("back", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            make_seam(
                "loop_in",
                side_ref("front", Side::Right, [0.45, 0.50]),
                side_ref("belt_loop", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
        ];
        t
    }

    #[test]
    fn hostile_a01_belt_loop_on_nonmatching_2_layer_side_seam_welds_sub_intervals() {
        // Variant 1: front ny=40 (0.45, 0.475, 0.50 exact vertices), back ny=5 (none of 0.45/0.475/0.50),
        // belt_loop ny=3.
        let t = belt_loop_template(40, 3);
        let g = t.compile().unwrap();
        let tris = front_triangles(&t, &g);
        let all = vec![true; g.panels.len()];
        let w = weld(&g, &tris, &all);
        assert_welded_2_manifold("a01_ny40", &t, &g, &all, &w);

        let side = g.seams.iter().find(|s| s.id == "side").unwrap();
        let loop_in = g.seams.iter().find(|s| s.id == "loop_in").unwrap();
        assert!(side.pairs.len() > side.weld_pairs().len());
        assert!(loop_in.weld_pairs().is_empty());
        assert!(!loop_in.pairs.is_empty());

        // belt_loop completely unwelded.
        assert!(w.piece_added[2].is_empty());
        assert!(!w.flipped[2]);
        let g_front = panel_group_set(&w, 0);
        let g_back = panel_group_set(&w, 1);
        let g_loop = panel_group_set(&w, 2);
        assert!(g_loop.is_disjoint(&g_front));
        assert!(g_loop.is_disjoint(&g_back));

        // Verify back.Left [0.40, 0.60] split ONLY at 0.45 and 0.50 (NOT 0.475, 0.4666, 0.4833).
        let back_chain =
            boundary_chain_on_segment(&g, &w, 1, DVec2::new(0.0, 0.0), DVec2::new(0.0, 0.40));
        let back_ts: Vec<f64> = back_chain.iter().map(|&(t, _)| t).collect();
        assert!(back_ts.iter().any(|&t| (t - 0.45).abs() < 1e-7));
        assert!(back_ts.iter().any(|&t| (t - 0.50).abs() < 1e-7));
        assert!(
            !back_ts.iter().any(|&t| t > 0.45 + 1e-6 && t < 0.50 - 1e-6),
            "back.Left must not be split inside (0.45, 0.50), got {back_ts:?}"
        );

        let uses = edge_uses(&w, 0..3);
        assert_stretch_completely_welded(
            "a01_ny40_lo",
            &g,
            &w,
            &uses,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.0,
            0.45,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.40),
            0.0,
            0.45,
        );
        assert_stretch_completely_welded(
            "a01_ny40_hi",
            &g,
            &w,
            &uses,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.50,
            1.0,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.40),
            0.50,
            1.0,
        );

        // Inside (0.45, 0.50): front's 0.475 vertex is unmerged, forming a 3-edge open slit loop.
        let front_chain =
            boundary_chain_on_segment(&g, &w, 0, DVec2::new(0.20, 0.0), DVec2::new(0.20, 0.40));
        let v_h45 = front_chain
            .iter()
            .find(|&&(t, _)| (t - 0.45).abs() < 1e-7)
            .unwrap()
            .1;
        let v_h475 = front_chain
            .iter()
            .find(|&&(t, _)| (t - 0.475).abs() < 1e-7)
            .unwrap()
            .1;
        let v_h50 = front_chain
            .iter()
            .find(|&&(t, _)| (t - 0.50).abs() < 1e-7)
            .unwrap()
            .1;
        let v_b45 = back_chain
            .iter()
            .find(|&&(t, _)| (t - 0.45).abs() < 1e-7)
            .unwrap()
            .1;
        let v_b50 = back_chain
            .iter()
            .find(|&&(t, _)| (t - 0.50).abs() < 1e-7)
            .unwrap()
            .1;
        assert_eq!(w.group[v_h45], w.group[v_b45]);
        assert_eq!(w.group[v_h50], w.group[v_b50]);
        assert!(!g_back.contains(&w.group[v_h475]));
        for (a, b) in [
            (w.group[v_h45], w.group[v_h475]),
            (w.group[v_h475], w.group[v_h50]),
            (w.group[v_h45], w.group[v_h50]),
        ] {
            assert_eq!(uses.get(&(a.min(b), a.max(b))).copied(), Some(1));
        }

        // OBJ (thin + thick), GLB, FBX export sanity.
        let _ = export_all_welded_formats(&t, &g, &w);

        // Variant 2: front ny=4 (0.45 strictly mid-edge on BOTH front and back).
        let t4 = belt_loop_template(4, 2);
        let g4 = t4.compile().unwrap();
        let tris4 = front_triangles(&t4, &g4);
        let w4 = weld(&g4, &tris4, &all);
        assert_welded_2_manifold("a01_ny4", &t4, &g4, &all, &w4);
        let f4 =
            boundary_chain_on_segment(&g4, &w4, 0, DVec2::new(0.20, 0.0), DVec2::new(0.20, 0.40));
        let b4 =
            boundary_chain_on_segment(&g4, &w4, 1, DVec2::new(0.0, 0.0), DVec2::new(0.0, 0.40));
        let vf45 = f4
            .iter()
            .find(|&&(t, _)| (t - 0.45).abs() < 1e-7)
            .unwrap()
            .1;
        let vb45 = b4
            .iter()
            .find(|&&(t, _)| (t - 0.45).abs() < 1e-7)
            .unwrap()
            .1;
        assert!(vf45 >= g4.mesh.uv.len() && vb45 >= g4.mesh.uv.len());
        assert_eq!(w4.group[vf45], w4.group[vb45]);
        // Untouched CompiledSeam.pairs check (Construction 10 companion).
        assert_eq!(g4.seams[0].pairs.len(), 9);
        assert_eq!(g4.seams[1].pairs.len(), 3);
    }

    #[test]
    fn hostile_a02_torn_third_layer_full_vs_half_tear_export_welding() {
        let all = vec![true; 3];
        // 2a: full tear of loop_in -> 2 closed layers everywhere -> bit-identical to 2c control.
        let mut t_full = belt_loop_template(40, 2);
        t_full.seam_tears.insert("loop_in".into(), vec![[0.0, 1.0]]);
        let g_full = t_full.compile().unwrap();
        let tris_full = front_triangles(&t_full, &g_full);
        let w_full = weld(&g_full, &tris_full, &all);
        assert_welded_2_manifold("a02_full", &t_full, &g_full, &all, &w_full);
        assert!(g_full.seams[0].weld_pairs.is_none());

        // 2c: control baseline with loop_in in inactive_seams.
        let mut t_ctrl = belt_loop_template(40, 2);
        t_ctrl.inactive_seams.insert("loop_in".into());
        let g_ctrl = t_ctrl.compile().unwrap();
        let tris_ctrl = front_triangles(&t_ctrl, &g_ctrl);
        let w_ctrl = weld(&g_ctrl, &tris_ctrl, &all);
        assert_welded_2_manifold("a02_ctrl", &t_ctrl, &g_ctrl, &all, &w_ctrl);

        assert_eq!(w_full.added.len(), w_ctrl.added.len());
        for (a, b) in w_full.added.iter().zip(&w_ctrl.added) {
            assert_eq!(a.edge, b.edge);
            assert_eq!(a.t.to_bits(), b.t.to_bits());
        }
        assert_eq!(w_full.triangles, w_ctrl.triangles);
        assert_eq!(w_full.piece_added, w_ctrl.piece_added);
        assert_eq!(w_full.group, w_ctrl.group);
        assert_eq!(w_full.groups, w_ctrl.groups);
        assert_eq!(w_full.flipped, w_ctrl.flipped);
        let exp_full = export_all_welded_formats(&t_full, &g_full, &w_full);
        let exp_ctrl = export_all_welded_formats(&t_ctrl, &g_ctrl, &w_ctrl);
        assert_eq!(
            exp_full, exp_ctrl,
            "2a full tear must export bit-identically to 2c control"
        );

        // 2b: half tear [0.0, 0.5] of loop_in -> welds [0.0, 0.475] and [0.50, 1.0], skips (0.475, 0.50).
        let mut t_half = belt_loop_template(40, 2);
        t_half.seam_tears.insert("loop_in".into(), vec![[0.0, 0.5]]);
        let g_half = t_half.compile().unwrap();
        let tris_half = front_triangles(&t_half, &g_half);
        let w_half = weld(&g_half, &tris_half, &all);
        assert_welded_2_manifold("a02_half", &t_half, &g_half, &all, &w_half);
        let uses_half = edge_uses(&w_half, 0..3);
        assert_stretch_completely_welded(
            "a02_half_lo",
            &g_half,
            &w_half,
            &uses_half,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.0,
            0.475,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.40),
            0.0,
            0.475,
        );
        assert_stretch_completely_welded(
            "a02_half_hi",
            &g_half,
            &w_half,
            &uses_half,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.50,
            1.0,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.40),
            0.50,
            1.0,
        );
        assert!(panel_group_set(&w_half, 2).is_disjoint(&panel_group_set(&w_half, 0)));
        assert!(panel_group_set(&w_half, 2).is_disjoint(&panel_group_set(&w_half, 1)));
    }

    #[test]
    fn hostile_a03_staggered_3_layer_overlap_eased_and_mixed_orientation() {
        let mut t = base_v2_template();
        t.panels = vec![
            rect_panel("H", 0.20, 0.50, 2, 5, DVec3::new(0.0, 1.0, 0.0)),
            rect_panel("A", 0.20, 0.35, 2, 4, DVec3::new(0.0, 1.0, -0.004)),
            rect_panel("B", 0.20, 0.385, 2, 6, DVec3::new(0.0, 0.85, 0.004)),
        ];
        let mut s_hb = make_seam(
            "s_hb",
            side_ref("H", Side::Right, [0.30, 1.00]),
            side_ref("B", Side::Left, [0.0, 1.0]),
            false,
            true,
        );
        s_hb.notches = vec![[0.5, 0.55]];
        t.seams = vec![
            make_seam(
                "s_ha",
                side_ref("H", Side::Right, [0.0, 0.70]),
                side_ref("A", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            s_hb,
        ];
        let g = t.compile().unwrap();
        let tris = front_triangles(&t, &g);
        let all = vec![true; 3];
        let w = weld(&g, &tris, &all);
        assert_welded_2_manifold("a03_staggered", &t, &g, &all, &w);
        // Side::Right runs top-to-bottom and Side::Left runs bottom-to-top on rectangular panels:
        // reverse_b: true aligns H.Right with A.Left without flipping A, while reverse_b: false
        // reverses B's winding relative to H so weld::weld flips B (`[false, false, true]`).
        assert_eq!(w.flipped, vec![false, false, true]);

        let uses = edge_uses(&w, 0..3);
        // [0.0, 0.30] on H.Right welded to A.Left[0.0, 3/7] (reverse_b: true -> top-down).
        assert_stretch_completely_welded(
            "a03_ha",
            &g,
            &w,
            &uses,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.50),
            0.0,
            0.30,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.35),
            0.0,
            3.0 / 7.0,
        );
        // [0.70, 1.00] on H.Right welded to B.Left with notch [0.5, 0.55] and reverse_b: false.
        // Side A parameter for H=0.70 on [0.30, 1.00] is s_A = 0.40/0.70 = 4/7 > 0.5;
        // mapped t_B = 0.55 + ((4/7 - 0.5) / 0.5) * 0.45 = 0.55 + (1/7) * 0.45 = 43/70.
        // Side::Left runs bottom-to-top (y=0.385 -> 0.0), so along y=0.385->0.0, t_B runs 43/70 -> 1.0.
        let tb_70 = 0.55 + ((4.0 / 7.0 - 0.5) / 0.5) * 0.45;
        assert_stretch_completely_welded(
            "a03_hb",
            &g,
            &w,
            &uses,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.50),
            0.70,
            1.0,
            2,
            DVec2::new(0.0, 0.385),
            DVec2::new(0.0, 0.0),
            tb_70,
            1.0,
        );

        // Zero interior overlap merges on (0.30, 0.70).
        let h_chain =
            boundary_chain_on_segment(&g, &w, 0, DVec2::new(0.20, 0.0), DVec2::new(0.20, 0.50));
        let g_a = panel_group_set(&w, 1);
        let g_b = panel_group_set(&w, 2);
        for &(t_pos, v) in &h_chain {
            if t_pos > 0.30 + 1e-6 && t_pos < 0.70 - 1e-6 {
                assert!(!g_a.contains(&w.group[v]));
                assert!(!g_b.contains(&w.group[v]));
            }
        }
        assert!(g_a.is_disjoint(&g_b));
        // Untouched CompiledSeam.pairs invariant.
        assert!(g.seams[0].pairs.len() > g.seams[0].weld_pairs().len());
        assert!(g.seams[1].pairs.len() > g.seams[1].weld_pairs().len());
    }

    #[test]
    fn hostile_a04_full_length_3_layer_and_8_layer_stacks_stay_unwelded_2_manifold() {
        let check_all_unwelded = |tag: &str, t: &GarmentTemplate| {
            let g = t.compile().unwrap();
            let tris = front_triangles(t, &g);
            let all = vec![true; g.panels.len()];
            let w = weld(&g, &tris, &all);
            assert_welded_2_manifold(tag, t, &g, &all, &w);
            let none = Welded::none(&g, &tris);
            for s in &g.seams {
                assert_eq!(
                    s.weld_pairs,
                    Some(vec![]),
                    "{tag}: {} must be Some([])",
                    s.id
                );
                assert!(
                    s.pairs.len() >= 2,
                    "{tag}: {} pairs must remain intact",
                    s.id
                );
            }
            assert!(w.added.is_empty());
            assert_eq!(w.groups, g.mesh.uv.len());
            assert_eq!(w.flipped, vec![false; g.panels.len()]);
            assert_eq!(w.triangles, none.triangles);
            assert_eq!(w.group, none.group);
            let _ = export_all_welded_formats(t, &g, &w);
        };

        // 4a matching 3-layer star & redundant 3-cycle.
        let mut t_star = base_v2_template();
        t_star.panels = vec![
            rect_panel("H", 0.20, 0.30, 2, 4, DVec3::new(0.0, 1.0, 0.0)),
            rect_panel("A", 0.20, 0.30, 2, 4, DVec3::new(0.0, 1.0, 0.006)),
            rect_panel("B", 0.20, 0.30, 2, 4, DVec3::new(0.0, 1.0, -0.006)),
        ];
        t_star.seams = vec![
            make_seam(
                "ha",
                side_ref("H", Side::Right, [0.0, 1.0]),
                side_ref("A", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            make_seam(
                "hb",
                side_ref("H", Side::Right, [0.0, 1.0]),
                side_ref("B", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
        ];
        check_all_unwelded("a04_matching_star", &t_star);

        let mut t_cycle = t_star.clone();
        t_cycle.seams.push(make_seam(
            "ab",
            side_ref("A", Side::Left, [0.0, 1.0]),
            side_ref("B", Side::Left, [0.0, 1.0]),
            false,
            false,
        ));
        check_all_unwelded("a04_matching_cycle", &t_cycle);

        // 4b nonmatching 3-layer star (ny = 3, 4, 5).
        let mut t_nm = t_star;
        t_nm.panels[0].pattern.ny = 3;
        t_nm.panels[1].pattern.ny = 4;
        t_nm.panels[2].pattern.ny = 5;
        check_all_unwelded("a04_nonmatching_star", &t_nm);

        // 4c 8-layer transitive chain L0..L7 meeting along a shared seam edge:
        // L0.Left <-> L1.Left <-> ... <-> L7.Left (every intermediate panel has degree 2,
        // endpoints L0 and L7 have degree 1, and all 8 layers form one transitive uf_closed
        // component of size 8).
        let mut t_chain = base_v2_template();
        for m in 0..8 {
            t_chain.panels.push(rect_panel(
                &format!("L{m}"),
                0.20,
                0.30,
                2,
                2 + m,
                DVec3::new(0.0, 1.0, 0.005 * m as f64),
            ));
        }
        for m in 0..7 {
            t_chain.seams.push(make_seam(
                &format!("c{m}"),
                side_ref(&format!("L{m}"), Side::Left, [0.0, 1.0]),
                side_ref(&format!("L{}", m + 1), Side::Left, [0.0, 1.0]),
                false,
                false,
            ));
        }
        check_all_unwelded("a04_chain8", &t_chain);
    }

    #[test]
    fn hostile_a05_mn_chain_joint_one_sided_limit_zero_bowtie_vertices() {
        for third_before in [true, false] {
            for reverse_b in [false, true] {
                let tag = format!("a05_before{third_before}_rev{reverse_b}");
                let mut t = base_v2_template();
                t.panels = vec![
                    rect_panel("A1", 0.15, 0.20, 2, 2, DVec3::new(0.0, 1.2, 0.0)),
                    rect_panel("A2", 0.15, 0.20, 2, 3, DVec3::new(0.0, 0.9, 0.0)),
                    rect_panel("B1", 0.15, 0.20, 2, 4, DVec3::new(0.2, 1.2, -0.005)),
                    rect_panel("B2", 0.15, 0.20, 2, 5, DVec3::new(0.2, 0.9, -0.005)),
                    rect_panel("C", 0.15, 0.20, 2, 3, DVec3::new(0.2, 1.05, 0.005)),
                ];
                let b_side = if reverse_b { Side::Left } else { Side::Right };
                let s_chain = SeamSpec {
                    id: "s_chain".into(),
                    a: side_ref("A1", Side::Right, [0.0, 1.0]),
                    a_tail: vec![side_ref("A2", Side::Right, [0.0, 1.0])],
                    b: side_ref("B1", b_side, [0.0, 1.0]),
                    b_tail: vec![side_ref("B2", b_side, [0.0, 1.0])],
                    reverse_b,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                };
                let host_c = if third_before { "A1" } else { "A2" };
                let s_c = make_seam(
                    "s_c",
                    side_ref(host_c, Side::Right, [0.0, 1.0]),
                    side_ref("C", Side::Left, [0.0, 1.0]),
                    true,
                    false,
                );
                t.seams = vec![s_chain, s_c];
                let g = t.compile().unwrap();
                let tris = front_triangles(&t, &g);
                let all = vec![true; 5];
                let w = weld(&g, &tris, &all);
                assert_welded_2_manifold(&tag, &t, &g, &all, &w);

                let g_a1 = panel_group_set(&w, 0);
                let g_a2 = panel_group_set(&w, 1);
                let g_c = panel_group_set(&w, 4);
                assert!(g_c.is_disjoint(&g_a1) && g_c.is_disjoint(&g_a2));
                assert!(g_a1.is_disjoint(&g_a2));

                let uses = edge_uses(&w, 0..5);
                // Which B panel pairs with the 2-layer A panel?
                // reverse_b=false: A1<->B1, A2<->B2. reverse_b=true: A1<->rev(B2), A2<->rev(B1).
                let (welded_a, unwelded_a, welded_b, unwelded_b) = match (third_before, reverse_b) {
                    (true, false) => (1, 0, 3, 2),
                    (false, false) => (0, 1, 2, 3),
                    (true, true) => (1, 0, 2, 3),
                    (false, true) => (0, 1, 3, 2),
                };
                assert!(
                    panel_group_set(&w, unwelded_a).is_disjoint(&panel_group_set(&w, unwelded_b)),
                    "{tag}: 3-layer half must share ZERO vertices (no bow-tie at joint)"
                );
                assert!(
                    panel_group_set(&w, unwelded_a).is_disjoint(&panel_group_set(&w, welded_b)),
                    "{tag}: 3-layer A must not merge with 2-layer B"
                );
                let (b0, b1_pt) = if reverse_b {
                    (DVec2::new(0.0, 0.0), DVec2::new(0.0, 0.20))
                } else {
                    (DVec2::new(0.15, 0.0), DVec2::new(0.15, 0.20))
                };
                assert_stretch_completely_welded(
                    &tag,
                    &g,
                    &w,
                    &uses,
                    welded_a,
                    DVec2::new(0.15, 0.0),
                    DVec2::new(0.15, 0.20),
                    0.0,
                    1.0,
                    welded_b,
                    b0,
                    b1_pt,
                    0.0,
                    1.0,
                );
            }
        }
    }

    #[test]
    fn hostile_a06_reversed_leaf_and_flipped_panel_under_partial_3_layer_welding() {
        let mut t = base_v2_template();
        t.panels = vec![
            poly_rect_panel("P1", 0.20, 0.24, 0.06, DVec3::new(0.0, 1.24, 0.0), vec![]),
            poly_rect_panel("P2", 0.20, 0.24, 0.05, DVec3::new(0.0, 0.96, 0.0), vec![]),
            poly_rect_panel(
                "Back",
                0.20,
                0.48,
                0.04,
                DVec3::new(0.25, 0.96, -0.005),
                vec![],
            ),
            poly_rect_panel(
                "Trim",
                0.12,
                0.12,
                0.045,
                DVec3::new(0.25, 1.15, 0.005),
                vec![],
            ),
        ];
        t.flipped_panels.insert("Back".into());
        t.seams = vec![
            SeamSpec {
                id: "s_main".into(),
                a: edge_ref("P1", "right", [0.0, 1.0], true),
                a_tail: vec![edge_ref("P2", "right", [0.0, 1.0], false)],
                b: edge_ref("Back", "left", [0.0, 1.0], false),
                b_tail: vec![],
                reverse_b: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            },
            make_seam(
                "s_trim",
                edge_ref("P1", "right", [0.25, 0.75], false),
                edge_ref("Trim", "left", [0.0, 1.0], false),
                true,
                false,
            ),
        ];
        let g = t.compile().unwrap();
        let tris = front_triangles(&t, &g);
        let all = vec![true; 4];
        let w = weld(&g, &tris, &all);
        assert_welded_2_manifold("a06_rev_flipped", &t, &g, &all, &w);

        let uses = edge_uses(&w, 0..4);
        // Trim stays unwelded.
        assert!(panel_group_set(&w, 3).is_disjoint(&panel_group_set(&w, 0)));
        assert!(panel_group_set(&w, 3).is_disjoint(&panel_group_set(&w, 2)));

        // P1.right reversed: P1.right[0.75, 1.0] (y in [0.18, 0.24]) maps to s_A in [0, 0.125] -> Back.left[0, 0.125] (y in [0.48, 0.42]).
        assert_stretch_completely_welded(
            "a06_p1_hi",
            &g,
            &w,
            &uses,
            0,
            DVec2::new(0.20, 0.24),
            DVec2::new(0.20, 0.0),
            0.0,
            0.25,
            2,
            DVec2::new(0.0, 0.48),
            DVec2::new(0.0, 0.0),
            0.0,
            0.125,
        );
        // P1.right[0.0, 0.25] maps to s_A in [0.375, 0.50] -> Back.left[0.375, 0.50].
        assert_stretch_completely_welded(
            "a06_p1_lo",
            &g,
            &w,
            &uses,
            0,
            DVec2::new(0.20, 0.24),
            DVec2::new(0.20, 0.0),
            0.75,
            1.0,
            2,
            DVec2::new(0.0, 0.48),
            DVec2::new(0.0, 0.0),
            0.375,
            0.50,
        );
        // P2.right[0.0, 1.0] maps to s_A in [0.50, 1.0] -> Back.left[0.50, 1.0].
        assert_stretch_completely_welded(
            "a06_p2_full",
            &g,
            &w,
            &uses,
            1,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.24),
            0.0,
            1.0,
            2,
            DVec2::new(0.0, 0.48),
            DVec2::new(0.0, 0.0),
            0.50,
            1.0,
        );
        // Opposite relative orientations on P1 vs P2 yield opposite w.flipped states.
        assert_ne!(w.flipped[0], w.flipped[1]);
    }

    #[test]
    fn hostile_a07_interior_and_abutting_partial_ranges_with_mid_edge_overlaps() {
        // 7a: interior partial 2-layer [0.15, 0.85] straddled by 3rd layer [0.35, 0.65].
        let mut t7a = base_v2_template();
        t7a.panels = vec![
            rect_panel("H", 0.20, 0.40, 2, 7, DVec3::new(0.0, 1.0, 0.0)),
            rect_panel("A", 0.20, 0.28, 2, 5, DVec3::new(0.0, 1.0, -0.004)),
            rect_panel("B", 0.20, 0.12, 2, 3, DVec3::new(0.0, 1.0, 0.004)),
        ];
        t7a.seams = vec![
            make_seam(
                "s_ha",
                side_ref("H", Side::Right, [0.15, 0.85]),
                side_ref("A", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            make_seam(
                "s_hb",
                side_ref("H", Side::Right, [0.35, 0.65]),
                side_ref("B", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
        ];
        let g7a = t7a.compile().unwrap();
        let tris7a = front_triangles(&t7a, &g7a);
        let all3 = vec![true; 3];
        let w7a = weld(&g7a, &tris7a, &all3);
        assert_welded_2_manifold("a07a", &t7a, &g7a, &all3, &w7a);
        let uses7a = edge_uses(&w7a, 0..3);
        assert_stretch_completely_welded(
            "a07a_lo",
            &g7a,
            &w7a,
            &uses7a,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.15,
            0.35,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.28),
            0.0,
            2.0 / 7.0,
        );
        assert_stretch_completely_welded(
            "a07a_hi",
            &g7a,
            &w7a,
            &uses7a,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.65,
            0.85,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.28),
            5.0 / 7.0,
            1.0,
        );
        assert!(panel_group_set(&w7a, 2).is_disjoint(&panel_group_set(&w7a, 0)));

        // 7b: abutting 2-layer [0.0, 0.5] + [0.5, 1.0] with 3rd layer abutting at 0.5 on [0.25, 0.50].
        let mut t7b = base_v2_template();
        t7b.panels = vec![
            rect_panel("H", 0.20, 0.40, 2, 3, DVec3::new(0.0, 1.0, 0.0)),
            rect_panel("A1", 0.20, 0.20, 2, 3, DVec3::new(0.0, 1.2, -0.004)),
            rect_panel("A2", 0.20, 0.20, 2, 4, DVec3::new(0.0, 0.9, -0.004)),
            rect_panel("B", 0.20, 0.10, 2, 2, DVec3::new(0.0, 1.05, 0.004)),
        ];
        t7b.seams = vec![
            make_seam(
                "s1",
                side_ref("H", Side::Right, [0.0, 0.5]),
                side_ref("A1", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            make_seam(
                "s2",
                side_ref("H", Side::Right, [0.5, 1.0]),
                side_ref("A2", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            make_seam(
                "s3",
                side_ref("H", Side::Right, [0.25, 0.50]),
                side_ref("B", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
        ];
        let g7b = t7b.compile().unwrap();
        let tris7b = front_triangles(&t7b, &g7b);
        let all4 = vec![true; 4];
        let w7b = weld(&g7b, &tris7b, &all4);
        assert_welded_2_manifold("a07b", &t7b, &g7b, &all4, &w7b);
        let uses7b = edge_uses(&w7b, 0..4);
        assert_stretch_completely_welded(
            "a07b_s1",
            &g7b,
            &w7b,
            &uses7b,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.0,
            0.25,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.20),
            0.0,
            0.5,
        );
        assert_stretch_completely_welded(
            "a07b_s2",
            &g7b,
            &w7b,
            &uses7b,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.5,
            1.0,
            2,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.20),
            0.0,
            1.0,
        );
        // Crucial: A1 bottom-left corner (y=0.20) must NOT merge with H(0.5) / A2(0.0)!
        let a1_chain =
            boundary_chain_on_segment(&g7b, &w7b, 1, DVec2::new(0.0, 0.0), DVec2::new(0.0, 0.20));
        let a1_end = a1_chain.last().unwrap().1;
        let h_chain =
            boundary_chain_on_segment(&g7b, &w7b, 0, DVec2::new(0.20, 0.0), DVec2::new(0.20, 0.40));
        let h_mid = h_chain
            .iter()
            .find(|&&(t, _)| (t - 0.5).abs() < 1e-7)
            .unwrap()
            .1;
        let a2_chain =
            boundary_chain_on_segment(&g7b, &w7b, 2, DVec2::new(0.0, 0.0), DVec2::new(0.0, 0.20));
        let a2_start = a2_chain.first().unwrap().1;
        assert_eq!(w7b.group[h_mid], w7b.group[a2_start]);
        assert_ne!(w7b.group[a1_end], w7b.group[h_mid]);
        assert!(panel_group_set(&w7b, 3).is_disjoint(&panel_group_set(&w7b, 0)));
    }

    #[test]
    fn hostile_a08_functional_zippers_open_partial_reversed_btail_and_host_zipper() {
        // 8a: open 3rd-layer zipper closed=0.0 -> identical to inactive control.
        let mut t8a = belt_loop_template(40, 2);
        t8a.seam_zippers.insert(
            "loop_in".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.012,
            },
        );
        let g8a = t8a.compile().unwrap();
        let tris8a = front_triangles(&t8a, &g8a);
        let w8a = weld(&g8a, &tris8a, &[true; 3]);
        assert_welded_2_manifold("a08a", &t8a, &g8a, &[true; 3], &w8a);
        assert!(g8a.seams[0].weld_pairs.is_none());

        let mut t8a_ctrl = belt_loop_template(40, 2);
        t8a_ctrl.inactive_seams.insert("loop_in".into());
        let g8a_ctrl = t8a_ctrl.compile().unwrap();
        let tris8a_ctrl = front_triangles(&t8a_ctrl, &g8a_ctrl);
        let w8a_ctrl = weld(&g8a_ctrl, &tris8a_ctrl, &[true; 3]);
        assert_eq!(w8a.group, w8a_ctrl.group);
        assert_eq!(w8a.triangles, w8a_ctrl.triangles);

        // 8b: reversed 2-segment b_tail + notch [0.3, 0.7] + closed=0.5 on 3rd-layer zipper.
        let mut t8b = base_v2_template();
        t8b.panels = vec![
            rect_panel("P_zip", 0.15, 0.40, 2, 7, DVec3::new(0.0, 1.0, 0.008)),
            rect_panel("H1", 0.15, 0.20, 2, 4, DVec3::new(0.0, 1.2, 0.0)),
            rect_panel("H2", 0.15, 0.20, 2, 5, DVec3::new(0.0, 0.9, 0.0)),
            rect_panel("A1", 0.15, 0.20, 2, 3, DVec3::new(0.2, 1.2, -0.005)),
            rect_panel("A2", 0.15, 0.20, 2, 4, DVec3::new(0.2, 0.9, -0.005)),
        ];
        let mut s_zip = SeamSpec {
            id: "s_zip".into(),
            a: side_ref("P_zip", Side::Right, [0.0, 1.0]),
            a_tail: vec![],
            b: side_ref("H1", Side::Right, [0.0, 1.0]),
            b_tail: vec![side_ref("H2", Side::Right, [0.0, 1.0])],
            reverse_b: true,
            notches: vec![[0.3, 0.7]],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        };
        s_zip.allow_ease = true;
        t8b.seams = vec![
            make_seam(
                "s_h1_a1",
                side_ref("H1", Side::Right, [0.0, 1.0]),
                side_ref("A1", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            make_seam(
                "s_h2_a2",
                side_ref("H2", Side::Right, [0.0, 1.0]),
                side_ref("A2", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            s_zip,
        ];
        t8b.seam_zippers.insert(
            "s_zip".into(),
            SeamZipper {
                closed: 0.5,
                width_m: 0.012,
            },
        );
        let g8b = t8b.compile().unwrap();
        let tris8b = front_triangles(&t8b, &g8b);
        let w8b = weld(&g8b, &tris8b, &[true; 5]);
        assert_welded_2_manifold("a08b", &t8b, &g8b, &[true; 5], &w8b);
        let s_h2_a2 = g8b.seams.iter().find(|s| s.id == "s_h2_a2").unwrap();
        assert_eq!(s_h2_a2.weld_pairs, Some(vec![]));
        assert!(panel_group_set(&w8b, 0).is_disjoint(&panel_group_set(&w8b, 1)));
        assert!(panel_group_set(&w8b, 2).is_disjoint(&panel_group_set(&w8b, 4)));
        let uses8b = edge_uses(&w8b, 0..5);
        // H1 and A1 welded strictly on [0.0, 3/7] (since t_B(0.5) = 0.7 + (0.2/0.7)*0.3 = 11/14,
        // and reversed b_tail puts H1 on [0.5, 1.0] reversed -> u_H1 = 1.0 - (11/14 - 0.5)/0.5 = 3/7).
        assert_stretch_completely_welded(
            "a08b_h1_a1",
            &g8b,
            &w8b,
            &uses8b,
            1,
            DVec2::new(0.15, 0.0),
            DVec2::new(0.15, 0.20),
            0.0,
            3.0 / 7.0,
            3,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.20),
            0.0,
            3.0 / 7.0,
        );
        let h1_chain =
            boundary_chain_on_segment(&g8b, &w8b, 1, DVec2::new(0.15, 0.0), DVec2::new(0.15, 0.20));
        let g_a1 = panel_group_set(&w8b, 3);
        for &(t_pos, v) in &h1_chain {
            if t_pos > 3.0 / 7.0 + 1e-6 {
                assert!(!g_a1.contains(&w8b.group[v]));
            }
        }

        // 8c: partially zipped 2-layer host seam closed=0.6 overlapped by 3rd layer on [0.2, 0.4].
        let mut t8c = base_v2_template();
        t8c.panels = vec![
            rect_panel("H", 0.20, 0.40, 2, 5, DVec3::new(0.0, 1.0, 0.0)),
            rect_panel("A", 0.20, 0.40, 2, 4, DVec3::new(0.0, 1.0, -0.004)),
            rect_panel("B", 0.20, 0.08, 2, 2, DVec3::new(0.0, 1.0, 0.004)),
        ];
        t8c.seams = vec![
            make_seam(
                "s_ha",
                side_ref("H", Side::Right, [0.0, 1.0]),
                side_ref("A", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
            make_seam(
                "s_hb",
                side_ref("H", Side::Right, [0.2, 0.4]),
                side_ref("B", Side::Left, [0.0, 1.0]),
                true,
                false,
            ),
        ];
        t8c.seam_zippers.insert(
            "s_ha".into(),
            SeamZipper {
                closed: 0.6,
                width_m: 0.012,
            },
        );
        let g8c = t8c.compile().unwrap();
        let tris8c = front_triangles(&t8c, &g8c);
        let w8c = weld(&g8c, &tris8c, &[true; 3]);
        assert_welded_2_manifold("a08c", &t8c, &g8c, &[true; 3], &w8c);
        let uses8c = edge_uses(&w8c, 0..3);
        assert_stretch_completely_welded(
            "a08c_0_2",
            &g8c,
            &w8c,
            &uses8c,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.0,
            0.2,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.40),
            0.0,
            0.2,
        );
        assert_stretch_completely_welded(
            "a08c_4_6",
            &g8c,
            &w8c,
            &uses8c,
            0,
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.40),
            0.4,
            0.6,
            1,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.40),
            0.4,
            0.6,
        );
        let h8c_chain =
            boundary_chain_on_segment(&g8c, &w8c, 0, DVec2::new(0.20, 0.0), DVec2::new(0.20, 0.40));
        let g8c_a = panel_group_set(&w8c, 1);
        for &(t_pos, v) in &h8c_chain {
            if (t_pos > 0.2 + 1e-6 && t_pos < 0.4 - 1e-6) || t_pos > 0.6 + 1e-6 {
                assert!(!g8c_a.contains(&w8c.group[v]));
            }
        }
    }

    #[test]
    fn hostile_a09_polygon_holes_welt_pocket_and_mirror_link_welding() {
        let make_holes = || {
            vec![
                Hole {
                    points: vec![
                        DVec2::new(0.05, 0.14),
                        DVec2::new(0.05, 0.18),
                        DVec2::new(0.17, 0.18),
                        DVec2::new(0.17, 0.14),
                    ],
                    edges: vec![
                        "welt_left".into(),
                        "welt_bottom".into(),
                        "welt_right".into(),
                        "welt_top".into(),
                    ],
                },
                Hole {
                    points: vec![
                        DVec2::new(0.08, 0.24),
                        DVec2::new(0.08, 0.27),
                        DVec2::new(0.14, 0.27),
                        DVec2::new(0.14, 0.24),
                    ],
                    edges: vec![
                        "vent_left".into(),
                        "vent_bottom".into(),
                        "vent_right".into(),
                        "vent_top".into(),
                    ],
                },
            ]
        };
        let mut t = base_v2_template();
        t.panels = vec![
            poly_rect_panel(
                "left_front",
                0.22,
                0.32,
                0.025,
                DVec3::new(-0.22, 1.0, 0.0),
                make_holes(),
            ),
            poly_rect_panel(
                "left_bag",
                0.12,
                0.10,
                0.022,
                DVec3::new(-0.17, 0.86, -0.005),
                vec![],
            ),
            poly_rect_panel(
                "left_flap",
                0.06,
                0.03,
                0.018,
                DVec3::new(-0.14, 0.86, 0.005),
                vec![],
            ),
            poly_rect_panel(
                "right_front",
                0.22,
                0.32,
                0.025,
                DVec3::new(0.0, 1.0, 0.0),
                make_holes(),
            ),
            poly_rect_panel(
                "right_bag",
                0.12,
                0.10,
                0.022,
                DVec3::new(0.05, 0.86, -0.005),
                vec![],
            ),
            poly_rect_panel(
                "right_flap",
                0.06,
                0.03,
                0.018,
                DVec3::new(0.08, 0.86, 0.005),
                vec![],
            ),
        ];
        t.mirror_links.push(MirrorLink {
            a: "left_front".into(),
            b: "right_front".into(),
            axis: MirrorAxis::X,
        });
        t.seams = vec![
            make_seam(
                "center",
                edge_ref("left_front", "right", [0.0, 1.0], false),
                edge_ref("right_front", "left", [0.0, 1.0], false),
                true,
                false,
            ),
            make_seam(
                "l_bag_seam",
                edge_ref("left_front", "welt_top", [0.0, 1.0], false),
                edge_ref("left_bag", "top", [0.0, 1.0], false),
                true,
                false,
            ),
            make_seam(
                "l_flap_seam",
                edge_ref("left_front", "welt_top", [0.25, 0.75], false),
                edge_ref("left_flap", "top", [0.0, 1.0], false),
                true,
                false,
            ),
            make_seam(
                "r_bag_seam",
                edge_ref("right_front", "welt_top", [0.0, 1.0], false),
                edge_ref("right_bag", "top", [0.0, 1.0], false),
                true,
                false,
            ),
            make_seam(
                "r_flap_seam",
                edge_ref("right_front", "welt_top", [0.25, 0.75], false),
                edge_ref("right_flap", "top", [0.0, 1.0], false),
                true,
                false,
            ),
        ];
        let g = t.compile().unwrap();
        let tris = front_triangles(&t, &g);
        let all = vec![true; 6];
        let w = weld(&g, &tris, &all);
        assert_welded_2_manifold("a09_holes_mirror", &t, &g, &all, &w);
        let uses = edge_uses(&w, 0..6);

        // Center seam welded.
        assert_stretch_completely_welded(
            "a09_center",
            &g,
            &w,
            &uses,
            0,
            DVec2::new(0.22, 0.0),
            DVec2::new(0.22, 0.32),
            0.0,
            1.0,
            3,
            DVec2::new(0.0, 0.0),
            DVec2::new(0.0, 0.32),
            0.0,
            1.0,
        );
        // Both welt_top holes weld [0.0, 0.25] and [0.75, 1.0] to bag.top (welt_top runs (0.17, 0.14) -> (0.05, 0.14),
        // reverse_b: true pairs with bag.top reversed (0.12, 0.0) -> (0.0, 0.0)).
        for (front_idx, bag_idx, flap_idx, label) in [(0, 1, 2, "left"), (3, 4, 5, "right")] {
            assert_stretch_completely_welded(
                &format!("a09_{label}_lo"),
                &g,
                &w,
                &uses,
                front_idx,
                DVec2::new(0.17, 0.14),
                DVec2::new(0.05, 0.14),
                0.0,
                0.25,
                bag_idx,
                DVec2::new(0.12, 0.0),
                DVec2::new(0.0, 0.0),
                0.0,
                0.25,
            );
            assert_stretch_completely_welded(
                &format!("a09_{label}_hi"),
                &g,
                &w,
                &uses,
                front_idx,
                DVec2::new(0.17, 0.14),
                DVec2::new(0.05, 0.14),
                0.75,
                1.0,
                bag_idx,
                DVec2::new(0.12, 0.0),
                DVec2::new(0.0, 0.0),
                0.75,
                1.0,
            );
            assert!(panel_group_set(&w, flap_idx).is_disjoint(&panel_group_set(&w, front_idx)));
            // vent_hole edges stay open (uses == 1).
            let vent_top = boundary_chain_on_segment(
                &g,
                &w,
                front_idx,
                DVec2::new(0.08, 0.24),
                DVec2::new(0.14, 0.24),
            );
            for pair in vent_top.windows(2) {
                let g0 = w.group[pair[0].1];
                let g1 = w.group[pair[1].1];
                assert_eq!(uses.get(&(g0.min(g1), g0.max(g1))).copied(), Some(1));
            }
        }
        // Mirror symmetry counts: welt bags and flaps are identical; left_front and right_front
        // both receive the same added splits along center + welt_top.
        assert_eq!(w.triangles[1].len(), w.triangles[4].len());
        assert_eq!(w.triangles[2].len(), w.triangles[5].len());
        assert_eq!(w.piece_added[1].len(), w.piece_added[4].len());
        assert_eq!(w.piece_added[2].len(), w.piece_added[5].len());
        // Pre-weld + added-split counts on left_front and right_front match their own mesh deltas.
        assert_eq!(
            w.triangles[0].len() - g.panels[0].triangles.len(),
            w.piece_added[0].len()
        );
        assert_eq!(
            w.triangles[3].len() - g.panels[3].triangles.len(),
            w.piece_added[3].len()
        );

        let _ = export_all_welded_formats(&t, &g, &w);
    }

    #[test]
    fn hostile_a10_all_2_layer_garments_export_bit_identically_to_pairs_oracle() {
        let mut fixtures: Vec<(String, GarmentTemplate)> = Vec::new();
        fixtures.push(("shirt_nonmatching".into(), shirt().template));
        let examples_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/templates");
        for name in [
            "two-panel.json",
            "local-ease.json",
            "tshirt.json",
            "dress.json",
            "curved-panels.json",
            "partial-chain.json",
        ] {
            let text = std::fs::read_to_string(examples_dir.join(name)).unwrap();
            let t: GarmentTemplate = serde_json::from_str(&text).unwrap();
            fixtures.push((format!("example_{name}"), t));
        }
        // Synthetic 2-layer cases: (a) abutting partial, (b) 2:2 M:N chain, (c) partial tear,
        // (d) partial zipper, (e) flipped + MirrorLink + Hole, (f) inactive 3rd layer.
        {
            let mut t = base_v2_template();
            t.panels = vec![
                rect_panel("H", 0.20, 0.40, 2, 5, DVec3::new(0.0, 1.0, 0.0)),
                rect_panel("A", 0.20, 0.20, 2, 3, DVec3::new(0.0, 1.2, -0.004)),
                rect_panel("B", 0.20, 0.20, 2, 4, DVec3::new(0.0, 0.9, -0.004)),
            ];
            t.seams = vec![
                make_seam(
                    "s1",
                    side_ref("H", Side::Right, [0.0, 0.5]),
                    side_ref("A", Side::Left, [0.0, 1.0]),
                    true,
                    false,
                ),
                make_seam(
                    "s2",
                    side_ref("H", Side::Right, [0.5, 1.0]),
                    side_ref("B", Side::Left, [0.0, 1.0]),
                    true,
                    false,
                ),
            ];
            fixtures.push(("synth_abutting".into(), t));
        }
        {
            let mut t = base_v2_template();
            t.panels = vec![
                rect_panel("A1", 0.15, 0.20, 2, 2, DVec3::new(0.0, 1.2, 0.0)),
                rect_panel("A2", 0.15, 0.20, 2, 3, DVec3::new(0.0, 0.9, 0.0)),
                rect_panel("B1", 0.15, 0.20, 2, 4, DVec3::new(0.2, 1.2, -0.004)),
                rect_panel("B2", 0.15, 0.20, 2, 5, DVec3::new(0.2, 0.9, -0.004)),
            ];
            t.seams = vec![SeamSpec {
                id: "mn".into(),
                a: side_ref("A1", Side::Right, [0.0, 1.0]),
                a_tail: vec![side_ref("A2", Side::Right, [0.0, 1.0])],
                b: side_ref("B1", Side::Left, [0.0, 1.0]),
                b_tail: vec![side_ref("B2", Side::Left, [0.0, 1.0])],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            }];
            fixtures.push(("synth_mn_chain".into(), t));
        }
        {
            let mut t = base_v2_template();
            t.panels = vec![
                rect_panel("A", 0.20, 0.30, 2, 5, DVec3::new(0.0, 1.0, 0.0)),
                rect_panel("B", 0.20, 0.30, 2, 4, DVec3::new(0.0, 1.0, -0.004)),
            ];
            t.seams = vec![make_seam(
                "s",
                side_ref("A", Side::Right, [0.0, 1.0]),
                side_ref("B", Side::Left, [0.0, 1.0]),
                true,
                false,
            )];
            let mut t_tear = t.clone();
            t_tear.seam_tears.insert("s".into(), vec![[0.25, 0.75]]);
            fixtures.push(("synth_partial_tear".into(), t_tear));
            let mut t_zip = t;
            t_zip.seam_zippers.insert(
                "s".into(),
                SeamZipper {
                    closed: 0.5,
                    width_m: 0.012,
                },
            );
            fixtures.push(("synth_partial_zip".into(), t_zip));
        }
        {
            let hole = Hole {
                points: vec![
                    DVec2::new(0.05, 0.08),
                    DVec2::new(0.05, 0.14),
                    DVec2::new(0.15, 0.14),
                    DVec2::new(0.15, 0.08),
                ],
                edges: vec!["hl".into(), "hb".into(), "hr".into(), "ht".into()],
            };
            let mut t = base_v2_template();
            t.panels = vec![
                poly_rect_panel(
                    "L",
                    0.20,
                    0.24,
                    0.03,
                    DVec3::new(-0.20, 1.0, 0.0),
                    vec![hole.clone()],
                ),
                poly_rect_panel(
                    "R",
                    0.20,
                    0.24,
                    0.025,
                    DVec3::new(0.0, 1.0, 0.0),
                    vec![hole],
                ),
            ];
            t.flipped_panels.insert("R".into());
            t.mirror_links.push(MirrorLink {
                a: "L".into(),
                b: "R".into(),
                axis: MirrorAxis::X,
            });
            t.seams = vec![make_seam(
                "c",
                edge_ref("L", "right", [0.0, 1.0], false),
                edge_ref("R", "left", [0.0, 1.0], false),
                true,
                false,
            )];
            fixtures.push(("synth_flipped_mirror_hole".into(), t));
        }
        {
            let mut t = belt_loop_template(8, 2);
            t.inactive_seams.insert("loop_in".into());
            fixtures.push(("synth_inactive_3rd".into(), t));
        }

        for (tag, template) in &fixtures {
            let g = template.compile().unwrap_or_else(|e| panic!("{tag}: {e}"));
            for s in &g.seams {
                assert!(
                    s.weld_pairs.is_none(),
                    "{tag}: {} weld_pairs must be None",
                    s.id
                );
                assert_eq!(s.weld_pairs().as_ptr(), s.pairs.as_ptr());
                assert_eq!(s.weld_pairs().len(), s.pairs.len());
            }
            let mut oracle = g.clone();
            for s in &mut oracle.seams {
                s.weld_pairs = Some(s.pairs.clone());
            }
            let tris = front_triangles(template, &g);
            let all = vec![true; g.panels.len()];
            let w_new = weld(&g, &tris, &all);
            let w_ref = weld(&oracle, &tris, &all);
            assert_eq!(w_new.vertices, w_ref.vertices, "{tag}");
            assert_eq!(w_new.added.len(), w_ref.added.len(), "{tag}");
            for (a, b) in w_new.added.iter().zip(&w_ref.added) {
                assert_eq!(a.edge, b.edge, "{tag}");
                assert_eq!(a.t.to_bits(), b.t.to_bits(), "{tag}");
            }
            assert_eq!(w_new.triangles, w_ref.triangles, "{tag}");
            assert_eq!(w_new.piece_added, w_ref.piece_added, "{tag}");
            assert_eq!(w_new.group, w_ref.group, "{tag}");
            assert_eq!(w_new.groups, w_ref.groups, "{tag}");
            assert_eq!(w_new.flipped, w_ref.flipped, "{tag}");

            // Byte-identical OBJ (thin, thick), MTL, GLB, and FBX (quads: false) exports.
            // (Note: `obj_export::quads` uses a `HashMap` without tie-breaking on equal-score
            // quads, so quad-recombined OBJ/FBX are verified separately via exact `Welded`
            // identity + identical summary counts.)
            let write_bundle = |g_in: &CompiledGarment| -> Vec<Vec<u8>> {
                let dir = tempfile::tempdir().unwrap();
                let obj_scene = ObjScene {
                    template,
                    garment: g_in,
                    state: &g_in.initial_state,
                    images: &[],
                    avatar: None,
                    atlas: None,
                };
                let mut out = Vec::new();
                for (name, opts) in [
                    (
                        "thin.obj",
                        ObjOptions {
                            weld: true,
                            ..Default::default()
                        },
                    ),
                    (
                        "thick.obj",
                        ObjOptions {
                            weld: true,
                            thick: true,
                            ..Default::default()
                        },
                    ),
                ] {
                    let p = dir.path().join(name);
                    obj_export::write(&obj_scene, &opts, &p).unwrap();
                    out.push(std::fs::read(&p).unwrap());
                    out.push(std::fs::read(p.with_extension("mtl")).unwrap());
                }
                let q_path = dir.path().join("quad.obj");
                let q_sum = obj_export::write(
                    &obj_scene,
                    &ObjOptions {
                        weld: true,
                        quads: true,
                        ..Default::default()
                    },
                    &q_path,
                )
                .unwrap();
                assert_eq!(q_sum.vertices, w_new.groups);
                let glb = gltf_export::glb_with_options(
                    &GltfScene {
                        template,
                        garment: g_in,
                        state: &g_in.initial_state,
                        images: &[],
                        avatar: None,
                        take: None,
                    },
                    &GltfOptions {
                        weld: true,
                        ..Default::default()
                    },
                )
                .unwrap();
                out.push(glb);
                let fbx_p = dir.path().join("out.fbx");
                fbx_export::write_with_options(
                    &FbxScene {
                        template,
                        garment: g_in,
                        state: &g_in.initial_state,
                        images: &[],
                        avatar: None,
                        take: None,
                    },
                    &FbxOptions {
                        weld: true,
                        quads: false,
                        ..Default::default()
                    },
                    &fbx_p,
                )
                .unwrap();
                out.push(std::fs::read(&fbx_p).unwrap());
                out
            };
            assert_eq!(
                write_bundle(&g),
                write_bundle(&oracle),
                "{tag}: 2-layer export bytes must be bit-identical"
            );
        }
    }

    #[test]
    fn hostile_a11_rigged_glb_and_fbx_2_layer_invariance_and_3_layer_welded_sanity() {
        let path = mannequin();
        let surface = SurfaceMesh::load_obj(&path).unwrap();
        let landmarks: BTreeMap<String, DVec3> = load_sidecar(&path)
            .unwrap()
            .unwrap()
            .landmarks
            .into_iter()
            .map(|l| (l.id, l.position_m))
            .collect();
        let rig = Rig::new(&landmarks, &surface).unwrap();
        assert_eq!(rig.bones.len(), 104);

        // 11a: 2-layer rigged GLB & FBX bit-identical to pre-Step-3 pairs oracle.
        let project = shirt();
        let scene = project.compile().unwrap();
        let mut oracle = (*scene.garment).clone();
        for s in &mut oracle.seams {
            s.weld_pairs = Some(s.pairs.clone());
        }
        for (with_avatar, with_skin_surface) in [(true, false), (false, true)] {
            let glb_a = gltf_export::glb_with_options(
                &GltfScene {
                    template: &project.template,
                    garment: &scene.garment,
                    state: &scene.state,
                    images: &[],
                    avatar: with_avatar.then_some(&surface),
                    take: None,
                },
                &GltfOptions {
                    weld: true,
                    skin: Some(&rig),
                    skin_surface: with_skin_surface.then_some(&surface),
                    ..Default::default()
                },
            )
            .unwrap();
            let glb_b = gltf_export::glb_with_options(
                &GltfScene {
                    template: &project.template,
                    garment: &oracle,
                    state: &scene.state,
                    images: &[],
                    avatar: with_avatar.then_some(&surface),
                    take: None,
                },
                &GltfOptions {
                    weld: true,
                    skin: Some(&rig),
                    skin_surface: with_skin_surface.then_some(&surface),
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(glb_a, glb_b, "11a rigged GLB must be byte-identical");
        }
        let dir = tempfile::tempdir().unwrap();
        let p_a = dir.path().join("a.fbx");
        let p_b = dir.path().join("b.fbx");
        for (g_in, p_out) in [(scene.garment.as_ref(), &p_a), (&oracle, &p_b)] {
            fbx_export::write_with_options(
                &FbxScene {
                    template: &project.template,
                    garment: g_in,
                    state: &scene.state,
                    images: &[],
                    avatar: Some(&surface),
                    take: None,
                },
                &FbxOptions {
                    weld: true,
                    quads: false,
                    skin: Some(&rig),
                    ..Default::default()
                },
                p_out,
            )
            .unwrap();
        }
        assert_eq!(
            std::fs::read(&p_a).unwrap(),
            std::fs::read(&p_b).unwrap(),
            "11a rigged FBX must be byte-identical"
        );

        // 11b: 3-layer rigged welded shirt with trim panels caught into [0.40, 0.55] of side seams.
        let mut p3 = shirt();
        let fabric_id = p3.template.fabrics[0].id.clone();
        let side_seams: Vec<(String, String, String)> = p3
            .template
            .seams
            .iter()
            .filter(|s| {
                s.a.edge
                    .as_deref()
                    .is_some_and(|e| e == "side-left" || e == "side-right")
            })
            .map(|s| (s.id.clone(), s.a.panel.clone(), s.a.edge.clone().unwrap()))
            .collect();
        assert_eq!(side_seams.len(), 2);
        for (idx, (_sid, panel_id, edge_name)) in side_seams.iter().enumerate() {
            let x_sign = if edge_name.contains("right") {
                -1.0
            } else {
                1.0
            };
            let mut trim = poly_rect_panel(
                &format!("trim_{idx}"),
                0.05,
                0.08,
                0.03,
                DVec3::new(x_sign * 0.28, 1.10, 0.08),
                vec![],
            );
            trim.fabric = fabric_id.clone();
            p3.template.panels.push(trim);
            p3.template.seams.push(make_seam(
                &format!("trim_seam_{idx}"),
                edge_ref(panel_id, edge_name, [0.40, 0.55], false),
                edge_ref(&format!("trim_{idx}"), "left", [0.0, 1.0], false),
                true,
                true,
            ));
        }
        let scene3 = p3.compile().unwrap();
        let tris3 = front_triangles(&p3.template, &scene3.garment);
        let all3 = vec![true; scene3.garment.panels.len()];
        let w3 = weld(&scene3.garment, &tris3, &all3);
        assert_welded_2_manifold(
            "a11b_rigged_3layer",
            &p3.template,
            &scene3.garment,
            &all3,
            &w3,
        );
        assert!(w3.groups < scene3.garment.mesh.uv.len());

        // Rigged welded GLB with avatar vs skin_surface.
        let glb_with_av = gltf_export::glb_with_options(
            &GltfScene {
                template: &p3.template,
                garment: &scene3.garment,
                state: &scene3.state,
                images: &[],
                avatar: Some(&surface),
                take: None,
            },
            &GltfOptions {
                weld: true,
                skin: Some(&rig),
                ..Default::default()
            },
        )
        .unwrap();
        let glb_skin_only = gltf_export::glb_with_options(
            &GltfScene {
                template: &p3.template,
                garment: &scene3.garment,
                state: &scene3.state,
                images: &[],
                avatar: None,
                take: None,
            },
            &GltfOptions {
                weld: true,
                skin: Some(&rig),
                skin_surface: Some(&surface),
                ..Default::default()
            },
        )
        .unwrap();
        let (j_av, b_av) = glb_chunks(&glb_with_av);
        let (j_sk, b_sk) = glb_chunks(&glb_skin_only);
        let prim_av = &j_av["meshes"][0]["primitives"][0];
        let prim_sk = &j_sk["meshes"][0]["primitives"][0];
        let pos_count = j_av["accessors"]
            [prim_av["attributes"]["POSITION"].as_u64().unwrap() as usize]["count"]
            .as_u64()
            .unwrap() as usize;
        let w_av = read_f32s(accessor_slice(
            &j_av,
            &b_av,
            prim_av["attributes"]["WEIGHTS_0"].as_u64().unwrap() as usize,
        ));
        let w_sk = read_f32s(accessor_slice(
            &j_sk,
            &b_sk,
            prim_sk["attributes"]["WEIGHTS_0"].as_u64().unwrap() as usize,
        ));
        assert_eq!(w_av.len(), 4 * pos_count);
        assert_eq!(w_av, w_sk);
        let w1_av = prim_av["attributes"]
            .get("WEIGHTS_1")
            .and_then(|v| v.as_u64())
            .map(|idx| read_f32s(accessor_slice(&j_av, &b_av, idx as usize)));
        let w1_sk = prim_sk["attributes"]
            .get("WEIGHTS_1")
            .and_then(|v| v.as_u64())
            .map(|idx| read_f32s(accessor_slice(&j_sk, &b_sk, idx as usize)));
        assert_eq!(w1_av, w1_sk);
        for v in 0..pos_count {
            let c0 = &w_av[4 * v..4 * v + 4];
            assert!(c0.iter().all(|&x| x.is_finite() && x >= 0.0));
            let mut sum: f32 = c0.iter().sum();
            if let Some(ref w1) = w1_av {
                let c1 = &w1[4 * v..4 * v + 4];
                assert!(c1.iter().all(|&x| x.is_finite() && x >= 0.0));
                sum += c1.iter().sum::<f32>();
            }
            assert!((sum - 1.0).abs() <= 1e-5, "vertex {v} weight sum {sum}");
        }

        // Rigged welded FBX (quads: true) + import validation.
        let fbx3_path = dir.path().join("rigged3.fbx");
        fbx_export::write_with_options(
            &FbxScene {
                template: &p3.template,
                garment: &scene3.garment,
                state: &scene3.state,
                images: &[],
                avatar: Some(&surface),
                take: None,
            },
            &FbxOptions {
                weld: true,
                quads: true,
                skin: Some(&rig),
                ..Default::default()
            },
            &fbx3_path,
        )
        .unwrap();
        let fbx3_bytes = std::fs::read(&fbx3_path).unwrap();
        let fbx_loaded = fashioncraft::fbx_import::fbx(&fbx3_bytes).unwrap();
        assert!(!fbx_loaded.mesh.vertices.is_empty());
        // Verify welded garment unique vertex count via direct group/UV check on w3.
        let ext_x = w3.extend(&scene3.state.x, |a, b, t| a.lerp(b, t));
        let group_pos = w3.positions(&ext_x);
        assert_eq!(group_pos.len(), w3.groups);
    }

    #[test]
    fn hostile_a24b_weld_order_permutation_determinism() {
        // Asymmetric 4-panel nonmatching multi-layer template:
        // H ny=5, A ny=6 (eased with notch [0.4, 0.5]), B partial [0.15, 0.85] ny=4,
        // C partial [0.25, 0.75] on B ny=3.
        let build_variant = |panel_perm: [usize; 4], seam_perm: [usize; 3], swaps: [bool; 3]| {
            let mut t = base_v2_template();
            let base_panels = [
                rect_panel("H", 0.20, 0.40, 2, 5, DVec3::new(0.0, 1.0, 0.0)),
                rect_panel("A", 0.20, 0.44, 2, 6, DVec3::new(0.0, 1.0, -0.005)),
                rect_panel("B", 0.20, 0.28, 2, 4, DVec3::new(0.0, 1.0, 0.005)),
                rect_panel("C", 0.20, 0.14, 2, 3, DVec3::new(0.0, 1.0, 0.010)),
            ];
            t.panels = panel_perm.iter().map(|&i| base_panels[i].clone()).collect();
            let mut s0 = make_seam(
                "s_ha",
                side_ref("H", Side::Right, [0.0, 1.0]),
                side_ref("A", Side::Left, [0.0, 1.0]),
                true,
                true,
            );
            s0.notches = vec![[0.4, 0.5]];
            let s1 = make_seam(
                "s_hb",
                side_ref("H", Side::Right, [0.15, 0.85]),
                side_ref("B", Side::Left, [0.0, 1.0]),
                true,
                false,
            );
            let s2 = make_seam(
                "s_bc",
                side_ref("B", Side::Left, [0.25, 0.75]),
                side_ref("C", Side::Left, [0.0, 1.0]),
                false,
                false,
            );
            let mut base_seams = [s0, s1, s2];
            for (idx, s) in base_seams.iter_mut().enumerate() {
                if swaps[idx] {
                    std::mem::swap(&mut s.a, &mut s.b);
                    std::mem::swap(&mut s.a_tail, &mut s.b_tail);
                    for n in &mut s.notches {
                        *n = [n[1], n[0]];
                    }
                    if s.reverse_b {
                        // Swapping A and B with reverse_b preserves opposite traversal; notches invert as (1-b, 1-a).
                        for n in &mut s.notches {
                            *n = [1.0 - n[0], 1.0 - n[1]];
                        }
                    }
                }
            }
            t.seams = seam_perm.iter().map(|&i| base_seams[i].clone()).collect();
            let g = t.compile().unwrap();
            let tris = front_triangles(&t, &g);
            let all = vec![true; 4];
            let w = weld(&g, &tris, &all);
            assert_welded_2_manifold("a24b_perm", &t, &g, &all, &w);

            let uses = edge_uses(&w, 0..4);
            let open_edges = uses.values().filter(|&&u| u == 1).count();
            let total_tris: usize = w.triangles.iter().map(Vec::len).sum();
            let uv = w.extend(&g.mesh.uv, |a, b, alpha| a.lerp(b, alpha));
            let mut by_group: BTreeMap<usize, BTreeSet<(String, i64, i64)>> = BTreeMap::new();
            for (k, p) in g.panels.iter().enumerate() {
                for tri in &w.triangles[k] {
                    for &v in tri {
                        let q = uv[v];
                        by_group.entry(w.group[v]).or_default().insert((
                            p.id.clone(),
                            (q.x * 1e9).round() as i64,
                            (q.y * 1e9).round() as i64,
                        ));
                    }
                }
            }
            let merged_groups: BTreeSet<Vec<(String, i64, i64)>> = by_group
                .into_values()
                .filter(|members| {
                    let panels: BTreeSet<&str> =
                        members.iter().map(|(pid, _, _)| pid.as_str()).collect();
                    panels.len() >= 2
                })
                .map(|m| m.into_iter().collect())
                .collect();
            (
                w.groups,
                w.added.len(),
                total_tris,
                open_edges,
                merged_groups,
            )
        };

        let baseline = build_variant([0, 1, 2, 3], [0, 1, 2], [false, false, false]);
        // All 8 A/B swap combinations.
        for mask in 0..8usize {
            let swaps = [mask & 1 != 0, mask & 2 != 0, mask & 4 != 0];
            let res = build_variant([0, 1, 2, 3], [0, 1, 2], swaps);
            assert_eq!(res, baseline, "swap mask {mask} diverged");
        }
        // 16 mixed panel/seam/swap permutations (deterministic Xorshift64).
        let mut rng: u64 = 0x5EED_0029_A324;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for trial in 0..16 {
            let mut p_perm = [0, 1, 2, 3];
            for i in (1..4).rev() {
                let j = (next() as usize) % (i + 1);
                p_perm.swap(i, j);
            }
            let mut s_perm = [0, 1, 2];
            for i in (1..3).rev() {
                let j = (next() as usize) % (i + 1);
                s_perm.swap(i, j);
            }
            let m = (next() as usize) & 7;
            let swaps = [m & 1 != 0, m & 2 != 0, m & 4 != 0];
            let res = build_variant(p_perm, s_perm, swaps);
            assert_eq!(res, baseline, "mixed trial {trial} diverged");
        }
    }

    // -------------------------------------------------------------------------
    // Track A Fix (B1 + H01..H08 + H16): shifted cycles, A/B side-swap invariance,
    // 3/4/5-layer start/middle/near-end stacks, inactive seams, zippers, and
    // 6-component bit-identity preservation of old garments & working stacks.
    // -------------------------------------------------------------------------

    fn template_v1(panels: Vec<Panel>, seams: Vec<SeamSpec>) -> GarmentTemplate {
        let mut t = base_v2_template();
        t.version = 1;
        t.panels = panels;
        t.seams = seams;
        t
    }

    fn flip_seam_sides(spec: &SeamSpec) -> SeamSpec {
        let mut s = spec.clone();
        std::mem::swap(&mut s.a, &mut s.b);
        std::mem::swap(&mut s.a_tail, &mut s.b_tail);
        if !s.reverse_b {
            for n in &mut s.notches {
                n.swap(0, 1);
            }
        } else {
            s.notches = s
                .notches
                .iter()
                .rev()
                .map(|&[na, nb]| [1.0 - nb, 1.0 - na])
                .collect();
        }
        s
    }

    type WeldUvPoint = (String, i64, i64);

    fn canonical_weld_pairs(
        garment: &CompiledGarment,
        pairs: &[fashioncraft::garment::seam::StitchGuide],
    ) -> Vec<(WeldUvPoint, WeldUvPoint)> {
        let point_key = |p: [(usize, f64); 2]| -> (String, i64, i64) {
            let pid = garment.panels[piece_of_vertex(garment, p[0].0)].id.clone();
            let uv = garment.mesh.uv[p[0].0] * p[0].1 + garment.mesh.uv[p[1].0] * p[1].1;
            (
                pid,
                (uv.x * 1e12).round() as i64,
                (uv.y * 1e12).round() as i64,
            )
        };
        let mut out: Vec<_> = pairs
            .iter()
            .map(|&[a, b]| {
                let pa = point_key(a);
                let pb = point_key(b);
                if pa <= pb { (pa, pb) } else { (pb, pa) }
            })
            .collect();
        out.sort();
        out
    }

    fn canonical_exclusions(garment: &CompiledGarment) -> Vec<((String, usize), (String, usize))> {
        let vert_key = |v: usize| -> (String, usize) {
            let k = piece_of_vertex(garment, v);
            (
                garment.panels[k].id.clone(),
                v - garment.panels[k].vertices.start,
            )
        };
        let mut out: Vec<_> = garment
            .contact_exclusions()
            .map(|[a, b]| {
                let ka = vert_key(a);
                let kb = vert_key(b);
                if ka <= kb { (ka, kb) } else { (kb, ka) }
            })
            .collect();
        out.sort();
        out
    }

    fn assert_welded_eq_tol(
        tag: &str,
        a: &Welded,
        b: &Welded,
        x_a: &[DVec3],
        x_b: &[DVec3],
        tol: f64,
    ) {
        assert_eq!(a.vertices, b.vertices, "{tag}: w.vertices mismatch");
        assert_eq!(a.added.len(), b.added.len(), "{tag}: w.added.len mismatch");
        for (i, (aa, bb)) in a.added.iter().zip(&b.added).enumerate() {
            assert_eq!(aa.edge, bb.edge, "{tag}: w.added[{i}].edge mismatch");
            assert!(
                (aa.t - bb.t).abs() <= tol,
                "{tag}: w.added[{i}].t mismatch: {} vs {} (diff {:.3e})",
                aa.t,
                bb.t,
                (aa.t - bb.t).abs()
            );
        }
        assert_eq!(a.triangles, b.triangles, "{tag}: w.triangles mismatch");
        assert_eq!(
            a.piece_added, b.piece_added,
            "{tag}: w.piece_added mismatch"
        );
        assert_eq!(a.group, b.group, "{tag}: w.group mismatch");
        assert_eq!(a.groups, b.groups, "{tag}: w.groups mismatch");
        assert_eq!(a.flipped, b.flipped, "{tag}: w.flipped mismatch");
        let pos_a = a.positions(x_a);
        let pos_b = b.positions(x_b);
        assert_eq!(pos_a.len(), pos_b.len(), "{tag}: w.positions len mismatch");
        for (i, (pa, pb)) in pos_a.iter().zip(&pos_b).enumerate() {
            assert!(
                pa.distance(*pb) <= tol,
                "{tag}: w.positions[{i}] mismatch: {pa:?} vs {pb:?}"
            );
        }
    }

    fn assert_welded_eq_bits(tag: &str, a: &Welded, b: &Welded, x_a: &[DVec3], x_b: &[DVec3]) {
        assert_eq!(a.vertices, b.vertices, "{tag}: w.vertices mismatch");
        assert_eq!(a.added.len(), b.added.len(), "{tag}: w.added.len mismatch");
        for (i, (aa, bb)) in a.added.iter().zip(&b.added).enumerate() {
            assert_eq!(aa.edge, bb.edge, "{tag}: w.added[{i}].edge mismatch");
            assert_eq!(
                aa.t.to_bits(),
                bb.t.to_bits(),
                "{tag}: w.added[{i}].t bits mismatch"
            );
        }
        assert_eq!(a.triangles, b.triangles, "{tag}: w.triangles mismatch");
        assert_eq!(
            a.piece_added, b.piece_added,
            "{tag}: w.piece_added mismatch"
        );
        assert_eq!(a.group, b.group, "{tag}: w.group mismatch");
        assert_eq!(a.groups, b.groups, "{tag}: w.groups mismatch");
        assert_eq!(a.flipped, b.flipped, "{tag}: w.flipped mismatch");
        let pos_a = a.positions(x_a);
        let pos_b = b.positions(x_b);
        assert_eq!(pos_a.len(), pos_b.len(), "{tag}: w.positions len mismatch");
        for (i, (pa, pb)) in pos_a.iter().zip(&pos_b).enumerate() {
            assert_eq!(
                [pa.x.to_bits(), pa.y.to_bits(), pa.z.to_bits()],
                [pb.x.to_bits(), pb.y.to_bits(), pb.z.to_bits()],
                "{tag}: w.positions[{i}] bits mismatch"
            );
        }
    }

    fn assert_compiled_and_welded_bit_identical(
        tag: &str,
        t_a: &GarmentTemplate,
        g_a: &CompiledGarment,
        t_b: &GarmentTemplate,
        g_b: &CompiledGarment,
    ) {
        // 1. Meshes
        assert_eq!(g_a.mesh.uv.len(), g_b.mesh.uv.len(), "{tag}: uv len");
        for (i, (u, v)) in g_a.mesh.uv.iter().zip(&g_b.mesh.uv).enumerate() {
            assert_eq!(
                [u.x.to_bits(), u.y.to_bits()],
                [v.x.to_bits(), v.y.to_bits()],
                "{tag}: uv[{i}]"
            );
        }
        assert_eq!(
            g_a.mesh.triangles.len(),
            g_b.mesh.triangles.len(),
            "{tag}: tri len"
        );
        for (i, (ta, tb)) in g_a
            .mesh
            .triangles
            .iter()
            .zip(&g_b.mesh.triangles)
            .enumerate()
        {
            assert_eq!(ta.vertices, tb.vertices, "{tag}: tri[{i}].vertices");
            assert_eq!(ta.material, tb.material, "{tag}: tri[{i}].material");
            assert_eq!(ta.area.to_bits(), tb.area.to_bits(), "{tag}: tri[{i}].area");
            for c in 0..3 {
                assert_eq!(
                    [ta.rest[c].x.to_bits(), ta.rest[c].y.to_bits()],
                    [tb.rest[c].x.to_bits(), tb.rest[c].y.to_bits()],
                    "{tag}: tri[{i}].rest[{c}]"
                );
            }
            for c in 0..4 {
                assert_eq!(
                    ta.inv_dm.to_cols_array()[c].to_bits(),
                    tb.inv_dm.to_cols_array()[c].to_bits(),
                    "{tag}: tri[{i}].inv_dm[{c}]"
                );
            }
        }
        assert_eq!(
            g_a.mesh.hinges.len(),
            g_b.mesh.hinges.len(),
            "{tag}: hinge len"
        );
        for (i, (ha, hb)) in g_a.mesh.hinges.iter().zip(&g_b.mesh.hinges).enumerate() {
            assert_eq!(ha.vertices, hb.vertices, "{tag}: hinge[{i}].vertices");
            assert_eq!(ha.material, hb.material, "{tag}: hinge[{i}].material");
            assert_eq!(
                ha.weight.to_bits(),
                hb.weight.to_bits(),
                "{tag}: hinge[{i}].weight"
            );
            assert_eq!(
                [ha.across.x.to_bits(), ha.across.y.to_bits()],
                [hb.across.x.to_bits(), hb.across.y.to_bits()],
                "{tag}: hinge[{i}].across"
            );
            assert_eq!(
                ha.rest_angle.to_bits(),
                hb.rest_angle.to_bits(),
                "{tag}: hinge[{i}].rest_angle"
            );
        }
        assert_eq!(
            g_a.mesh.masses.len(),
            g_b.mesh.masses.len(),
            "{tag}: masses len"
        );
        for (i, (ma, mb)) in g_a.mesh.masses.iter().zip(&g_b.mesh.masses).enumerate() {
            assert_eq!(ma.to_bits(), mb.to_bits(), "{tag}: mass[{i}]");
        }
        assert_eq!(g_a.panels.len(), g_b.panels.len(), "{tag}: panels len");
        for (pa, pb) in g_a.panels.iter().zip(&g_b.panels) {
            assert_eq!(pa.id, pb.id, "{tag}: panel id");
            assert_eq!(pa.vertices, pb.vertices, "{tag}: panel vertices");
            assert_eq!(pa.triangles, pb.triangles, "{tag}: panel triangles");
        }
        for (label, xa, xb) in [
            ("x", &g_a.initial_state.x, &g_b.initial_state.x),
            ("v", &g_a.initial_state.v, &g_b.initial_state.v),
        ] {
            assert_eq!(xa.len(), xb.len(), "{tag}: initial_state.{label} len");
            for (i, (pa, pb)) in xa.iter().zip(xb).enumerate() {
                assert_eq!(
                    [pa.x.to_bits(), pa.y.to_bits(), pa.z.to_bits()],
                    [pb.x.to_bits(), pb.y.to_bits(), pb.z.to_bits()],
                    "{tag}: initial_state.{label}[{i}]"
                );
            }
        }
        // 2 & 3. Seams + weld_pairs
        assert_eq!(g_a.seams.len(), g_b.seams.len(), "{tag}: seams len");
        let point_bits = |p: &fashioncraft::garment::seam::StitchPoint| -> Vec<(usize, u64)> {
            p.terms.iter().map(|&(v, w)| (v, w.to_bits())).collect()
        };
        let guide_bits = |g: &fashioncraft::garment::seam::StitchGuide| {
            [
                [
                    (g[0][0].0, g[0][0].1.to_bits()),
                    (g[0][1].0, g[0][1].1.to_bits()),
                ],
                [
                    (g[1][0].0, g[1][0].1.to_bits()),
                    (g[1][1].0, g[1][1].1.to_bits()),
                ],
            ]
        };
        for (sa, sb) in g_a.seams.iter().zip(&g_b.seams) {
            assert_eq!(sa.id, sb.id, "{tag}: seam id");
            assert_eq!(
                sa.stiffness.to_bits(),
                sb.stiffness.to_bits(),
                "{tag}: seam {} stiffness",
                sa.id
            );
            assert_eq!(
                sa.samples.len(),
                sb.samples.len(),
                "{tag}: seam {} samples len",
                sa.id
            );
            for (i, (xa, xb)) in sa.samples.iter().zip(&sb.samples).enumerate() {
                assert_eq!(
                    xa.weight_m.to_bits(),
                    xb.weight_m.to_bits(),
                    "{tag}: seam {} sample[{i}].weight_m",
                    sa.id
                );
                assert_eq!(
                    [xa.span[0].to_bits(), xa.span[1].to_bits()],
                    [xb.span[0].to_bits(), xb.span[1].to_bits()],
                    "{tag}: seam {} sample[{i}].span",
                    sa.id
                );
                assert_eq!(
                    point_bits(&xa.point),
                    point_bits(&xb.point),
                    "{tag}: seam {} sample[{i}].terms",
                    sa.id
                );
            }
            assert_eq!(
                sa.pairs.iter().map(guide_bits).collect::<Vec<_>>(),
                sb.pairs.iter().map(guide_bits).collect::<Vec<_>>(),
                "{tag}: seam {} pairs",
                sa.id
            );
            assert_eq!(
                sa.probes.iter().map(point_bits).collect::<Vec<_>>(),
                sb.probes.iter().map(point_bits).collect::<Vec<_>>(),
                "{tag}: seam {} probes",
                sa.id
            );
            assert_eq!(
                sa.guides.iter().map(guide_bits).collect::<Vec<_>>(),
                sb.guides.iter().map(guide_bits).collect::<Vec<_>>(),
                "{tag}: seam {} guides",
                sa.id
            );
            assert_eq!(
                sa.torn.iter().map(point_bits).collect::<Vec<_>>(),
                sb.torn.iter().map(point_bits).collect::<Vec<_>>(),
                "{tag}: seam {} torn",
                sa.id
            );
            assert_eq!(
                sa.weld_pairs.is_some(),
                sb.weld_pairs.is_some(),
                "{tag}: seam {} weld_pairs Option variant",
                sa.id
            );
            assert_eq!(
                sa.weld_pairs().iter().map(guide_bits).collect::<Vec<_>>(),
                sb.weld_pairs().iter().map(guide_bits).collect::<Vec<_>>(),
                "{tag}: seam {} weld_pairs",
                sa.id
            );
        }
        // 4. junction_vertices
        assert_eq!(
            g_a.junction_vertices, g_b.junction_vertices,
            "{tag}: junction_vertices"
        );
        // 5. contact_exclusions
        assert_eq!(
            g_a.extra_seam_exclusions, g_b.extra_seam_exclusions,
            "{tag}: extra_seam_exclusions"
        );
        assert_eq!(
            g_a.contact_exclusions().collect::<Vec<_>>(),
            g_b.contact_exclusions().collect::<Vec<_>>(),
            "{tag}: contact_exclusions"
        );
        // 6. weld output
        let kept_a = vec![true; g_a.panels.len()];
        let kept_b = vec![true; g_b.panels.len()];
        let tris_a = front_triangles(t_a, g_a);
        let tris_b = front_triangles(t_b, g_b);
        let w_a = weld(g_a, &tris_a, &kept_a);
        let w_b = weld(g_b, &tris_b, &kept_b);
        assert_welded_eq_bits(tag, &w_a, &w_b, &g_a.initial_state.x, &g_b.initial_state.x);
    }

    fn b1_reproducer_template(shift_um: u32) -> GarmentTemplate {
        let delta = (shift_um as f64 * 1e-6) / 0.10;
        let json = format!(
            r#"{{
  "format": "fashioncraft-template",
  "version": 1,
  "name": "B1 shifted cycle weld non-manifold reproducer ({shift_um} um)",
  "fabrics": [
    {{
      "id": "woven-demo",
      "name": "Uncalibrated woven reference",
      "properties": {{
        "warp": 350.0, "weft": 180.0, "shear": 45.0,
        "compression_ratio": 0.15, "compression_transition": 0.005,
        "bend_warp": 0.00008, "bend_weft": 0.00004,
        "density": 0.2, "thickness": 0.001
      }}
    }}
  ],
  "panels": [
    {{
      "id": "H", "name": "H",
      "pattern": {{ "width": 0.1, "height": 0.1, "nx": 1, "ny": 1 }},
      "fabric": "woven-demo", "grain_degrees": 0.0,
      "placement": {{ "translation": [0.0, 1.2, 0.0], "rotation_degrees": [0.0, 0.0, 0.0] }},
      "pins": []
    }},
    {{
      "id": "A", "name": "A",
      "pattern": {{ "width": 0.1, "height": 0.1, "nx": 1, "ny": 1 }},
      "fabric": "woven-demo", "grain_degrees": 0.0,
      "placement": {{ "translation": [0.0, 1.2, 0.005], "rotation_degrees": [0.0, 0.0, 0.0] }},
      "pins": []
    }},
    {{
      "id": "B", "name": "B",
      "pattern": {{ "width": 0.1, "height": 0.1, "nx": 1, "ny": 1 }},
      "fabric": "woven-demo", "grain_degrees": 0.0,
      "placement": {{ "translation": [0.0, 1.2, 0.010], "rotation_degrees": [0.0, 0.0, 0.0] }},
      "pins": []
    }},
    {{
      "id": "T", "name": "T",
      "pattern": {{ "width": 0.1, "height": 0.05, "nx": 1, "ny": 1 }},
      "fabric": "woven-demo", "grain_degrees": 0.0,
      "placement": {{ "translation": [0.0, 1.2, 0.015], "rotation_degrees": [0.0, 0.0, 0.0] }},
      "pins": []
    }}
  ],
  "seams": [
    {{
      "id": "s_ha",
      "a": {{ "panel": "H", "side": "right", "range": [0.0, 1.0] }},
      "b": {{ "panel": "A", "side": "right", "range": [0.0, 1.0] }},
      "reverse_b": false, "notches": [], "stiffness": 1000.0, "allow_ease": false
    }},
    {{
      "id": "s_ab",
      "a": {{ "panel": "A", "side": "right", "range": [0.0, 1.0] }},
      "b": {{ "panel": "B", "side": "right", "range": [0.0, 1.0] }},
      "reverse_b": false, "notches": [], "stiffness": 1000.0, "allow_ease": false
    }},
    {{
      "id": "s_bh",
      "a": {{ "panel": "B", "side": "right", "range": [0.0, {b_hi:.17}] }},
      "b": {{ "panel": "H", "side": "right", "range": [{h_lo:.17}, 1.0] }},
      "reverse_b": false, "notches": [], "stiffness": 1000.0, "allow_ease": false
    }},
    {{
      "id": "s_bt",
      "a": {{ "panel": "B", "side": "right", "range": [0.0, 0.5] }},
      "b": {{ "panel": "T", "side": "right", "range": [0.0, 1.0] }},
      "reverse_b": false, "notches": [], "stiffness": 1000.0, "allow_ease": false
    }}
  ]
}}"#,
            b_hi = 1.0 - delta,
            h_lo = delta,
        );
        serde_json::from_str(&json).unwrap()
    }

    fn all_perms(n: usize) -> Vec<Vec<usize>> {
        fn rec(cur: &mut Vec<usize>, used: &mut [bool], out: &mut Vec<Vec<usize>>) {
            if cur.len() == used.len() {
                out.push(cur.clone());
                return;
            }
            for i in 0..used.len() {
                if !used[i] {
                    used[i] = true;
                    cur.push(i);
                    rec(cur, used, out);
                    cur.pop();
                    used[i] = false;
                }
            }
        }
        let mut out = Vec::new();
        rec(&mut Vec::new(), &mut vec![false; n], &mut out);
        out
    }

    #[test]
    fn hostile_afix_h01_shifted_cycle_all_side_panel_seam_orders_and_shifts() {
        let perms4 = all_perms(4);
        assert_eq!(perms4.len(), 24);

        for shift_um in [1u32, 4, 9, 10, 11, 100] {
            let base = b1_reproducer_template(shift_um);
            let expect_valid = shift_um <= 10;

            let check_variant = |tag: &str, t: &GarmentTemplate| {
                let audit = fashioncraft::garment::seam::audit::report(t).unwrap();
                if expect_valid {
                    let g = t
                        .compile()
                        .unwrap_or_else(|e| panic!("{tag}: compile failed: {e}"));
                    assert!(audit.valid, "{tag}: audit should be valid");
                    let cycle_warnings: Vec<_> = audit
                        .warnings
                        .iter()
                        .filter(|w| w.code == "redundant_seam_cycle")
                        .collect();
                    assert_eq!(
                        cycle_warnings.len(),
                        1,
                        "{tag}: expected 1 redundant_seam_cycle audit warning, got {:?}",
                        audit.warnings
                    );
                    assert_eq!(
                        g.warnings.len(),
                        1,
                        "{tag}: expected 1 compiled warning, got {:?}",
                        g.warnings
                    );
                    for s in &g.seams {
                        assert_eq!(
                            s.weld_pairs,
                            Some(vec![]),
                            "{tag}: seam {} must have empty weld_pairs on >=3-layer shifted cycle",
                            s.id
                        );
                    }
                    let tris = front_triangles(t, &g);
                    let all = vec![true; g.panels.len()];
                    let w = weld(&g, &tris, &all);
                    assert_welded_2_manifold(tag, t, &g, &all, &w);
                    let none = Welded::none(&g, &tris);
                    assert_welded_eq_bits(tag, &w, &none, &g.initial_state.x, &g.initial_state.x);
                    Some(canonical_exclusions(&g))
                } else {
                    let err = t
                        .compile()
                        .err()
                        .unwrap_or_else(|| panic!("{tag}: shift {shift_um} um must be rejected"));
                    if shift_um == 11 {
                        assert!(
                            err.contains("unbounded refinement")
                                || err.contains("shifts a boundary onto itself"),
                            "{tag}: unexpected 11 um error: {err}"
                        );
                    } else {
                        assert!(
                            err.contains("shifts a boundary onto itself"),
                            "{tag}: unexpected 100 um error: {err}"
                        );
                    }
                    assert!(!audit.valid, "{tag}: audit must be invalid");
                    assert!(
                        audit
                            .seams
                            .iter()
                            .flat_map(|s| &s.errors)
                            .any(|e| e.code == "overlapping_ownership"),
                        "{tag}: expected overlapping_ownership audit error"
                    );
                    None
                }
            };

            let baseline_excl = check_variant(&format!("h01_{shift_um}um_base"), &base);

            // All 24 panel orders x all 16 side-order masks (384 runs).
            for (pi, p_perm) in perms4.iter().enumerate() {
                for mask in 0..16usize {
                    let mut t = base.clone();
                    t.panels = p_perm.iter().map(|&i| base.panels[i].clone()).collect();
                    t.seams = base
                        .seams
                        .iter()
                        .enumerate()
                        .map(|(si, s)| {
                            if (mask >> si) & 1 != 0 {
                                flip_seam_sides(s)
                            } else {
                                s.clone()
                            }
                        })
                        .collect();
                    let excl = check_variant(&format!("h01_{shift_um}um_p{pi}_m{mask}"), &t);
                    assert_eq!(
                        excl, baseline_excl,
                        "h01_{shift_um}um_p{pi}_m{mask}: exclusions"
                    );
                }
            }

            // All 24 seam orders x all 16 side-order masks (384 runs).
            for (si, s_perm) in perms4.iter().enumerate() {
                for mask in 0..16usize {
                    let mut t = base.clone();
                    t.seams = s_perm
                        .iter()
                        .enumerate()
                        .map(|(k, &idx)| {
                            let s = &base.seams[idx];
                            if (mask >> k) & 1 != 0 {
                                flip_seam_sides(s)
                            } else {
                                s.clone()
                            }
                        })
                        .collect();
                    let excl = check_variant(&format!("h01_{shift_um}um_s{si}_m{mask}"), &t);
                    assert_eq!(
                        excl, baseline_excl,
                        "h01_{shift_um}um_s{si}_m{mask}: exclusions"
                    );
                }
            }

            // All 24 x 24 (panel_order, seam_order) pairs at canonical (mask 0) and all-flipped (mask 15).
            for (pi, p_perm) in perms4.iter().enumerate() {
                for (si, s_perm) in perms4.iter().enumerate() {
                    for mask in [0usize, 15] {
                        let mut t = base.clone();
                        t.panels = p_perm.iter().map(|&i| base.panels[i].clone()).collect();
                        t.seams = s_perm
                            .iter()
                            .enumerate()
                            .map(|(k, &idx)| {
                                let s = &base.seams[idx];
                                if (mask >> k) & 1 != 0 {
                                    flip_seam_sides(s)
                                } else {
                                    s.clone()
                                }
                            })
                            .collect();
                        let excl =
                            check_variant(&format!("h01_{shift_um}um_p{pi}_s{si}_m{mask}"), &t);
                        assert_eq!(
                            excl, baseline_excl,
                            "h01_{shift_um}um_p{pi}_s{si}_m{mask}: exclusions"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn hostile_afix_h02_nonmatching_coprime_and_1m_1um_snap_boundary() {
        // H02a: coprime nonmatching meshes ny = [2, 3, 5] + off-vertex cut bt = 0.27
        let mut h02a = b1_reproducer_template(4);
        h02a.panels[0].pattern.ny = 2;
        h02a.panels[1].pattern.ny = 3;
        h02a.panels[2].pattern.ny = 5;
        h02a.panels[3].pattern.height = 0.027;
        h02a.panels[3].pattern.ny = 2;
        h02a.seams[3].a.range = [0.0, 0.27];

        // H02b: 1.00 m panels with 1 um shift (delta = 1e-6 == weld::SNAP)
        let mut h02b = b1_reproducer_template(4);
        for p in &mut h02b.panels[..3] {
            p.pattern.height = 1.0;
        }
        h02b.panels[3].pattern.height = 0.5;
        h02b.seams[2].a.range = [0.0, 0.999999];
        h02b.seams[2].b.range = [0.000001, 1.0];

        for (label, base) in [("h02a", h02a), ("h02b", h02b)] {
            for mask in 0..16usize {
                let mut t = base.clone();
                for (si, s) in t.seams.iter_mut().enumerate() {
                    if (mask >> si) & 1 != 0 {
                        *s = flip_seam_sides(s);
                    }
                }
                let g = t
                    .compile()
                    .unwrap_or_else(|e| panic!("{label}_m{mask}: compile failed: {e}"));
                assert!(
                    fashioncraft::garment::seam::audit::report(&t)
                        .unwrap()
                        .valid,
                    "{label}_m{mask}: audit invalid"
                );
                for s in &g.seams {
                    assert!(
                        s.weld_pairs().is_empty(),
                        "{label}_m{mask}: {} must have empty weld_pairs",
                        s.id
                    );
                }
                let tris = front_triangles(&t, &g);
                let all = vec![true; g.panels.len()];
                let w = weld(&g, &tris, &all);
                assert_welded_2_manifold(&format!("{label}_m{mask}"), &t, &g, &all, &w);
                assert!(
                    w.added.is_empty(),
                    "{label}_m{mask}: expected no added vertices"
                );
            }
        }
    }

    #[test]
    fn hostile_afix_h03_hybrid_partial_shifted_cycle_with_reverse_b() {
        let base = template_v1(
            vec![
                rect_panel("H", 0.10, 0.20, 1, 4, DVec3::new(0.0, 1.2, 0.0)),
                rect_panel("A", 0.10, 0.20, 1, 4, DVec3::new(0.0, 1.2, 0.005)),
                rect_panel("B", 0.10, 0.10, 1, 3, DVec3::new(0.0, 1.2, 0.010)),
                rect_panel("T", 0.10, 0.05, 1, 2, DVec3::new(0.0, 1.2, 0.015)),
            ],
            vec![
                make_seam(
                    "s_ha",
                    side_ref("H", Side::Right, [0.0, 1.0]),
                    side_ref("A", Side::Left, [0.0, 1.0]),
                    true,
                    false,
                ),
                make_seam(
                    "s_ab",
                    side_ref("A", Side::Left, [0.25, 0.75]),
                    side_ref("B", Side::Right, [0.0, 1.0]),
                    false,
                    false,
                ),
                make_seam(
                    "s_bh",
                    side_ref("B", Side::Right, [0.0, 0.99996]),
                    side_ref("H", Side::Right, [0.25, 0.74998]),
                    true,
                    false,
                ),
                make_seam(
                    "s_bt",
                    side_ref("B", Side::Right, [0.0, 0.5]),
                    side_ref("T", Side::Right, [0.0, 1.0]),
                    false,
                    false,
                ),
            ],
        );
        let mut baseline_ha_pairs = None;
        for mask in 0..16usize {
            let mut t = base.clone();
            for (si, s) in t.seams.iter_mut().enumerate() {
                if (mask >> si) & 1 != 0 {
                    *s = flip_seam_sides(s);
                }
            }
            let g = t
                .compile()
                .unwrap_or_else(|e| panic!("h03_m{mask}: compile failed: {e}"));
            assert!(
                fashioncraft::garment::seam::audit::report(&t)
                    .unwrap()
                    .valid,
                "h03_m{mask}: audit invalid"
            );
            for s in &g.seams {
                if s.id == "s_ha" {
                    assert!(
                        !s.weld_pairs().is_empty(),
                        "h03_m{mask}: s_ha must weld 2-layer ends"
                    );
                    let canon = canonical_weld_pairs(&g, s.weld_pairs());
                    // Verify zero pairs strictly inside H.Right (0.25, 0.75) => y in (0.05, 0.15).
                    for (pa, pb) in &canon {
                        for (pid, _x, y_pm) in [pa, pb] {
                            if pid == "H" {
                                let frac = (*y_pm as f64 * 1e-12) / 0.20;
                                assert!(
                                    frac <= 0.25 + 1e-9 || frac >= 0.75 - 1e-9,
                                    "h03_m{mask}: s_ha weld_pair leaked into (0.25, 0.75) at frac={frac}"
                                );
                            }
                        }
                    }
                    if let Some(ref expected) = baseline_ha_pairs {
                        assert_eq!(
                            &canon, expected,
                            "h03_m{mask}: s_ha weld_pairs not invariant"
                        );
                    } else {
                        baseline_ha_pairs = Some(canon);
                    }
                } else {
                    assert!(
                        s.weld_pairs().is_empty(),
                        "h03_m{mask}: {} must have empty weld_pairs",
                        s.id
                    );
                }
            }
            let tris = front_triangles(&t, &g);
            let all = vec![true; g.panels.len()];
            let w = weld(&g, &tris, &all);
            assert_welded_2_manifold(&format!("h03_m{mask}"), &t, &g, &all, &w);
            let uses = edge_uses(&w, 0..g.panels.len());
            // Both 2-layer ends of H.Right ([0, 0.25] and [0.75, 1.0]) must be completely welded to A.Left.
            // Note: Side::Left runs bottom-to-top ((0, height) -> (0, 0)).
            assert_stretch_completely_welded(
                &format!("h03_m{mask}_lo"),
                &g,
                &w,
                &uses,
                0,
                DVec2::new(0.10, 0.0),
                DVec2::new(0.10, 0.20),
                0.0,
                0.25,
                1,
                DVec2::new(0.0, 0.20),
                DVec2::new(0.0, 0.0),
                1.0,
                0.75,
            );
            assert_stretch_completely_welded(
                &format!("h03_m{mask}_hi"),
                &g,
                &w,
                &uses,
                0,
                DVec2::new(0.10, 0.0),
                DVec2::new(0.10, 0.20),
                0.75,
                1.0,
                1,
                DVec2::new(0.0, 0.20),
                DVec2::new(0.0, 0.0),
                0.25,
                0.0,
            );
            assert_eq!(
                w.flipped[0], w.flipped[1],
                "h03_m{mask}: H.Right (top->bottom) reversed against A.Left (bottom->top) runs opposite in UV, so front faces match"
            );
        }
    }

    #[test]
    fn hostile_afix_h04_mn_chain_joint_in_shifted_cycle() {
        let base_full = template_v1(
            vec![
                rect_panel("H1", 0.10, 0.05, 1, 1, DVec3::new(0.0, 1.2, 0.0)),
                rect_panel("H2", 0.10, 0.05, 1, 1, DVec3::new(0.0, 1.2, 0.001)),
                rect_panel("A", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.006)),
                rect_panel("B", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.011)),
                rect_panel("T", 0.10, 0.03, 1, 1, DVec3::new(0.0, 1.2, 0.016)),
            ],
            vec![
                SeamSpec {
                    id: "s_ha".into(),
                    a: side_ref("H1", Side::Right, [0.0, 1.0]),
                    a_tail: vec![side_ref("H2", Side::Right, [0.0, 1.0])],
                    b: side_ref("A", Side::Right, [0.0, 1.0]),
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: 1000.0,
                    allow_ease: false,
                },
                make_seam(
                    "s_ab",
                    side_ref("A", Side::Right, [0.0, 1.0]),
                    side_ref("B", Side::Right, [0.0, 1.0]),
                    false,
                    false,
                ),
                SeamSpec {
                    id: "s_bh".into(),
                    a: side_ref("B", Side::Right, [0.0, 0.99996]),
                    a_tail: vec![],
                    b: side_ref("H1", Side::Right, [0.00008, 1.0]),
                    b_tail: vec![side_ref("H2", Side::Right, [0.0, 1.0])],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: 1000.0,
                    allow_ease: false,
                },
                make_seam(
                    "s_bt",
                    side_ref("B", Side::Right, [0.20, 0.50]),
                    side_ref("T", Side::Right, [0.0, 1.0]),
                    false,
                    false,
                ),
            ],
        );

        for mask in 0..16usize {
            let mut t = base_full.clone();
            for (si, s) in t.seams.iter_mut().enumerate() {
                if (mask >> si) & 1 != 0 {
                    *s = flip_seam_sides(s);
                }
            }
            let g = t.compile().unwrap();
            for s in &g.seams {
                assert!(
                    s.weld_pairs().is_empty(),
                    "h04_full_m{mask}: {} must have empty weld_pairs",
                    s.id
                );
            }
            let tris = front_triangles(&t, &g);
            let all = vec![true; g.panels.len()];
            let w = weld(&g, &tris, &all);
            assert_welded_2_manifold(&format!("h04_full_m{mask}"), &t, &g, &all, &w);
            assert!(w.added.is_empty());
        }

        // Hybrid variant: s_ab and s_bh cover only H1 ([0, 0.5]), leaving H2 ([0.5, 1.0]) 2-layer.
        let mut base_hybrid = base_full.clone();
        base_hybrid.panels[3].pattern.height = 0.05; // B: 0.05 m
        base_hybrid.seams[1] = make_seam(
            "s_ab",
            side_ref("A", Side::Right, [0.0, 0.5]),
            side_ref("B", Side::Right, [0.0, 1.0]),
            false,
            false,
        );
        base_hybrid.seams[2] = make_seam(
            "s_bh",
            side_ref("B", Side::Right, [0.0, 0.99992]),
            side_ref("H1", Side::Right, [0.00008, 1.0]),
            false,
            false,
        );
        base_hybrid.seams[3] = make_seam(
            "s_bt",
            side_ref("B", Side::Right, [0.40, 1.0]),
            side_ref("T", Side::Right, [0.0, 1.0]),
            false,
            false,
        );
        for mask in 0..16usize {
            let mut t = base_hybrid.clone();
            for (si, s) in t.seams.iter_mut().enumerate() {
                if (mask >> si) & 1 != 0 {
                    *s = flip_seam_sides(s);
                }
            }
            let g = t.compile().unwrap();
            let tris = front_triangles(&t, &g);
            let all = vec![true; g.panels.len()];
            let w = weld(&g, &tris, &all);
            assert_welded_2_manifold(&format!("h04_hybrid_m{mask}"), &t, &g, &all, &w);
            let uses = edge_uses(&w, 0..g.panels.len());
            // H2.Right welds 100% to A.Right[0.5, 1.0].
            assert_stretch_completely_welded(
                &format!("h04_hybrid_m{mask}_h2"),
                &g,
                &w,
                &uses,
                1,
                DVec2::new(0.10, 0.0),
                DVec2::new(0.10, 0.05),
                0.0,
                1.0,
                2,
                DVec2::new(0.10, 0.0),
                DVec2::new(0.10, 0.10),
                0.5,
                1.0,
            );
            // H1 must share zero welded groups with A, B, H2, or T.
            let g_h1 = panel_group_set(&w, 0);
            for other in 1..5 {
                let g_o = panel_group_set(&w, other);
                assert!(
                    g_h1.is_disjoint(&g_o),
                    "h04_hybrid_m{mask}: H1 pinched onto panel {}",
                    g.panels[other].id
                );
            }
        }
    }

    #[test]
    fn hostile_afix_h05_shifted_cycle_stacks_3_4_5_layers_start_mid_end() {
        let ranges = [
            ("start", [0.0, 0.25]),
            ("middle", [0.35, 0.65]),
            ("near_end", [0.72, 0.96]),
        ];

        for (rname, range) in ranges {
            let cut_h = (range[1] - range[0]) * 0.10;

            // 1a. Literal H05 3-layer stack: s_ha [0,1], s_bh B[0.00004,1] <-> H[0,0.99996],
            //     s_ab [range]. Note: on H.Right[0.99996, 1.0] (4 um at the end), neither s_bh
            //     nor s_ab is present, so [0.99996, 1.0] is genuinely a 2-layer stretch on s_ha
            //     while [0.0, 0.99996] (including all cycle-stop slivers at `range`) is 3-layer.
            let t3_literal = template_v1(
                vec![
                    rect_panel("H", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.0)),
                    rect_panel("A", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.005)),
                    rect_panel("B", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.010)),
                ],
                vec![
                    make_seam(
                        "s_ha",
                        side_ref("H", Side::Right, [0.0, 1.0]),
                        side_ref("A", Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_bh",
                        side_ref("B", Side::Right, [0.00004, 1.0]),
                        side_ref("H", Side::Right, [0.0, 0.99996]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_ab",
                        side_ref("A", Side::Right, range),
                        side_ref("B", Side::Right, range),
                        false,
                        false,
                    ),
                ],
            );
            {
                let mut baseline_ha = None;
                for mask in 0..8usize {
                    let mut t = t3_literal.clone();
                    for (si, s) in t.seams.iter_mut().enumerate() {
                        if (mask >> si) & 1 != 0 {
                            *s = flip_seam_sides(s);
                        }
                    }
                    let g = t.compile().unwrap();
                    let tag = format!("h05_3layer_literal_{rname}_m{mask}");
                    assert!(
                        fashioncraft::garment::seam::audit::report(&t)
                            .unwrap()
                            .valid,
                        "{tag}: audit invalid"
                    );
                    for s in &g.seams {
                        if s.id == "s_ha" {
                            let canon = canonical_weld_pairs(&g, s.weld_pairs());
                            // Every welded pair on s_ha must lie strictly on the genuine 2-layer
                            // overhang [0.99996, 1.0], NEVER inside the 3-layer [0.0, 0.99996).
                            for (pa, pb) in &canon {
                                for (_, _, y_pm) in [pa, pb] {
                                    let frac = (*y_pm as f64 * 1e-12) / 0.10;
                                    assert!(
                                        frac >= 0.99996 - 1e-9,
                                        "{tag}: s_ha weld_pair leaked into 3-layer stretch at frac={frac}"
                                    );
                                }
                            }
                            if let Some(ref exp) = baseline_ha {
                                assert_eq!(
                                    &canon, exp,
                                    "{tag}: s_ha weld_pairs not side-swap invariant"
                                );
                            } else {
                                baseline_ha = Some(canon);
                            }
                        } else {
                            assert!(
                                s.weld_pairs().is_empty(),
                                "{tag}: {} must have empty weld_pairs",
                                s.id
                            );
                        }
                    }
                    let tris = front_triangles(&t, &g);
                    let all = vec![true; g.panels.len()];
                    let w = weld(&g, &tris, &all);
                    assert_welded_2_manifold(&tag, &t, &g, &all, &w);
                }
            }

            // 1b. Full-coverage 3-layer shifted cycle (every point on [0.0, 0.99996] is 3-layer):
            let t3 = template_v1(
                vec![
                    rect_panel("H", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.0)),
                    rect_panel("A", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.005)),
                    rect_panel("B", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.010)),
                ],
                vec![
                    make_seam(
                        "s_ha",
                        side_ref("H", Side::Right, [0.0, 0.99996]),
                        side_ref("A", Side::Right, [0.0, 0.99996]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_bh",
                        side_ref("B", Side::Right, [0.00004, 1.0]),
                        side_ref("H", Side::Right, [0.0, 0.99996]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_ab",
                        side_ref("A", Side::Right, range),
                        side_ref("B", Side::Right, range),
                        false,
                        false,
                    ),
                ],
            );

            // 2. 4-layer stack (H, A, B, T)
            let t4 = template_v1(
                vec![
                    rect_panel("H", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.0)),
                    rect_panel("A", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.005)),
                    rect_panel("B", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.010)),
                    rect_panel("T", 0.10, cut_h, 1, 1, DVec3::new(0.0, 1.2, 0.015)),
                ],
                vec![
                    make_seam(
                        "s_ha",
                        side_ref("H", Side::Right, [0.0, 1.0]),
                        side_ref("A", Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_ab",
                        side_ref("A", Side::Right, [0.0, 1.0]),
                        side_ref("B", Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_bh",
                        side_ref("B", Side::Right, [0.0, 0.99996]),
                        side_ref("H", Side::Right, [0.00004, 1.0]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_bt",
                        side_ref("B", Side::Right, range),
                        side_ref("T", Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ),
                ],
            );

            // 3a. 5-layer stack (3-cycle + C + T)
            let mut t5_star = t4.clone();
            t5_star.panels.insert(
                3,
                rect_panel("C", 0.10, 0.10, 1, 1, DVec3::new(0.0, 1.2, 0.012)),
            );
            t5_star.seams.insert(
                3,
                make_seam(
                    "s_bc",
                    side_ref("B", Side::Right, [0.0, 1.0]),
                    side_ref("C", Side::Right, [0.0, 1.0]),
                    false,
                    false,
                ),
            );

            // 3b. 5-layer 4-cycle (H-A-B-C-H + B-T)
            let t5_4cyc = template_v1(
                t5_star.panels.clone(),
                vec![
                    make_seam(
                        "s_ha",
                        side_ref("H", Side::Right, [0.0, 1.0]),
                        side_ref("A", Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_ab",
                        side_ref("A", Side::Right, [0.0, 1.0]),
                        side_ref("B", Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_bc",
                        side_ref("B", Side::Right, [0.0, 1.0]),
                        side_ref("C", Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_ch",
                        side_ref("C", Side::Right, [0.0, 0.99996]),
                        side_ref("H", Side::Right, [0.00004, 1.0]),
                        false,
                        false,
                    ),
                    make_seam(
                        "s_bt",
                        side_ref("B", Side::Right, range),
                        side_ref("T", Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ),
                ],
            );

            for (kind, base) in [
                ("3layer", t3),
                ("4layer", t4),
                ("5layer_star", t5_star),
                ("5layer_4cyc", t5_4cyc),
            ] {
                let s_count = base.seams.len();
                let p_count = base.panels.len();
                for mask in 0..(1usize << s_count) {
                    let mut t = base.clone();
                    for (si, s) in t.seams.iter_mut().enumerate() {
                        if (mask >> si) & 1 != 0 {
                            *s = flip_seam_sides(s);
                        }
                    }
                    let g = t.compile().unwrap();
                    assert!(
                        fashioncraft::garment::seam::audit::report(&t)
                            .unwrap()
                            .valid,
                        "h05_{kind}_{rname}_m{mask}: audit invalid"
                    );
                    let tag = format!("h05_{kind}_{rname}_m{mask}");
                    for s in &g.seams {
                        assert!(
                            s.weld_pairs().is_empty(),
                            "{tag}: seam {} had {} weld_pairs: {:?}",
                            s.id,
                            s.weld_pairs().len(),
                            s.weld_pairs()
                        );
                    }
                    let tris = front_triangles(&t, &g);
                    let all = vec![true; g.panels.len()];
                    let w = weld(&g, &tris, &all);
                    assert_welded_2_manifold(&tag, &t, &g, &all, &w);
                    let none = Welded::none(&g, &tris);
                    assert_welded_eq_bits(&tag, &w, &none, &g.initial_state.x, &g.initial_state.x);
                }
                // Cyclic panel & seam rotations
                for rot in 1..p_count.max(s_count) {
                    let mut t = base.clone();
                    t.panels.rotate_left(rot % p_count);
                    t.seams.rotate_left(rot % s_count);
                    let g = t.compile().unwrap();
                    for s in &g.seams {
                        assert!(
                            s.weld_pairs().is_empty(),
                            "h05_{kind}_{rname}_rot{rot}: {} non-empty",
                            s.id
                        );
                    }
                }
            }
        }
    }

    fn h06_acyclic_stack(k_extra: usize, range: [f64; 2]) -> GarmentTemplate {
        let [lo, hi] = range;
        let cut_h = 0.20 * (hi - lo);
        let mut panels = vec![
            rect_panel("H", 0.15, 0.20, 2, 5, DVec3::new(0.0, 1.2, 0.0)),
            rect_panel("L1", 0.15, 0.20, 2, 7, DVec3::new(0.0, 1.2, -0.005)),
        ];
        let mut seams = vec![make_seam(
            "s_base",
            side_ref("H", Side::Right, [0.0, 1.0]),
            side_ref("L1", Side::Left, [0.0, 1.0]),
            true,
            false,
        )];
        for m in 1..=k_extra {
            let pid = format!("P_{m}");
            panels.push(rect_panel(
                &pid,
                0.15,
                cut_h,
                2,
                3 + m,
                DVec3::new(0.0, 1.2, 0.005 * (m as f64 + 1.0)),
            ));
            seams.push(make_seam(
                &format!("s_extra_{m}"),
                side_ref("H", Side::Right, [lo, hi]),
                side_ref(&pid, Side::Left, [0.0, 1.0]),
                true,
                false,
            ));
        }
        template_v1(panels, seams)
    }

    #[test]
    fn hostile_afix_h06_acyclic_nonmatching_3_4_5_layer_stacks_start_mid_end() {
        use fashioncraft::{
            body_comfort,
            garment::sdf_arrange::{ArrangeOptions, separate_for_ogc},
            vbd::VbdSolver,
        };
        use std::sync::Arc;
        let far_avatar = SurfaceMesh {
            vertices: vec![
                DVec3::new(10.0, 0.0, 0.0),
                DVec3::new(10.1, 0.0, 0.0),
                DVec3::new(10.0, 0.1, 0.0),
            ],
            triangles: vec![[0, 1, 2]],
        };
        let ranges = [
            ("start", [0.0, 0.25]),
            ("middle", [0.35, 0.65]),
            ("near_end", [0.72, 0.96]),
        ];
        for k_extra in 1..=3usize {
            for (rname, range) in ranges {
                let [lo, hi] = range;
                let base = h06_acyclic_stack(k_extra, range);
                let s_count = base.seams.len();
                for mask in 0..(1usize << s_count) {
                    let mut t = base.clone();
                    for (si, s) in t.seams.iter_mut().enumerate() {
                        if (mask >> si) & 1 != 0 {
                            *s = flip_seam_sides(s);
                        }
                    }
                    let tag = format!("h06_L{}_{rname}_m{mask}", 2 + k_extra);
                    let g = t.compile().unwrap();
                    let tris = front_triangles(&t, &g);
                    let all = vec![true; g.panels.len()];
                    let w = weld(&g, &tris, &all);
                    assert_welded_2_manifold(&tag, &t, &g, &all, &w);
                    let uses = edge_uses(&w, 0..g.panels.len());
                    for s in &g.seams {
                        if s.id != "s_base" {
                            assert!(
                                s.weld_pairs().is_empty(),
                                "{tag}: {} must stay unwelded",
                                s.id
                            );
                        }
                    }
                    // Verify 2-layer complement of [lo, hi] is 100% welded.
                    if lo > 0.0 {
                        assert_stretch_completely_welded(
                            &format!("{tag}_lo"),
                            &g,
                            &w,
                            &uses,
                            0,
                            DVec2::new(0.15, 0.0),
                            DVec2::new(0.15, 0.20),
                            0.0,
                            lo,
                            1,
                            DVec2::new(0.0, 0.20),
                            DVec2::new(0.0, 0.0),
                            1.0,
                            1.0 - lo,
                        );
                    }
                    if hi < 1.0 {
                        assert_stretch_completely_welded(
                            &format!("{tag}_hi"),
                            &g,
                            &w,
                            &uses,
                            0,
                            DVec2::new(0.15, 0.0),
                            DVec2::new(0.15, 0.20),
                            hi,
                            1.0,
                            1,
                            DVec2::new(0.0, 0.20),
                            DVec2::new(0.0, 0.0),
                            1.0 - hi,
                            0.0,
                        );
                    }
                    // Check P_1..P_K are completely unwelded and unflipped.
                    for m in 0..k_extra {
                        let p_idx = 2 + m;
                        assert!(!w.flipped[p_idx], "{tag}: P_{} must stay unflipped", m + 1);
                        let gp = panel_group_set(&w, p_idx);
                        for other in 0..g.panels.len() {
                            if other != p_idx {
                                assert!(
                                    gp.is_disjoint(&panel_group_set(&w, other)),
                                    "{tag}: P_{} merged into panel {}",
                                    m + 1,
                                    g.panels[other].id
                                );
                            }
                        }
                    }
                    // On mask 0, verify OGC exclusions locality, no same-panel triangle edges,
                    // and 3-consumer acceptance (VbdSolver, ExcludedPairs, body_comfort).
                    if mask == 0 {
                        let tri_edges: BTreeSet<[usize; 2]> = g
                            .mesh
                            .triangles
                            .iter()
                            .flat_map(|tr| {
                                let [a, b, c] = tr.vertices;
                                [
                                    [a.min(b), a.max(b)],
                                    [b.min(c), b.max(c)],
                                    [a.min(c), a.max(c)],
                                ]
                            })
                            .collect();
                        let excl: Vec<[usize; 2]> = g.contact_exclusions().collect();
                        for &[u, v] in &excl {
                            assert!(
                                !tri_edges.contains(&[u.min(v), u.max(v)]),
                                "{tag}: exclusion [{u}, {v}] is a same-panel triangle edge"
                            );
                        }
                        // Every pair among {L1, P_1..P_K} must have transitive exclusions on [lo, hi],
                        // and L1 vertices outside [lo, hi] (with 1-ring margin of L1's 1/7 step)
                        // must never be excluded against any P_m.
                        let l1_step = 1.0 / 7.0;
                        for m in 1..=k_extra {
                            let pm_idx = 1 + m;
                            let has_l1_pm = excl.iter().any(|&[u, v]| {
                                let pu = piece_of_vertex(&g, u);
                                let pv = piece_of_vertex(&g, v);
                                (pu == 1 && pv == pm_idx) || (pv == 1 && pu == pm_idx)
                            });
                            assert!(has_l1_pm, "{tag}: missing transitive (L1, P_{m}) exclusion");
                            for &[u, v] in &excl {
                                let pu = piece_of_vertex(&g, u);
                                let pv = piece_of_vertex(&g, v);
                                let l1_v = if pu == 1 && pv == pm_idx {
                                    Some(u)
                                } else if pv == 1 && pu == pm_idx {
                                    Some(v)
                                } else {
                                    None
                                };
                                if let Some(lv) = l1_v {
                                    let frac = g.mesh.uv[lv].y / 0.20;
                                    assert!(
                                        frac >= lo - l1_step - 1e-9 && frac <= hi + l1_step + 1e-9,
                                        "{tag}: (L1, P_{m}) exclusion leaked outside [lo, hi] at frac={frac}"
                                    );
                                }
                            }
                        }
                        let g_arc = Arc::new(g.clone());
                        let _ = VbdSolver::new(g_arc, None, &g.initial_state).unwrap();
                        let mut sep_state = g.initial_state.clone();
                        let _ = separate_for_ogc(
                            &t,
                            &g,
                            &mut sep_state,
                            None,
                            &[],
                            ArrangeOptions::default(),
                        )
                        .unwrap();
                        let _ = body_comfort::contact_world(&g, &g.initial_state.x, &far_avatar)
                            .unwrap();
                    }
                }
            }
        }
    }

    #[test]
    fn hostile_afix_h07_inactive_seams_reduction_cycle_break_and_reactivation_guard() {
        use fashioncraft::authoring::{self, Command, History};
        // H07a: 3-layer stack reduced to 2-layer via inactive_seams vs same-run RemoveSeam control
        let mut t = h06_acyclic_stack(1, [0.35, 0.65]);
        let mut history = History::default();
        let before_all = t.clone();
        let edit_off = authoring::apply(
            &t,
            Command::SetSeamsActive {
                seams: vec!["s_extra_1".into()],
                active: false,
            },
        )
        .unwrap();
        history.record_named(before_all.clone(), "Deactivate seams");
        t = edit_off.template.clone();

        let t_two = authoring::apply(
            &before_all,
            Command::RemoveSeam {
                seam: "s_extra_1".into(),
            },
        )
        .unwrap()
        .template;
        let g_off = t.compile().unwrap();
        let g_two = t_two.compile().unwrap();
        assert_eq!(g_off.seams[0].weld_pairs, None);
        assert!(g_off.extra_seam_exclusions.is_empty());
        assert_compiled_and_welded_bit_identical(
            "h07a_inactive_vs_removed",
            &t,
            &g_off,
            &t_two,
            &g_two,
        );

        // Reactivate, Undo, Redo
        let before_on = t.clone();
        let edit_on = authoring::apply(
            &t,
            Command::SetSeamsActive {
                seams: vec!["s_extra_1".into()],
                active: true,
            },
        )
        .unwrap();
        history.record_named(before_on.clone(), "Activate seams");
        let after_on = edit_on.template.clone();
        assert!(after_on.compile().unwrap().seams[0].weld_pairs.is_some());
        let undone = history.restore(&after_on, false).unwrap();
        assert_eq!(
            serde_json::to_value(&undone.template).unwrap(),
            serde_json::to_value(&before_on).unwrap()
        );
        let redone = history.restore(&undone.template, true).unwrap();
        assert_eq!(
            serde_json::to_value(&redone.template).unwrap(),
            serde_json::to_value(&after_on).unwrap()
        );

        // H07b: H01 (4 um) with s_bh inactive, then both s_ab and s_bh inactive
        let mut b4_no_bh = b1_reproducer_template(4);
        b4_no_bh.inactive_seams.insert("s_bh".into());
        for mask in 0..16usize {
            let mut tv = b4_no_bh.clone();
            for (si, s) in tv.seams.iter_mut().enumerate() {
                if (mask >> si) & 1 != 0 {
                    *s = flip_seam_sides(s);
                }
            }
            let g = tv.compile().unwrap();
            assert!(g.warnings.is_empty(), "h07b1_m{mask}: expected 0 warnings");
            for s in &g.seams {
                assert!(
                    s.weld_pairs().is_empty(),
                    "h07b1_m{mask}: {} non-empty",
                    s.id
                );
            }
            let tris = front_triangles(&tv, &g);
            let all = vec![true; g.panels.len()];
            let w = weld(&g, &tris, &all);
            assert_welded_2_manifold(&format!("h07b1_m{mask}"), &tv, &g, &all, &w);
        }
        let mut b4_two = b4_no_bh.clone();
        b4_two.inactive_seams.insert("s_ab".into());
        let g_two_disjoint = b4_two.compile().unwrap();
        assert_eq!(g_two_disjoint.seams.len(), 2);
        for s in &g_two_disjoint.seams {
            assert_eq!(
                s.weld_pairs, None,
                "h07b2: {} must have weld_pairs == None",
                s.id
            );
        }
        let tris = front_triangles(&b4_two, &g_two_disjoint);
        let all = vec![true; g_two_disjoint.panels.len()];
        let w = weld(&g_two_disjoint, &tris, &all);
        assert_welded_2_manifold("h07b2", &b4_two, &g_two_disjoint, &all, &w);
        let uses = edge_uses(&w, 0..g_two_disjoint.panels.len());
        assert_stretch_completely_welded(
            "h07b2_ha",
            &g_two_disjoint,
            &w,
            &uses,
            0,
            DVec2::new(0.10, 0.0),
            DVec2::new(0.10, 0.10),
            0.0,
            1.0,
            1,
            DVec2::new(0.10, 0.0),
            DVec2::new(0.10, 0.10),
            0.0,
            1.0,
        );
        assert_stretch_completely_welded(
            "h07b2_bt",
            &g_two_disjoint,
            &w,
            &uses,
            2,
            DVec2::new(0.10, 0.0),
            DVec2::new(0.10, 0.10),
            0.0,
            0.5,
            3,
            DVec2::new(0.10, 0.0),
            DVec2::new(0.10, 0.05),
            0.0,
            1.0,
        );

        // H07c: 100 um shifted cycle with s_bh inactive
        let mut b100 = b1_reproducer_template(100);
        b100.inactive_seams.insert("s_bh".into());
        b100.compile().unwrap();
        let audit = fashioncraft::garment::seam::audit::report(&b100).unwrap();
        assert!(audit.valid);
        assert_eq!(
            audit
                .warnings
                .iter()
                .filter(|w| w.code == "inactive_overlapping_ownership")
                .count(),
            1
        );
        let err = authoring::apply(
            &b100,
            Command::SetSeamsActive {
                seams: vec!["s_bh".into()],
                active: true,
            },
        )
        .err()
        .expect("reactivating 100 um shifted cycle must fail");
        assert!(err.contains("shifts a boundary onto itself"), "got {err}");
    }

    #[test]
    fn hostile_afix_h08_zippers_open_partial_reversed_btail_and_shifted_cycle_slider() {
        // H08a (1): open zipper closed: 0.0 on 3rd layer -> bit-identical to inactive control
        let mut t_open = h06_acyclic_stack(1, [0.0, 1.0]);
        t_open.seam_zippers.insert(
            "s_extra_1".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.012,
            },
        );
        let mut t_inact = h06_acyclic_stack(1, [0.0, 1.0]);
        t_inact.inactive_seams.insert("s_extra_1".into());
        let g_open = t_open.compile().unwrap();
        let g_inact = t_inact.compile().unwrap();
        assert_eq!(g_open.seams.len(), 1);
        assert_eq!(g_open.seams[0].weld_pairs, None);
        assert!(g_open.extra_seam_exclusions.is_empty());
        assert_compiled_and_welded_bit_identical("h08a1", &t_open, &g_open, &t_inact, &g_inact);

        // H08a (2): open zipper on 100 um shifted cycle (NOT inactive) must still reject in compile & audit
        let mut t100_zip = b1_reproducer_template(100);
        t100_zip.seam_zippers.insert(
            "s_bh".into(),
            SeamZipper {
                closed: 0.0,
                width_m: 0.012,
            },
        );
        assert!(t100_zip.compile().is_err());
        assert!(
            !fashioncraft::garment::seam::audit::report(&t100_zip)
                .unwrap()
                .valid
        );

        // H08b: partial zipper closed: 0.35 on 3rd layer with reverse_b: true and 2-segment b_tail
        let mut base_8b = template_v1(
            vec![
                rect_panel("H", 0.15, 0.20, 2, 5, DVec3::new(0.0, 1.2, 0.0)),
                rect_panel("A", 0.15, 0.20, 2, 7, DVec3::new(0.0, 1.2, -0.005)),
                rect_panel("B1", 0.15, 0.10, 2, 3, DVec3::new(0.0, 1.2, 0.005)),
                rect_panel("B2", 0.15, 0.10, 2, 4, DVec3::new(0.0, 1.2, 0.006)),
            ],
            vec![
                make_seam(
                    "s_ha",
                    side_ref("H", Side::Right, [0.0, 1.0]),
                    side_ref("A", Side::Left, [0.0, 1.0]),
                    true,
                    false,
                ),
                SeamSpec {
                    id: "s_zip".into(),
                    a: side_ref("H", Side::Right, [0.0, 1.0]),
                    a_tail: vec![],
                    b: side_ref("B1", Side::Left, [0.0, 1.0]),
                    b_tail: vec![side_ref("B2", Side::Left, [0.0, 1.0])],
                    reverse_b: true,
                    notches: vec![],
                    stiffness: DEFAULT_SEAM_STIFFNESS,
                    allow_ease: false,
                },
            ],
        );
        base_8b.seam_zippers.insert(
            "s_zip".into(),
            SeamZipper {
                closed: 0.35,
                width_m: 0.012,
            },
        );
        for flip_ha in [false, true] {
            let mut t = base_8b.clone();
            if flip_ha {
                t.seams[0] = flip_seam_sides(&t.seams[0]);
            }
            let tag = format!("h08b_flip{flip_ha}");
            let g = t.compile().unwrap();
            let s_zip = g.seams.iter().find(|s| s.id == "s_zip").unwrap();
            assert!(
                s_zip.weld_pairs().is_empty(),
                "{tag}: s_zip must be unwelded"
            );
            let tris = front_triangles(&t, &g);
            let all = vec![true; g.panels.len()];
            let w = weld(&g, &tris, &all);
            assert_welded_2_manifold(&tag, &t, &g, &all, &w);
            let uses = edge_uses(&w, 0..g.panels.len());
            assert_stretch_completely_welded(
                &format!("{tag}_open_tail"),
                &g,
                &w,
                &uses,
                0,
                DVec2::new(0.15, 0.0),
                DVec2::new(0.15, 0.20),
                0.35,
                1.0,
                1,
                DVec2::new(0.0, 0.20),
                DVec2::new(0.0, 0.0),
                0.65,
                0.0,
            );
            // Extra exclusions must include (A, B2) and emit zero pairs touching B1.
            let has_a_b2 = g.extra_seam_exclusions.iter().any(|&[u, v]| {
                let pu = piece_of_vertex(&g, u);
                let pv = piece_of_vertex(&g, v);
                (pu == 1 && pv == 3) || (pv == 1 && pu == 3)
            });
            assert!(has_a_b2, "{tag}: missing (A, B2) exclusion");
            let touches_b1 = g
                .extra_seam_exclusions
                .iter()
                .any(|&[u, v]| piece_of_vertex(&g, u) == 2 || piece_of_vertex(&g, v) == 2);
            assert!(
                !touches_b1,
                "{tag}: extra exclusions must not touch open B1"
            );
        }

        // H08c: 4-layer 4 um shifted cycle where 4th seam is a partial zipper closed: 0.60
        let mut base_8c = b1_reproducer_template(4);
        base_8c.panels[3].pattern.height = 0.10;
        base_8c.seams[3].a.range = [0.0, 1.0];
        base_8c.seam_zippers.insert(
            "s_bt".into(),
            SeamZipper {
                closed: 0.60,
                width_m: 0.012,
            },
        );
        for mask in 0..16usize {
            let mut t = base_8c.clone();
            for (si, s) in t.seams.iter_mut().enumerate() {
                if (mask >> si) & 1 != 0 {
                    *s = flip_seam_sides(s);
                }
            }
            let g = t.compile().unwrap();
            for s in &g.seams {
                assert!(
                    s.weld_pairs().is_empty(),
                    "h08c_m{mask}: {} must have empty weld_pairs",
                    s.id
                );
            }
            let tris = front_triangles(&t, &g);
            let all = vec![true; g.panels.len()];
            let w = weld(&g, &tris, &all);
            assert_welded_2_manifold(&format!("h08c_m{mask}"), &t, &g, &all, &w);
        }
    }

    #[test]
    fn hostile_afix_h16_bit_identical_old_garments_and_working_stacks() {
        use fashioncraft::{
            fcraft,
            fitting::FittingProject,
            garment::presets::{self, GarmentKind},
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));

        // Part A: All old / 2-layer garments
        let mut old_targets: Vec<(String, GarmentTemplate)> =
            vec![("two_panel_demo".into(), GarmentTemplate::two_panel_demo())];
        for size in 0..=2u32 {
            old_targets.push((
                format!("preset_tshirt_{size}"),
                presets::basic(GarmentKind::Tshirt, size),
            ));
            old_targets.push((
                format!("preset_dress_{size}"),
                presets::basic(GarmentKind::Dress, size),
            ));
        }
        for name in [
            "two-panel",
            "local-ease",
            "tshirt",
            "dress",
            "curved-panels",
            "partial-chain",
        ] {
            let path = root.join(format!("examples/templates/{name}.json"));
            let t = GarmentTemplate::load(&path).unwrap();
            old_targets.push((format!("example_{name}"), t));
        }
        for entry in std::fs::read_dir(root.join("tests/fixtures/rewrite")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("json")
                && let Ok(t) = GarmentTemplate::load(&path)
                && t.compile().is_ok()
            {
                let label = path.file_stem().unwrap().to_string_lossy().into_owned();
                old_targets.push((format!("rewrite_{label}"), t));
            }
        }
        for dir_name in ["fashioncraft-0.2.8", "clothcraft-upstream"] {
            let dir = root.join(format!("tests/fixtures/legacy-projects/{dir_name}"));
            if dir.exists() {
                for entry in std::fs::read_dir(&dir).unwrap() {
                    let path = entry.unwrap().path();
                    let ext = path.extension().and_then(|e| e.to_str());
                    if matches!(ext, Some("json" | "clothcraft"))
                        && let Ok(proj) = FittingProject::load(&path)
                    {
                        let label = path.file_name().unwrap().to_string_lossy().into_owned();
                        old_targets.push((format!("legacy_{dir_name}_{label}"), proj.template));
                    }
                }
            }
        }

        // Synthetic 2-layer with abutting 1e-12, tears, partial zipper, fold, inactive seam
        {
            let mut syn = template_v1(
                vec![
                    rect_panel("P", 0.20, 0.20, 2, 4, DVec3::new(0.0, 1.2, 0.0)),
                    rect_panel("Q1", 0.20, 0.10, 2, 2, DVec3::new(0.0, 1.2, 0.005)),
                    rect_panel("Q2", 0.20, 0.10, 2, 2, DVec3::new(0.0, 1.2, 0.010)),
                    rect_panel("R", 0.20, 0.20, 2, 4, DVec3::new(0.0, 1.2, 0.015)),
                ],
                vec![
                    make_seam(
                        "s_lo",
                        side_ref("P", Side::Right, [0.0, 0.5]),
                        side_ref("Q1", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                    make_seam(
                        "s_hi",
                        side_ref("P", Side::Right, [0.5 - 1e-12, 1.0]),
                        side_ref("Q2", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                    make_seam(
                        "s_off",
                        side_ref("P", Side::Right, [0.0, 1.0]),
                        side_ref("R", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                ],
            );
            syn.inactive_seams.insert("s_off".into());
            syn.seam_tears.insert("s_lo".into(), vec![[0.2, 0.4]]);
            syn.seam_zippers.insert(
                "s_hi".into(),
                SeamZipper {
                    closed: 0.5,
                    width_m: 0.01,
                },
            );
            syn.seam_folds.insert(
                "s_lo".into(),
                fashioncraft::garment::template::SeamFold {
                    angle: 120.0,
                    strength: 2.0,
                },
            );
            old_targets.push(("synthetic_2layer_abutting_1e12".into(), syn));
        }

        let tmp = tempfile::tempdir().unwrap();
        for (label, t) in &old_targets {
            let g = t.compile().unwrap();
            assert!(g.junction_vertices.is_empty(), "{label}: junction_vertices");
            assert!(
                g.extra_seam_exclusions.is_empty(),
                "{label}: extra_seam_exclusions"
            );
            let mut direct: Vec<[usize; 2]> = g
                .seams
                .iter()
                .flat_map(|s| s.contact_exclusions())
                .filter(|&[a, b]| a != b)
                .collect();
            direct.sort_unstable();
            direct.dedup();
            assert_eq!(
                g.contact_exclusions().collect::<Vec<_>>(),
                direct,
                "{label}: contact_exclusions != direct"
            );
            for s in &g.seams {
                assert_eq!(
                    s.weld_pairs, None,
                    "{label}: {} weld_pairs must be None",
                    s.id
                );
            }
            // JSON round-trip bit-identity
            let t_json: GarmentTemplate =
                serde_json::from_str(&serde_json::to_string(t).unwrap()).unwrap();
            let g_json = t_json.compile().unwrap();
            assert_compiled_and_welded_bit_identical(
                &format!("{label}_json_rt"),
                t,
                &g,
                &t_json,
                &g_json,
            );
            // .fcraft round-trip bit-identity
            let mut proj = FittingProject::empty(mannequin());
            proj.template = t.clone();
            proj.state = None;
            let fc_path = tmp.path().join(format!("{label}.fcraft"));
            fcraft::save(&proj, &fc_path).unwrap();
            let opened = fcraft::open(&fc_path).unwrap();
            let g_fc = opened.project.template.compile().unwrap();
            assert_compiled_and_welded_bit_identical(
                &format!("{label}_fcraft_rt"),
                t,
                &g,
                &opened.project.template,
                &g_fc,
            );
        }

        // Adding a 3rd-layer seam in inactive_seams or closed=0.0 zipper on a 3-panel template
        // produces all 6 components bit-identical to the same 3-panel 2-layer baseline.
        {
            let mut base = GarmentTemplate::two_panel_demo();
            let mut p3 = base.panels[1].clone();
            p3.id = "third_layer".into();
            p3.name = "Third layer".into();
            p3.placement.translation.z += 0.01;
            base.panels.push(p3);
            let g_base = base.compile().unwrap();
            for as_zipper in [false, true] {
                let mut t3 = base.clone();
                let mut extra = t3.seams[0].clone();
                extra.id = "s_suppressed_3rd".into();
                extra.b.panel = "third_layer".into();
                t3.seams.push(extra);
                if as_zipper {
                    t3.seam_zippers.insert(
                        "s_suppressed_3rd".into(),
                        SeamZipper {
                            closed: 0.0,
                            width_m: 0.01,
                        },
                    );
                } else {
                    t3.inactive_seams.insert("s_suppressed_3rd".into());
                }
                let g3 = t3.compile().unwrap();
                assert_compiled_and_welded_bit_identical(
                    &format!("h16a_suppressed_zip{as_zipper}"),
                    &base,
                    &g_base,
                    &t3,
                    &g3,
                );
            }
        }

        // Part B: Every stack that welds correctly today (same-run reference control bit-identity)
        // Stack 1: Belt loop caught into [0.45, 0.50] of nonmatching 2-layer seam, ny = [40,5,3] & [4,5,3]
        for ny_h in [40usize, 4] {
            let panels = vec![
                rect_panel("front", 0.20, 0.40, 2, ny_h, DVec3::new(0.0, 1.2, 0.0)),
                rect_panel("back", 0.20, 0.40, 2, 5, DVec3::new(0.0, 1.2, -0.005)),
                rect_panel("belt_loop", 0.06, 0.02, 1, 3, DVec3::new(0.0, 1.2, 0.005)),
            ];
            let t_stack = template_v1(
                panels.clone(),
                vec![
                    make_seam(
                        "side",
                        side_ref("front", Side::Right, [0.0, 1.0]),
                        side_ref("back", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                    make_seam(
                        "loop_in",
                        side_ref("front", Side::Right, [0.45, 0.50]),
                        side_ref("belt_loop", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                ],
            );
            let t_ref = template_v1(
                panels,
                vec![
                    make_seam(
                        "side_lo",
                        side_ref("front", Side::Right, [0.0, 0.45]),
                        side_ref("back", Side::Left, [0.55, 1.0]),
                        true,
                        false,
                    ),
                    make_seam(
                        "side_hi",
                        side_ref("front", Side::Right, [0.50, 1.0]),
                        side_ref("back", Side::Left, [0.0, 0.50]),
                        true,
                        false,
                    ),
                ],
            );
            let g_stack = t_stack.compile().unwrap();
            let g_ref = t_ref.compile().unwrap();
            assert_eq!(g_stack.mesh.uv, g_ref.mesh.uv);
            assert_eq!(g_stack.junction_vertices, g_ref.junction_vertices);
            let all = vec![true; 3];
            let w_stack = weld(&g_stack, &front_triangles(&t_stack, &g_stack), &all);
            let w_ref = weld(&g_ref, &front_triangles(&t_ref, &g_ref), &all);
            assert_welded_eq_tol(
                &format!("h16b_stack1_ny{ny_h}"),
                &w_stack,
                &w_ref,
                &g_stack.initial_state.x,
                &g_ref.initial_state.x,
                1e-13,
            );
        }

        // Stack 2 & 3: Full-tear [0, 1] and half-tear [0, 0.5] 3rd-layer belt loop
        {
            let panels = vec![
                rect_panel("front", 0.20, 0.40, 2, 5, DVec3::new(0.0, 1.2, 0.0)),
                rect_panel("back", 0.20, 0.40, 2, 7, DVec3::new(0.0, 1.2, -0.005)),
                rect_panel("belt_loop", 0.06, 0.02, 1, 3, DVec3::new(0.0, 1.2, 0.005)),
            ];
            let base_bl = template_v1(
                panels.clone(),
                vec![
                    make_seam(
                        "side",
                        side_ref("front", Side::Right, [0.0, 1.0]),
                        side_ref("back", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                    make_seam(
                        "loop_in",
                        side_ref("front", Side::Right, [0.45, 0.50]),
                        side_ref("belt_loop", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                ],
            );
            // Stack 2: full tear vs inactive
            let mut t_full = base_bl.clone();
            t_full.seam_tears.insert("loop_in".into(), vec![[0.0, 1.0]]);
            let mut t_inact = base_bl.clone();
            t_inact.inactive_seams.insert("loop_in".into());
            let g_full = t_full.compile().unwrap();
            let g_inact = t_inact.compile().unwrap();
            let all = vec![true; 3];
            let w_full = weld(&g_full, &front_triangles(&t_full, &g_full), &all);
            let w_inact = weld(&g_inact, &front_triangles(&t_inact, &g_inact), &all);
            assert_welded_eq_bits(
                "h16b_stack2_full_tear",
                &w_full,
                &w_inact,
                &g_full.initial_state.x,
                &g_inact.initial_state.x,
            );
            assert_eq!(
                export_all_welded_formats(&t_full, &g_full, &w_full),
                export_all_welded_formats(&t_inact, &g_inact, &w_inact),
                "h16b_stack2_exports"
            );

            // Stack 3: half tear [0, 0.5] vs 2-layer ref [0, 0.475] + [0.50, 1.0]
            let mut t_half = base_bl.clone();
            t_half.seam_tears.insert("loop_in".into(), vec![[0.0, 0.5]]);
            let t_half_ref = template_v1(
                panels,
                vec![
                    make_seam(
                        "side_lo",
                        side_ref("front", Side::Right, [0.0, 0.475]),
                        side_ref("back", Side::Left, [0.525, 1.0]),
                        true,
                        false,
                    ),
                    make_seam(
                        "side_hi",
                        side_ref("front", Side::Right, [0.50, 1.0]),
                        side_ref("back", Side::Left, [0.0, 0.50]),
                        true,
                        false,
                    ),
                ],
            );
            let g_half = t_half.compile().unwrap();
            let g_half_ref = t_half_ref.compile().unwrap();
            let w_half = weld(&g_half, &front_triangles(&t_half, &g_half), &all);
            let w_half_ref = weld(
                &g_half_ref,
                &front_triangles(&t_half_ref, &g_half_ref),
                &all,
            );
            assert_welded_eq_tol(
                "h16b_stack3_half_tear",
                &w_half,
                &w_half_ref,
                &g_half.initial_state.x,
                &g_half_ref.initial_state.x,
                1e-13,
            );
        }

        // Stack 4: Staggered 3-layer [0, 0.70] + [0.30, 1.0] with 10% ease and notch [0.50, 0.55]
        {
            let panels = vec![
                rect_panel("H", 0.15, 0.20, 2, 4, DVec3::new(0.0, 1.2, 0.0)),
                rect_panel("A", 0.15, 0.14, 2, 3, DVec3::new(0.0, 1.2, -0.005)),
                rect_panel("B", 0.15, 0.154, 2, 3, DVec3::new(0.0, 1.2, 0.005)),
            ];
            let mut s_hb = make_seam(
                "s_hb",
                side_ref("H", Side::Right, [0.30, 1.0]),
                side_ref("B", Side::Left, [0.0, 1.0]),
                true,
                true,
            );
            s_hb.notches = vec![[0.50, 0.55]];
            let t_stag = template_v1(
                panels.clone(),
                vec![
                    make_seam(
                        "s_ha",
                        side_ref("H", Side::Right, [0.0, 0.70]),
                        side_ref("A", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                    s_hb,
                ],
            );
            // On s_hb, H[0.30, 1.0] has span 0.70; H = 0.70 is s_A = (0.70 - 0.30) / 0.70 = 4/7 > 0.50.
            // With notch [0.50, 0.55], t_B(4/7) = 0.55 + ((4/7 - 0.50) / 0.50) * 0.45.
            // Because reverse_b = true, s_A in [4/7, 1.0] maps to B.Left[0.0, 1.0 - t_B(4/7)].
            let s_cut = (0.70 - 0.30) / 0.70;
            let t_b_cut = 0.55 + ((s_cut - 0.50) / 0.50) * 0.45;
            let t_stag_ref = template_v1(
                panels,
                vec![
                    make_seam(
                        "s_ha_2",
                        side_ref("H", Side::Right, [0.0, 0.30]),
                        side_ref("A", Side::Left, [1.0 - 3.0 / 7.0, 1.0]),
                        true,
                        false,
                    ),
                    make_seam(
                        "s_hb_2",
                        side_ref("H", Side::Right, [0.70, 1.0]),
                        side_ref("B", Side::Left, [0.0, 1.0 - t_b_cut]),
                        true,
                        true,
                    ),
                ],
            );
            let g_stag = t_stag.compile().unwrap();
            let g_ref = t_stag_ref.compile().unwrap();
            let all = vec![true; 3];
            let w_stag = weld(&g_stag, &front_triangles(&t_stag, &g_stag), &all);
            let w_ref = weld(&g_ref, &front_triangles(&t_stag_ref, &g_ref), &all);
            assert_welded_eq_tol(
                "h16b_stack4_staggered",
                &w_stag,
                &w_ref,
                &g_stag.initial_state.x,
                &g_ref.initial_state.x,
                1e-13,
            );
        }

        // Stack 5: Full-length 3-layer star, unshifted 0 um 3-cycle, and 8-layer chain
        {
            let star = h06_acyclic_stack(1, [0.0, 1.0]);
            let mut cyc0 = b1_reproducer_template(4);
            cyc0.panels.pop(); // H, A, B
            cyc0.seams.pop(); // s_ha, s_ab, s_bh
            cyc0.seams[2].a.range = [0.0, 1.0];
            cyc0.seams[2].b.range = [0.0, 1.0];
            let mut chain8_panels = Vec::new();
            let mut chain8_seams = Vec::new();
            for i in 0..8usize {
                chain8_panels.push(rect_panel(
                    &format!("L{i}"),
                    0.10,
                    0.10,
                    1,
                    2 + (i % 3),
                    DVec3::new(0.0, 1.2, 0.005 * i as f64),
                ));
                if i > 0 {
                    chain8_seams.push(make_seam(
                        &format!("s_{i}"),
                        side_ref(&format!("L{}", i - 1), Side::Right, [0.0, 1.0]),
                        side_ref(&format!("L{i}"), Side::Right, [0.0, 1.0]),
                        false,
                        false,
                    ));
                }
            }
            let chain8 = template_v1(chain8_panels, chain8_seams);
            for (tag, t) in [("star", star), ("cyc0", cyc0), ("chain8", chain8)] {
                let g = t.compile().unwrap();
                for s in &g.seams {
                    assert_eq!(s.weld_pairs, Some(vec![]), "h16b_stack5_{tag}: {}", s.id);
                }
                let tris = front_triangles(&t, &g);
                let all = vec![true; g.panels.len()];
                let w = weld(&g, &tris, &all);
                let none = Welded::none(&g, &tris);
                assert_welded_eq_bits(
                    &format!("h16b_stack5_{tag}"),
                    &w,
                    &none,
                    &g.initial_state.x,
                    &g.initial_state.x,
                );
            }
        }

        // Stack 6: M:N 2:2 chain joint at s = 0.5 with 3rd layer on [0.0, 0.5]
        {
            let panels = vec![
                rect_panel("A1", 0.10, 0.10, 1, 2, DVec3::new(0.0, 1.2, 0.0)),
                rect_panel("A2", 0.10, 0.10, 1, 3, DVec3::new(0.0, 1.2, 0.001)),
                rect_panel("B1", 0.10, 0.10, 1, 4, DVec3::new(0.0, 1.2, -0.005)),
                rect_panel("B2", 0.10, 0.10, 1, 5, DVec3::new(0.0, 1.2, -0.006)),
                rect_panel("C1", 0.10, 0.10, 1, 2, DVec3::new(0.0, 1.2, 0.006)),
            ];
            let t_mn = template_v1(
                panels.clone(),
                vec![
                    SeamSpec {
                        id: "chain".into(),
                        a: side_ref("A1", Side::Right, [0.0, 1.0]),
                        a_tail: vec![side_ref("A2", Side::Right, [0.0, 1.0])],
                        b: side_ref("B1", Side::Left, [0.0, 1.0]),
                        b_tail: vec![side_ref("B2", Side::Left, [0.0, 1.0])],
                        reverse_b: false,
                        notches: vec![],
                        stiffness: DEFAULT_SEAM_STIFFNESS,
                        allow_ease: false,
                    },
                    make_seam(
                        "s_c1",
                        side_ref("A1", Side::Right, [0.0, 1.0]),
                        side_ref("C1", Side::Left, [0.0, 1.0]),
                        true,
                        false,
                    ),
                ],
            );
            let t_mn_ref = template_v1(
                panels,
                vec![make_seam(
                    "tail_only",
                    side_ref("A2", Side::Right, [0.0, 1.0]),
                    side_ref("B2", Side::Left, [0.0, 1.0]),
                    false,
                    false,
                )],
            );
            let g_mn = t_mn.compile().unwrap();
            let g_mn_ref = t_mn_ref.compile().unwrap();
            let all = vec![true; 5];
            let w_mn = weld(&g_mn, &front_triangles(&t_mn, &g_mn), &all);
            let w_mn_ref = weld(&g_mn_ref, &front_triangles(&t_mn_ref, &g_mn_ref), &all);
            assert_welded_eq_tol(
                "h16b_stack6_mn_joint",
                &w_mn,
                &w_mn_ref,
                &g_mn.initial_state.x,
                &g_mn_ref.initial_state.x,
                1e-13,
            );
        }
    }
}

mod track_a_fix2_weld_equiv {
    use fashioncraft::{
        garment::{
            CompiledGarment,
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
            template::{GarmentTemplate, SeamZipper},
        },
        gltf_export::front_triangles,
        weld::{Welded, weld},
    };
    use std::collections::{BTreeSet, HashMap};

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
                p.pattern.width = 0.2;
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
            allow_ease: false,
        }
    }

    fn flip_seam_sides(spec: &SeamSpec) -> SeamSpec {
        let mut s = spec.clone();
        std::mem::swap(&mut s.a, &mut s.b);
        std::mem::swap(&mut s.a_tail, &mut s.b_tail);
        if !s.reverse_b {
            for n in &mut s.notches {
                n.swap(0, 1);
            }
        } else {
            s.notches = s
                .notches
                .iter()
                .rev()
                .map(|&[na, nb]| [1.0 - nb, 1.0 - na])
                .collect();
        }
        s
    }

    fn open_boundary_max_degree(w: &Welded) -> usize {
        let mut uses: HashMap<(usize, usize), usize> = HashMap::new();
        for list in &w.triangles {
            for t in list {
                for i in 0..3 {
                    let (a, b) = (w.group[t[i]], w.group[t[(i + 1) % 3]]);
                    *uses.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
        }
        let mut deg: HashMap<usize, usize> = HashMap::new();
        for ((a, b), u) in uses {
            if u == 1 {
                *deg.entry(a).or_default() += 1;
                *deg.entry(b).or_default() += 1;
            }
        }
        deg.values().copied().max().unwrap_or(0)
    }

    fn weld_all(t: &GarmentTemplate) -> (CompiledGarment, Welded) {
        let g = t.compile().expect("template must compile");
        let tris = front_triangles(t, &g);
        let pieces = vec![true; g.panels.len()];
        let w = weld(&g, &tris, &pieces);
        (g, w)
    }

    fn top_vertex(g: &CompiledGarment, panel_id: &str, u_target: f64) -> usize {
        let pr = g.panels.iter().find(|p| p.id == panel_id).unwrap();
        pr.vertices
            .clone()
            .find(|&v| (g.mesh.uv[v].y).abs() < 1e-9 && (g.mesh.uv[v].x - u_target).abs() < 1e-9)
            .expect("top vertex not found")
    }

    fn permutations(n: usize) -> Vec<Vec<usize>> {
        fn rec(cur: &mut Vec<usize>, used: &mut Vec<bool>, out: &mut Vec<Vec<usize>>) {
            if cur.len() == used.len() {
                out.push(cur.clone());
                return;
            }
            for i in 0..used.len() {
                if !used[i] {
                    used[i] = true;
                    cur.push(i);
                    rec(cur, used, out);
                    cur.pop();
                    used[i] = false;
                }
            }
        }
        let mut out = Vec::new();
        rec(&mut Vec::new(), &mut vec![false; n], &mut out);
        out
    }

    #[test]
    fn fix2_h23_split_seam_with_tear_and_two_layer_tear_controls() {
        // H23a: 3-layer whole vs split at 0.5 with tear [0.75, 1.0] / local [0.5, 1.0]
        {
            let mut t_whole = base(3, 4);
            t_whole.seams = vec![
                seam("s_ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![]),
                seam("s_hb", r(0, [0.0, 0.25]), r(2, [0.0, 0.25]), vec![]),
            ];
            t_whole.seam_tears.insert("s_ha".into(), vec![[0.75, 1.0]]);

            let mut t_split = base(3, 4);
            t_split.seams = vec![
                seam("s_ha1", r(0, [0.0, 0.5]), r(1, [0.0, 0.5]), vec![]),
                seam("s_ha2", r(0, [0.5, 1.0]), r(1, [0.5, 1.0]), vec![]),
                seam("s_hb", r(0, [0.0, 0.25]), r(2, [0.0, 0.25]), vec![]),
            ];
            t_split.seam_tears.insert("s_ha2".into(), vec![[0.5, 1.0]]);

            let (_, w_whole) = weld_all(&t_whole);
            let (g_split, w_split) = weld_all(&t_split);
            assert_eq!(w_whole.groups, 27, "H23a whole groups");
            assert_eq!(
                w_split.groups, w_whole.groups,
                "H23a split must match whole groups (must not weld across tear at 1.0)"
            );
            let h1 = top_vertex(&g_split, "P0", 0.20);
            let a1 = top_vertex(&g_split, "P1", 0.20);
            assert_ne!(
                w_split.group[h1], w_split.group[a1],
                "H23a torn endpoint at 1.0 must stay open"
            );
            assert!(open_boundary_max_degree(&w_whole) <= 2);
            assert!(open_boundary_max_degree(&w_split) <= 2);
        }

        // H23b: 2-layer 1-edge tear [0.75, 1.0] and mirror [0.0, 0.25]
        for (label, tear, open_u) in [
            ("H23b_right", [0.75, 1.0], 0.20),
            ("H23b_left", [0.0, 0.25], 0.0),
        ] {
            let mut t = base(2, 4);
            t.seams = vec![seam("s_ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![])];
            t.seam_tears.insert("s_ha".into(), vec![tear]);
            let (g, w) = weld_all(&t);
            assert_eq!(
                w.groups, 16,
                "{label}: groups must leave torn endpoint open"
            );
            let hv = top_vertex(&g, "P0", open_u);
            let av = top_vertex(&g, "P1", open_u);
            assert_ne!(
                w.group[hv], w.group[av],
                "{label}: torn corner must stay open"
            );
            assert!(open_boundary_max_degree(&w) <= 2, "{label}: manifold check");
        }

        // H23c: 2-layer 2-edge tear [0.5, 1.0] (must not create degree-4 bow-tie pinch)
        {
            let mut t = base(2, 4);
            t.seams = vec![seam("s_ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![])];
            t.seam_tears.insert("s_ha".into(), vec![[0.5, 1.0]]);
            let (g, w) = weld_all(&t);
            assert_eq!(w.groups, 17, "H23c groups");
            let hv = top_vertex(&g, "P0", 0.20);
            let av = top_vertex(&g, "P1", 0.20);
            assert_ne!(w.group[hv], w.group[av]);
            assert_eq!(
                open_boundary_max_degree(&w),
                2,
                "H23c must not create degree-4 bow-tie pinch"
            );
        }
    }

    #[test]
    fn fix2_h24_split_seam_zipper_tear_reverse_b_and_mn_torn_leaf() {
        // H24a: Partial zipper + abutting tear
        {
            let mut t_whole = base(3, 4);
            t_whole.seams = vec![
                seam("s_ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![]),
                seam("s_hb", r(0, [0.0, 0.25]), r(2, [0.0, 0.25]), vec![]),
            ];
            t_whole.seam_zippers.insert(
                "s_ha".into(),
                SeamZipper {
                    closed: 0.75,
                    width_m: 0.01,
                },
            );
            t_whole.seam_tears.insert("s_ha".into(), vec![[0.5, 0.75]]);

            let mut t_split = base(3, 4);
            t_split.seams = vec![
                seam("s_ha1", r(0, [0.0, 0.5]), r(1, [0.0, 0.5]), vec![]),
                seam("s_ha2", r(0, [0.5, 1.0]), r(1, [0.5, 1.0]), vec![]),
                seam("s_hb", r(0, [0.0, 0.25]), r(2, [0.0, 0.25]), vec![]),
            ];
            t_split.seam_zippers.insert(
                "s_ha2".into(),
                SeamZipper {
                    closed: 0.5,
                    width_m: 0.01,
                },
            );
            t_split.seam_tears.insert("s_ha2".into(), vec![[0.0, 0.5]]);

            let (_, w_whole) = weld_all(&t_whole);
            let (_, w_split) = weld_all(&t_split);
            assert_eq!(w_whole.groups, 28, "H24a whole groups");
            assert_eq!(w_split.groups, 28, "H24a split groups must match whole");
            assert!(open_boundary_max_degree(&w_split) <= 2);
        }

        // H24b: reverse_b = true
        {
            let mut t_whole = base(3, 4);
            let mut s_ha = seam("s_ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![]);
            s_ha.reverse_b = true;
            t_whole.seams = vec![
                s_ha,
                seam("s_hb", r(0, [0.0, 0.25]), r(2, [0.0, 0.25]), vec![]),
            ];
            t_whole.seam_tears.insert("s_ha".into(), vec![[0.75, 1.0]]);

            let mut t_split = base(3, 4);
            let mut s_ha1 = seam("s_ha1", r(0, [0.0, 0.5]), r(1, [0.5, 1.0]), vec![]);
            s_ha1.reverse_b = true;
            let mut s_ha2 = seam("s_ha2", r(0, [0.5, 1.0]), r(1, [0.0, 0.5]), vec![]);
            s_ha2.reverse_b = true;
            t_split.seams = vec![
                s_ha1,
                s_ha2,
                seam("s_hb", r(0, [0.0, 0.25]), r(2, [0.0, 0.25]), vec![]),
            ];
            t_split.seam_tears.insert("s_ha2".into(), vec![[0.5, 1.0]]);

            let (_, w_whole) = weld_all(&t_whole);
            let (_, w_split) = weld_all(&t_split);
            assert_eq!(w_whole.groups, 27, "H24b whole groups");
            assert_eq!(w_split.groups, 27, "H24b split groups must match whole");
            assert!(open_boundary_max_degree(&w_split) <= 2);
        }

        // H24c: 3-layer stack on 2nd half [0.5, 0.75] control
        {
            let mut t_whole = base(3, 4);
            t_whole.seams = vec![
                seam("s_ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![]),
                seam("s_hb", r(0, [0.5, 0.75]), r(2, [0.5, 0.75]), vec![]),
            ];
            t_whole.seam_tears.insert("s_ha".into(), vec![[0.75, 1.0]]);

            let mut t_split = base(3, 4);
            t_split.seams = vec![
                seam("s_ha1", r(0, [0.0, 0.5]), r(1, [0.0, 0.5]), vec![]),
                seam("s_ha2", r(0, [0.5, 1.0]), r(1, [0.5, 1.0]), vec![]),
                seam("s_hb", r(0, [0.5, 0.75]), r(2, [0.5, 0.75]), vec![]),
            ];
            t_split.seam_tears.insert("s_ha2".into(), vec![[0.5, 1.0]]);

            let (_, w_whole) = weld_all(&t_whole);
            let (_, w_split) = weld_all(&t_split);
            assert_eq!(w_whole.groups, 27);
            assert_eq!(w_split.groups, 27);
            assert!(open_boundary_max_degree(&w_split) <= 2);
        }

        // H24d: M:N b_tail chain [P1, P2] torn on [0.5, 1.0] so P2 is 100% torn
        {
            let mut t = base(3, 2);
            t.panels[0].pattern.width = 0.20;
            t.panels[1].pattern.width = 0.10;
            t.panels[2].pattern.width = 0.10;
            let mut s_mn = seam("s_mn", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![]);
            s_mn.b_tail = vec![r(2, [0.0, 1.0])];
            t.seams = vec![s_mn];
            t.seam_tears.insert("s_mn".into(), vec![[0.5, 1.0]]);

            let (g, w) = weld_all(&t);
            let p0_groups: BTreeSet<usize> =
                g.panels[0].vertices.clone().map(|v| w.group[v]).collect();
            let p2_pinched = g.panels[2]
                .vertices
                .clone()
                .any(|v| p0_groups.contains(&w.group[v]));
            assert!(
                !p2_pinched,
                "H24d: 100%-torn P2 must share zero weld groups with P0"
            );
            assert_eq!(open_boundary_max_degree(&w), 2);
        }
    }

    #[test]
    fn fix2_h25_seam_order_panel_order_and_flip_invariance_within_snap() {
        for with_z in [false, true] {
            let n = if with_z { 4 } else { 3 };
            let mut t0 = base(n, 1);
            t0.panels[0].id = "H".into();
            t0.panels[0].pattern.width = 0.20;
            t0.panels[0].pattern.nx = 1;
            t0.panels[1].id = "X".into();
            t0.panels[1].pattern.width = 0.10;
            t0.panels[1].pattern.nx = 1;
            t0.panels[2].id = "Y".into();
            t0.panels[2].pattern.width = 0.20;
            t0.panels[2].pattern.nx = 4;
            if with_z {
                t0.panels[3].id = "Z".into();
                t0.panels[3].pattern.width = 0.05;
                t0.panels[3].pattern.nx = 1;
            }
            let pref = |id: &str, range: [f64; 2]| BoundaryRef {
                panel: id.into(),
                side: Side::Top,
                edge: None,
                range,
                reversed: false,
            };
            let mut s_hy = seam(
                "s_hy",
                pref("H", [0.50000075, 1.0]),
                pref("Y", [0.0, 1.0]),
                vec![[0.0000015, 0.25]],
            );
            s_hy.allow_ease = true;
            let mut base_seams = vec![
                seam("s_hx", pref("H", [0.0, 0.5]), pref("X", [0.0, 1.0]), vec![]),
                s_hy,
            ];
            if with_z {
                base_seams.push(seam(
                    "s_hz",
                    pref("H", [0.0, 0.25]),
                    pref("Z", [0.0, 1.0]),
                    vec![],
                ));
            }

            let panel_perms = permutations(n);
            let seam_perms = permutations(base_seams.len());
            let mut signatures: BTreeSet<(usize, usize, usize, usize)> = BTreeSet::new();

            for pp in &panel_perms {
                for sp in &seam_perms {
                    for mask in 0..(1usize << base_seams.len()) {
                        let mut tv = t0.clone();
                        tv.panels = pp.iter().map(|&i| t0.panels[i].clone()).collect();
                        tv.seams = sp
                            .iter()
                            .enumerate()
                            .map(|(bit, &si)| {
                                let s = &base_seams[si];
                                if (mask & (1 << bit)) != 0 {
                                    flip_seam_sides(s)
                                } else {
                                    s.clone()
                                }
                            })
                            .collect();
                        let (g, w) = weld_all(&tv);
                        let y_idx = g.panels.iter().position(|p| p.id == "Y").unwrap();
                        let y_tris = w.triangles[y_idx].len();
                        let total_tris: usize = w.triangles.iter().map(|l| l.len()).sum();
                        assert_eq!(
                            y_tris, 8,
                            "H25(with_z={with_z}): Y must never lose a triangle across seam/panel orders"
                        );
                        assert!(open_boundary_max_degree(&w) <= 2);
                        signatures.insert((w.added.len(), w.groups, total_tris, y_tris));
                    }
                }
            }
            assert_eq!(
                signatures.len(),
                1,
                "H25(with_z={with_z}): expected 1 canonical topology across all permutations, got {signatures:?}"
            );
        }
    }

    #[test]
    fn fix2_h26_multihop_snap_chain_invariant_across_all_seam_orders() {
        let mut t0 = base(4, 1);
        t0.panels[3].pattern.nx = 4;
        let base_seams = [
            {
                let mut s = seam("s1", r(0, [0.0, 0.5000000]), r(1, [0.0, 1.0]), vec![]);
                s.allow_ease = true;
                s
            },
            {
                let mut s = seam("s2", r(0, [0.5000007, 0.5000014]), r(2, [0.0, 1.0]), vec![]);
                s.allow_ease = true;
                s
            },
            {
                let mut s = seam("s3", r(0, [0.5000021, 1.0]), r(3, [0.0, 1.0]), vec![]);
                s.allow_ease = true;
                s
            },
        ];
        let mut signatures: BTreeSet<(usize, usize, usize)> = BTreeSet::new();
        for sp in permutations(3) {
            for mask in 0..8usize {
                let mut tv = t0.clone();
                tv.seams = sp
                    .iter()
                    .enumerate()
                    .map(|(bit, &si)| {
                        let s = &base_seams[si];
                        if (mask & (1 << bit)) != 0 {
                            flip_seam_sides(s)
                        } else {
                            s.clone()
                        }
                    })
                    .collect();
                let (_, w) = weld_all(&tv);
                let total_tris: usize = w.triangles.iter().map(|l| l.len()).sum();
                assert!(open_boundary_max_degree(&w) <= 2);
                signatures.insert((w.added.len(), w.groups, total_tris));
            }
        }
        assert_eq!(
            signatures.len(),
            1,
            "H26: expected 1 identical topology across all 48 orders/flips, got {signatures:?}"
        );
    }

    #[test]
    fn fix2_h27_control_guard_two_panel_demo_and_belt_loop() {
        let t = GarmentTemplate::two_panel_demo();
        let (_, w) = weld_all(&t);
        assert_eq!(w.groups, 58);
        assert_eq!(open_boundary_max_degree(&w), 2);

        let mut t_bl = base(3, 4);
        t_bl.seams = vec![
            seam("s_ha", r(0, [0.0, 1.0]), r(1, [0.0, 1.0]), vec![]),
            seam("s_hb", r(0, [0.25, 0.75]), r(2, [0.25, 0.75]), vec![]),
        ];
        let (_, w_bl) = weld_all(&t_bl);
        assert_eq!(open_boundary_max_degree(&w_bl), 2);
    }
}
