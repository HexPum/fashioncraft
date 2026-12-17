//! Regression and hostile tests for v0.2.9 Track B fix5 (B1, B2, M1-M3, L1-L3).

use fashioncraft::authoring::{self, Command};
use fashioncraft::garment::{
    meshing::{self, MeshingSettings},
    polygon::PolygonPattern,
    template::GarmentTemplate,
};
use fashioncraft::model::Material;
use glam::DVec2;
use std::collections::BTreeMap;

#[test]
fn fix5_b1_outer_contour_constraint_never_panics_and_names_edges() {
    // Exact Review B1 reproducer: reflex corner 3 sits ~1e-17 m inside edge_1;
    // subdividing edge_1 shifts a sub-chord across corner 3 and previously panicked in
    // Spade's raw `cdt.add_constraint` inside `triangulate_domain_legacy`.
    let poly = PolygonPattern {
        points: vec![
            DVec2::new(0.0, 0.14355206550299476),
            DVec2::new(0.2759792482308145, 0.0),
            DVec2::new(0.38, 0.24083910468759537),
            DVec2::new(0.1719463343254429, 0.05411327035328827),
            DVec2::new(0.08281992656399795, 0.28882613912869864),
        ],
        edges: vec![
            "edge_1".into(),
            "edge_2".into(),
            "edge_3".into(),
            "edge_4".into(),
            "edge_5".into(),
        ],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m: 0.025,
            anisotropy: 1.0,
            axis_degrees: 0.0,
            min_angle_degrees: 25.0,
            max_vertices: 20_000,
            quads: false,
            refine: vec![],
        }),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: BTreeMap::new(),
    };
    let mat = Material::default();

    // 1. PolygonPattern::build must not panic; if unmeshable it must return Err naming outer edges.
    match poly.build(&mat) {
        Ok(built) => {
            assert!(!built.mesh.triangles.is_empty());
            let x: Vec<glam::DVec3> = built.mesh.uv.iter().map(|p| p.extend(0.0)).collect();
            let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
            fashioncraft::ogc::OgcWorld::new(&x, tris, x.len(), std::iter::empty::<[usize; 2]>())
                .expect("B1 fallback mesh must be OGC-valid");
        }
        Err(msg) => {
            assert!(
                msg.contains("'edge_1'") && (msg.contains("'edge_3'") || msg.contains("'edge_4'")),
                "B1 PolygonPattern::build error must name both conflicting outer edges, got: {msg}"
            );
            assert!(
                !msg.contains("@part_"),
                "B1 error must not leak internal @part_ labels, got: {msg}"
            );
        }
    }

    // 2. Direct meshing::triangulate must not panic either.
    let settings = poly.meshing_settings();
    match meshing::triangulate(&poly.points, &poly.edges, &settings) {
        Ok(contour) => {
            assert!(!contour.faces.is_empty());
        }
        Err(msg) => {
            assert!(
                msg.contains("edge_1") || msg.contains("edge_3") || msg.contains("edge_4"),
                "B1 meshing::triangulate error must name conflicting outer edges, got: {msg}"
            );
        }
    }

    // 3. GarmentTemplate::compile and authoring::apply(Command::Polygon) must not panic.
    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();
    match authoring::apply(
        &t,
        Command::Polygon {
            points: poly.points.clone(),
            tangents: vec![],
            meshing: settings.clone(),
            fabric,
            replace: false,
        },
    ) {
        Ok(ed) => {
            assert!(!ed.garment.mesh.triangles.is_empty());
        }
        Err(msg) => {
            assert!(
                msg.contains("edge_"),
                "B1 authoring::apply(Command::Polygon) error must name edges, got: {msg}"
            );
        }
    }

    // 4. Same contour with a disjoint interior line (enters LegacyDisjoint path, not boundary-only).
    let mut poly_with_line = poly.clone();
    poly_with_line
        .lines
        .push(fashioncraft::garment::domain::InternalLine {
            id: "L_inner".into(),
            points: vec![DVec2::new(0.05, 0.14), DVec2::new(0.09, 0.18)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        });
    match poly_with_line.build(&mat) {
        Ok(built) => {
            assert!(!built.mesh.triangles.is_empty());
        }
        Err(msg) => {
            assert!(
                msg.contains("edge_1") || msg.contains("edge_3") || msg.contains("edge_4"),
                "B1 LegacyDisjoint error must name conflicting outer edges, got: {msg}"
            );
            assert!(
                !msg.contains("@part_"),
                "B1 LegacyDisjoint error must not leak @part_, got: {msg}"
            );
        }
    }
}

mod b2_helpers {
    use fashioncraft::garment::{
        curves,
        domain::{Hole, InternalLine},
        meshing::MeshingSettings,
        polygon::{MeshedPolygon, PolygonPattern},
        shapes::{self, MirrorAxis},
    };
    use fashioncraft::model::Material;
    use glam::DVec2;
    use std::collections::{BTreeMap, BTreeSet};

    pub fn rect(w: f64, h: f64, lines: Vec<InternalLine>) -> PolygonPattern {
        PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(w, 0.0),
                DVec2::new(w, h),
                DVec2::new(0.0, h),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            }),
            curves: BTreeMap::new(),
            holes: vec![],
            lines,
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        }
    }

    pub fn curved_top(w: f64, h: f64, lines: Vec<InternalLine>) -> PolygonPattern {
        let mut p = rect(w, h, lines);
        p.curves.insert(
            "top".into(),
            [DVec2::new(0.268, 0.345), DVec2::new(0.132, 0.345)],
        );
        p
    }

    pub fn cw_hole(name_prefix: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> Hole {
        Hole {
            points: vec![
                DVec2::new(x0, y0),
                DVec2::new(x0, y1),
                DVec2::new(x1, y1),
                DVec2::new(x1, y0),
            ],
            edges: (0..4).map(|i| format!("{name_prefix}_{i}")).collect(),
        }
    }

    pub fn sline(id: &str, pts: Vec<DVec2>) -> InternalLine {
        let n = pts.len();
        InternalLine {
            id: id.into(),
            points: pts,
            tangents: vec![DVec2::ZERO; n],
            closed: false,
            group: None,
        }
    }

    pub fn closed_line(id: &str, pts: Vec<DVec2>) -> InternalLine {
        let n = pts.len();
        InternalLine {
            id: id.into(),
            points: pts,
            tangents: vec![DVec2::ZERO; n],
            closed: true,
            group: None,
        }
    }

    pub fn reverse_line(l: &InternalLine) -> InternalLine {
        let n = l.points.len();
        if l.closed {
            let points = (0..n).map(|k| l.points[(n - k) % n]).collect();
            let tangents = (0..n).map(|k| -l.tangents[(n - k) % n]).collect();
            InternalLine {
                id: l.id.clone(),
                points,
                tangents,
                closed: true,
                group: l.group.clone(),
            }
        } else {
            let mut points = l.points.clone();
            points.reverse();
            let tangents: Vec<DVec2> = l.tangents.iter().rev().map(|t| -*t).collect();
            InternalLine {
                id: l.id.clone(),
                points,
                tangents,
                closed: false,
                group: l.group.clone(),
            }
        }
    }

    fn canonical_bits(x: f64) -> u64 {
        if x == 0.0 {
            0.0f64.to_bits()
        } else {
            x.to_bits()
        }
    }

    type CanonicalMesh = (
        Vec<(u64, u64)>,
        Vec<[usize; 3]>,
        BTreeSet<usize>,
        BTreeMap<String, Vec<usize>>,
    );

    fn canonicalize_built(
        built: &MeshedPolygon,
        reversed_lines: &BTreeSet<String>,
    ) -> CanonicalMesh {
        let uv: Vec<(u64, u64)> = built
            .mesh
            .uv
            .iter()
            .map(|p| (canonical_bits(p.x), canonical_bits(p.y)))
            .collect();
        let tris: Vec<[usize; 3]> = built.mesh.triangles.iter().map(|t| t.vertices).collect();
        let mut bounds = BTreeMap::new();
        for (k, v) in &built.boundaries {
            let mut chain = v.clone();
            if reversed_lines.contains(k) {
                chain.reverse();
            }
            bounds.insert(k.clone(), chain);
        }
        (uv, tris, built.junction_vertices.clone(), bounds)
    }

    fn next_perm(a: &mut [usize]) -> bool {
        let n = a.len();
        if n < 2 {
            return false;
        }
        let mut i = n - 2;
        while a[i] >= a[i + 1] {
            if i == 0 {
                return false;
            }
            i -= 1;
        }
        let mut j = n - 1;
        while a[j] <= a[i] {
            j -= 1;
        }
        a.swap(i, j);
        a[i + 1..].reverse();
        true
    }

    /// Run all `k! * 2^k` permutations × direction reversals on `poly`, asserting identical
    /// `Ok`/`Err` outcome and 0-bit-difference canonical mesh across every variant.
    /// Returns `(is_ok, junction_count)`.
    pub fn assert_all_variants_invariant(label: &str, poly: &PolygonPattern) -> (bool, usize) {
        let mat = Material::default();
        let k = poly.lines.len();
        let mut perm: Vec<usize> = (0..k).collect();
        let mut first_ok: Option<(CanonicalMesh, usize)> = None;
        let mut first_err: Option<String> = None;
        let mut variant_count = 0usize;

        loop {
            for mask in 0..(1usize << k) {
                let mut variant = poly.clone();
                let mut rev_set = BTreeSet::new();
                variant.lines = perm
                    .iter()
                    .enumerate()
                    .map(|(pos, &orig_idx)| {
                        let l = &poly.lines[orig_idx];
                        if (mask >> pos) & 1 == 1 {
                            rev_set.insert(l.id.clone());
                            reverse_line(l)
                        } else {
                            l.clone()
                        }
                    })
                    .collect();
                variant_count += 1;
                match variant.build(&mat) {
                    Ok(built) => {
                        if let Some(ref e) = first_err {
                            panic!(
                                "{label}: Ok/Err flip on perm={perm:?} mask={mask:#b} (first was Err({e:?}))"
                            );
                        }
                        let canon = canonicalize_built(&built, &rev_set);
                        let jlen = built.junction_vertices.len();
                        if let Some((ref expected, _)) = first_ok {
                            assert_eq!(
                                &canon, expected,
                                "{label}: mesh differed on perm={perm:?} mask={mask:#b}"
                            );
                        } else {
                            first_ok = Some((canon, jlen));
                        }
                    }
                    Err(e) => {
                        if first_ok.is_some() {
                            panic!(
                                "{label}: Ok/Err flip on perm={perm:?} mask={mask:#b} (got Err({e:?}) after Ok)"
                            );
                        }
                        if let Some(ref first_e) = first_err {
                            assert_eq!(
                                &e, first_e,
                                "{label}: Err message differed on perm={perm:?} mask={mask:#b}"
                            );
                        } else {
                            first_err = Some(e);
                        }
                    }
                }
            }
            if !next_perm(&mut perm) {
                break;
            }
        }
        assert!(variant_count > 0);
        match first_ok {
            Some((_, jlen)) => (true, jlen),
            None => (false, 0),
        }
    }

    pub fn assert_with_mirrors(label: &str, base: &PolygonPattern, size: DVec2) -> (bool, usize) {
        let base_res = assert_all_variants_invariant(&format!("{label}[base]"), base);
        let mut mx = base.clone();
        shapes::mirror(&mut mx, MirrorAxis::X, size);
        let mx_res = assert_all_variants_invariant(&format!("{label}[mirrorX]"), &mx);
        let mut my = base.clone();
        shapes::mirror(&mut my, MirrorAxis::Y, size);
        let my_res = assert_all_variants_invariant(&format!("{label}[mirrorY]"), &my);
        assert_eq!(
            mx_res, base_res,
            "{label}: Mirror X outcome/junctions {mx_res:?} != Base {base_res:?}"
        );
        assert_eq!(
            my_res, base_res,
            "{label}: Mirror Y outcome/junctions {my_res:?} != Base {base_res:?}"
        );
        base_res
    }

    pub fn curved_top_arclength_pt(poly: &PolygonPattern, frac: f64) -> DVec2 {
        let idx = poly.edges.iter().position(|e| e == "top").unwrap();
        let pts = poly.edge_points(idx).unwrap();
        curves::arclength_point(&pts, frac)
    }
}

