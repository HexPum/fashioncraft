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
    poly_with_line.lines.push(fashioncraft::garment::domain::InternalLine {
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
        if x == 0.0 { 0.0f64.to_bits() } else { x.to_bits() }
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
        let k0 = sline("K0", vec![c - DVec2::new(0.05, 0.0), c + DVec2::new(0.05, 0.0)]);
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
                sline("L1", vec![DVec2::new(0.10, 0.15), DVec2::new(0.12, 0.1507015)]),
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
                sline("L1", vec![DVec2::new(0.100000, 0.15), DVec2::new(0.0, 0.03)]),
                sline("L2", vec![DVec2::new(0.100007, 0.15), DVec2::new(0.04, 0.27)]),
                sline("L3", vec![DVec2::new(0.100015, 0.15), DVec2::new(0.28, 0.27)]),
                sline("L4", vec![DVec2::new(0.100024, 0.15), DVec2::new(0.28, 0.03)]),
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
            vec![
                DVec2::new(0.05, 0.150000125),
                DVec2::new(0.35, 0.150000125),
            ],
        );
        let p4 = rect(0.40, 0.30, vec![l1, l2, l3, l4]);
        assert_with_mirrors("H04b", &p4, size);
    }

    // H05a (60 deg) and H05b (~2.0 deg) in Arranged mode (with L_touch per H05 spec).
    {
        let l_touch = sline("L_touch", vec![DVec2::new(0.0, 0.04), DVec2::new(0.08, 0.04)]);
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
                sline("L1", vec![DVec2::new(0.03, 0.15 - dy), DVec2::new(0.27, 0.15 + dy)]),
                sline("L2", vec![DVec2::new(0.03, 0.15 + dy), DVec2::new(0.27, 0.15 - dy)]),
                sline("L3", vec![DVec2::new(0.150013, 0.15), DVec2::new(0.40, 0.15)]),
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
                sline("Lt", vec![DVec2::new(0.150013, 0.15), DVec2::new(0.40, 0.15)]),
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
                sline("La", vec![DVec2::new(0.20, 0.150008), DVec2::new(0.12, 0.27)]),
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
                sline("L2", vec![DVec2::new(0.15, 0.150006), DVec2::new(0.40, 0.150006)]),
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
                sline("L3", vec![DVec2::new(0.220009, 0.14), DVec2::new(0.36, 0.14)]),
                sline("L4", vec![DVec2::new(0.220004, 0.04), DVec2::new(0.26, 0.26)]),
            ],
        );
        p15.holes.push(cw_hole("h1", 0.26, 0.06, 0.33, 0.13));
        let (ok, _) = assert_with_mirrors("H15", &p15, size);
        assert!(ok);
    }
}
