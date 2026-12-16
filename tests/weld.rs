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
}