#[test]
fn fix5_b2_review_reproducers_and_hostile_h01_to_h15() {
    use b2_helpers::*;
    use fashioncraft::garment::{
        domain::InternalLine,
        meshing::{MeshingSettings, RefineZone},
    };

    let size = DVec2::new(0.40, 0.30);

    // Review B2 #1: permutation flipped [L0, L1, L2] -> Err vs [L1, L2, L0] -> Ok.
    {
        let l0 = sline("L0", vec![DVec2::new(0.05, 0.15), DVec2::new(0.35, 0.15)]);
        let l1 = sline("L1", vec![DVec2::new(0.20, 0.05), DVec2::new(0.20, 0.25)]);
        let l2 = sline(
            "L2",
            vec![
                DVec2::new(0.08, 0.15 + 5e-13),
                DVec2::new(0.20 + 2e-11, 0.15 + 5e-13),
            ],
        );
        let mut p = rect(0.40, 0.30, vec![l0, l1, l2]);
        p.meshing = Some(MeshingSettings::default());
        assert_with_mirrors("Review_B2_1", &p, size);
    }

    // Review B2 #2: sub-femtometre/femtometre 3-full-line crossing (1e-17..1e-15 m).
    {
        let c = DVec2::new(0.20, 0.15);
        let k0 = sline(
            "K0",
            vec![c - DVec2::new(0.05, 0.0), c + DVec2::new(0.05, 0.0)],
        );
        let k1 = sline(
            "K1",
            vec![
                c + DVec2::new(1.1e-17, -0.05),
                c + DVec2::new(1.1e-17, 0.05),
            ],
        );
        let k2 = sline(
            "K2",
            vec![
                c + DVec2::new(-0.04, -0.04 + 1.05e-15),
                c + DVec2::new(0.04, 0.04 + 1.05e-15),
            ],
        );
        let mut p = rect(0.40, 0.30, vec![k0, k1, k2]);
        p.meshing = Some(MeshingSettings::default());
        let (ok, _) = assert_with_mirrors("Review_B2_2", &p, size);
        assert!(ok);
    }

    // H01a (8 um) and H01b (12 um).
    for (tag, y2, must_ok) in [("H01a_8um", 0.150008, false), ("H01b_12um", 0.150012, true)] {
        let p = rect(
            0.40,
            0.30,
            vec![
                sline(
                    "L1",
                    vec![DVec2::new(0.10, 0.15), DVec2::new(0.12, 0.1507015)],
                ),
                sline("L2", vec![DVec2::new(0.10, y2), DVec2::new(0.35, y2)]),
                sline("L3", vec![DVec2::new(0.20, 0.05), DVec2::new(0.20, 0.25)]),
            ],
        );
        let (ok, _) = assert_with_mirrors(tag, &p, size);
        if must_ok {
            assert!(ok, "{tag} must succeed");
        }
    }

    // H02 (Arranged variant: adds a zero-gap touch on L1 so the panel enters PlanarArrangement
    // and exercises Step 1's 2.0 * EPS_SNAP_M radius cap across all 384 variants).
    {
        let mut p = rect(
            0.40,
            0.30,
            vec![
                sline(
                    "L1",
                    vec![DVec2::new(0.100000, 0.15), DVec2::new(0.0, 0.03)],
                ),
                sline(
                    "L2",
                    vec![DVec2::new(0.100007, 0.15), DVec2::new(0.04, 0.27)],
                ),
                sline(
                    "L3",
                    vec![DVec2::new(0.100015, 0.15), DVec2::new(0.28, 0.27)],
                ),
                sline(
                    "L4",
                    vec![DVec2::new(0.100024, 0.15), DVec2::new(0.28, 0.03)],
                ),
            ],
        );
        p.holes.push(cw_hole("h1", 0.31, 0.12, 0.36, 0.18));
        assert_eq!(p.domain_validation_kind().unwrap(), "arranged");
        let (ok, _) = assert_with_mirrors("H02_arranged", &p, size);
        assert!(ok);
    }

    // H03: single-line direction reversal (vertex_index tie-break at 6 um).
    {
        let p = rect(
            0.40,
            0.30,
            vec![
                sline(
                    "L1",
                    vec![
                        DVec2::new(0.199994, 0.15),
                        DVec2::new(0.14, 0.04),
                        DVec2::new(0.26, 0.04),
                        DVec2::new(0.200006, 0.15),
                    ],
                ),
                sline("L2", vec![DVec2::new(0.20, 0.15), DVec2::new(0.20, 0.28)]),
                sline("L3", vec![DVec2::new(0.10, 0.22), DVec2::new(0.30, 0.22)]),
            ],
        );
        let (ok, _) = assert_with_mirrors("H03", &p, size);
        assert!(ok);
    }

    // H04a (3-line star) and H04b (4-line star).
    {
        let l1 = sline("L1", vec![DVec2::new(0.0, 0.15), DVec2::new(0.40, 0.15)]);
        let l2 = sline("L2", vec![DVec2::new(0.08, 0.066), DVec2::new(0.32, 0.234)]);
        let l3 = sline(
            "L3",
            vec![DVec2::new(0.08000014, 0.234), DVec2::new(0.32000014, 0.066)],
        );
        let p3 = rect(0.40, 0.30, vec![l1.clone(), l2.clone(), l3.clone()]);
        assert_with_mirrors("H04a", &p3, size);
        let l4 = sline(
            "L4",
            vec![DVec2::new(0.05, 0.150000125), DVec2::new(0.35, 0.150000125)],
        );
        let p4 = rect(0.40, 0.30, vec![l1, l2, l3, l4]);
        assert_with_mirrors("H04b", &p4, size);
    }

    // H05a (60 deg) and H05b (~2.0 deg) in Arranged mode (with L_touch per H05 spec).
    {
        let l_touch = sline(
            "L_touch",
            vec![DVec2::new(0.0, 0.04), DVec2::new(0.08, 0.04)],
        );
        let p5a = rect(
            0.40,
            0.30,
            vec![
                sline("L1", vec![DVec2::new(0.20, 0.15), DVec2::new(0.36, 0.15)]),
                sline(
                    "L2",
                    vec![
                        DVec2::new(0.200011, 0.149995),
                        DVec2::new(0.120011, 0.288559),
                    ],
                ),
                l_touch.clone(),
            ],
        );
        assert_with_mirrors("H05a_arranged", &p5a, size);

        let p5b = rect(
            0.40,
            0.30,
            vec![
                sline("L1", vec![DVec2::new(0.20, 0.15), DVec2::new(0.38, 0.15)]),
                sline(
                    "L2",
                    vec![
                        DVec2::new(0.200012, 0.150005),
                        DVec2::new(0.180012, 0.150702),
                    ],
                ),
                l_touch,
            ],
        );
        assert_with_mirrors("H05b_arranged", &p5b, size);
    }

    // H06a (X-bisector) and H06b (V-line reversal).
    {
        let dy = 0.12 * 20.0_f64.to_radians().tan();
        let p6a = rect(
            0.40,
            0.30,
            vec![
                sline(
                    "L1",
                    vec![DVec2::new(0.03, 0.15 - dy), DVec2::new(0.27, 0.15 + dy)],
                ),
                sline(
                    "L2",
                    vec![DVec2::new(0.03, 0.15 + dy), DVec2::new(0.27, 0.15 - dy)],
                ),
                sline(
                    "L3",
                    vec![DVec2::new(0.150013, 0.15), DVec2::new(0.40, 0.15)],
                ),
            ],
        );
        let (ok, _) = assert_with_mirrors("H06a", &p6a, size);
        assert!(ok);

        let dy_v = 0.15 * 20.0_f64.to_radians().tan();
        let p6b = rect(
            0.40,
            0.30,
            vec![
                sline(
                    "Lv",
                    vec![
                        DVec2::new(0.30, 0.15 + dy_v),
                        DVec2::new(0.15, 0.15),
                        DVec2::new(0.30, 0.15 - dy_v),
                    ],
                ),
                sline(
                    "Lt",
                    vec![DVec2::new(0.150013, 0.15), DVec2::new(0.40, 0.15)],
                ),
            ],
        );
        let (ok, _) = assert_with_mirrors("H06b", &p6b, size);
        assert!(ok);
    }

    // H07: opposite-side T-snaps within EPS_MERGE_M (80 nm) coupled to crossing at 150 nm.
    {
        let p7 = rect(
            0.40,
            0.30,
            vec![
                sline("L_car", vec![DVec2::new(0.0, 0.15), DVec2::new(0.40, 0.15)]),
                sline(
                    "La",
                    vec![DVec2::new(0.20, 0.150008), DVec2::new(0.12, 0.27)],
                ),
                sline(
                    "Lb",
                    vec![DVec2::new(0.20000008, 0.149992), DVec2::new(0.20, 0.03)],
                ),
                sline(
                    "Lc",
                    vec![DVec2::new(0.20000015, 0.03), DVec2::new(0.20000015, 0.27)],
                ),
            ],
        );
        let (ok, _) = assert_with_mirrors("H07", &p7, size);
        assert!(ok);
    }

    // H08a (6 um open parallel overlap) & H08b (2 nm & 0.5 nm closed shapes).
    {
        let p8a = rect(
            0.40,
            0.30,
            vec![
                sline("L1", vec![DVec2::new(0.0, 0.15), DVec2::new(0.25, 0.15)]),
                sline(
                    "L2",
                    vec![DVec2::new(0.15, 0.150006), DVec2::new(0.40, 0.150006)],
                ),
            ],
        );
        let (ok, _) = assert_with_mirrors("H08a", &p8a, size);
        assert!(ok);

        for (tag, x2) in [("H08b_2nm", 0.1999999980), ("H08b_0.5nm", 0.1999999995)] {
            let p8b = rect(
                0.40,
                0.30,
                vec![
                    closed_line(
                        "S1",
                        vec![
                            DVec2::new(0.08, 0.10),
                            DVec2::new(0.20, 0.10),
                            DVec2::new(0.20, 0.20),
                            DVec2::new(0.08, 0.20),
                        ],
                    ),
                    closed_line(
                        "S2",
                        vec![
                            DVec2::new(x2, 0.100004),
                            DVec2::new(0.32, 0.100004),
                            DVec2::new(0.32, 0.200004),
                            DVec2::new(x2, 0.200004),
                        ],
                    ),
                ],
            );
            let (ok, _) = assert_with_mirrors(tag, &p8b, size);
            assert!(ok);
        }
    }

    // H09: curved-line is_interior_curve_sample vs equidistant straight rail.
    {
        let l_curve = InternalLine {
            id: "L_curve".into(),
            points: vec![DVec2::new(0.0, 0.15), DVec2::new(0.40, 0.15)],
            tangents: vec![DVec2::new(0.12, 0.025), DVec2::new(0.12, -0.025)],
            closed: false,
            group: None,
        };
        let samples = l_curve.samples().unwrap();
        let m = samples.len() / 2;
        let a_c = samples[m - 1];
        let b_c = samples[m];
        let dir = (b_c - a_c).normalize();
        let mut nrm = DVec2::new(-dir.y, dir.x);
        if (samples[m + 1] - b_c).dot(nrm) > 0.0 {
            nrm = -nrm;
        }
        let l_rail = sline(
            "L_rail",
            vec![a_c - 0.02 * dir + 1.2e-5 * nrm, b_c + 1.2e-5 * nrm],
        );
        let l_str = sline(
            "L_str",
            vec![
                a_c.lerp(b_c, 0.40) + 6.0e-6 * nrm,
                b_c + 0.025 * dir + 6.0e-6 * nrm,
            ],
        );
        let p9 = rect(0.40, 0.30, vec![l_curve, l_rail, l_str]);
        assert_with_mirrors("H09", &p9, size);
    }

    // H10: EXACT_COINCIDENCE_M sweep (5e-13, 1.5e-12, 3.0e-12) with hole & curved top.
    for (tag, eps) in [
        ("H10_5e-13", 5e-13),
        ("H10_1.5e-12", 1.5e-12),
        ("H10_3e-12", 3.0e-12),
    ] {
        let mut p = curved_top(
            0.40,
            0.30,
            vec![
                sline("L1", vec![DVec2::new(0.0, 0.15), DVec2::new(0.40, 0.15)]),
                sline("L2", vec![DVec2::new(0.20, 0.0), DVec2::new(0.20, 0.30)]),
                sline(
                    "L3",
                    vec![
                        DVec2::new(0.20 + eps, 0.15 + 0.6 * eps),
                        DVec2::new(0.06, 0.26),
                    ],
                ),
            ],
        );
        p.holes.push(cw_hole("h1", 0.28, 0.05, 0.35, 0.11));
        assert_with_mirrors(tag, &p, size);
    }

    // H11: ~1e-17 m (1-ULP) domain::intersects reversal asymmetry.
    {
        let p11 = rect(
            0.40,
            0.30,
            vec![
                sline("L1", vec![DVec2::new(0.07, 0.06), DVec2::new(0.33, 0.23)]),
                sline(
                    "L2",
                    vec![
                        DVec2::new(
                            f64::from_bits(0x3fb1f41205bc01a4),
                            f64::from_bits(0x3faebde00d1b7176),
                        ),
                        DVec2::new(0.12, 0.26),
                    ],
                ),
            ],
        );
        let mut p11_rev = p11.clone();
        p11_rev.lines[0] = reverse_line(&p11.lines[0]);
        assert_eq!(
            p11.domain_validation_kind().unwrap(),
            p11_rev.domain_validation_kind().unwrap(),
            "H11 validation regime must not flip on line reversal"
        );
        assert_with_mirrors("H11", &p11, size);
    }

    // Note: H12 (1-ULP reversal asymmetry inside `curves::flatten`) is intentionally NOT
    // asserted here because `curves::flatten` is left untouched per coordinator scope update
    // (modifying `curves::flatten` could shift existing curved garments).

    // H14: Anisotropic quad + RefineZone + hole + curved top + closed shape.
    {
        let mut base = curved_top(0.40, 0.30, vec![]);
        let top_pt = curved_top_arclength_pt(&base, 0.45);
        base.meshing = Some(MeshingSettings {
            target_edge_m: 0.04,
            anisotropy: 3.5,
            axis_degrees: 37.0,
            min_angle_degrees: 25.0,
            max_vertices: 20_000,
            quads: true,
            refine: vec![RefineZone {
                triangles: vec![[
                    DVec2::new(0.16, 0.10),
                    DVec2::new(0.28, 0.10),
                    DVec2::new(0.22, 0.24),
                ]],
                edge_m: 0.015,
            }],
        });
        base.holes.push(cw_hole("h1", 0.05, 0.05, 0.11, 0.11));
        base.lines = vec![
            closed_line(
                "S1",
                vec![
                    DVec2::new(0.11, 0.05),
                    DVec2::new(0.19, 0.05),
                    DVec2::new(0.19, 0.11),
                    DVec2::new(0.11, 0.11),
                ],
            ),
            sline(
                "L2",
                vec![DVec2::new(0.15, 0.0), DVec2::new(0.15, 0.16), top_pt],
            ),
            sline("L3", vec![DVec2::new(0.05, 0.18), DVec2::new(0.35, 0.14)]),
        ];
        // Note: axis_degrees = 37° is not mirror-symmetric, so assert each orientation's
        // 48 variants are bit-identical with identical outcome/junctions.
        let (ok_b, jb) = assert_all_variants_invariant("H14[base]", &base);
        assert!(ok_b);
        let mut mx = base.clone();
        fashioncraft::garment::shapes::mirror(
            &mut mx,
            fashioncraft::garment::shapes::MirrorAxis::X,
            size,
        );
        let (ok_x, jx) = assert_all_variants_invariant("H14[mirrorX]", &mx);
        assert_eq!((ok_x, jx), (ok_b, jb));
        let mut my = base.clone();
        fashioncraft::garment::shapes::mirror(
            &mut my,
            fashioncraft::garment::shapes::MirrorAxis::Y,
            size,
        );
        let (ok_y, jy) = assert_all_variants_invariant("H14[mirrorY]", &my);
        assert_eq!((ok_y, jy), (ok_b, jb));
    }

    // H15: Multi-pass snap-bend secondary crossing with closed shapes, hole, curved outer.
    {
        let mut p15 = curved_top(
            0.40,
            0.30,
            vec![
                closed_line(
                    "S1",
                    vec![
                        DVec2::new(0.0, 0.08),
                        DVec2::new(0.14, 0.08),
                        DVec2::new(0.14, 0.20),
                        DVec2::new(0.0, 0.20),
                    ],
                ),
                closed_line(
                    "S2",
                    vec![
                        DVec2::new(0.140004, 0.08),
                        DVec2::new(0.22, 0.08),
                        DVec2::new(0.22, 0.20),
                        DVec2::new(0.140004, 0.20),
                    ],
                ),
                sline(
                    "L3",
                    vec![DVec2::new(0.220009, 0.14), DVec2::new(0.36, 0.14)],
                ),
                sline(
                    "L4",
                    vec![DVec2::new(0.220004, 0.04), DVec2::new(0.26, 0.26)],
                ),
            ],
        );
        p15.holes.push(cw_hole("h1", 0.26, 0.06, 0.33, 0.13));
        let (ok, _) = assert_with_mirrors("H15", &p15, size);
        assert!(ok);
    }
}

