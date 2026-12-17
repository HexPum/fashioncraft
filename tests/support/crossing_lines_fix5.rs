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