#[test]
fn fix5_m1_and_l3_shared_reattachment_and_hostile_commands() {
    use fashioncraft::authoring::{
        self, Command, ConstructionRef, History, PointConstruction, SpreadSide,
        arrange2d::{AlignMode, SegmentEnd},
    };
    use fashioncraft::garment::{
        curves,
        domain::InternalLine,
        grading::{Grading, PanelRules, Rule, Size, SizeGroup},
        meshing::MeshingSettings,
        polygon::PolygonPattern,
        seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
        shapes::{self, BooleanOp, MirrorAxis},
        template::GarmentTemplate,
    };
    use fashioncraft::model::Material;

    let min_outer_gap = |poly: &PolygonPattern, q: DVec2| -> f64 {
        let o = poly.outer_points().unwrap();
        (0..o.len())
            .map(|i| {
                let (a, b) = (o[i], o[(i + 1) % o.len()]);
                let d = b - a;
                let s = ((q - a).dot(d) / d.length_squared().max(1e-30)).clamp(0.0, 1.0);
                q.distance(a + d * s)
            })
            .fold(f64::MAX, f64::min)
    };
    let sline = |id: &str, pts: Vec<DVec2>, closed: bool| InternalLine {
        id: id.into(),
        tangents: vec![DVec2::ZERO; pts.len()],
        points: pts,
        closed,
        group: None,
    };
    let make_template_with_poly = |poly: PolygonPattern| -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        t = authoring::apply(
            &t,
            Command::Polygon {
                points: poly.points.clone(),
                tangents: vec![],
                meshing: poly.meshing_settings(),
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let hi = poly
            .outer_points()
            .unwrap()
            .into_iter()
            .fold(DVec2::ZERO, DVec2::max);
        t.panels[0].pattern.width = hi.x.max(0.01);
        t.panels[0].pattern.height = hi.y.max(0.01);
        t.panels[0].polygon = Some(poly);
        t.compile().expect("fixture template must compile");
        t
    };

    // Build `rich_panel` from hostile-v029-b4-fix5-carbon.md Topic 2.
    let make_rich_panel = || -> GarmentTemplate {
        let mut poly = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            }),
            curves: BTreeMap::from([(
                "top".into(),
                [DVec2::new(0.268, 0.345), DVec2::new(0.132, 0.345)],
            )]),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let top_pts = poly.edge_points(2).unwrap();
        let top_touch = curves::arclength_point(&top_pts, 0.45);
        poly.lines = vec![
            sline(
                "L_int_str",
                vec![DVec2::new(0.18, 0.0), DVec2::new(0.18, 0.14)],
                false,
            ),
            sline(
                "L_near_corner",
                vec![DVec2::new(0.40, 0.001), DVec2::new(0.26, 0.08)],
                false,
            ),
            sline(
                "L_at_corner",
                vec![
                    DVec2::new(0.40, 0.30),
                    DVec2::new(0.30, 0.22),
                    DVec2::new(0.24, 0.16),
                ],
                false,
            ),
            sline(
                "L_curve_touch",
                vec![top_touch, DVec2::new(0.20, 0.24), DVec2::new(0.15, 0.18)],
                false,
            ),
            sline(
                "S_closed",
                vec![
                    DVec2::new(0.0, 0.08),
                    DVec2::new(0.08, 0.08),
                    DVec2::new(0.08, 0.18),
                    DVec2::new(0.0, 0.18),
                ],
                true,
            ),
            sline(
                "L_ctrl_interior",
                vec![DVec2::new(0.12, 0.10), DVec2::new(0.22, 0.10)],
                false,
            ),
        ];
        make_template_with_poly(poly)
    };

    // Build `slanted_trap` (zero curved edges; tests bit-identity of unmoved corner 3).
    let make_slanted_trap = || -> GarmentTemplate {
        let poly = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.42, 0.0),
                DVec2::new(0.3709, 0.29),
                DVec2::new(0.07, 0.2309),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings {
                target_edge_m: 0.05,
                ..Default::default()
            }),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![
                sline(
                    "L_unmoved_c3",
                    vec![DVec2::new(0.07, 0.2309), DVec2::new(0.15, 0.10)],
                    false,
                ),
                sline(
                    "L_moved_c2",
                    vec![DVec2::new(0.3709, 0.29), DVec2::new(0.25, 0.10)],
                    false,
                ),
            ],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        make_template_with_poly(poly)
    };

    let assert_all_touches_preserved =
        |label: &str, before: &PolygonPattern, after: &PolygonPattern| {
            for lb in &before.lines {
                for (pi, &pt) in lb.points.iter().enumerate() {
                    if min_outer_gap(before, pt) <= 1e-9 {
                        let la = after
                            .lines
                            .iter()
                            .find(|l| l.id == lb.id)
                            .unwrap_or_else(|| panic!("{label}: line '{}' disappeared", lb.id));
                        let new_pt = if pi == 0 {
                            la.points[0]
                        } else if !lb.closed && pi + 1 == lb.points.len() {
                            *la.points.last().unwrap()
                        } else if pi < la.points.len() {
                            la.points[pi]
                        } else {
                            continue;
                        };
                        let gap = min_outer_gap(after, new_pt);
                        assert!(
                            gap <= 1e-9,
                            "{label}: touching anchor {}[{pi}] detached to {gap:.3e} m (> 1e-9 m)",
                            lb.id
                        );
                    }
                }
            }
        };

    // --- 1. H17: Command::TransformPointGroups ---
    {
        let rich = make_rich_panel();
        let pid = rich.panels[0].id.clone();
        let before = rich.panels[0].polygon.as_ref().unwrap();
        for (tag, pivot, rot, scale) in [
            ("H17a", DVec2::new(0.0, 0.15), 0.0, DVec2::new(1.15, 1.05)),
            ("H17b", DVec2::new(0.20, 0.15), 8.0, DVec2::new(1.15, 1.10)),
            ("M1_rot_neg", DVec2::new(0.20, 0.15), -8.0, DVec2::ONE),
            (
                "M1_scale_down",
                DVec2::new(0.20, 0.15),
                0.0,
                DVec2::new(0.88, 0.88),
            ),
        ] {
            match authoring::apply(
                &rich,
                Command::TransformPointGroups {
                    groups: vec![(pid.clone(), vec![1, 2])],
                    pivot,
                    rotation_degrees: rot,
                    scale,
                },
            ) {
                Ok(ed) => {
                    let after = ed.template.panels[0].polygon.as_ref().unwrap();
                    assert_all_touches_preserved(tag, before, after);
                    assert!(
                        !ed.garment.junction_vertices.is_empty(),
                        "{tag}: junctions preserved"
                    );
                }
                Err(msg) => {
                    let named = before.lines.iter().any(|l| msg.contains(&l.id));
                    assert!(named, "{tag}: refusal must name a line, got: {msg}");
                }
            }
        }
    }

    // --- 2. H18 & Review M1: Command::SetLength (all 3 SegmentEnd values, grow & shrink) ---
    {
        let rich = make_rich_panel();
        let pid = rich.panels[0].id.clone();
        let before = rich.panels[0].polygon.as_ref().unwrap();
        let ctrl_before = before
            .lines
            .iter()
            .find(|l| l.id == "L_ctrl_interior")
            .unwrap()
            .points
            .clone();
        for (tag, target, moving) in [
            ("H18a_end", 0.52, SegmentEnd::End),
            ("H18a_start", 0.52, SegmentEnd::Start),
            ("H18b_center", 0.36, SegmentEnd::Center),
        ] {
            let ed = authoring::apply(
                &rich,
                Command::SetLength {
                    panel: pid.clone(),
                    edge: "top".into(),
                    length_m: target,
                    moving,
                },
            )
            .unwrap_or_else(|e| panic!("{tag}: SetLength failed unexpectedly: {e}"));
            let after = ed.template.panels[0].polygon.as_ref().unwrap();
            assert_all_touches_preserved(tag, before, after);
            if matches!(moving, SegmentEnd::Start) {
                let ctrl_after = after
                    .lines
                    .iter()
                    .find(|l| l.id == "L_ctrl_interior")
                    .unwrap()
                    .points
                    .clone();
                assert_eq!(
                    ctrl_after
                        .iter()
                        .map(|p| (p.x.to_bits(), p.y.to_bits()))
                        .collect::<Vec<_>>(),
                    ctrl_before
                        .iter()
                        .map(|p| (p.x.to_bits(), p.y.to_bits()))
                        .collect::<Vec<_>>(),
                    "{tag}: non-touching interior line must stay bit-identical"
                );
            }
        }
    }

    // --- 3. H19 & Review M1: Command::CleanUpPoints (curved split + reflex corner) ---
    {
        // Review M1 curved-edge CleanUpPoints reproducer (both inward +0.04 and outward -0.04).
        for (tag, bow_y) in [("M1_cleanup_inward", 0.04), ("M1_cleanup_outward", -0.04)] {
            let mut t = GarmentTemplate::two_panel_demo();
            t.version = 2;
            t.panels.clear();
            t.seams.clear();
            let fabric = t.fabrics[0].id.clone();
            t = authoring::apply(
                &t,
                Command::Polygon {
                    points: vec![
                        DVec2::ZERO,
                        DVec2::new(0.40, 0.0),
                        DVec2::new(0.40, 0.30),
                        DVec2::new(0.0, 0.30),
                    ],
                    tangents: vec![],
                    meshing: MeshingSettings::default(),
                    fabric,
                    replace: false,
                },
            )
            .unwrap()
            .template;
            let pid = t.panels[0].id.clone();
            let mut poly = t.panels[0].polygon.clone().unwrap();
            let top = poly.edges[0].clone();
            poly.curves.insert(
                top.clone(),
                [DVec2::new(0.12, bow_y), DVec2::new(0.28, bow_y)],
            );
            t = authoring::apply(
                &t,
                Command::Shape {
                    panel: pid.clone(),
                    polygon: poly,
                },
            )
            .unwrap()
            .template;
            let len = authoring::edge_length(t.panels[0].polygon.as_ref().unwrap(), &top).unwrap();
            t = authoring::apply(
                &t,
                Command::PerpendicularLine {
                    panel: pid.clone(),
                    path: top.clone(),
                    at_m: len * 0.5,
                    angle_degrees: 90.0,
                    length_m: Some(0.10),
                    reverse: false,
                },
            )
            .unwrap()
            .template;
            let t_split = authoring::apply(
                &t,
                Command::SplitBoundary {
                    panel: pid.clone(),
                    edge: top,
                    at_m: len - 0.004,
                },
            )
            .unwrap()
            .template;
            let before = t_split.panels[0].polygon.as_ref().unwrap();
            match authoring::apply(
                &t_split,
                Command::CleanUpPoints {
                    panels: vec![pid],
                    overlap_m: 0.006,
                    straight_degrees: Some(5.0),
                },
            ) {
                Ok(ed) => {
                    let after = ed.template.panels[0].polygon.as_ref().unwrap();
                    assert_all_touches_preserved(tag, before, after);
                }
                Err(msg) => {
                    assert!(
                        msg.contains(&before.lines[0].id),
                        "{tag}: CleanUpPoints refusal must name line, got: {msg}"
                    );
                }
            }
        }

        // H19: reflex corner removed by CleanUpPoints.
        let poly19 = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.20, 0.006),
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec![
                "e1".into(),
                "e2".into(),
                "right".into(),
                "top".into(),
                "left".into(),
            ],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::from([(
                "top".into(),
                [DVec2::new(0.27, 0.34), DVec2::new(0.13, 0.34)],
            )]),
            holes: vec![],
            lines: vec![
                sline(
                    "L_reflex",
                    vec![DVec2::new(0.20, 0.006), DVec2::new(0.20, 0.18)],
                    false,
                ),
                sline(
                    "L_mid_e1",
                    vec![DVec2::new(0.10, 0.003), DVec2::new(0.10, 0.18)],
                    false,
                ),
                sline(
                    "L_ctrl_far",
                    vec![DVec2::new(0.28, 0.12), DVec2::new(0.35, 0.18)],
                    false,
                ),
            ],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let t19 = make_template_with_poly(poly19);
        let pid19 = t19.panels[0].id.clone();
        let before19 = t19.panels[0].polygon.as_ref().unwrap();
        let ed19 = authoring::apply(
            &t19,
            Command::CleanUpPoints {
                panels: vec![pid19],
                overlap_m: 0.005,
                straight_degrees: Some(8.0),
            },
        )
        .expect("H19 CleanUpPoints must succeed with re-attached lines");
        let after19 = ed19.template.panels[0].polygon.as_ref().unwrap();
        assert_all_touches_preserved("H19", before19, after19);
        assert_eq!(
            after19.lines[2].points, before19.lines[2].points,
            "H19 untouched interior line must stay bit-identical"
        );
    }

    // --- 4. H20: Command::OptimizeCurvePoints when optimize_line reduces point count ---
    {
        let mut poly20 = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.28),
                DVec2::new(0.20, 0.34),
                DVec2::new(0.0, 0.28),
            ],
            edges: vec![
                "bottom".into(),
                "right".into(),
                "top_a".into(),
                "top_b".into(),
                "left".into(),
            ],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::from([
                (
                    "top_a".into(),
                    [DVec2::new(0.34, 0.31), DVec2::new(0.27, 0.34)],
                ),
                (
                    "top_b".into(),
                    [DVec2::new(0.13, 0.34), DVec2::new(0.06, 0.31)],
                ),
            ]),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let top_a_pts = poly20.edge_points(2).unwrap();
        let touch_top = curves::arclength_point(&top_a_pts, 0.55);
        poly20.lines = vec![
            InternalLine {
                id: "L_smooth4".into(),
                points: vec![
                    DVec2::new(0.15, 0.05),
                    DVec2::new(0.19, 0.13),
                    DVec2::new(0.24, 0.22),
                    touch_top,
                ],
                tangents: vec![
                    DVec2::new(0.01, 0.02),
                    DVec2::new(0.012, 0.025),
                    DVec2::new(0.012, 0.025),
                    DVec2::new(0.01, 0.02),
                ],
                closed: false,
                group: None,
            },
            sline(
                "L_ctrl_str",
                vec![DVec2::new(0.28, 0.06), DVec2::new(0.34, 0.12)],
                false,
            ),
        ];
        let t20 = make_template_with_poly(poly20);
        let pid20 = t20.panels[0].id.clone();
        let before20 = t20.panels[0].polygon.as_ref().unwrap();
        let ed20 = authoring::apply(
            &t20,
            Command::OptimizeCurvePoints {
                panels: vec![pid20],
                ratio: 0.0,
            },
        )
        .expect("H20 OptimizeCurvePoints must succeed with re-attached shortened line");
        let after20 = ed20.template.panels[0].polygon.as_ref().unwrap();
        assert!(
            after20.lines[0].points.len() < before20.lines[0].points.len(),
            "H20 precondition: optimize_line reduced anchor count"
        );
        assert_all_touches_preserved("H20", before20, after20);
        assert_eq!(after20.lines[1].points, before20.lines[1].points);
    }

    // --- 5. H21a & H21b: Command::Dimensions (resize_rectangle) ---
    {
        let poly21a = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.40, 8.0e-10),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![sline(
                "L_bot",
                vec![DVec2::new(0.35, 7.0e-10), DVec2::new(0.35, 0.18)],
                false,
            )],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let t21a = make_template_with_poly(poly21a);
        let pid21a = t21a.panels[0].id.clone();
        let before21a = t21a.panels[0].polygon.as_ref().unwrap();
        let ed21a = authoring::apply(
            &t21a,
            Command::Dimensions {
                panel: pid21a,
                width: 1.60,
                height: 1.20,
            },
        )
        .expect("H21a Dimensions must succeed");
        assert_all_touches_preserved(
            "H21a",
            before21a,
            ed21a.template.panels[0].polygon.as_ref().unwrap(),
        );

        let poly21b = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![sline(
                "L_tiny_leg",
                vec![
                    DVec2::new(0.20, 0.0),
                    DVec2::new(0.20004, 0.00004),
                    DVec2::new(0.20, 0.20),
                ],
                false,
            )],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let t21b = make_template_with_poly(poly21b);
        let pid21b = t21b.panels[0].id.clone();
        let err21b = authoring::apply(
            &t21b,
            Command::Dimensions {
                panel: pid21b,
                width: 0.005,
                height: 0.005,
            },
        )
        .err()
        .expect("H21b tiny leg collapse must refuse");
        assert!(
            err21b.contains("L_tiny_leg"),
            "H21b refusal must name L_tiny_leg, got: {err21b}"
        );
    }

    // --- 6. H22: Command::MergeAlongSeam (8 nm seam tolerance corner) ---
    {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        t = authoring::apply(
            &t,
            Command::Polygon {
                points: vec![
                    DVec2::ZERO,
                    DVec2::new(0.40, 0.0),
                    DVec2::new(0.40, 1.0),
                    DVec2::new(0.0, 1.0),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.10,
                    ..Default::default()
                },
                fabric: fabric.clone(),
                replace: false,
            },
        )
        .unwrap()
        .template;
        let id_a = t.panels[0].id.clone();
        {
            let pa = t.panels[0].polygon.as_mut().unwrap();
            pa.edges = vec!["bottom".into(), "right".into(), "top".into(), "left".into()];
            pa.lines.push(sline(
                "La_touch",
                vec![DVec2::new(0.0, 0.50), DVec2::new(0.20, 0.50)],
                false,
            ));
        }

        t = authoring::apply(
            &t,
            Command::Polygon {
                points: vec![
                    DVec2::ZERO,
                    DVec2::new(0.40, 0.0),
                    DVec2::new(0.40, 1.0 - 8.0e-9),
                    DVec2::new(0.0, 1.0 - 8.0e-9),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.10,
                    ..Default::default()
                },
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let id_b = t.panels[1].id.clone();
        {
            let pb = t.panels[1].polygon.as_mut().unwrap();
            pb.edges = vec!["bottom".into(), "right".into(), "top".into(), "left".into()];
            pb.lines.push(sline(
                "Lb_corner",
                vec![DVec2::ZERO, DVec2::new(0.20, 0.20)],
                false,
            ));
        }
        t.seams.push(SeamSpec {
            id: "s_merge".into(),
            a: BoundaryRef {
                reversed: false,
                panel: id_a.clone(),
                side: Side::Right,
                edge: Some("right".into()),
                range: [0.0, 1.0],
            },
            b: BoundaryRef {
                reversed: false,
                panel: id_b.clone(),
                side: Side::Left,
                edge: Some("left".into()),
                range: [0.0, 1.0],
            },
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: true,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease: false,
        });
        let ed22 = authoring::apply(
            &t,
            Command::MergeAlongSeam {
                seam: "s_merge".into(),
            },
        )
        .expect("H22 MergeAlongSeam must succeed");
        let merged = ed22.template.panels[0].polygon.as_ref().unwrap();
        let lb = merged
            .lines
            .iter()
            .find(|l| l.id.contains("Lb_corner"))
            .expect("Lb_corner preserved");
        assert!(
            min_outer_gap(merged, lb.points[0]) <= 1e-9,
            "H22 Lb_corner must stay <= 1e-9 m on merged outline, got {:.3e}",
            min_outer_gap(merged, lb.points[0])
        );
    }

    // --- 7. H24: Command::RunScript ---
    {
        let rich = make_rich_panel();
        let before = rich.panels[0].polygon.as_ref().unwrap();
        let mut scripted = rich.clone();
        scripted.panels[0].polygon.as_mut().unwrap().points[1].x = 0.45;
        let ed24 = authoring::apply(
            &rich,
            Command::RunScript {
                template: Box::new(scripted),
            },
        )
        .expect("H24 RunScript must re-attach or refuse cleanly");
        assert_all_touches_preserved(
            "H24",
            before,
            ed24.template.panels[0].polygon.as_ref().unwrap(),
        );
    }

    // --- 8. H25 (Boolean) & H26 (DartCutSew) name internal lines on refusal ---
    {
        let mut rich = make_rich_panel();
        let pid = rich.panels[0].id.clone();
        let fabric = rich.fabrics[0].id.clone();
        rich = authoring::apply(
            &rich,
            Command::Polygon {
                points: vec![
                    DVec2::ZERO,
                    DVec2::new(0.10, 0.0),
                    DVec2::new(0.10, 0.10),
                    DVec2::new(0.0, 0.10),
                ],
                tangents: vec![],
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let tool_id = rich.panels[1].id.clone();
        rich.panels[0].layout_2d = Some(DVec2::ZERO);
        rich.panels[1].layout_2d = Some(DVec2::new(0.35, 0.10));
        let err25 = authoring::apply(
            &rich,
            Command::Boolean {
                a: pid.clone(),
                b: tool_id,
                op: BooleanOp::Union,
                keep_tool: false,
            },
        )
        .err()
        .expect("H25 Boolean must refuse panel with internal lines");
        assert!(
            err25.contains("L_int_str") && err25.contains("L_curve_touch"),
            "H25 Boolean refusal must name internal lines, got: {err25}"
        );

        let err26 = authoring::apply(
            &rich,
            Command::DartCutSew {
                panel: pid,
                edge: "bottom".into(),
                left_t: 0.40,
                right_t: 0.50,
                apex: DVec2::new(0.18, 0.06),
            },
        )
        .err()
        .expect("H26 DartCutSew must refuse panel with internal lines");
        assert!(
            err26.contains("L_int_str") && err26.contains("L_curve_touch"),
            "H26 DartCutSew refusal must name internal lines, got: {err26}"
        );
    }

    // --- 9. H27..H34, H39: slanted_trap unmoved corner bit-identity + StyleLine scales (H33c) ---
    {
        let trap = make_slanted_trap();
        let pid = trap.panels[0].id.clone();
        let c3_bits = (
            trap.panels[0].polygon.as_ref().unwrap().lines[0].points[0]
                .x
                .to_bits(),
            trap.panels[0].polygon.as_ref().unwrap().lines[0].points[0]
                .y
                .to_bits(),
        );
        let check_c3 = |label: &str, cmd: Command| {
            let ed = authoring::apply(&trap, cmd).unwrap_or_else(|e| panic!("{label} failed: {e}"));
            let after = ed.template.panels[0].polygon.as_ref().unwrap();
            let got = (
                after.lines[0].points[0].x.to_bits(),
                after.lines[0].points[0].y.to_bits(),
            );
            assert_eq!(
                got, c3_bits,
                "{label}: unmoved corner L_unmoved_c3[0] mutated"
            );
            assert!(min_outer_gap(after, after.lines[1].points[0]) <= 1e-9);
        };
        check_c3(
            "H27",
            Command::ConstructPoint {
                target: ConstructionRef {
                    panel: pid.clone(),
                    edge: "top".into(),
                },
                reference: ConstructionRef {
                    panel: pid.clone(),
                    edge: "bottom".into(),
                },
                operation: PointConstruction::Perpendicular(0.30),
            },
        );
        check_c3(
            "H28",
            Command::Anchor {
                panel: pid.clone(),
                anchor: 2,
                position: DVec2::new(0.3709, 0.30),
            },
        );
        check_c3(
            "H29",
            Command::MovePoints {
                panel: pid.clone(),
                points: vec![2],
                delta: DVec2::new(0.0, 0.01),
            },
        );
        check_c3(
            "H30",
            Command::MovePointGroups {
                groups: vec![(pid.clone(), vec![2])],
                board_delta: DVec2::new(0.0, 0.01),
            },
        );
        check_c3(
            "H31",
            Command::Nudge {
                panel: pid.clone(),
                points: vec![2],
                delta_mm: DVec2::new(0.0, 10.0),
            },
        );
        check_c3(
            "H32",
            Command::AlignPointGroups {
                groups: vec![(pid.clone(), vec![1, 2])],
                mode: AlignMode::Right,
                reference: None,
            },
        );
        check_c3(
            "H33a",
            Command::StyleLine {
                moves: vec![(pid.clone(), vec![2], DVec2::new(0.0, 0.01))],
                bends: vec![],
                scales: vec![],
            },
        );
        check_c3(
            "H34",
            Command::TargetLength {
                panel: pid.clone(),
                edge: "right".into(),
                target_m: 0.31,
            },
        );
        let mut next_poly = trap.panels[0].polygon.clone().unwrap();
        next_poly.points[2] = DVec2::new(0.3709, 0.31);
        check_c3(
            "H39",
            Command::Shape {
                panel: pid.clone(),
                polygon: next_poly,
            },
        );

        // H33c: StyleLine scales on rich_panel shrinking curved top to 45%.
        let rich = make_rich_panel();
        let rpid = rich.panels[0].id.clone();
        let before = rich.panels[0].polygon.as_ref().unwrap();
        match authoring::apply(
            &rich,
            Command::StyleLine {
                moves: vec![],
                bends: vec![],
                scales: vec![(rpid, "top".into(), 0.45)],
            },
        ) {
            Ok(ed) => {
                assert_all_touches_preserved(
                    "H33c",
                    before,
                    ed.template.panels[0].polygon.as_ref().unwrap(),
                );
            }
            Err(msg) => {
                assert!(
                    before.lines.iter().any(|l| msg.contains(&l.id)),
                    "H33c refusal must name a line, got: {msg}"
                );
            }
        }
    }

    // --- 10. H35 (SplitBoundary) & H36 (CutAndExtend) self-intersecting sibling line names line ---
    {
        let mut base = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::from([(
                "top".into(),
                [DVec2::new(0.268, 0.345), DVec2::new(0.132, 0.345)],
            )]),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let top_pts = base.edge_points(2).unwrap();
        let pt_c = curves::arclength_point(&top_pts, 0.21);
        let split_len = authoring::edge_length(&base, "top").unwrap();
        let shift_vec = DVec2::new(7.060270e-6, -4.208498e-5);
        base.lines.push(sline(
            "L_hook_split",
            vec![
                pt_c,
                pt_c + DVec2::new(0.0, -0.05),
                pt_c + DVec2::new(0.03, -0.05),
                pt_c + DVec2::new(0.0, -0.005) + 0.45 * shift_vec,
            ],
            false,
        ));
        let t35 = make_template_with_poly(base.clone());
        let pid35 = t35.panels[0].id.clone();
        let err35 = authoring::apply(
            &t35,
            Command::SplitBoundary {
                panel: pid35,
                edge: "top".into(),
                at_m: 0.37 * split_len,
            },
        )
        .err()
        .expect("H35 SplitBoundary must refuse self-intersecting L_hook_split");
        assert!(
            err35.contains("L_hook_split"),
            "H35 SplitBoundary refusal must name L_hook_split, got: {err35}"
        );

        let mut base36 = base;
        base36.lines[0].id = "L_hook_ce".into();
        base36.lines.push(sline(
            "L_ext",
            vec![DVec2::new(0.252, 0.10), DVec2::new(0.252, 0.29)],
            false,
        ));
        let ext_hit =
            fashioncraft::garment::lines2d::extended_end(&base36, "L_ext", false).unwrap();
        let top_pts36 = base36.edge_points(2).unwrap();
        let mut at_m36 = 0.0;
        let mut best_d36 = f64::INFINITY;
        let mut acc36 = 0.0;
        for w in top_pts36.windows(2) {
            let ab = w[1] - w[0];
            let seg_len = ab.length();
            let s = ((ext_hit - w[0]).dot(ab) / ab.length_squared().max(1e-30)).clamp(0.0, 1.0);
            let d = ext_hit.distance(w[0] + ab * s);
            if d < best_d36 {
                best_d36 = d;
                at_m36 = acc36 + s * seg_len;
            }
            acc36 += seg_len;
        }
        let t36 = make_template_with_poly(base36);
        let pid36 = t36.panels[0].id.clone();
        let err36 = authoring::apply(
            &t36,
            Command::CutAndExtend {
                panel: pid36,
                line: "L_ext".into(),
                at_start: false,
                edge: "top".into(),
                at_m: at_m36,
            },
        )
        .err()
        .expect("H36 CutAndExtend must refuse self-intersecting L_hook_ce");
        assert!(
            err36.contains("L_hook_ce"),
            "H36 CutAndExtend refusal must name L_hook_ce, got: {err36}"
        );
    }

    // --- 11. H37: Command::RemovePoint curved interior touch at reflex corner ---
    {
        let poly37 = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.20, 0.06),
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec![
                "e1".into(),
                "e2".into(),
                "right".into(),
                "top".into(),
                "left".into(),
            ],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![InternalLine {
                id: "L_arch_touch".into(),
                points: vec![DVec2::new(0.12, 0.12), DVec2::new(0.28, 0.12)],
                tangents: vec![DVec2::new(0.04, -0.08), DVec2::new(0.04, 0.08)],
                closed: false,
                group: None,
            }],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let t37 = make_template_with_poly(poly37);
        let pid37 = t37.panels[0].id.clone();
        let err37 = authoring::apply(
            &t37,
            Command::RemovePoint {
                panel: pid37,
                point: 1,
            },
        )
        .err()
        .expect("H37 RemovePoint must refuse detaching curved L_arch_touch");
        assert!(
            err37.contains("L_arch_touch"),
            "H37 RemovePoint refusal must name L_arch_touch, got: {err37}"
        );
    }

    // --- 12. H40 (ScalePanel) & H41 (FitPieces) name collapsed straight-edge line ---
    {
        let poly40 = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![sline(
                "L_tiny_x",
                vec![
                    DVec2::new(0.20, 0.0),
                    DVec2::new(0.20005, 0.0),
                    DVec2::new(0.20005, 0.18),
                ],
                false,
            )],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let t40 = make_template_with_poly(poly40);
        let pid40 = t40.panels[0].id.clone();
        let err40 = authoring::apply(
            &t40,
            Command::ScalePanel {
                panel: pid40.clone(),
                scale: DVec2::new(0.01, 1.0),
            },
        )
        .err()
        .expect("H40 ScalePanel must refuse collapsing L_tiny_x");
        assert!(
            err40.contains("L_tiny_x"),
            "H40 ScalePanel refusal must name L_tiny_x, got: {err40}"
        );

        let err41 = authoring::apply(
            &t40,
            Command::FitPieces {
                scales: vec![(pid40, DVec2::new(0.01, 1.0))],
            },
        )
        .err()
        .expect("H41 FitPieces must refuse collapsing L_tiny_x");
        assert!(
            err41.contains("L_tiny_x"),
            "H41 FitPieces refusal must name L_tiny_x, got: {err41}"
        );
    }

    // --- 13. L3, H16, H42, H43: shapes::mirror / Mirror / LinkedMirror on slanted straight edge ---
    {
        let mat = Material::default();
        let slant_a = DVec2::new(0.0, 0.07);
        let slant_b = DVec2::new(0.37, 0.0);
        let poly_slant = PolygonPattern {
            points: vec![
                slant_a,
                slant_b,
                DVec2::new(0.37, 0.31),
                DVec2::new(0.0, 0.31),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::new(),
            holes: vec![],
            lines: vec![sline(
                "L_slant",
                vec![slant_a.lerp(slant_b, 0.334), DVec2::new(0.20, 0.20)],
                false,
            )],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let built_base = poly_slant.build(&mat).unwrap();
        assert_eq!(built_base.junction_vertices.len(), 1);
        for axis in [MirrorAxis::X, MirrorAxis::Y] {
            let mut m = poly_slant.clone();
            shapes::mirror(&mut m, axis, DVec2::new(0.37, 0.31));
            let bm = m.build(&mat).unwrap();
            assert_eq!(
                bm.junction_vertices.len(),
                1,
                "H16/L3 shapes::mirror({axis:?}) must keep outer T-junction"
            );
        }

        // H42: Command::Mirror
        let t42 = make_template_with_poly(poly_slant.clone());
        let pid42 = t42.panels[0].id.clone();
        let ed42 = authoring::apply(
            &t42,
            Command::Mirror {
                panel: pid42.clone(),
                axis: MirrorAxis::X,
                copy_side: None,
            },
        )
        .unwrap();
        assert_eq!(
            ed42.garment.junction_vertices.len(),
            1,
            "H42 Command::Mirror keeps junction"
        );

        // H43a & H43b: Command::LinkedMirror + TransformPointGroups
        let mut poly43 = poly_slant;
        poly43.lines.push(sline(
            "L_right",
            vec![DVec2::new(0.37, 0.18), DVec2::new(0.22, 0.18)],
            false,
        ));
        let t43 = make_template_with_poly(poly43);
        let pid43 = t43.panels[0].id.clone();
        let ed43a = authoring::apply(
            &t43,
            Command::LinkedMirror {
                panel: pid43.clone(),
                axis: MirrorAxis::X,
            },
        )
        .unwrap();
        assert_eq!(
            ed43a.garment.junction_vertices.len(),
            4,
            "H43a LinkedMirror must preserve both junctions on both partners"
        );
        let ed43b = authoring::apply(
            &ed43a.template,
            Command::TransformPointGroups {
                groups: vec![(pid43, vec![2])],
                pivot: DVec2::new(0.0, 0.31),
                rotation_degrees: 0.0,
                scale: DVec2::new(1.10, 1.0),
            },
        )
        .unwrap();
        for p in &ed43b.template.panels {
            let poly = p.polygon.as_ref().unwrap();
            let lr = poly.lines.iter().find(|l| l.id == "L_right").unwrap();
            assert!(
                min_outer_gap(poly, lr.points[0]) <= 1e-9,
                "H43b partner {} detached L_right",
                p.id
            );
        }
    }

    // --- 14. H38, H44, H45, H46, H47 regression guards (CurvePoint, Unfold, CutAndSew, SlashSpread, History + Grading + JSON reload) ---
    {
        // H38: CurvePoint
        let rich = make_rich_panel();
        let pid = rich.panels[0].id.clone();
        let before = rich.panels[0].polygon.as_ref().unwrap();
        let ed_str = authoring::apply(
            &rich,
            Command::CurvePoint {
                panel: pid.clone(),
                anchor: 2,
                curved: false,
            },
        )
        .unwrap();
        assert_all_touches_preserved(
            "H38_false",
            before,
            ed_str.template.panels[0].polygon.as_ref().unwrap(),
        );
        let ed_crv = authoring::apply(
            &rich,
            Command::CurvePoint {
                panel: pid.clone(),
                anchor: 0,
                curved: true,
            },
        )
        .unwrap();
        assert_all_touches_preserved(
            "H38_true",
            before,
            ed_crv.template.panels[0].polygon.as_ref().unwrap(),
        );

        // H44: Unfold across slanted fold edge
        let mut p44 = PolygonPattern {
            points: vec![
                DVec2::new(0.08, 0.0),
                DVec2::new(0.38, 0.0),
                DVec2::new(0.38, 0.30),
                DVec2::new(0.20, 0.30),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "fold".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::from([(
                "right".into(),
                [DVec2::new(0.42, 0.10), DVec2::new(0.42, 0.20)],
            )]),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let r_mid = curves::arclength_point(&p44.edge_points(1).unwrap(), 0.50);
        p44.lines = vec![
            sline("L_curv", vec![r_mid, DVec2::new(0.28, 0.15)], false),
            sline(
                "L_bot",
                vec![
                    DVec2::new(0.08, 0.0).lerp(DVec2::new(0.38, 0.0), 0.37),
                    DVec2::new(0.22, 0.12),
                ],
                false,
            ),
            sline(
                "L_fold_c",
                vec![DVec2::new(0.20, 0.30), DVec2::new(0.26, 0.20)],
                false,
            ),
        ];
        let t44 = make_template_with_poly(p44);
        let pid44 = t44.panels[0].id.clone();
        let ed44 = authoring::apply(
            &t44,
            Command::Unfold {
                panel: pid44,
                edge: "fold".into(),
            },
        )
        .unwrap();
        assert!(ed44.garment.junction_vertices.len() >= 5);

        // H45 (CutAndSew) & H46 (SlashSpread)
        let mut p45 = PolygonPattern {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
            subdivisions: 0,
            meshing: Some(MeshingSettings::default()),
            curves: BTreeMap::from([(
                "right".into(),
                [DVec2::new(0.44, 0.10), DVec2::new(0.44, 0.20)],
            )]),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: BTreeMap::new(),
        };
        let r_pt = curves::arclength_point(&p45.edge_points(1).unwrap(), 0.45);
        p45.lines = vec![
            sline(
                "L_cut",
                vec![DVec2::new(0.20, 0.0), DVec2::new(0.20, 0.30)],
                false,
            ),
            sline("L_right_curv", vec![r_pt, DVec2::new(0.28, 0.15)], false),
            sline(
                "L_left_str",
                vec![DVec2::new(0.0, 0.11), DVec2::new(0.12, 0.15)],
                false,
            ),
            sline(
                "S_box",
                vec![
                    DVec2::new(0.0, 0.20),
                    DVec2::new(0.08, 0.20),
                    DVec2::new(0.08, 0.28),
                    DVec2::new(0.0, 0.28),
                ],
                true,
            ),
        ];
        let t45 = make_template_with_poly(p45);
        let pid45 = t45.panels[0].id.clone();
        let ed45 = authoring::apply(
            &t45,
            Command::CutAndSew {
                panel: pid45.clone(),
                line: "L_cut".into(),
            },
        )
        .unwrap();
        assert!(ed45.garment.junction_vertices.len() >= 4);
        let ed46 = authoring::apply(
            &t45,
            Command::SlashSpread {
                panel: pid45,
                line: "L_cut".into(),
                degrees: 23.0,
                side: SpreadSide::Both,
            },
        )
        .unwrap();
        assert!(ed46.garment.junction_vertices.len() >= 4);

        // H47: Chained SetLength + SplitBoundary + Grading + History undo/redo + JSON reload
        let mut t47 = make_rich_panel();
        let pid47 = t47.panels[0].id.clone();
        t47.grading = Some(Grading {
            groups: vec![SizeGroup {
                id: "g1".into(),
                name: "Standard".into(),
                sizes: vec![
                    Size {
                        id: "M".into(),
                        name: "M".into(),
                        hidden: false,
                    },
                    Size {
                        id: "L".into(),
                        name: "L".into(),
                        hidden: false,
                    },
                ],
                base: "M".into(),
                active: Some("L".into()),
            }],
            panel_groups: BTreeMap::from([(pid47.clone(), "g1".into())]),
            panels: BTreeMap::from([(
                pid47.clone(),
                PanelRules {
                    points: BTreeMap::from([(
                        "right".into(),
                        Rule {
                            deltas: BTreeMap::from([("L".into(), DVec2::new(0.02, 0.0))]),
                            step: None,
                        },
                    )]),
                    proportional: Default::default(),
                    curves: BTreeMap::new(),
                    notches: vec![],
                },
            )]),
            graphics: BTreeMap::new(),
            measurements: vec![],
        });
        let g0 = t47.compile().unwrap();
        let sig0 = fashioncraft::fitting::mesh_signature(&t47, &g0);
        let mut hist = History::default();
        let mut cur = t47.clone();
        let ed1 = authoring::apply(
            &cur,
            Command::SetLength {
                panel: pid47.clone(),
                edge: "top".into(),
                length_m: 0.48,
                moving: SegmentEnd::End,
            },
        )
        .unwrap();
        hist.record_named(cur, "SetLength");
        cur = ed1.template;
        let top_len =
            authoring::edge_length(cur.panels[0].polygon.as_ref().unwrap(), "top").unwrap();
        let ed2 = authoring::apply(
            &cur,
            Command::SplitBoundary {
                panel: pid47.clone(),
                edge: "top".into(),
                at_m: 0.60 * top_len,
            },
        )
        .unwrap();
        hist.record_named(cur, "SplitBoundary");
        cur = ed2.template;
        let sig2 = fashioncraft::fitting::mesh_signature(&cur, &ed2.garment);
        let re: GarmentTemplate =
            serde_json::from_str(&serde_json::to_string_pretty(&cur).unwrap()).unwrap();
        let re_g = re.compile().unwrap();
        assert_eq!(fashioncraft::fitting::mesh_signature(&re, &re_g), sig2);
        // Line-order/reversal invariance after reload.
        let mut re_rev = re.clone();
        {
            let lines = &mut re_rev.panels[0].polygon.as_mut().unwrap().lines;
            lines.reverse();
            for l in lines.iter_mut() {
                if !l.closed {
                    l.points.reverse();
                    l.tangents.reverse();
                    for t in &mut l.tangents {
                        *t = -*t;
                    }
                }
            }
        }
        let re_rev_g = re_rev.compile().unwrap();
        assert_eq!(
            re_rev_g
                .mesh
                .uv
                .iter()
                .map(|p| (p.x.to_bits(), p.y.to_bits()))
                .collect::<Vec<_>>(),
            re_g.mesh
                .uv
                .iter()
                .map(|p| (p.x.to_bits(), p.y.to_bits()))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            re_rev_g
                .mesh
                .triangles
                .iter()
                .map(|t| t.vertices)
                .collect::<Vec<_>>(),
            re_g.mesh
                .triangles
                .iter()
                .map(|t| t.vertices)
                .collect::<Vec<_>>()
        );
        assert_eq!(re_rev_g.junction_vertices, re_g.junction_vertices);
        // 2-step undo & 2-step redo keeping active size "L".
        let undo_ed = hist
            .restore_steps_checked(&cur, false, 2, |_| Ok(()))
            .unwrap();
        assert_eq!(
            fashioncraft::fitting::mesh_signature(&undo_ed.template, &undo_ed.garment),
            sig0
        );
        let redo_ed = hist
            .restore_steps_checked(&undo_ed.template, true, 2, |_| Ok(()))
            .unwrap();
        assert_eq!(
            fashioncraft::fitting::mesh_signature(&redo_ed.template, &redo_ed.garment),
            sig2
        );
    }
}

#[test]
fn fix5_m2_split_boundary_and_cut_and_extend_keep_line_springs() {
    use fashioncraft::authoring::{self, Command};
    use fashioncraft::garment::{
        domain::InternalLine,
        meshing::MeshingSettings,
        template::{GarmentTemplate, LineKind, LineSpring},
    };

    for (label, kind, ratio, strength) in [
        ("elastic", LineKind::Elastic, 70.0, 30.0),
        ("tape", LineKind::Tape, 100.0, 50.0),
        ("puckering", LineKind::Puckering, 95.0, 20.0),
    ] {
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        t = authoring::apply(
            &t,
            Command::Polygon {
                points: vec![
                    DVec2::ZERO,
                    DVec2::new(0.40, 0.0),
                    DVec2::new(0.40, 0.30),
                    DVec2::new(0.0, 0.30),
                ],
                tangents: vec![],
                meshing: MeshingSettings::default(),
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let pid = t.panels[0].id.clone();
        let edge = t.panels[0].polygon.as_ref().unwrap().edges[0].clone();
        t.panels[0]
            .polygon
            .as_mut()
            .unwrap()
            .lines
            .push(InternalLine {
                id: "line_1".into(),
                points: vec![DVec2::new(0.20, 0.05), DVec2::new(0.20, 0.25)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
        let spring = LineSpring {
            panel: pid.clone(),
            line: edge.clone(),
            kind,
            ratio,
            strength,
        };
        let t_with_spring = authoring::apply(
            &t,
            Command::SetLineSpring {
                panel: pid.clone(),
                line: edge.clone(),
                spring: Some(spring.clone()),
            },
        )
        .unwrap()
        .template;
        let compiled_before = t_with_spring.compile().unwrap();
        let rest_before: f64 = compiled_before.lines.iter().map(|s| s.rest).sum();
        assert!(
            (rest_before - 0.40 * (ratio / 100.0)).abs() < 1e-6,
            "{label} before rest length: {rest_before}"
        );

        // 1. Command::SplitBoundary must duplicate the LineSpring onto the second half.
        let ed_split = authoring::apply(
            &t_with_spring,
            Command::SplitBoundary {
                panel: pid.clone(),
                edge: edge.clone(),
                at_m: 0.20,
            },
        )
        .unwrap();
        assert_eq!(
            ed_split.template.line_springs.len(),
            2,
            "{label} SplitBoundary must keep LineSpring on both halves"
        );
        let second_edge = format!("{edge}_2");
        assert!(
            ed_split.template.line_springs.iter().any(|s| {
                s.panel == pid
                    && s.line == second_edge
                    && s.kind == kind
                    && (s.ratio - ratio).abs() <= 1e-12
                    && (s.strength - strength).abs() <= 1e-12
            }),
            "{label} SplitBoundary missing LineSpring on '{second_edge}'"
        );
        let rest_split: f64 = ed_split.garment.lines.iter().map(|s| s.rest).sum();
        assert!(
            (rest_split - rest_before).abs() < 1e-6,
            "{label} SplitBoundary changed total spring rest length: {rest_before} -> {rest_split}"
        );

        // 2. Command::CutAndExtend must also duplicate the LineSpring onto the second half.
        let ed_ce = authoring::apply(
            &t_with_spring,
            Command::CutAndExtend {
                panel: pid.clone(),
                line: "line_1".into(),
                at_start: true,
                edge: edge.clone(),
                at_m: 0.20,
            },
        )
        .unwrap();
        assert_eq!(
            ed_ce.template.line_springs.len(),
            2,
            "{label} CutAndExtend must keep LineSpring on both halves"
        );
        assert!(
            ed_ce.template.line_springs.iter().any(|s| {
                s.panel == pid
                    && s.line == second_edge
                    && s.kind == kind
                    && (s.ratio - ratio).abs() <= 1e-12
                    && (s.strength - strength).abs() <= 1e-12
            }),
            "{label} CutAndExtend missing LineSpring on '{second_edge}'"
        );
        let rest_ce: f64 = ed_ce.garment.lines.iter().map(|s| s.rest).sum();
        assert!(
            (rest_ce - rest_before).abs() < 1e-6,
            "{label} CutAndExtend changed total spring rest length: {rest_before} -> {rest_ce}"
        );
    }
}

#[test]
fn fix5_m3_1_offset_extend_false_unclamped() {
    use fashioncraft::authoring::{self, Command};
    use fashioncraft::garment::{lines2d, meshing::MeshingSettings, template::GarmentTemplate};

    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();
    t = authoring::apply(
        &t,
        Command::Polygon {
            points: vec![
                DVec2::ZERO,
                DVec2::new(0.40, 0.0),
                DVec2::new(0.40, 0.30),
                DVec2::new(0.0, 0.30),
            ],
            tangents: vec![],
            meshing: MeshingSettings::default(),
            fabric,
            replace: false,
        },
    )
    .unwrap()
    .template;
    let pid = t.panels[0].id.clone();
    let mut poly = t.panels[0].polygon.clone().unwrap();
    let top = poly.edges[0].clone();
    poly.curves.insert(
        top.clone(),
        [DVec2::new(0.12, 0.045), DVec2::new(0.28, 0.045)],
    );
    t = authoring::apply(
        &t,
        Command::Shape {
            panel: pid.clone(),
            polygon: poly,
        },
    )
    .unwrap()
    .template;
    let ed = authoring::apply(
        &t,
        Command::OffsetAsLines {
            panel: pid,
            path: Some(top),
            count: 3,
            distance_m: 0.025,
            reverse: false,
            extend: false,
        },
    )
    .unwrap();
    let after = ed.template.panels[0].polygon.as_ref().unwrap();
    assert_eq!(after.lines.len(), 3);
    let mut unclamped_count = 0usize;
    let mut clamped_count = 0usize;
    for line in &after.lines {
        let n = line.points.len();
        for i in 1..n.saturating_sub(1) {
            let (a, p, b) = (line.points[i - 1], line.points[i], line.points[i + 1]);
            if (p - a).angle_to(b - p).abs().to_degrees() < 35.0 {
                let expected = (b - a) / 6.0;
                if line.tangents[i].distance(expected) <= 1e-15 {
                    unclamped_count += 1;
                } else {
                    // Only allowed when the unclamped Catmull-Rom handle on an adjacent span
                    // actually shoots outside the fabric boundary `[0, 0.40] x [0, 0.30]`.
                    let prev_c2 = p - expected;
                    let next_c1 = p + expected;
                    let leaves_box = |q: DVec2| q.x < 0.0 || q.x > 0.40 || q.y < 0.0 || q.y > 0.30;
                    assert!(
                        leaves_box(prev_c2) || leaves_box(next_c1),
                        "M3.1 tangent at {}[{i}] was clamped even though unclamped controls stay inside fabric: got {:?}, expected {:?}",
                        line.id,
                        line.tangents[i],
                        expected
                    );
                    clamped_count += 1;
                }
            }
        }
    }
    assert!(
        unclamped_count >= 35 && clamped_count <= 4,
        "M3.1 expected ordinary interior anchors unclamped (got unclamped={unclamped_count}, clamped={clamped_count})"
    );

    // Direct `line_from_polyline` must also return unclamped `(b - a) / 6.0`.
    let uneven = vec![
        DVec2::new(0.0, 0.0),
        DVec2::new(0.01, 0.001),
        DVec2::new(0.10, 0.012),
        DVec2::new(0.15, 0.020),
    ];
    let direct = lines2d::line_from_polyline("direct".into(), &uneven).unwrap();
    let expected_t1 = (direct.points[2] - direct.points[0]) / 6.0;
    assert!(
        direct.tangents[1].distance(expected_t1) <= 1e-15,
        "M3.1 line_from_polyline must not clamp tangents unconditionally"
    );
}

#[test]
fn fix5_m3_2_encroached_split_refinement_error_names_lines() {
    use fashioncraft::garment::{
        domain::InternalLine, meshing::MeshingSettings, polygon::PolygonPattern,
    };
    use fashioncraft::model::Material;

    let poly = PolygonPattern {
        points: vec![
            DVec2::new(0.4, 0.3),
            DVec2::new(0.0, 0.3),
            DVec2::new(0.0, 0.0),
            DVec2::new(0.4, 0.0),
        ],
        edges: vec!["e2".into(), "e1".into(), "e0".into(), "e3".into()],
        subdivisions: 0,
        meshing: Some(MeshingSettings {
            target_edge_m: 0.025,
            anisotropy: 1.0,
            axis_degrees: 180.0,
            min_angle_degrees: 25.0,
            max_vertices: 20_000,
            quads: false,
            refine: vec![],
        }),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![
            InternalLine {
                id: "L0".into(),
                points: vec![
                    DVec2::new(0.19541338086473584, 0.1599486455287307),
                    DVec2::new(0.29368652981766485, 0.17845238014840745),
                ],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            },
            InternalLine {
                id: "L1".into(),
                points: vec![
                    DVec2::new(0.20118832796656794, 0.194095678464925),
                    DVec2::new(0.28791158271260026, 0.14430534721221314),
                ],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            },
            InternalLine {
                id: "L2".into(),
                points: vec![
                    DVec2::new(0.2739312128318967, 0.20965717741063108),
                    DVec2::new(0.24454995534206855, 0.16920051283832552),
                ],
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
    let mat = Material::default();
    let err = poly
        .build(&mat)
        .err()
        .expect("M3.2 reproducer should refuse sub-nanometre encroached micro-edge");
    assert!(
        err.contains("'L0'") || err.contains("'L1'") || err.contains("'L2'"),
        "M3.2 refinement error must name offending lines, got: {err}"
    );
}
