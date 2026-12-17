//! DXF-AAMA and DXF-ASTM: a sample garment goes out in both dialects and comes back with its
//! pieces, boundary lengths (under 0.1 mm apart), seam allowances, notches and grain; files
//! written by hand from the public descriptions read as they should, unsupported entities
//! listed rather than dropped.
use fashioncraft::garment::{
    GarmentTemplate,
    domain::InternalLine,
    dxf_aama::{
        Dialect, NotchShape, PatternFile, Quantity, ReadOptions, Units, WriteOptions, detect, read,
        template::{self, PieceOptions},
        write,
    },
    markings::{Notch, NotchKind, polyline_length},
    meshing::MeshingSettings,
    polygon::PolygonPattern,
    presets::{TshirtMeasurements, tshirt},
    template::CutInfo,
    trims::{Trim, TrimKind},
};
use glam::{DVec2, DVec3};
use std::{collections::BTreeMap, path::PathBuf};

/// A T-shirt with a scooped neckline and shaped sides, its allowances, slit and V notches,
/// and a bias-cut pocket with a placement line.
fn sample() -> GarmentTemplate {
    let mut t = tshirt(&TshirtMeasurements::default(), 0).unwrap();
    t.name = "Sample T-shirt".into();
    for (panel, name) in t.panels.iter_mut().zip(["Front", "Back"]) {
        panel.name = name.into();
        let poly = panel.polygon.as_mut().unwrap();
        let p = poly.points.clone();
        let (a, b) = (p[0], p[1]);
        poly.curves.insert(
            "neck-left".into(),
            [
                a + DVec2::new(0., (b.y - a.y) * 0.6),
                b - DVec2::new((b.x - a.x) * 0.5, 0.),
            ],
        );
        let (c, d) = (p[2], p[3]);
        poly.curves.insert(
            "neck-right".into(),
            [
                c + DVec2::new((d.x - c.x) * 0.5, 0.),
                d + DVec2::new(0., (c.y - d.y) * 0.6),
            ],
        );
        let (u, h) = (p[7], p[8]);
        poly.curves.insert(
            "side-right".into(),
            [
                u + (h - u) / 3. - DVec2::new(0.015, 0.),
                u + (h - u) * 2. / 3. - DVec2::new(0.015, 0.),
            ],
        );
        let (h, u) = (p[9], p[10]);
        poly.curves.insert(
            "side-left".into(),
            [
                h + (u - h) / 3. + DVec2::new(0.015, 0.),
                h + (u - h) * 2. / 3. + DVec2::new(0.015, 0.),
            ],
        );
        for edge in poly.edges.clone() {
            let width = match edge.as_str() {
                "hem" => 0.025,
                "neck-left" | "neck-bottom" | "neck-right" => 0.006,
                "cuff-left" | "cuff-right" => 0.02,
                _ => 0.01,
            };
            poly.seam_allowances.insert(edge, width);
        }
        let notch = |at, length, kind| Notch::new(at, length, kind);
        poly.notches = BTreeMap::from([
            ("side-right".into(), vec![notch(0.4, 0.005, NotchKind::V)]),
            ("side-left".into(), vec![notch(0.6, 0.005, NotchKind::V)]),
            (
                "shoulder-right".into(),
                vec![notch(0.5, 0.005, NotchKind::Slit)],
            ),
            (
                "shoulder-left".into(),
                vec![notch(0.5, 0.005, NotchKind::Slit)],
            ),
            (
                "neck-bottom".into(),
                vec![notch(0.5, 0.004, NotchKind::Slit)],
            ),
            (
                "hem".into(),
                vec![
                    notch(0.25, 0.005, NotchKind::Slit),
                    notch(0.5, 0.005, NotchKind::V),
                ],
            ),
        ]);
    }
    let mut pocket = t.panels[0].clone();
    pocket.id = "pocket".into();
    pocket.name = "Pocket".into();
    pocket.grain_degrees = 45.;
    pocket.pattern.width = 0.14;
    pocket.pattern.height = 0.16;
    pocket.placement.translation = DVec3::new(1.5, 1.2, 0.3);
    let edges = ["top", "right", "bottom-right", "bottom-left", "left"];
    pocket.polygon = Some(PolygonPattern {
        points: vec![
            DVec2::new(0., 0.),
            DVec2::new(0.14, 0.),
            DVec2::new(0.14, 0.13),
            DVec2::new(0.07, 0.16),
            DVec2::new(0., 0.13),
        ],
        edges: edges.iter().map(|e| e.to_string()).collect(),
        subdivisions: 0,
        meshing: t.panels[0].polygon.as_ref().unwrap().meshing.clone(),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![InternalLine {
            id: "placement".into(),
            points: vec![DVec2::new(0.02, 0.04), DVec2::new(0.12, 0.04)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        }],
        target_lengths: BTreeMap::new(),
        seam_allowances: edges
            .iter()
            .map(|e| (e.to_string(), if *e == "top" { 0.025 } else { 0.01 }))
            .collect(),
        notches: BTreeMap::from([
            (
                "right".into(),
                vec![Notch::new(0.025 / 0.13, 0.005, NotchKind::Slit)],
            ),
            (
                "left".into(),
                vec![Notch::new(1. - 0.025 / 0.13, 0.005, NotchKind::Slit)],
            ),
        ]),
        corner_treatments: Default::default(),
    });
    t.panels.push(pocket);
    t.compile().unwrap();
    t
}

fn options() -> PieceOptions {
    PieceOptions {
        size: "M".into(),
        quantities: BTreeMap::from([("pocket".into(), Quantity { right: 2, left: 0 })]),
        panels: None,
    }
}

fn write_options(dialect: Dialect, units: Units) -> WriteOptions {
    WriteOptions {
        dialect,
        units,
        style: "Sample T-shirt".into(),
        sample_size: "M".into(),
        author: "FashionCraft;FashionCraft;test".into(),
        created: None,
        grade_rule_table: String::new(),
    }
}

fn export(t: &GarmentTemplate, dialect: Dialect, units: Units) -> String {
    let pieces = template::pieces(t, &options()).unwrap();
    let bytes = write(&pieces, &write_options(dialect, units)).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.is_ascii(), "apparel DXF text is 7-bit ASCII");
    text
}

fn bounds_min(points: &[DVec2]) -> DVec2 {
    points
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |lo, p| lo.min(*p))
}

/// The original panel against the piece read back: the same boundaries, each as long as
/// before, with the same allowance and notches; the same grain axis; the same lines.
/// The worst differences seen, metres: boundary length, allowance, notch position.
#[derive(Default, Debug)]
struct Worst {
    length: f64,
    allowance: f64,
    notch: f64,
}

fn compare(original: &PolygonPattern, grain: f64, piece: &template::Converted, worst: &mut Worst) {
    let back = &piece.polygon;
    let lo = bounds_min(&original.outer_points().unwrap());
    assert_eq!(
        back.points.len(),
        original.points.len(),
        "every boundary comes back as one boundary"
    );
    let n = back.points.len();
    for i in 0..original.points.len() {
        let a = original.points[i] - lo;
        let b = original.points[(i + 1) % original.points.len()] - lo;
        let j = (0..n)
            .find(|j| {
                back.points[*j].distance(a) < 2e-5 && back.points[(j + 1) % n].distance(b) < 2e-5
            })
            .unwrap_or_else(|| panic!("boundary {} not found", original.edges[i]));
        let (name, other) = (&original.edges[i], &back.edges[j]);
        let length = polyline_length(&original.edge_points(i).unwrap());
        let again = polyline_length(&back.edge_points(j).unwrap());
        worst.length = worst.length.max((length - again).abs());
        worst.allowance = worst
            .allowance
            .max((original.allowance_of(name) - back.allowance_of(other)).abs());
        assert!(
            (length - again).abs() < 0.0001,
            "{name}: {:.4} mm became {:.4} mm",
            length * 1000.,
            again * 1000.
        );
        assert!(
            (original.allowance_of(name) - back.allowance_of(other)).abs() < 2e-5,
            "{name}: allowance {} became {}",
            original.allowance_of(name),
            back.allowance_of(other)
        );
        let before = original.notches.get(name).cloned().unwrap_or_default();
        let after = back.notches.get(other).cloned().unwrap_or_default();
        assert_eq!(before.len(), after.len(), "{name}: notches");
        for (x, y) in before.iter().zip(&after) {
            worst.notch = worst.notch.max((x.at * length - y.at * again).abs());
            assert!(
                (x.at * length - y.at * again).abs() < 0.0001,
                "{name}: notch moved"
            );
            assert!(
                (x.length_m - y.length_m).abs() < 1e-5,
                "{name}: notch depth"
            );
            assert_eq!(x.kind, y.kind, "{name}: notch kind");
        }
    }
    let axis = grain.rem_euclid(180.);
    let gap = (axis - piece.grain_degrees).abs();
    assert!(
        gap.min(180. - gap) <= 0.01,
        "grain {grain} became {}",
        piece.grain_degrees
    );
    assert_eq!(back.lines.len(), original.lines.len());
    for (x, y) in original.lines.iter().zip(&back.lines) {
        let (xs, ys) = (x.samples().unwrap(), y.samples().unwrap());
        assert!((xs[0] - lo).distance(ys[0]) < 2e-5);
        assert!((*xs.last().unwrap() - lo).distance(*ys.last().unwrap()) < 2e-5);
    }
}

fn round_trip(dialect: Dialect, units: Units) -> PatternFile {
    let t = sample();
    let text = export(&t, dialect, units);
    let file = read(&text, ReadOptions::default()).unwrap();
    assert_eq!(file.dialect, dialect);
    assert_eq!(file.units, Some(units));
    assert_eq!(file.units_source, "Units text");
    assert!(file.issues.is_empty(), "{:#?}", file.issues);
    assert_eq!(file.style, "Sample T-shirt");
    assert_eq!(file.sample_size, "M");
    assert_eq!(file.pieces.len(), 3);
    let mut worst = Worst::default();
    for (panel, piece) in t.panels.iter().zip(&file.pieces) {
        assert_eq!(piece.name, panel.name);
        assert_eq!(piece.size, "M");
        assert_eq!(piece.material, t.fabrics[0].name);
        let expected = if panel.id == "pocket" { 2 } else { 1 };
        assert_eq!(
            piece.quantity,
            Quantity {
                right: expected,
                left: 0
            }
        );
        assert!(piece.sew.is_some(), "the sew line is written apart");
        let converted = template::convert(piece).unwrap();
        assert!(converted.notes.is_empty(), "{:?}", converted.notes);
        compare(
            panel.polygon.as_ref().unwrap(),
            panel.grain_degrees,
            &converted,
            &mut worst,
        );
    }
    eprintln!(
        "{dialect:?} {units:?}: worst boundary length {:.4} mm, allowance {:.4} mm, notch {:.4} mm",
        worst.length * 1000.,
        worst.allowance * 1000.,
        worst.notch * 1000.
    );
    // The whole import adds the three pieces as panels that compile.
    let edit = template::prepare(
        &t,
        &file,
        &[0, 1, 2],
        &t.fabrics[0].id,
        MeshingSettings {
            target_edge_m: 0.03,
            ..Default::default()
        },
        DVec3::new(3., 1.5, 0.),
    )
    .unwrap();
    assert_eq!(edit.template.panels.len(), 6);
    file
}

#[test]
fn aama_round_trip_in_millimetres() {
    round_trip(Dialect::Aama, Units::Millimetres);
}

#[test]
fn astm_round_trip_in_millimetres() {
    round_trip(Dialect::Astm, Units::Millimetres);
}

#[test]
fn both_round_trip_in_inches() {
    round_trip(Dialect::Aama, Units::Inches);
    round_trip(Dialect::Astm, Units::Inches);
}

#[test]
fn the_dialects_differ_in_the_version_line_only_for_these_pieces() {
    let t = sample();
    let aama = export(&t, Dialect::Aama, Units::Millimetres);
    let astm = export(&t, Dialect::Astm, Units::Millimetres);
    assert!(!aama.contains("ASTM"));
    assert!(astm.contains("ASTM/D13 Proposal 1 Version: D 6673-04"));
    assert_eq!(detect(&aama), None);
    assert_eq!(detect(&astm), Some(Dialect::Astm));
    for text in [&aama, &astm] {
        assert!(text.contains("Units: METRIC"));
        assert!(text.contains("Piece Name: Front"));
        assert!(text.contains("Quantity: 2,0"));
        assert!(text.contains("AC1009"));
    }
    // V notches carry their opening; slits none.
    let file = read(&astm, ReadOptions::default()).unwrap();
    let front = &file.pieces[0];
    let v = front
        .notches
        .iter()
        .filter(|n| n.shape == NotchShape::V)
        .count();
    let slit = front
        .notches
        .iter()
        .filter(|n| n.shape == NotchShape::Slit)
        .count();
    assert_eq!((v, slit), (3, 4));
}

#[test]
fn accents_are_written_without_them_and_names_stay_unique() {
    let mut t = sample();
    t.panels[0].name = "Delantero puño".into();
    t.panels[1].name = "Delantero puño".into();
    let text = export(&t, Dialect::Aama, Units::Millimetres);
    let file = read(&text, ReadOptions::default()).unwrap();
    assert_eq!(file.pieces[0].name, "Delantero puno");
    assert_eq!(file.pieces[1].name, "Delantero puno 2");
}

#[test]
fn a_file_without_units_asks_for_a_scale() {
    let text = export(&sample(), Dialect::Aama, Units::Millimetres)
        .replace("Units: METRIC", "Note: none")
        .replace("$INSUNITS\n 70\n4", "$INSUNITS\n 70\n0");
    let error = read(&text, ReadOptions::default()).unwrap_err();
    assert!(error.contains("units"), "{error}");
    let file = read(
        &text,
        ReadOptions {
            metres_per_unit: Some(0.001),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(file.units_source, "chosen scale");
}

#[test]
fn a_plain_drawing_is_not_taken_for_a_pattern() {
    let plain =
        "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n1\n21\n1\n0\nENDSEC\n0\nEOF\n";
    let error = read(plain, ReadOptions::default()).unwrap_err();
    assert!(error.contains("No pattern pieces"), "{error}");
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/dxf-aama")
        .join(name)
}

fn load(name: &str) -> PatternFile {
    let text = std::fs::read_to_string(fixture(name)).unwrap();
    read(&text, ReadOptions::default()).unwrap()
}

fn reasons(file: &PatternFile) -> Vec<String> {
    file.issues
        .iter()
        .map(|i| {
            format!(
                "{} | {} | {} | {} | {}",
                i.piece, i.layer, i.entity, i.reason, i.count
            )
        })
        .collect()
}

/// Written by hand from the public descriptions, not by FashionCraft: an AAMA file in
/// millimetres with an arc on the outline, notches as points and as a line, and entities
/// FashionCraft does not take, which must be listed.
#[test]
fn handmade_aama_file() {
    let file = load("handmade-aama.dxf");
    assert_eq!(file.dialect, Dialect::Aama);
    assert_eq!(
        file.dialect_reason,
        "no ASTM version text or ASTM-only layers"
    );
    assert_eq!(file.units, Some(Units::Millimetres));
    assert_eq!(file.style, "Camisa prueba");
    assert_eq!(file.pieces.len(), 2);

    let front = &file.pieces[0];
    assert_eq!(front.name, "Delantero");
    assert_eq!(front.size, "M", "the sample size when the piece names none");
    assert_eq!(front.quantity, Quantity { right: 1, left: 1 });
    assert_eq!(front.material, "Denim");
    assert_eq!(front.annotations, vec!["Lavar a 30 C".to_string()]);
    assert_eq!(front.drill_holes.len(), 1);
    assert_eq!(front.notches.len(), 3);
    let piece = template::convert(front).unwrap();
    let poly = &piece.polygon;
    // 200 × 300 mm sew line with a 50 mm round corner: four straight boundaries and the arc
    // as one cubic.
    assert_eq!(poly.points.len(), 5);
    assert_eq!(poly.curves.len(), 1);
    let perimeter: f64 = (0..5)
        .map(|i| polyline_length(&poly.edge_points(i).unwrap()))
        .sum();
    let expected = 0.2 + 0.25 + 0.15 + 0.3 + std::f64::consts::FRAC_PI_2 * 0.05;
    assert!((perimeter - expected).abs() < 0.0002, "{perimeter}");
    for width in poly.seam_allowances.values() {
        assert!((width - 0.01).abs() < 2e-5, "{width}");
    }
    assert_eq!(poly.seam_allowances.len(), 5);
    let mut kinds: Vec<(f64, NotchKind)> = poly
        .notches
        .values()
        .flatten()
        .map(|n| ((n.length_m * 1e4).round() / 10., n.kind))
        .collect();
    kinds.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        kinds,
        vec![
            (5., NotchKind::Slit),
            (5., NotchKind::Slit),
            (6., NotchKind::V)
        ]
    );
    assert!((piece.grain_degrees - 90.).abs() < 1e-9);
    assert_eq!(poly.lines.len(), 1);
    assert!(piece.notes.iter().any(|n| n.contains("drill hole")));
    assert!(piece.notes.iter().any(|n| n.contains("Lavar a 30 C")));

    let pocket = &file.pieces[1];
    assert_eq!(pocket.name, "Bolsillo");
    assert!(pocket.sew.is_none(), "cut line only: no allowance");
    let piece = template::convert(pocket).unwrap();
    assert_eq!(
        piece.polygon.points.len(),
        4,
        "boundary drawn as four lines"
    );
    assert!(piece.polygon.seam_allowances.is_empty());
    assert!((piece.grain_degrees - 90.).abs() < 1e-9);
    // Its mirror line runs along its left boundary: a half cut on the fold, kept as drawn.
    assert!(pocket.mirror.is_some());
    let fold = piece.fold_edge.as_deref().expect("fold boundary");
    let k = piece.polygon.edges.iter().position(|e| e == fold).unwrap();
    let (a, b) = (
        piece.polygon.points[k],
        piece.polygon.points[(k + 1) % piece.polygon.points.len()],
    );
    assert!(a.x.abs() < 1e-9 && b.x.abs() < 1e-9, "{a} {b}");

    let listed = reasons(&file);
    assert!(
        !listed.iter().any(|l| l.contains("| 6 |")),
        "the mirror line is read: {listed:#?}"
    );
    for expected in [
        "Bolsillo | 8 | SPLINE | SPLINE entities are not part of the apparel layers | 1",
        "Bolsillo | CORTE | LINE | Not on a numbered AAMA/ASTM layer | 1",
    ] {
        assert!(
            listed.iter().any(|l| l == expected),
            "{expected}\n{listed:#?}"
        );
    }
    // Grade rule numbers on the turn points' layer are read as such; they grade the piece
    // with a rule table beside the file (tests/grading.rs).
    let rules: Vec<i64> = file.pieces[0].grade_points.iter().map(|g| g.rule).collect();
    assert_eq!(rules, [1, 2]);
    assert!(
        !listed.iter().any(|l| l.contains("grade rule numbers")),
        "{listed:#?}"
    );
}

/// Written by hand: an ASTM file in inches with its version line, a piece inserted turned
/// 90°, ASTM notch shapes, a cutout and a quality curve.
#[test]
fn handmade_astm_file() {
    let file = load("handmade-astm.dxf");
    assert_eq!(file.dialect, Dialect::Astm);
    assert_eq!(file.dialect_reason, "ASTM version text");
    assert_eq!(file.units, Some(Units::Inches));
    assert_eq!(file.pieces.len(), 2);

    let yoke = &file.pieces[0];
    assert_eq!(yoke.name, "Back Yoke");
    assert_eq!(yoke.size, "8");
    assert_eq!(yoke.quantity, Quantity { right: 2, left: 0 });
    let shapes: Vec<NotchShape> = yoke.notches.iter().map(|n| n.shape).collect();
    assert_eq!(
        shapes,
        vec![NotchShape::T, NotchShape::Check, NotchShape::Slit]
    );
    let piece = template::convert(yoke).unwrap();
    // 12 × 4 in sew line, inserted turned 90°: its size is swapped on the board.
    assert!(
        (piece.size.x - 4. * 0.0254).abs() < 1e-6,
        "{:?}",
        piece.size
    );
    assert!((piece.size.y - 12. * 0.0254).abs() < 1e-6);
    for width in piece.polygon.seam_allowances.values() {
        assert!((width - 0.375 * 0.0254).abs() < 2e-5, "{width}");
    }
    assert_eq!(piece.polygon.notches.values().flatten().count(), 3);
    assert!(
        piece
            .notes
            .iter()
            .any(|n| n.contains("A T notch came in as a slit"))
    );
    // Horizontal in the block, turned 90° by its insert: vertical.
    assert!(
        (piece.grain_degrees - 90.).abs() < 1e-6,
        "{}",
        piece.grain_degrees
    );
    assert!(piece.notes.iter().any(|n| n.contains("Rotation: 0")));

    let cuff = &file.pieces[1];
    assert_eq!(cuff.cutouts.len(), 1);
    let piece = template::convert(cuff).unwrap();
    assert_eq!(piece.polygon.holes.len(), 1);
    assert!(
        reasons(&file)
            .iter()
            .any(|l| l.contains("Quality validation curves are not imported"))
    );
    let t = sample();
    let edit = template::prepare(
        &t,
        &file,
        &[0, 1],
        &t.fabrics[0].id,
        MeshingSettings {
            target_edge_m: 0.02,
            ..Default::default()
        },
        DVec3::new(3., 1.5, 0.),
    )
    .unwrap();
    assert_eq!(edit.template.panels.len(), 5);
}

/// Written by hand: an AAMA file whose piece texts (`Piece Name:`, `Quantity:`, `Category:`)
/// all sit on the annotation layer 15, with a mirror line, a drill hole and a free note.
#[test]
fn handmade_layer_15_file() {
    let file = load("handmade-layer15-aama.dxf");
    assert_eq!(file.dialect, Dialect::Aama);
    assert_eq!(file.style, "Capa quince");
    assert!(file.issues.is_empty(), "{:#?}", reasons(&file));
    assert_eq!(file.pieces.len(), 1);
    let sleeve = &file.pieces[0];
    assert_eq!(
        sleeve.name, "Manga",
        "Piece Name on layer 15 names the piece"
    );
    assert_eq!(sleeve.quantity, Quantity { right: 1, left: 1 });
    assert_eq!(sleeve.size, "S");
    assert_eq!(sleeve.category, "Forro");
    assert_eq!(
        sleeve.annotations,
        vec!["Cortar con el derecho arriba".to_string()]
    );
    assert_eq!(sleeve.drill_holes.len(), 1);
    let converted = template::convert(sleeve).unwrap();
    assert!(converted.fold_edge.is_some());
    assert!(
        !converted.notes.iter().any(|n| n.contains("Piece Name")),
        "{:?}",
        converted.notes
    );
    let t = sample();
    let edit = template::prepare(
        &t,
        &file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings {
            target_edge_m: 0.03,
            ..Default::default()
        },
        DVec3::new(3., 1.5, 0.),
    )
    .unwrap();
    assert_eq!(edit.template.panels.last().unwrap().name, "Manga");
}

/// A front with six buttons and a buttonhole: six drill holes on layer 13, inside the cut
/// line where the buttons are, and the buttonhole as an internal line along its slit.
#[test]
fn buttons_and_buttonholes_go_out_as_workshop_marks() {
    let mut t = sample();
    let front = t.panels[0].clone();
    let outline = front.polygon.as_ref().unwrap().outer_points().unwrap();
    let (lo, hi) = outline.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let x = (lo.x + hi.x) * 0.5;
    let centres: Vec<DVec2> = (0..6)
        .map(|k| DVec2::new(x, lo.y + (hi.y - lo.y) * (0.3 + 0.1 * k as f64)))
        .collect();
    for (k, c) in centres.iter().enumerate() {
        t.trims.push(Trim {
            id: format!("button_{k}"),
            panel_id: front.id.clone(),
            kind: TrimKind::Button {
                center_m: *c,
                diameter_m: 0.012,
            },
        });
    }
    let (start, end) = (
        DVec2::new(x - 0.03, centres[0].y),
        DVec2::new(x - 0.01, centres[0].y),
    );
    t.trims.push(Trim {
        id: "hole_0".into(),
        panel_id: front.id.clone(),
        kind: TrimKind::Buttonhole {
            start_m: start,
            end_m: end,
            width_m: 0.004,
        },
    });
    t.compile().unwrap();
    let text = export(&t, Dialect::Aama, Units::Millimetres);
    assert_eq!(
        text.matches(
            "POINT
  8
13
"
        )
        .count(),
        6
    );
    let file = read(&text, ReadOptions::default()).unwrap();
    assert!(file.issues.is_empty(), "{:#?}", file.issues);
    let piece = &file.pieces[0];
    assert_eq!(piece.drill_holes.len(), 6);
    let cut = &piece.cut.points;
    let inside = |p: DVec2| {
        let mut yes = false;
        for i in 0..cut.len() {
            let (a, b) = (cut[i], cut[(i + 1) % cut.len()]);
            if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                yes = !yes;
            }
        }
        yes
    };
    assert!(piece.drill_holes.iter().all(|p| inside(*p)));
    // Back in material coordinates, each drill hole is on its button's centre.
    let converted = template::convert(piece).unwrap();
    let material_lo = bounds_min(&outline);
    let file_lo = piece
        .sew_line()
        .points
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |lo, p| lo.min(*p));
    let file_hi_y = piece
        .sew_line()
        .points
        .iter()
        .fold(f64::NEG_INFINITY, |hi, p| hi.max(p.y));
    for (c, d) in centres.iter().zip(&piece.drill_holes) {
        let back = DVec2::new(d.x - file_lo.x, file_hi_y - d.y);
        assert!(
            (back - (*c - material_lo)).length() < 2e-5,
            "{c} came back at {back}"
        );
    }
    assert!(
        converted
            .notes
            .iter()
            .any(|n| n.contains("6 drill hole(s)"))
    );
    // The buttonhole is one more internal line, from its start to its end.
    let front_lines = t.panels[0].polygon.as_ref().unwrap().lines.len();
    assert_eq!(converted.polygon.lines.len(), front_lines + 1);
    let slit = converted.polygon.lines.last().unwrap();
    assert!((slit.points[0] - (start - material_lo)).length() < 2e-5);
    assert!((slit.points[1] - (end - material_lo)).length() < 2e-5);
    // The other pieces carry no marks, and the files without trims are as before
    // (`sample_files_are_current_and_reopen`).
    assert!(file.pieces[1].drill_holes.is_empty());
}

/// The pieces' own cutting data goes into the file (quantity, fold line, category, notes)
/// and comes back into the new panels; an export's own quantities still win.
#[test]
fn cutting_data_goes_out_and_comes_back() {
    let mut t = sample();
    t.panels[0].cutting = CutInfo {
        right: 1,
        left: 1,
        ..Default::default()
    };
    // The pocket is a half cut on the fold along its straight left boundary.
    t.panels[2].cutting = CutInfo {
        right: 2,
        left: 0,
        fold_edge: Some("left".into()),
        category: "Lining".into(),
        notes: vec!["Nap up".into()],
    };
    t.compile().unwrap();
    let own = PieceOptions {
        size: "M".into(),
        ..Default::default()
    };
    let pieces = template::pieces(&t, &own).unwrap();
    let text = String::from_utf8(
        write(&pieces, &write_options(Dialect::Astm, Units::Millimetres)).unwrap(),
    )
    .unwrap();
    assert!(text.contains("Piece Name: Front\n"));
    assert!(text.contains("Quantity: 1,1\n"));
    assert!(
        text.contains("Quantity: 1,0\n"),
        "the back keeps the default"
    );
    assert!(text.contains("Quantity: 2,0\n"));
    assert!(text.contains("Category: Lining\n"));
    assert!(text.contains("Nap up\n"));
    assert_eq!(text.matches("LINE\n  8\n6\n").count(), 1);

    let file = read(&text, ReadOptions::default()).unwrap();
    assert!(file.issues.is_empty(), "{:#?}", file.issues);
    assert_eq!(file.pieces[0].name, "Front");
    assert_eq!(file.pieces[0].quantity, Quantity { right: 1, left: 1 });
    let edit = template::prepare(
        &t,
        &file,
        &[0, 1, 2],
        &t.fabrics[0].id,
        MeshingSettings {
            target_edge_m: 0.03,
            ..Default::default()
        },
        DVec3::new(3., 1.5, 0.),
    )
    .unwrap();
    let added = &edit.template.panels[3..];
    assert_eq!(added[0].name, "Front");
    assert_eq!((added[0].cutting.right, added[0].cutting.left), (1, 1));
    assert!(added[1].cutting.is_default());
    let pocket = &added[2].cutting;
    assert_eq!((pocket.right, pocket.left), (2, 0));
    assert_eq!(pocket.category, "Lining");
    assert_eq!(pocket.notes, ["Nap up"]);
    // The fold boundary is renamed on import; it is the same line of the piece.
    let [a, b] = added[2].fold_line().expect("fold line");
    let original = t.panels[2].fold_line().unwrap();
    let lo = bounds_min(
        &t.panels[2]
            .polygon
            .as_ref()
            .unwrap()
            .outer_points()
            .unwrap(),
    );
    assert!((a - (original[0] - lo)).length() < 2e-5, "{a}");
    assert!((b - (original[1] - lo)).length() < 2e-5, "{b}");

    // The export dialog's own quantities win over the piece's.
    let pieces = template::pieces(&t, &options()).unwrap();
    assert_eq!(pieces[2].quantity, Quantity { right: 2, left: 0 });
    assert_eq!(pieces[0].quantity, Quantity { right: 1, left: 1 });
}

/// The sample garment as FashionCraft writes it, kept in the repository for workshops and
/// other CAD to open. Set `DXF_AAMA_BLESS=1` to write them again after a format change.
#[test]
fn sample_files_are_current_and_reopen() {
    let t = sample();
    for (dialect, name) in [
        (Dialect::Aama, "sample-tshirt-aama.dxf"),
        (Dialect::Astm, "sample-tshirt-astm.dxf"),
    ] {
        let text = export(&t, dialect, Units::Millimetres);
        let path = fixture(name);
        if std::env::var_os("DXF_AAMA_BLESS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let kept = std::fs::read_to_string(&path).unwrap();
        assert!(
            kept == text,
            "{name} is out of date: run with DXF_AAMA_BLESS=1"
        );
        let file = read(&kept, ReadOptions::default()).unwrap();
        assert_eq!(file.dialect, dialect);
        assert_eq!(file.pieces.len(), 3);
    }
}

/// Build a minimal metric AAMA DXF with one piece block containing `entities`.
fn handmade_metric_block(block: &str, name: &str, entities: &str) -> String {
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n0\nENDSEC\n\
         0\nSECTION\n2\nBLOCKS\n\
         0\nBLOCK\n8\n0\n2\n{block}\n70\n0\n10\n0\n20\n0\n30\n0\n3\n{block}\n\
         {entities}\
         0\nTEXT\n8\n1\n10\n10\n20\n10\n30\n0\n40\n5\n1\nPiece Name: {name}\n\
         0\nTEXT\n8\n1\n10\n10\n20\n20\n30\n0\n40\n5\n1\nQuantity: 1,0\n\
         0\nENDBLK\n8\n0\n\
         0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n\
         0\nTEXT\n8\n1\n10\n0\n20\n-10\n30\n0\n40\n5\n1\nUnits: METRIC\n\
         0\nINSERT\n8\n1\n2\n{block}\n10\n0\n20\n0\n30\n0\n\
         0\nENDSEC\n0\nEOF\n"
    )
}

fn dxf_polyline(layer: u32, points: &[(f64, f64)], closed: bool) -> String {
    let mut out = format!(
        "0\nPOLYLINE\n8\n{layer}\n66\n1\n10\n0\n20\n0\n30\n0\n70\n{}\n",
        usize::from(closed)
    );
    for (x, y) in points {
        out.push_str(&format!(
            "0\nVERTEX\n8\n{layer}\n10\n{x:.6}\n20\n{y:.6}\n30\n0\n"
        ));
    }
    out.push_str(&format!("0\nSEQEND\n8\n{layer}\n"));
    out
}

fn dxf_point(layer: u32, x: f64, y: f64) -> String {
    format!("0\nPOINT\n8\n{layer}\n10\n{x:.4}\n20\n{y:.4}\n30\n0\n")
}

/// An internal line ending right on the outline or a cutout rim keeps its full length at zero
/// gap (no 1 mm inward pullback or shortening note), and `prepare` succeeds.
#[test]
fn internal_line_ending_on_outline_is_shortened_and_prepares() {
    let mut entities = String::new();
    // 200 x 300 mm rectangle.
    entities.push_str(&dxf_polyline(
        1,
        &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
        true,
    ));
    // Cutout 40 x 40 mm inside the rectangle.
    entities.push_str(&dxf_polyline(
        11,
        &[(130., 50.), (170., 50.), (170., 90.), (130., 90.)],
        true,
    ));
    // Internal line 1: 100 mm dart leg starting right on the top outline edge.
    entities.push_str(&dxf_polyline(8, &[(100., 300.), (100., 200.)], false));
    // Internal line 2: short 6 mm tick starting right on the bottom outline edge.
    entities.push_str(&dxf_polyline(8, &[(50., 0.), (50., 6.)], false));
    // Internal line 3: 50 mm line starting right on the cutout rim.
    entities.push_str(&dxf_polyline(8, &[(150., 90.), (150., 140.)], false));
    // Grain line.
    entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n50\n30\n0\n11\n100\n21\n250\n31\n0\n");

    let text = handmade_metric_block("FRONT_DART", "FrontDart", &entities);
    let file = read(&text, ReadOptions::default()).unwrap();
    let converted = template::convert(&file.pieces[0]).unwrap();
    assert_eq!(
        template::last_convert_mesh_builds(),
        1,
        "happy-path convert must build the arrangement/mesh exactly once"
    );
    assert_eq!(
        converted.polygon.lines.len(),
        3,
        "all three lines kept at full length: {:?}",
        converted.notes
    );
    let lengths_mm: Vec<f64> = converted
        .polygon
        .lines
        .iter()
        .map(|l| polyline_length(&l.samples().unwrap()) * 1000.)
        .collect();
    assert!(
        (lengths_mm[0] - 100.0).abs() < 0.02,
        "100 mm line should keep full 100.0 mm length, got {:.4} mm",
        lengths_mm[0]
    );
    assert!(
        (lengths_mm[1] - 6.0).abs() < 0.02,
        "6 mm line should keep full 6.0 mm length, got {:.4} mm",
        lengths_mm[1]
    );
    assert!(
        (lengths_mm[2] - 50.0).abs() < 0.02,
        "50 mm line on cutout rim should keep full 50.0 mm length, got {:.4} mm",
        lengths_mm[2]
    );
    assert!(
        !converted.notes.iter().any(|n| n.contains("shortened")),
        "zero-gap outline/cutout lines must not emit shortening notes, got {:?}",
        converted.notes
    );

    let t = sample();
    let edit = template::prepare(
        &t,
        &file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings {
            target_edge_m: 0.025,
            ..Default::default()
        },
        DVec3::new(3., 1.5, 0.),
    );
    let edit = edit.expect("prepare failed");
    assert!(edit.template.compile().is_ok());
}

/// Crossing internal lines are kept with a shared crossing vertex, while self-intersecting
/// internal lines are still left out with a note naming each dropped line, and `prepare` succeeds.
#[test]
fn crossing_internal_lines_drop_the_crossing_one_with_note_and_prepare() {
    let mut entities = String::new();
    entities.push_str(&dxf_polyline(
        1,
        &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
        true,
    ));
    // Line 1: valid horizontal line.
    entities.push_str(&dxf_polyline(8, &[(40., 150.), (160., 150.)], false));
    // Line 2: vertical line crossing Line 1 at (100, 150).
    entities.push_str(&dxf_polyline(8, &[(100., 100.), (100., 200.)], false));
    // Line 3: self-intersecting bowtie polyline.
    entities.push_str(&dxf_polyline(
        8,
        &[(20., 20.), (60., 60.), (60., 20.), (20., 60.)],
        false,
    ));
    entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n50\n30\n0\n11\n100\n21\n250\n31\n0\n");

    let text = handmade_metric_block("CROSS_PIECE", "CrossPiece", &entities);
    let file = read(&text, ReadOptions::default()).unwrap();
    let converted = template::convert(&file.pieces[0]).unwrap();
    let kept_ids: Vec<&str> = converted
        .polygon
        .lines
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert_eq!(
        kept_ids,
        vec!["line_1", "line_2"],
        "lines 1 and 2 stay kept by name: {:?}",
        converted.notes
    );
    assert!(
        !converted
            .notes
            .iter()
            .any(|n| n.contains("Internal line 2")),
        "unexpected note for kept Internal line 2: {:?}",
        converted.notes
    );
    assert!(
        converted
            .notes
            .iter()
            .any(|n| n.contains("Internal line 3")),
        "missing note naming Internal line 3: {:?}",
        converted.notes
    );

    let t = sample();
    let edit = template::prepare(
        &t,
        &file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings {
            target_edge_m: 0.025,
            ..Default::default()
        },
        DVec3::new(3., 1.5, 0.),
    )
    .expect("prepare failed on kept crossing lines");

    let compiled = edit.template.compile().expect("prepared garment compiles");
    let panel_range = compiled
        .panels
        .iter()
        .find(|p| p.id == edit.selected.as_deref().unwrap())
        .expect("imported panel range");
    let chain1 = &panel_range.boundaries["line_1"];
    let chain2 = &panel_range.boundaries["line_2"];
    let shared: Vec<usize> = chain1
        .iter()
        .copied()
        .filter(|v| chain2.contains(v))
        .collect();
    assert_eq!(
        shared.len(),
        1,
        "line_1 and line_2 must share exactly one crossing vertex, got {shared:?}"
    );
    let crossing_uv = compiled.mesh.uv[shared[0]];
    assert!(
        crossing_uv.distance(DVec2::new(0.10, 0.15)) < 1e-12,
        "shared crossing vertex should lie at (0.10, 0.15) m, got {crossing_uv:?}"
    );
}

/// DXF import must never regress for shallow-angle crossings (below and above the 2° floor) or
/// crossings close to the outline: valid lines stay and compile with shared crossing vertices,
/// while rejected/unmeshable/too-close lines are dropped with specific notes so `convert` and
/// `prepare` always succeed.
#[test]
fn dxf_shallow_crossings_and_near_outline_crossings_import_and_prepare() {
    let settings = MeshingSettings {
        target_edge_m: 0.025,
        ..Default::default()
    };
    let base = sample();

    // (a) Crossing below the 2° material floor (1.0°): Line 2 must be dropped with a note naming
    // the acute junction angle, and prepare must succeed.
    {
        let angle = 1.0_f64.to_radians();
        let dx = 60.0 * angle.cos();
        let dy = 60.0 * angle.sin();
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(30., 150.), (170., 150.)], false));
        entities.push_str(&dxf_polyline(
            8,
            &[(100. - dx, 150. - dy), (100. + dx, 150. + dy)],
            false,
        ));
        entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n50\n30\n0\n11\n100\n21\n250\n31\n0\n");
        let text = handmade_metric_block("SHALLOW_BELOW", "ShallowBelow", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        let kept_ids: Vec<&str> = converted
            .polygon
            .lines
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert_eq!(kept_ids, vec!["line_1"]);
        assert!(
            converted.notes.iter().any(|n| {
                n.contains("Internal line 2") && n.contains("1.00°") && n.contains("minimum 2.0°")
            }),
            "expected acute junction-angle note dropping 1° crossing Line 2, got {:?}",
            converted.notes
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            settings.clone(),
            DVec3::new(3., 1.5, 0.),
        )
        .expect("prepare failed for 1° crossing");
        assert!(edit.template.compile().is_ok());
    }

    // (b) Crossing just above the 2° material floor (2.5°): both lines must be kept with no
    // "Internal line 2" note, and the compiled garment from prepare must share the crossing vertex.
    {
        let angle = 2.5_f64.to_radians();
        let dx = 60.0 * angle.cos();
        let dy = 60.0 * angle.sin();
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(30., 150.), (170., 150.)], false));
        entities.push_str(&dxf_polyline(
            8,
            &[(100. - dx, 150. - dy), (100. + dx, 150. + dy)],
            false,
        ));
        entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n50\n30\n0\n11\n100\n21\n250\n31\n0\n");
        let text = handmade_metric_block("SHALLOW_ABOVE", "ShallowAbove", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        let kept_ids: Vec<&str> = converted
            .polygon
            .lines
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert_eq!(
            kept_ids,
            vec!["line_1", "line_2"],
            "2.5° crossing must keep both lines: {:?}",
            converted.notes
        );
        assert!(
            !converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 2")),
            "unexpected note for kept 2.5° line_2: {:?}",
            converted.notes
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            settings.clone(),
            DVec3::new(3., 1.5, 0.),
        )
        .expect("prepare failed for 2.5° crossing");
        let compiled = edit.template.compile().expect("2.5° garment compiles");
        let panel_range = compiled
            .panels
            .iter()
            .find(|p| p.id == edit.selected.as_deref().unwrap())
            .expect("imported panel range");
        let chain1 = &panel_range.boundaries["line_1"];
        let chain2 = &panel_range.boundaries["line_2"];
        let shared: Vec<usize> = chain1
            .iter()
            .copied()
            .filter(|v| chain2.contains(v))
            .collect();
        assert_eq!(
            shared.len(),
            1,
            "2.5° line_1 and line_2 must share exactly one crossing vertex, got {shared:?}"
        );
        assert!(
            compiled.mesh.uv[shared[0]].distance(DVec2::new(0.10, 0.15)) < 1e-12,
            "shared 2.5° crossing vertex should lie at (0.10, 0.15) m, got {:?}",
            compiled.mesh.uv[shared[0]]
        );
    }

    // (c) Crossing very close to the outline (0.30 mm from bottom edge, vertical arm starting
    // 0.16 mm from bottom edge — above 0.15 mm trim threshold and 0.10 mm clearance): both lines
    // must be kept with no "Internal line 2" note, and share the crossing vertex at (0.10, 0.00030).
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(20., 0.30), (180., 0.30)], false));
        entities.push_str(&dxf_polyline(8, &[(100., 0.16), (100., 120.0)], false));
        entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n50\n30\n0\n11\n100\n21\n250\n31\n0\n");
        let text = handmade_metric_block("NEAR_OUTLINE", "NearOutline", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        let kept_ids: Vec<&str> = converted
            .polygon
            .lines
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert_eq!(
            kept_ids,
            vec!["line_1", "line_2"],
            "0.30/0.16 mm near-outline crossing must keep both lines: {:?}",
            converted.notes
        );
        assert!(
            !converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 2")),
            "unexpected note for kept near-outline line_2: {:?}",
            converted.notes
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            settings.clone(),
            DVec3::new(3., 1.5, 0.),
        )
        .expect("prepare failed for crossing next to outline");
        let compiled = edit
            .template
            .compile()
            .expect("near-outline crossing garment compiles");
        let panel_range = compiled
            .panels
            .iter()
            .find(|p| p.id == edit.selected.as_deref().unwrap())
            .expect("imported panel range");
        let chain1 = &panel_range.boundaries["line_1"];
        let chain2 = &panel_range.boundaries["line_2"];
        let shared: Vec<usize> = chain1
            .iter()
            .copied()
            .filter(|v| chain2.contains(v))
            .collect();
        assert_eq!(
            shared.len(),
            1,
            "near-outline line_1 and line_2 must share exactly one crossing vertex, got {shared:?}"
        );
        assert!(
            compiled.mesh.uv[shared[0]].distance(DVec2::new(0.10, 0.29970)) < 1e-12,
            "shared near-outline crossing vertex should lie at (0.10, 0.29970) m (Y-flipped from DXF y = 0.30 mm), got {:?}",
            compiled.mesh.uv[shared[0]]
        );
    }

    // (c2) Crossing whose vertical arm starts within 0.15 mm of the outline (y = 0.10 mm) across
    // a horizontal line at y = 1.05 mm: Step 5 forward-extends/projects the near-touching end
    // onto the bottom outline (y = 0.0 mm, zero gap) instead of pulling back 1 mm into line_1,
    // so both lines are kept and share the crossing vertex at (0.10, 0.29895) m.
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(20., 1.05), (180., 1.05)], false));
        entities.push_str(&dxf_polyline(8, &[(100., 0.10), (100., 120.0)], false));
        entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n50\n30\n0\n11\n100\n21\n250\n31\n0\n");
        let text = handmade_metric_block("NEAR_OUTLINE_TRIM", "NearOutlineTrim", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        let kept_ids: Vec<&str> = converted
            .polygon
            .lines
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert_eq!(
            kept_ids,
            vec!["line_1", "line_2"],
            "near-outline arm within 0.15 mm must project onto outline and keep both lines: {:?}",
            converted.notes
        );
        assert!(
            !converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 2") || n.contains("shortened")),
            "unexpected drop/shortening note for projected line_2: {:?}",
            converted.notes
        );
        assert!(
            (converted.polygon.lines[1].points[0].y - 0.30).abs() < 1e-9,
            "line_2 start must project onto bottom edge (material y = 0.30 m), got {:?}",
            converted.polygon.lines[1].points[0]
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            settings.clone(),
            DVec3::new(3., 1.5, 0.),
        )
        .expect("prepare failed for projected near-outline crossing");
        let compiled = edit
            .template
            .compile()
            .expect("projected near-outline crossing garment compiles");
        let panel_range = compiled
            .panels
            .iter()
            .find(|p| p.id == edit.selected.as_deref().unwrap())
            .expect("imported panel range");
        let chain1 = &panel_range.boundaries["line_1"];
        let chain2 = &panel_range.boundaries["line_2"];
        let shared: Vec<usize> = chain1
            .iter()
            .copied()
            .filter(|v| chain2.contains(v))
            .collect();
        assert_eq!(
            shared.len(),
            1,
            "projected near-outline line_1 and line_2 must share exactly one crossing vertex, got {shared:?}"
        );
        assert!(
            compiled.mesh.uv[shared[0]].distance(DVec2::new(0.10, 0.29895)) < 1e-12,
            "shared crossing vertex should lie at (0.10, 0.29895) m (Y-flipped from DXF y = 1.05 mm), got {:?}",
            compiled.mesh.uv[shared[0]]
        );
    }

    // (d) Kept crossing lines that pass domain validation (77 arrangement vertices) and the
    // 0.1 mm clearance check (0.15 mm spacing) but exhaust the default mesher's 20,000-vertex
    // budget: `convert` must keep multiple crossing lines and drop the excess ones in its mesher
    // isolation fallback with budget/refinement notes, and `prepare` must still succeed.
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(100., 50.), (100., 250.)], false));
        for i in 0..25 {
            let y = 100.0 + (i as f64) * 0.15;
            entities.push_str(&dxf_polyline(8, &[(10., y), (190., y)], false));
        }
        entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n50\n30\n0\n11\n100\n21\n250\n31\n0\n");
        let text = handmade_metric_block("MESHER_FALLBACK", "MesherFallback", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert!(
            converted.polygon.lines.len() >= 2,
            "mesher fallback must keep multiple crossing lines, kept {}",
            converted.polygon.lines.len()
        );
        let dropped_count = 26 - converted.polygon.lines.len();
        assert!(
            dropped_count > 0,
            "expected mesher budget fallback to drop excess crossing corridor lines, kept {}",
            converted.polygon.lines.len()
        );
        let drop_notes: Vec<&String> = converted
            .notes
            .iter()
            .filter(|n| n.contains("Internal line ") && n.contains("left out"))
            .collect();
        assert_eq!(
            drop_notes.len(),
            dropped_count,
            "every mesher-dropped line must carry a note: {:?}",
            converted.notes
        );
        assert!(
            drop_notes
                .iter()
                .all(|n| { n.contains("Delaunay refinement") || n.contains("vertex budget") }),
            "every drop note in (d) must cite the mesher budget/refinement limit, got {:?}",
            drop_notes
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            settings,
            DVec3::new(3., 1.5, 0.),
        )
        .expect("prepare must not fail when mesher drops a kept crossing line");
        assert!(edit.template.compile().is_ok());
    }
}

/// A piece with a self-intersecting outline is rejected in review (`convert`), and `prepare`
/// names the piece in its error.
#[test]
fn self_intersecting_outline_is_rejected_by_convert_and_prepare_names_piece() {
    let mut entities = String::new();
    // Asymmetric figure-8 outline with positive net area that crosses itself.
    entities.push_str(&dxf_polyline(
        1,
        &[
            (0., 0.),
            (200., 0.),
            (200., 220.),
            (40., 260.),
            (160., 260.),
            (0., 220.),
        ],
        true,
    ));
    entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n20\n30\n0\n11\n100\n21\n180\n31\n0\n");

    let text = handmade_metric_block("BOWTIE", "BowtiePiece", &entities);
    let file = read(&text, ReadOptions::default()).unwrap();
    let err = template::convert(&file.pieces[0])
        .expect_err("self-intersecting outline must be rejected by convert");
    assert!(
        err.to_lowercase().contains("self-intersect") || err.to_lowercase().contains("intersect"),
        "expected self-intersection reason, got: {err}"
    );
    let t = sample();
    let Err(prep_err) = template::prepare(
        &t,
        &file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::ZERO,
    ) else {
        panic!("prepare must fail on self-intersecting outline");
    };
    assert!(
        prep_err.contains("BowtiePiece"),
        "prepare error must name the piece, got: {prep_err}"
    );
}

/// Handmade 300 x 200 mm piece whose top edge is a 100-sample S-curve between two turn points.
fn s_curve_samples_mm() -> Vec<(f64, f64)> {
    (0..100)
        .map(|k| {
            let t = k as f64 / 99.0;
            let x = 300.0 * (1.0 - t);
            let y = 200.0 + 25.0 * (std::f64::consts::TAU * t).sin();
            (x, y)
        })
        .collect()
}

fn s_curve_piece_dxf(extra_entities: &str) -> String {
    let curve = s_curve_samples_mm();
    // Counter-clockwise in DXF (+Y up): (0,0) -> (300,0) -> curve from (300,200) to (0,200) -> back to (0,0).
    let mut ring = vec![(0., 0.), (300., 0.)];
    ring.extend_from_slice(&curve);
    let mut entities = dxf_polyline(1, &ring, true);
    // Turn points only at the 4 corners.
    for (x, y) in [(0., 0.), (300., 0.), (300., 200.), (0., 200.)] {
        entities.push_str(&dxf_point(2, x, y));
    }
    // Curve points on the interior samples of the S-curve.
    for &(x, y) in &curve[1..curve.len() - 1] {
        entities.push_str(&dxf_point(3, x, y));
    }
    entities.push_str("0\nLINE\n8\n7\n10\n150\n20\n40\n30\n0\n11\n150\n21\n160\n31\n0\n");
    entities.push_str(extra_entities);
    handmade_metric_block("SCURVE", "SCurvePiece", &entities)
}

/// A 100-sample S-curve between two turn points fits into at most 8 piecewise cubics,
/// keeping sample distance <= 0.1 mm, perimeter within 0.02 mm per edge, and exact turn points.
#[test]
fn long_s_curve_between_two_turn_points_fits_piecewise_cubics() {
    let text = s_curve_piece_dxf("");
    let file = read(&text, ReadOptions::default()).unwrap();
    let converted = template::convert(&file.pieces[0]).unwrap();
    let poly = &converted.polygon;

    // 3 straight sides + S-curve boundaries.
    let curve_edges = poly.points.len().saturating_sub(3);
    assert!(
        curve_edges <= 8,
        "S-curve should fit in at most 8 boundaries, got {curve_edges} (total {})",
        poly.points.len()
    );

    // Map the 100 S-curve DXF samples into the piece's material frame.
    let sew = &file.pieces[0].cut.points;
    let lo = sew
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |m, p| m.min(*p));
    let hi = sew
        .iter()
        .fold(DVec2::splat(f64::NEG_INFINITY), |m, p| m.max(*p));
    let to_mat = |x_mm: f64, y_mm: f64| DVec2::new(x_mm * 0.001 - lo.x, hi.y - y_mm * 0.001);

    let curve_mat: Vec<DVec2> = s_curve_samples_mm()
        .into_iter()
        .map(|(x, y)| to_mat(x, y))
        .collect();
    // Both turn points are exact.
    for &tp in &[curve_mat[0], *curve_mat.last().unwrap()] {
        let min_d = poly
            .points
            .iter()
            .map(|p| p.distance(tp))
            .fold(f64::INFINITY, f64::min);
        assert!(
            min_d < 1e-9,
            "turn point {tp:?} not preserved exactly (nearest {min_d} m)"
        );
    }

    // Distance from each of the 100 samples to the actual fitted Bézier curves <= 0.1 mm
    // (evaluated at 1 µm flatness so coarse 0.25 mm meshing flatness does not mask curve fit).
    let mut dense_outline = vec![];
    for i in 0..poly.points.len() {
        let a = poly.points[i];
        let b = poly.points[(i + 1) % poly.points.len()];
        if let Some(&[c1, c2]) = poly.curves.get(&poly.edges[i]) {
            let pts = fashioncraft::garment::curves::flatten([a, c1, c2, b], 1e-6).unwrap();
            dense_outline.extend_from_slice(&pts[..pts.len() - 1]);
        } else {
            dense_outline.push(a);
        }
    }
    let seg_dist = |p: DVec2, a: DVec2, b: DVec2| {
        let d = b - a;
        let t = ((p - a).dot(d) / d.length_squared().max(1e-300)).clamp(0., 1.);
        p.distance(a + d * t)
    };
    let max_sample_dist = curve_mat
        .iter()
        .map(|&s| {
            (0..dense_outline.len())
                .map(|i| {
                    seg_dist(
                        s,
                        dense_outline[i],
                        dense_outline[(i + 1) % dense_outline.len()],
                    )
                })
                .fold(f64::INFINITY, f64::min)
        })
        .fold(0.0_f64, f64::max);
    assert!(
        max_sample_dist <= 0.0001,
        "max sample-to-curve distance {:.4} mm exceeds 0.1 mm",
        max_sample_dist * 1000.
    );

    // Perimeter of the reconstructed polygon vs original samples: difference <= 0.02 mm per S-curve edge.
    let orig_perimeter = {
        let mut ring_mat = vec![to_mat(0., 0.), to_mat(300., 0.)];
        ring_mat.extend_from_slice(&curve_mat);
        let n = ring_mat.len();
        (0..n)
            .map(|i| ring_mat[i].distance(ring_mat[(i + 1) % n]))
            .sum::<f64>()
    };
    let fitted_perimeter: f64 = (0..poly.points.len())
        .map(|i| polyline_length(&poly.edge_points(i).unwrap()))
        .sum();
    let perim_diff = (fitted_perimeter - orig_perimeter).abs();
    assert!(
        perim_diff <= 0.00002 * curve_edges as f64,
        "perimeter diff {:.4} mm exceeds {:.4} mm (0.02 mm x {curve_edges} edges)",
        perim_diff * 1000.,
        0.02 * curve_edges as f64
    );

    let t = sample();
    template::prepare(
        &t,
        &file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings {
            target_edge_m: 0.025,
            ..Default::default()
        },
        DVec3::new(3., 1.5, 0.),
    )
    .unwrap();
}

/// A notch POINT on layer 4 in the middle of a long S-curve is preserved within 0.5 mm of its
/// file position instead of being dropped at a straight-segment endpoint.
#[test]
fn notch_point_in_middle_of_long_curve_is_preserved() {
    let curve = s_curve_samples_mm();
    // Place a slit notch POINT right at sample 50 (middle of the 100-sample S-curve).
    let (nx, ny) = curve[50];
    let notch = format!("0\nPOINT\n8\n4\n10\n{nx:.4}\n20\n{ny:.4}\n30\n5.00\n50\n270.0\n");
    let text = s_curve_piece_dxf(&notch);
    let file = read(&text, ReadOptions::default()).unwrap();
    assert_eq!(file.pieces[0].notches.len(), 1);
    let converted = template::convert(&file.pieces[0]).unwrap();
    let poly = &converted.polygon;

    let all_notches: Vec<(&String, &Notch)> = poly
        .notches
        .iter()
        .flat_map(|(e, list)| list.iter().map(move |n| (e, n)))
        .collect();
    assert_eq!(
        all_notches.len(),
        1,
        "notch on long curve was lost; notes: {:?}",
        converted.notes
    );
    // Verify position on the outline matches the file's notch position within 0.5 mm.
    let sew = &file.pieces[0].cut.points;
    let lo = sew
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |m, p| m.min(*p));
    let hi = sew
        .iter()
        .fold(DVec2::splat(f64::NEG_INFINITY), |m, p| m.max(*p));
    let expected = DVec2::new(nx * 0.001 - lo.x, hi.y - ny * 0.001);
    let (edge, mark) = all_notches[0];
    let boundary = poly.closed_boundary(edge).unwrap();
    let placed = fashioncraft::garment::curves::arclength_point(&boundary, mark.at);
    let dist_mm = placed.distance(expected) * 1000.;
    assert!(
        dist_mm <= 0.5,
        "notch shifted by {dist_mm:.3} mm (limit 0.5 mm)"
    );

    // Also verify that a notch truly sitting at a turn-point corner reports the real reason
    // from `validate_notch`, not the hardcoded "too close to a boundary's end" when at=0/1.
    let corner_notch = "0\nPOINT\n8\n4\n10\n0.00\n20\n0.00\n30\n5.00\n50\n45.0\n";
    let text_corner = s_curve_piece_dxf(corner_notch);
    let file_corner = read(&text_corner, ReadOptions::default()).unwrap();
    let converted_corner = template::convert(&file_corner.pieces[0]).unwrap();
    assert!(
        converted_corner
            .notes
            .iter()
            .any(|n| n.contains("Notch position must be inside the boundary")),
        "expected real validate_notch reason in notes, got: {:?}",
        converted_corner.notes
    );
}

/// Sub-tolerance (`<= 10 µm`) T-approaches (0.4 µm at ~12° and 50 nm at 90°) are snapped and
/// kept cleanly so `prepare` succeeds with all three lines, while a companion piece carrying
/// genuinely unmeshable lines (`0.5°` ultra-acute crossing and `15 µm` parallel corridor) drops
/// both bad lines with real-reason notes and still prepares cleanly.
#[test]
fn nearly_touching_internal_lines_are_filtered_in_convert_so_prepare_succeeds() {
    let mut entities = String::new();
    entities.push_str(&dxf_polyline(
        1,
        &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
        true,
    ));
    // Line 1: horizontal internal line at y = 150 mm.
    entities.push_str(&dxf_polyline(8, &[(40., 150.), (160., 150.)], false));
    // Line 2: nearly-touching dart-like leg approaching Line 1 at ~12 deg to within 0.4 µm.
    entities.push_str(&dxf_polyline(8, &[(100., 150.0004), (180., 167.)], false));
    // Line 3: T-approaching line stopping 50 nm short of Line 1.
    entities.push_str(&dxf_polyline(8, &[(70., 149.99995), (70., 60.)], false));
    entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n40\n30\n0\n11\n100\n21\n260\n31\n0\n");

    let text = handmade_metric_block("NEAR_TOUCH", "NearTouchPiece", &entities);
    let file = read(&text, ReadOptions::default()).unwrap();
    let converted = template::convert(&file.pieces[0]).unwrap();
    assert_eq!(
        converted.polygon.lines.len(),
        3,
        "sub-10 µm T-approaches above 2° must be snapped and kept; notes: {:?}",
        converted.notes
    );
    assert!(
        !converted.notes.iter().any(|n| n.contains("too close")),
        "unexpected 'too close' note for sub-10 µm T-approaches: {:?}",
        converted.notes
    );

    let t = sample();
    let edit = template::prepare(
        &t,
        &file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(3., 1.5, 0.),
    )
    .expect("prepare with default meshing failed on snapped sub-10 µm T-approaches");
    assert!(edit.template.compile().is_ok());

    // Companion unmeshable case: 0.5° ultra-acute crossing + 15 µm parallel corridor must be
    // dropped with real-reason notes while Line 1 stays and prepare succeeds.
    let mut bad_entities = String::new();
    bad_entities.push_str(&dxf_polyline(
        1,
        &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
        true,
    ));
    // Line 1: valid horizontal line at y = 150 mm.
    bad_entities.push_str(&dxf_polyline(8, &[(30., 150.), (170., 150.)], false));
    // Line 2: 0.5° ultra-acute crossing of Line 1 at (100, 150).
    let angle = 0.5_f64.to_radians();
    let dx = 60.0 * angle.cos();
    let dy = 60.0 * angle.sin();
    bad_entities.push_str(&dxf_polyline(
        8,
        &[(100. - dx, 150. - dy), (100. + dx, 150. + dy)],
        false,
    ));
    // Line 3: 15 µm parallel corridor running beside Line 1 over 120 mm.
    bad_entities.push_str(&dxf_polyline(8, &[(40., 150.015), (160., 150.015)], false));
    bad_entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n40\n30\n0\n11\n100\n21\n260\n31\n0\n");

    let bad_text = handmade_metric_block("UNMESHABLE_COMP", "UnmeshableComp", &bad_entities);
    let bad_file = read(&bad_text, ReadOptions::default()).unwrap();
    let bad_conv = template::convert(&bad_file.pieces[0]).unwrap();
    let kept_ids: Vec<&str> = bad_conv
        .polygon
        .lines
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert_eq!(
        kept_ids,
        vec!["line_1"],
        "0.5° crossing and 15 µm parallel corridor must be dropped; notes: {:?}",
        bad_conv.notes
    );
    assert!(
        bad_conv.notes.iter().any(|n| {
            n.contains("Internal line 2") && n.contains("0.50°") && n.contains("minimum 2.0°")
        }),
        "missing acute-angle drop note for Internal line 2: {:?}",
        bad_conv.notes
    );
    assert!(
        bad_conv.notes.iter().any(|n| {
            n.contains("Internal line 3") && n.contains("too close") && n.contains("0.0150 mm")
        }),
        "missing parallel-corridor drop note for Internal line 3: {:?}",
        bad_conv.notes
    );
    let bad_edit = template::prepare(
        &t,
        &bad_file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(3., 1.5, 0.),
    )
    .expect("prepare failed on companion unmeshable case");
    assert!(bad_edit.template.compile().is_ok());
}

/// A long 100-sample S-curve between two turn points where a CAD wrote a `# n` grade-rule
/// text on EVERY outline vertex must NOT be split into straight segments when no `.rul`
/// rule table is provided: it keeps the piecewise cubic fit (<= 8 curve edges, <= 0.1 mm
/// sample error) and notes how many non-moving outline grade-rule points were ignored.
#[test]
fn dense_grade_rules_without_rul_keep_piecewise_cubic_curve() {
    let curve = s_curve_samples_mm();
    let mut ring = vec![(0., 0.), (300., 0.)];
    ring.extend_from_slice(&curve);
    let mut extra = String::new();
    for (idx, &(x, y)) in ring.iter().enumerate() {
        extra.push_str(&format!(
            "0\nTEXT\n8\n1\n10\n{x:.4}\n20\n{y:.4}\n30\n0\n40\n5\n1\n# {}\n",
            idx + 1
        ));
    }
    let text = s_curve_piece_dxf(&extra);
    let file = read(&text, ReadOptions::default()).unwrap();
    assert_eq!(file.pieces[0].grade_points.len(), ring.len());

    let converted = template::convert(&file.pieces[0]).unwrap();
    let poly = &converted.polygon;

    // 3 straight sides + piecewise-cubic S-curve boundaries (must be <= 8, not 99).
    let curve_edges = poly.points.len().saturating_sub(3);
    assert!(
        curve_edges <= 8,
        "without .rul, S-curve with #n on every sample must fit in <= 8 boundaries, got {curve_edges} (total {})",
        poly.points.len()
    );

    // Distance from each of the 100 samples to the fitted cubic outline <= 0.1 mm.
    let sew = &file.pieces[0].cut.points;
    let lo = sew
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |m, p| m.min(*p));
    let hi = sew
        .iter()
        .fold(DVec2::splat(f64::NEG_INFINITY), |m, p| m.max(*p));
    let to_mat = |x_mm: f64, y_mm: f64| DVec2::new(x_mm * 0.001 - lo.x, hi.y - y_mm * 0.001);
    let curve_mat: Vec<DVec2> = curve.iter().map(|&(x, y)| to_mat(x, y)).collect();

    let mut dense_outline = vec![];
    for i in 0..poly.points.len() {
        let a = poly.points[i];
        let b = poly.points[(i + 1) % poly.points.len()];
        if let Some(&[c1, c2]) = poly.curves.get(&poly.edges[i]) {
            let pts = fashioncraft::garment::curves::flatten([a, c1, c2, b], 1e-6).unwrap();
            dense_outline.extend_from_slice(&pts[..pts.len() - 1]);
        } else {
            dense_outline.push(a);
        }
    }
    let seg_dist = |p: DVec2, a: DVec2, b: DVec2| {
        let d = b - a;
        let t = ((p - a).dot(d) / d.length_squared().max(1e-300)).clamp(0., 1.);
        p.distance(a + d * t)
    };
    let max_sample_dist = curve_mat
        .iter()
        .map(|&s| {
            (0..dense_outline.len())
                .map(|i| {
                    seg_dist(
                        s,
                        dense_outline[i],
                        dense_outline[(i + 1) % dense_outline.len()],
                    )
                })
                .fold(f64::INFINITY, f64::min)
        })
        .fold(0.0_f64, f64::max);
    assert!(
        max_sample_dist <= 0.0001,
        "max sample-to-curve distance {:.4} mm exceeds 0.1 mm",
        max_sample_dist * 1000.
    );

    // Must note how many interior outline grade-rule points (98) were ignored.
    assert!(
        converted
            .notes
            .iter()
            .any(|n| n.contains("98") && n.to_lowercase().contains("grade")),
        "expected note reporting 98 ignored grade-rule points, got {:?}",
        converted.notes
    );

    let t = sample();
    template::prepare(
        &t,
        &file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(3., 1.5, 0.),
    )
    .unwrap();
}

/// Shared pattern validation (`domain::validate` / `GarmentTemplate::compile`) must stay
/// compatible with saved non-imported projects that place an internal line 0.05 mm from the
/// outline without touching or crossing it.
#[test]
fn non_imported_pattern_with_internal_line_at_0_05mm_still_compiles() {
    let mut t = tshirt(&TshirtMeasurements::default(), 0).unwrap();
    t.panels.truncate(1);
    t.seams.clear();
    let poly = PolygonPattern {
        edges: vec!["bottom".into(), "right".into(), "top".into(), "left".into()],
        points: vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(0.20, 0.0),
            DVec2::new(0.20, 0.30),
            DVec2::new(0.0, 0.30),
        ],
        subdivisions: 0,
        meshing: Some(MeshingSettings::default()),
        curves: BTreeMap::new(),
        holes: vec![],
        lines: vec![InternalLine {
            id: "near_outline_0_05mm".into(),
            // 0.05 mm inside the y = 0 edge, perpendicular, neither touching nor crossing.
            points: vec![DVec2::new(0.10, 0.00005), DVec2::new(0.10, 0.15)],
            tangents: vec![DVec2::ZERO; 2],
            closed: false,
            group: None,
        }],
        target_lengths: BTreeMap::new(),
        seam_allowances: BTreeMap::new(),
        notches: BTreeMap::new(),
        corner_treatments: Default::default(),
    };
    t.panels[0].polygon = Some(poly);
    let compiled = t.compile();
    assert!(
        compiled.is_ok(),
        "non-imported pattern with internal line 0.05 mm from outline must compile: {:?}",
        compiled.err()
    );
}

/// The DXF importer projects a near-touching open line end (`0.05 mm` from the top outline)
/// onto the outline with zero gap (no 1 mm pullback), still drops a closed `50 µm` parallel
/// corridor beside the left outline with its `"too close"` note, keeps interior lines, and
/// `prepare` succeeds.
#[test]
fn dxf_importer_handles_internal_line_at_0_05mm_with_note_and_convert_invariant() {
    let mut entities = String::new();
    entities.push_str(&dxf_polyline(
        1,
        &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
        true,
    ));
    // Line 1: open line whose start sits 0.05 mm from the top outline (projected to y = 300 mm).
    entities.push_str(&dxf_polyline(8, &[(100., 299.95), (100., 150.)], false));
    // Line 2: closed rectangle passing 0.05 mm from the left outline (left out as 50 µm corridor).
    entities.push_str(&dxf_polyline(
        8,
        &[(0.05, 60.), (40., 60.), (40., 240.), (0.05, 240.)],
        true,
    ));
    // Line 3: clearly interior line (kept unchanged).
    entities.push_str(&dxf_polyline(8, &[(80., 80.), (160., 80.)], false));
    entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n40\n30\n0\n11\n100\n21\n260\n31\n0\n");

    let text = handmade_metric_block("CLEARANCE_005", "Clearance005", &entities);
    let file = read(&text, ReadOptions::default()).unwrap();
    let converted = template::convert(&file.pieces[0]).unwrap();

    let kept_ids: Vec<&str> = converted
        .polygon
        .lines
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert_eq!(
        kept_ids,
        vec!["line_1", "line_3"],
        "expected line_1 (projected) and line_3 (interior), with line_2 dropped; notes: {:?}",
        converted.notes
    );
    // DXF y = 300.0 mm maps to material y = 0.0 m (top edge).
    assert!(
        converted.polygon.lines[0].points[0].y.abs() < 1e-9,
        "Line 1 start must project onto top edge (0.0 mm gap), got {:?}",
        converted.polygon.lines[0].points[0]
    );
    let line1_len_mm = polyline_length(&converted.polygon.lines[0].samples().unwrap()) * 1000.;
    assert!(
        (line1_len_mm - 150.0).abs() < 0.02,
        "projected Line 1 should span 150.0 mm, got {line1_len_mm:.4} mm"
    );
    assert!(
        !converted.notes.iter().any(|n| n.contains("shortened")),
        "projected Line 1 must not emit a shortening note: {:?}",
        converted.notes
    );
    assert!(
        converted.notes.iter().any(|n| {
            n.contains("Internal line 2") && n.contains("too close") && n.contains("0.0500 mm")
        }),
        "expected 0.1 mm parallel-corridor drop note for Internal line 2: {:?}",
        converted.notes
    );

    let t = sample();
    let edit = template::prepare(
        &t,
        &file,
        &[0],
        &t.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(3., 1.5, 0.),
    )
    .expect("convert invariant violated: prepare failed after Ok convert");
    assert!(edit.template.compile().is_ok());
}

/// Curved-outline DXF multi-sample tail clipping within `FIT_BAND_M` (0.30 mm), near-touch
/// interior end projection (0.05 mm inside -> 0.0 mm gap), out-of-band tail rejection
/// (> 0.30 mm outside `outer` and > 0.15 mm from raw `outline`), and hole-rim touching line.
#[test]
fn dxf_curved_outline_tail_clipping_projection_rejection_and_hole_rim_touch() {
    let mut extra = String::new();
    // Cutout 40 x 40 mm inside the S-curve piece.
    extra.push_str(&dxf_polyline(
        11,
        &[(60., 40.), (100., 40.), (100., 80.), (60., 80.)],
        true,
    ));

    // At x = 75 mm (t = 0.75 on s_curve_samples_mm, where x = 300 * (1 - t)),
    // y_curve = 200 + 25 * sin(2*pi*0.75) = 175.0 mm (local valley of the S-curve).
    // Line 1: densely sampled 0.10 mm-step vertical line whose tail protrudes 0.20 mm outside
    // the curved top edge (past y = 175.0 up to y = 175.20 mm) -> clipped at the boundary hit,
    // no fold-back, kept.
    let mut dense_tail: Vec<(f64, f64)> = Vec::new();
    // Start inside at y = 120.0 mm, then step up at 0.10 mm increments from 170.0 to 175.20 mm.
    dense_tail.push((75.0, 120.0));
    for step in 0..=52 {
        let y = 170.0 + (step as f64) * 0.10;
        dense_tail.push((75.0, y));
    }
    extra.push_str(&dxf_polyline(8, &dense_tail, false));

    // Line 2: interior open line ending 0.05 mm inside the curved top edge at x = 225 mm
    // (t = 0.25 -> y_curve = 200 + 25 * sin(pi/2) = 225.0 mm; ends at y = 224.95 mm) ->
    // projected onto the curved outer contour with 0.0 mm gap.
    extra.push_str(&dxf_polyline(8, &[(225.0, 120.0), (225.0, 224.95)], false));

    // Line 3: open line whose tail protrudes 0.50 mm outside `outer` (> FIT_BAND_M = 0.30 mm
    // and > INTERNAL_END_TOUCH_M = 0.15 mm from raw `outline`) at x = 150 mm (y_curve = 200 mm) ->
    // still rejected.
    extra.push_str(&dxf_polyline(8, &[(150.0, 120.0), (150.0, 200.50)], false));

    // Line 4: open line starting 0.05 mm outside the hole rim (at y = 80.05 mm, approaching
    // y = 80.0 mm hole top) and ending right on the bottom outline -> projected onto the hole
    // rim at 0.0 mm gap and kept.
    extra.push_str(&dxf_polyline(8, &[(80.0, 80.05), (80.0, 120.0)], false));

    // Line 5: open line whose tail protrudes 0.15 mm inside the cutout hole (y = 79.85 mm) ->
    // clipped cleanly at the hole rim (y = 80.0 mm) and kept.
    extra.push_str(&dxf_polyline(
        8,
        &[(90.0, 79.85), (90.0, 79.95), (90.0, 80.05), (90.0, 120.0)],
        false,
    ));

    // Line 6: closed internal shape whose bottom vertices poke 0.15 mm outside the bottom
    // outline (`y = -0.15 mm <= FIT_BAND_M`) -> clipped cyclically onto `outer` and kept.
    extra.push_str(&dxf_polyline(
        8,
        &[(180.0, -0.15), (230.0, -0.15), (230.0, 40.0), (180.0, 40.0)],
        true,
    ));

    let text = s_curve_piece_dxf(&extra);
    let file = read(&text, ReadOptions::default()).unwrap();
    let converted = template::convert(&file.pieces[0]).unwrap();
    assert_eq!(
        template::last_convert_mesh_builds(),
        1,
        "happy-path curved convert (after pre-mesh out-of-bounds rejection of Line 3) must build once"
    );

    let kept_ids: Vec<&str> = converted
        .polygon
        .lines
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert_eq!(
        kept_ids,
        vec!["line_1", "line_2", "line_4", "line_5", "line_6"],
        "expected clipped Line 1, projected Line 2, hole-rim Line 4 & Line 5, clipped closed Line 6 kept and out-of-band Line 3 dropped; notes: {:?}",
        converted.notes
    );
    assert!(
        converted
            .notes
            .iter()
            .any(|n| n.contains("Internal line 3") && n.contains("stay inside the fabric")),
        "expected out-of-bounds rejection note for Internal line 3, got {:?}",
        converted.notes
    );
    assert!(
        !converted.notes.iter().any(|n| n.contains("shortened")),
        "no line should be shortened by 1 mm: {:?}",
        converted.notes
    );

    let outer = converted.polygon.outer_points().unwrap();
    let ring_dist = |p: DVec2, ring: &[DVec2]| -> f64 {
        let m = ring.len();
        (0..m)
            .map(|i| {
                let a = ring[i];
                let b = ring[(i + 1) % m];
                let d = b - a;
                let t = ((p - a).dot(d) / d.length_squared().max(1e-300)).clamp(0.0, 1.0);
                p.distance(a + d * t)
            })
            .fold(f64::INFINITY, f64::min)
    };

    // Line 1 terminal end clipped exactly onto curved `outer` (0.0 mm gap).
    let l1_end = *converted.polygon.lines[0].points.last().unwrap();
    let l1_gap = ring_dist(l1_end, &outer);
    assert!(
        l1_gap < 1e-9,
        "Line 1 clipped tail must lie on curved outer (gap={l1_gap:.3e} m)"
    );

    // Line 2 end projected from 0.05 mm inside onto curved `outer` (0.0 mm gap).
    let l2_end = *converted.polygon.lines[1].points.last().unwrap();
    let l2_gap = ring_dist(l2_end, &outer);
    assert!(
        l2_gap < 1e-9,
        "Line 2 end must project onto curved outer (gap={l2_gap:.3e} m)"
    );

    // Line 4 and Line 5 start endpoints sit exactly on the hole rim (0.0 mm gap).
    let hole_ring = &converted.polygon.holes[0].points;
    let l4_gap = ring_dist(converted.polygon.lines[2].points[0], hole_ring);
    assert!(
        l4_gap < 1e-9,
        "Line 4 end must project onto hole rim (gap={l4_gap:.3e} m)"
    );
    let l5_gap = ring_dist(converted.polygon.lines[3].points[0], hole_ring);
    assert!(
        l5_gap < 1e-9,
        "Line 5 tail must clip onto hole rim (gap={l5_gap:.3e} m)"
    );
    assert!(converted.polygon.lines[4].closed);
    let l6_min_outer_gap = converted.polygon.lines[4]
        .points
        .iter()
        .map(|&p| ring_dist(p, &outer))
        .fold(f64::INFINITY, f64::min);
    assert!(
        l6_min_outer_gap < 1e-9,
        "Line 6 closed shape must clip flush onto outer (min gap={l6_min_outer_gap:.3e} m)"
    );

    let base = sample();
    let edit = template::prepare(
        &base,
        &file,
        &[0],
        &base.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(3., 1.5, 0.),
    )
    .expect("prepare failed on curved-outline clipped/projected piece");
    assert!(edit.template.compile().is_ok());
}

/// 200-line quilting piece with one `15 µm` parallel duplicate and one isolated `0.5°` bad line:
/// both bad lines are dropped with their real reasons, the other 198 stay at full length,
/// `prepare` succeeds, and the number of mesh builds is O(1) via attribution / O(log N) via
/// divide-and-conquer binary isolation for an unattributed bad line.
#[test]
fn dxf_200_line_piece_filters_corridor_and_isolates_bad_line_in_log_n_builds() {
    let base = sample();

    // Part 1: 99 x 99 orthogonal quilting grid (198 valid lines) + 15 µm parallel duplicate
    // (Line 199) + isolated 0.5° crossing (Line 200).
    let mut entities = String::new();
    entities.push_str(&dxf_polyline(
        1,
        &[(0., 0.), (400., 0.), (400., 400.), (0., 400.)],
        true,
    ));
    for i in 0..99 {
        let y = 4.0 * (i + 1) as f64;
        entities.push_str(&dxf_polyline(8, &[(0., y), (400., y)], false));
    }
    for j in 0..99 {
        let x = 4.0 * (j + 1) as f64;
        entities.push_str(&dxf_polyline(8, &[(x, 0.), (x, 400.)], false));
    }
    // Line 199: 15 µm parallel duplicate of Line 50 (y = 200 mm).
    entities.push_str(&dxf_polyline(8, &[(10., 200.015), (390., 200.015)], false));
    // Line 200: 0.5° isolated bad line crossing Line 50 at (200, 200).
    let ang = 0.5_f64.to_radians();
    let dx = 20.0 * ang.cos();
    let dy = 20.0 * ang.sin();
    entities.push_str(&dxf_polyline(
        8,
        &[(200. - dx, 200. - dy), (200. + dx, 200. + dy)],
        false,
    ));
    entities.push_str("0\nLINE\n8\n7\n10\n200\n20\n50\n30\n0\n11\n200\n21\n350\n31\n0\n");

    let text = handmade_metric_block("QUILT200", "Quilt200", &entities);
    let file = read(&text, ReadOptions::default()).unwrap();

    let t0 = std::time::Instant::now();
    let converted = template::convert(&file.pieces[0]).unwrap();
    let dt_convert = t0.elapsed();
    let builds_part1 = template::last_convert_mesh_builds();

    assert_eq!(
        converted.polygon.lines.len(),
        198,
        "198 valid quilting lines must be kept; notes: {:?}",
        converted.notes
    );
    assert!(
        !converted.notes.iter().any(|n| n.contains("shortened")),
        "no quilting line should be shortened: {:?}",
        converted.notes
    );
    assert!(
        converted.notes.iter().any(|n| {
            n.contains("Internal line 199") && n.contains("too close") && n.contains("0.0150 mm")
        }),
        "missing 15 µm parallel-corridor drop note for Line 199: {:?}",
        converted.notes
    );
    assert!(
        converted.notes.iter().any(|n| {
            n.contains("Internal line 200") && n.contains("0.50°") && n.contains("minimum 2.0°")
        }),
        "missing 0.5° acute-angle drop note for Line 200: {:?}",
        converted.notes
    );
    assert_eq!(
        builds_part1, 2,
        "error attribution must resolve Line 200 in 2 mesh builds (initial fail + retry), got {builds_part1}"
    );
    for l in &converted.polygon.lines {
        let len_mm = polyline_length(&l.samples().unwrap()) * 1000.;
        assert!(
            (len_mm - 400.0).abs() < 0.02,
            "kept quilting line {} must stay full 400.0 mm, got {len_mm:.4} mm",
            l.id
        );
    }

    let t1 = std::time::Instant::now();
    let edit = template::prepare(
        &base,
        &file,
        &[0],
        &base.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(3., 1.5, 0.),
    )
    .expect("prepare failed on 200-line quilting piece");
    let dt_prepare = t1.elapsed();
    assert!(edit.template.compile().is_ok());
    eprintln!(
        "STEP5_200LINE builds={builds_part1} convert_ms={:.2} prepare_ms={:.2} total_ms={:.2}",
        dt_convert.as_secs_f64() * 1000.0,
        dt_prepare.as_secs_f64() * 1000.0,
        (dt_convert + dt_prepare).as_secs_f64() * 1000.0
    );

    // Part 2: 200-line piece with an UNATTRIBUTED bad line at position 138/200 (endpoints inside
    // material on both sides of a concave bay, so the segment cuts outside fabric without naming
    // a line ID), exercising divide-and-conquer binary isolation in O(log N) builds (<= 20 vs 201).
    let mut bay_entities = String::new();
    // 400 x 400 mm U-shaped outline with a deep top bay [150..250] x [250..400].
    bay_entities.push_str(&dxf_polyline(
        1,
        &[
            (0., 0.),
            (400., 0.),
            (400., 400.),
            (250., 400.),
            (250., 250.),
            (150., 250.),
            (150., 400.),
            (0., 400.),
        ],
        true,
    ));
    // 199 valid 10 mm horizontal ticks on a 20 x 10 grid in the lower body (well inside
    // default 20,000-vertex budget), with the bay-crossing bad line inserted as Internal line 138.
    let mut placed_valid = 0usize;
    for row in 0..10 {
        for col in 0..20 {
            if placed_valid == 137 {
                // Internal line 138: both endpoints strictly inside the two top wings, while its
                // midpoint crosses the empty concave bay at y = 320 mm (unattributed error).
                bay_entities.push_str(&dxf_polyline(8, &[(100., 320.), (300., 320.)], false));
            }
            if placed_valid < 199 {
                let x = 15.0 + (col as f64) * 18.5;
                let y = 15.0 + (row as f64) * 22.0;
                bay_entities.push_str(&dxf_polyline(8, &[(x, y), (x + 10.0, y)], false));
                placed_valid += 1;
            }
        }
    }
    bay_entities.push_str("0\nLINE\n8\n7\n10\n200\n20\n50\n30\n0\n11\n200\n21\n220\n31\n0\n");

    let bay_text = handmade_metric_block("BAY200", "Bay200", &bay_entities);
    let bay_file = read(&bay_text, ReadOptions::default()).unwrap();
    let bay_conv = template::convert(&bay_file.pieces[0]).unwrap();
    let builds_part2 = template::last_convert_mesh_builds();
    assert_eq!(
        bay_conv.polygon.lines.len(),
        199,
        "199 valid lines must be kept around the bay-crossing line; notes: {:?}",
        bay_conv.notes
    );
    assert!(
        bay_conv
            .notes
            .iter()
            .any(|n| { n.contains("Internal line 138") && n.contains("stay inside the fabric") }),
        "expected bay-crossing drop note for Line 138, got {:?}",
        bay_conv.notes
    );
    assert!(
        builds_part2 <= 20,
        "binary isolation for 1 unattributed bad line among 200 must use O(log N) <= 20 builds, got {builds_part2}"
    );
    eprintln!("STEP5_200LINE_UNATTRIBUTED builds={builds_part2}");
    let bay_edit = template::prepare(
        &base,
        &bay_file,
        &[0],
        &base.fabrics[0].id,
        MeshingSettings::default(),
        DVec3::new(3., 1.5, 0.),
    )
    .expect("prepare failed on 200-line concave-bay piece");
    assert!(bay_edit.template.compile().is_ok());
}

/// Edge-to-edge two-point internal lines with one or both ends slightly outside `outer` (or a
/// hole rim) within `FIT_BAND_M` must clip at the entry crossing nearest the outside end and stay
/// kept in both directions, with or without an intermediate point.
#[test]
fn dxf_mac_defect1_edge_to_edge_two_point_tail_clipping_and_hole_rim() {
    let base = sample();
    let cases: &[(f64, f64)] = &[
        (0.0, 70.0),
        (-0.001, 70.0),
        (0.0, 70.001),
        (0.001, 70.001),
        (-0.1, 70.0),
        (-0.001, 70.001),
        (0.001, 69.999),
        (-0.001, 69.999),
        (-0.1, 70.1),
    ];

    // Part A: 500 x 70 mm rectangle, edge-to-edge at x = 250 mm, both directions, 2-pt and 3-pt.
    for &(a, b) in cases {
        for reversed in [false, true] {
            for with_mid in [false, true] {
                let mut pts = if with_mid {
                    vec![(250.0, a), (250.0, 35.0), (250.0, b)]
                } else {
                    vec![(250.0, a), (250.0, b)]
                };
                if reversed {
                    pts.reverse();
                }
                let mut entities = String::new();
                entities.push_str(&dxf_polyline(
                    1,
                    &[(0., 0.), (500., 0.), (500., 70.), (0., 70.)],
                    true,
                ));
                entities.push_str(&dxf_polyline(8, &pts, false));
                entities.push_str("0\nLINE\n8\n7\n10\n50\n20\n10\n30\n0\n11\n50\n21\n60\n31\n0\n");

                let text = handmade_metric_block("EDGE2EDGE", "EdgeToEdge", &entities);
                let file = read(&text, ReadOptions::default()).unwrap();
                let converted = template::convert(&file.pieces[0]).unwrap();
                assert_eq!(
                    converted.polygon.lines.len(),
                    1,
                    "outer edge-to-edge (a={a}, b={b}, rev={reversed}, mid={with_mid}) must be kept; notes: {:?}",
                    converted.notes
                );
                let len_mm =
                    polyline_length(&converted.polygon.lines[0].samples().unwrap()) * 1000.0;
                assert!(
                    (len_mm - 70.0).abs() < 0.02,
                    "outer edge-to-edge (a={a}, b={b}, rev={reversed}, mid={with_mid}) expected 70.0 mm, got {len_mm:.4} mm"
                );
                assert!(
                    !converted
                        .notes
                        .iter()
                        .any(|n| n.contains("left out") || n.contains("shortened")),
                    "unexpected note for (a={a}, b={b}, rev={reversed}, mid={with_mid}): {:?}",
                    converted.notes
                );
                if !reversed && !with_mid && (a == -0.001 || a == -0.1) {
                    let edit = template::prepare(
                        &base,
                        &file,
                        &[0],
                        &base.fabrics[0].id,
                        MeshingSettings::default(),
                        DVec3::new(3., 1.5, 0.),
                    )
                    .expect("prepare must succeed for clipped edge-to-edge line");
                    assert!(edit.template.compile().is_ok());
                }
            }
        }
    }

    // Part B: same table against a hole rim (500 x 200 mm piece with cutout [150..350] x [70..130],
    // line from bottom outline y = 0 to hole bottom rim y = 70).
    for &(a, b) in cases {
        for reversed in [false, true] {
            for with_mid in [false, true] {
                let mut pts = if with_mid {
                    vec![(250.0, a), (250.0, 35.0), (250.0, b)]
                } else {
                    vec![(250.0, a), (250.0, b)]
                };
                if reversed {
                    pts.reverse();
                }
                let mut entities = String::new();
                entities.push_str(&dxf_polyline(
                    1,
                    &[(0., 0.), (500., 0.), (500., 200.), (0., 200.)],
                    true,
                ));
                entities.push_str(&dxf_polyline(
                    11,
                    &[(150., 70.), (350., 70.), (350., 130.), (150., 130.)],
                    true,
                ));
                entities.push_str(&dxf_polyline(8, &pts, false));
                entities.push_str("0\nLINE\n8\n7\n10\n50\n20\n20\n30\n0\n11\n50\n21\n180\n31\n0\n");

                let text = handmade_metric_block("HOLE2EDGE", "HoleToEdge", &entities);
                let file = read(&text, ReadOptions::default()).unwrap();
                let converted = template::convert(&file.pieces[0]).unwrap();
                assert_eq!(
                    converted.polygon.lines.len(),
                    1,
                    "outer-to-hole (a={a}, b={b}, rev={reversed}, mid={with_mid}) must be kept; notes: {:?}",
                    converted.notes
                );
                let len_mm =
                    polyline_length(&converted.polygon.lines[0].samples().unwrap()) * 1000.0;
                assert!(
                    (len_mm - 70.0).abs() < 0.02,
                    "outer-to-hole (a={a}, b={b}, rev={reversed}, mid={with_mid}) expected 70.0 mm, got {len_mm:.4} mm"
                );
                assert!(
                    !converted
                        .notes
                        .iter()
                        .any(|n| n.contains("left out") || n.contains("shortened")),
                    "unexpected note for outer-to-hole (a={a}, b={b}, rev={reversed}, mid={with_mid}): {:?}",
                    converted.notes
                );
            }
        }
    }
}

/// Multi-crossing segments (entering, exiting across a concave bay / S-valley / concave hole, and
/// re-entering) must be rejected with a note rather than amputated into a fragment; two-point
/// lines with both ends inside `FIT_BAND_M` (including curved outlines and hole-to-outer spans)
/// must clip both ends and stay kept.
#[test]
fn dxf_review_b1_b2_multi_crossing_rejection_and_double_end_clipping() {
    let base = sample();

    // B1.1: Concave U-bay outline, both vertex orders + 3-pt jump across bay -> rejected, never truncated.
    for pts in [
        vec![(-0.10, 320.0), (300.0, 320.0)],
        vec![(300.0, 320.0), (-0.10, 320.0)],
        vec![(-0.10, 320.0), (249.90, 320.0), (300.0, 320.0)],
    ] {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[
                (0., 0.),
                (400., 0.),
                (400., 400.),
                (250., 400.),
                (250., 250.),
                (150., 250.),
                (150., 400.),
                (0., 400.),
            ],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str("0\nLINE\n8\n7\n10\n50\n20\n20\n30\n0\n11\n50\n21\n200\n31\n0\n");
        let text = handmade_metric_block("UBAY_B1", "UBayB1", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert!(
            converted.polygon.lines.is_empty(),
            "U-bay multi-crossing {pts:?} must be rejected, got {:?}",
            converted.polygon.lines
        );
        assert!(
            converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 1") && n.contains("stay inside the fabric")),
            "expected out-of-fabric note for U-bay multi-crossing {pts:?}, got {:?}",
            converted.notes
        );
    }

    // B1.2: Curved S-outline (`s_curve_piece_dxf`), line exiting across valley and re-entering.
    {
        let extra = dxf_polyline(8, &[(-0.10, 190.0), (250.0, 190.0)], false);
        let text = s_curve_piece_dxf(&extra);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert!(
            converted.polygon.lines.is_empty(),
            "S-curve valley-crossing line must be rejected, got {:?}",
            converted.polygon.lines
        );
        assert!(
            converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 1") && n.contains("stay inside the fabric")),
            "expected out-of-fabric note for S-curve multi-crossing, got {:?}",
            converted.notes
        );
    }

    // B1.3: Concave C-shaped hole, line exiting hole arm into fabric peninsula then right arm.
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (400., 0.), (400., 400.), (0., 400.)],
            true,
        ));
        entities.push_str(&dxf_polyline(
            11,
            &[
                (100., 100.),
                (300., 100.),
                (300., 300.),
                (230., 300.),
                (230., 180.),
                (170., 180.),
                (170., 300.),
                (100., 300.),
            ],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(169.90, 250.0), (350.0, 250.0)], false));
        entities.push_str("0\nLINE\n8\n7\n10\n50\n20\n20\n30\n0\n11\n50\n21\n350\n31\n0\n");
        let text = handmade_metric_block("CHOLE_B1", "CHoleB1", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert!(
            converted.polygon.lines.is_empty(),
            "C-hole multi-crossing line must be rejected, got {:?}",
            converted.polygon.lines
        );
        assert!(
            converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 1") && n.contains("stay inside the fabric")),
            "expected out-of-fabric note for C-hole multi-crossing, got {:?}",
            converted.notes
        );
    }

    // B2.1: Straight 300 x 200 mm piece with 2-point line protruding 0.10 mm at both ends.
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (300., 0.), (300., 200.), (0., 200.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(-0.10, 100.0), (300.10, 100.0)], false));
        entities.push_str("0\nLINE\n8\n7\n10\n50\n20\n20\n30\n0\n11\n50\n21\n180\n31\n0\n");
        let text = handmade_metric_block("B2_BOTH", "B2Both", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(converted.polygon.lines.len(), 1, "{:?}", converted.notes);
        let len_mm = polyline_length(&converted.polygon.lines[0].samples().unwrap()) * 1000.0;
        assert!((len_mm - 300.0).abs() < 0.02, "got {len_mm:.4} mm");
    }

    // B2.2: Double-S-curve piece (cubic-fitted top and bottom edges) with 2-point vertical line
    // drawn exact on raw DXF outline where refitting shifts both ends slightly inward.
    {
        let top_curve = s_curve_samples_mm();
        let mut bot_curve: Vec<(f64, f64)> = (0..=99)
            .map(|i| {
                let t = i as f64 / 99.0;
                let x = 300.0 * t;
                let y = 25.0 * (2.0 * std::f64::consts::PI * t).sin();
                (x, y)
            })
            .collect();
        let mut ring = Vec::new();
        ring.append(&mut bot_curve);
        ring.extend_from_slice(&top_curve);
        let mut entities = dxf_polyline(1, &ring, true);
        for (x, y) in [(0., 0.), (300., 0.), (300., 200.), (0., 200.)] {
            entities.push_str(&dxf_point(2, x, y));
        }
        entities.push_str(&dxf_polyline(8, &[(225.0, -25.0), (225.0, 225.0)], false));
        entities.push_str("0\nLINE\n8\n7\n10\n50\n20\n20\n30\n0\n11\n50\n21\n160\n31\n0\n");
        let text = handmade_metric_block("DOUBLE_S", "DoubleS", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            1,
            "double-S-curve 2-pt line must clip both ends and stay kept; notes: {:?}",
            converted.notes
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            MeshingSettings::default(),
            DVec3::new(3., 1.5, 0.),
        )
        .expect("prepare must succeed on double-S-curve piece");
        assert!(edit.template.compile().is_ok());
    }

    // B2.3: 200 x 200 mm piece with cutout [60..140]^2 and 2-point hole-to-outer line.
    for pts in [
        [(100.0, 60.05), (100.0, -0.05)],
        [(100.0, -0.05), (100.0, 60.05)],
    ] {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (200., 0.), (200., 200.), (0., 200.)],
            true,
        ));
        entities.push_str(&dxf_polyline(
            11,
            &[(60., 60.), (140., 60.), (140., 140.), (60., 140.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str("0\nLINE\n8\n7\n10\n30\n20\n20\n30\n0\n11\n30\n21\n180\n31\n0\n");
        let text = handmade_metric_block("HOLE_OUTER", "HoleOuter", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            1,
            "hole-to-outer {pts:?} must clip both ends and stay kept; notes: {:?}",
            converted.notes
        );
        let len_mm = polyline_length(&converted.polygon.lines[0].samples().unwrap()) * 1000.0;
        assert!((len_mm - 60.0).abs() < 0.02, "got {len_mm:.4} mm");
    }
}

/// Diverging multi-segment crossings (`2.5°`, `5°`, `10°`), multi-segment outline T-junctions
/// (`8°`), and diverging `14.9°` pairs must NOT be dropped as parallel corridors, while open
/// `50 µm` corridors beside `outer` (2-point and 3-point) and `15 µm` duplicates stay dropped
/// with `"too close"` notes.
#[test]
fn dxf_review_b3_m1_corridor_filter_diverging_and_open_outline_corridors() {
    let base = sample();

    // B3.1: Multi-segment 5°, 10°, and 2.5° crossing lines near (150, 150).
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (300., 0.), (300., 300.), (0., 300.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(20., 150.), (280., 150.)], false));
        for deg in [5.0_f64, 10.0_f64, 2.5_f64] {
            let rad = deg.to_radians();
            let pts: Vec<(f64, f64)> = (-5..=5)
                .map(|i| {
                    let s = (i as f64) * 1.0 + 0.3;
                    (150.0 + s * rad.cos(), 150.0 + s * rad.sin())
                })
                .collect();
            entities.push_str(&dxf_polyline(8, &pts, false));
        }
        entities.push_str("0\nLINE\n8\n7\n10\n40\n20\n40\n30\n0\n11\n40\n21\n260\n31\n0\n");
        let text = handmade_metric_block("B3_CROSS", "B3Cross", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            4,
            "multi-segment 5°, 10°, and 2.5° crossings must all be kept; notes: {:?}",
            converted.notes
        );
        assert!(
            !converted.notes.iter().any(|n| n.contains("too close")),
            "unexpected corridor note on diverging crossings: {:?}",
            converted.notes
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            MeshingSettings::default(),
            DVec3::new(3., 1.5, 0.),
        )
        .expect("prepare must succeed on multi-segment shallow crossings");
        assert!(edit.template.compile().is_ok());
    }

    // B3.2: Multi-segment 8° outline T-junction with sample distances [0.0, 0.3, 2.0, 5.0, 20.0] mm.
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (300., 0.), (300., 300.), (0., 300.)],
            true,
        ));
        let rad = 8.0_f64.to_radians();
        let pts: Vec<(f64, f64)> = [0.0, 0.3, 2.0, 5.0, 20.0]
            .into_iter()
            .map(|s| (100.0 + s * rad.cos(), s * rad.sin()))
            .collect();
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str("0\nLINE\n8\n7\n10\n40\n20\n40\n30\n0\n11\n40\n21\n260\n31\n0\n");
        let text = handmade_metric_block("B3_TJUNC", "B3TJunc", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            1,
            "8° multi-segment outline T-junction must be kept; notes: {:?}",
            converted.notes
        );
        assert!(!converted.notes.iter().any(|n| n.contains("too close")));
    }

    // B3.3: Diverging 2-point lines starting 50 µm from Line 1 at 14.9° over 100 mm.
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (300., 0.), (300., 300.), (0., 300.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(20., 150.), (280., 150.)], false));
        let rad = 14.9_f64.to_radians();
        entities.push_str(&dxf_polyline(
            8,
            &[
                (100.0, 150.05),
                (100.0 + 100.0 * rad.cos(), 150.05 + 100.0 * rad.sin()),
            ],
            false,
        ));
        entities.push_str("0\nLINE\n8\n7\n10\n40\n20\n40\n30\n0\n11\n40\n21\n260\n31\n0\n");
        let text = handmade_metric_block("B3_DIV149", "B3Div149", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            2,
            "diverging 14.9° 2-point line must be kept; notes: {:?}",
            converted.notes
        );
    }

    // Medium 1: Open 50 µm corridors beside x = 0 (2-point and 3-point) must be dropped as
    // corridors ("too close", "0.0500 mm") rather than projected onto outer or bent into 1.91°.
    for (name, pts) in [
        ("OPEN2", vec![(0.05, 60.0), (0.05, 240.0)]),
        ("OPEN3", vec![(0.05, 60.0), (0.05, 61.5), (0.05, 63.0)]),
    ] {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (200., 0.), (200., 300.), (0., 300.)],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str("0\nLINE\n8\n7\n10\n100\n20\n40\n30\n0\n11\n100\n21\n260\n31\n0\n");
        let text = handmade_metric_block(name, name, &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert!(
            converted.polygon.lines.is_empty(),
            "{name} open 50 µm corridor beside outer must be dropped, got {:?}",
            converted.polygon.lines
        );
        assert!(
            converted.notes.iter().any(|n| {
                n.contains("Internal line 1") && n.contains("too close") && n.contains("0.0500 mm")
            }),
            "{name} expected 'too close (0.0500 mm)' note, got {:?}",
            converted.notes
        );
    }
}

/// Pairwise error attribution must never drop an innocent valid line because it happens to have
/// a higher index or lexicographically smaller ID, and `last_convert_mesh_builds()` must reset to
/// 0 on early-error `convert` calls.
#[test]
fn dxf_review_b4_l2_error_attribution_keeps_innocent_lines_and_resets_build_hook() {
    let base = sample();

    // B4 Reproducer 1: Doomed earlier Line 1 (crosses empty U-bay AND slopes 1.0°) must not
    // cause innocent valid Line 2 (inside left wing) to be dropped.
    {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[
                (0., 0.),
                (400., 0.),
                (400., 400.),
                (250., 400.),
                (250., 250.),
                (150., 250.),
                (150., 400.),
                (0., 400.),
            ],
            true,
        ));
        entities.push_str(&dxf_polyline(8, &[(50.0, 320.0), (300.0, 324.3638)], false));
        entities.push_str(&dxf_polyline(
            8,
            &[(60.0, 320.8727), (140.0, 320.8727)],
            false,
        ));
        entities.push_str("0\nLINE\n8\n7\n10\n50\n20\n20\n30\n0\n11\n50\n21\n200\n31\n0\n");
        let text = handmade_metric_block("B4_R1", "B4R1", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        let kept_ids: Vec<&str> = converted
            .polygon
            .lines
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert_eq!(
            kept_ids,
            vec!["line_2"],
            "innocent valid Line 2 must be kept while doomed Line 1 is dropped; notes: {:?}",
            converted.notes
        );
        assert!(
            converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 1") && n.contains("left out")),
            "expected drop note for Line 1, got {:?}",
            converted.notes
        );
        assert!(
            !converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 2")),
            "innocent Line 2 must not be dropped: {:?}",
            converted.notes
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            MeshingSettings::default(),
            DVec3::new(3., 1.5, 0.),
        )
        .expect("prepare failed for B4 Reproducer 1");
        assert!(edit.template.compile().is_ok());
    }

    // B4 Reproducer 2: Lexicographic provenance ("line_10" < "line_8") must not drop valid
    // closed square Line 10 when bad Line 9 crosses Line 8 at 0.5°.
    for with_extra_bad in [false, true] {
        let mut entities = String::new();
        entities.push_str(&dxf_polyline(
            1,
            &[(0., 0.), (300., 0.), (300., 300.), (0., 300.)],
            true,
        ));
        // Lines 1..7: valid horizontal lines.
        for i in 1..=7 {
            let y = 20.0 * (i as f64);
            entities.push_str(&dxf_polyline(8, &[(30., y), (270., y)], false));
        }
        // Line 8: valid horizontal line at y = 150.
        entities.push_str(&dxf_polyline(8, &[(50., 150.), (250., 150.)], false));
        // Line 9: bad line crossing (150, 150) at 0.5°.
        let rad = 0.5_f64.to_radians();
        let dx = 40.0 * rad.cos();
        let dy = 40.0 * rad.sin();
        entities.push_str(&dxf_polyline(
            8,
            &[(150. - dx, 150. - dy), (150. + dx, 150. + dy)],
            false,
        ));
        // Line 10: valid closed square sharing its bottom edge with Line 8.
        entities.push_str(&dxf_polyline(
            8,
            &[(50., 150.), (250., 150.), (250., 230.), (50., 230.)],
            true,
        ));
        if with_extra_bad {
            // Line 11: second unrelated bad line crossing Line 1 at 0.5°.
            entities.push_str(&dxf_polyline(
                8,
                &[(150. - dx, 20. - dy), (150. + dx, 20. + dy)],
                false,
            ));
        }
        entities.push_str("0\nLINE\n8\n7\n10\n20\n20\n20\n30\n0\n11\n20\n21\n280\n31\n0\n");
        let text = handmade_metric_block("B4_R2", "B4R2", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        let kept_ids: Vec<&str> = converted
            .polygon
            .lines
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert_eq!(
            kept_ids,
            vec![
                "line_1", "line_2", "line_3", "line_4", "line_5", "line_6", "line_7", "line_8",
                "line_10"
            ],
            "innocent Line 10 must be kept (with_extra_bad={with_extra_bad}); notes: {:?}",
            converted.notes
        );
        assert!(
            !converted
                .notes
                .iter()
                .any(|n| n.contains("Internal line 10")),
            "innocent Line 10 must not appear in drop notes: {:?}",
            converted.notes
        );
    }

    // Low 2: `last_convert_mesh_builds()` must reset to 0 on early-error `convert` calls.
    assert!(
        template::last_convert_mesh_builds() >= 1,
        "precondition: previous convert ran at least one mesh build"
    );
    let bowtie_outline = dxf_polyline(
        1,
        &[
            (0., 0.),
            (200., 0.),
            (200., 220.),
            (40., 260.),
            (160., 260.),
            (0., 220.),
        ],
        true,
    );
    let bad_text = handmade_metric_block("BOWTIE_OUT", "BowtieOut", &bowtie_outline);
    let bad_file = read(&bad_text, ReadOptions::default()).unwrap();
    assert!(
        template::convert(&bad_file.pieces[0]).is_err(),
        "bowtie outline must fail convert early"
    );
    assert_eq!(
        template::last_convert_mesh_builds(),
        0,
        "early Err in convert_with_rules must reset last_convert_mesh_builds() to 0"
    );
}

/// Review Blocking 1 & Blocking 2: the diverging-chord corridor exception must be symmetric and
/// independent of DXF entity order or point counts (`ADV_A1`, `ADV_A2`), and must measure
/// perpendicular distance to the target segment's supporting line within the overlapping
/// projection so longitudinal travel past endpoints cannot bypass a `20..64 µm` corridor
/// (`ADV_B`, `ADV_B2`).
#[test]
fn dxf_review_b5c_corridor_symmetry_and_line_projection() {
    let base = sample();
    let square = dxf_polyline(1, &[(0., 0.), (300., 0.), (300., 300.), (0., 300.)], true);
    let grain = "0\nLINE\n8\n7\n10\n20\n20\n20\n30\n0\n11\n20\n21\n280\n31\n0\n";

    // ADV_A1: 2-point baseline vs multi-point diverging polyline at 2.5°, 5°, 10° in BOTH entity
    // orders and BOTH point-direction reversals.
    for (deg, len_mm) in [(2.5_f64, 10.0_f64), (5.0, 5.0), (10.0, 2.5)] {
        let rad = deg.to_radians();
        let l_2pt = vec![(100.0, 150.0), (100.0 + len_mm, 150.0)];
        let l_multi: Vec<(f64, f64)> = (0..=10)
            .map(|i| {
                let s = (i as f64 / 10.0) * len_mm;
                (100.0 + s * rad.cos(), 150.0 + s * rad.sin())
            })
            .collect();
        for swap_order in [false, true] {
            for rev_pts in [false, true] {
                let mut a = l_2pt.clone();
                let mut b = l_multi.clone();
                if rev_pts {
                    a.reverse();
                    b.reverse();
                }
                let mut entities = String::new();
                entities.push_str(&square);
                if swap_order {
                    entities.push_str(&dxf_polyline(8, &b, false));
                    entities.push_str(&dxf_polyline(8, &a, false));
                } else {
                    entities.push_str(&dxf_polyline(8, &a, false));
                    entities.push_str(&dxf_polyline(8, &b, false));
                }
                entities.push_str(grain);
                let text = handmade_metric_block("ADV_A1", "AdvA1", &entities);
                let file = read(&text, ReadOptions::default()).unwrap();
                let converted = template::convert(&file.pieces[0]).unwrap();
                assert_eq!(
                    converted.polygon.lines.len(),
                    2,
                    "ADV_A1 deg={deg} swap={swap_order} rev={rev_pts} must keep both lines; notes={:?}",
                    converted.notes
                );
                assert!(
                    !converted.notes.iter().any(|n| n.contains("too close")),
                    "ADV_A1 deg={deg} swap={swap_order} rev={rev_pts} unexpected note: {:?}",
                    converted.notes
                );
                assert_eq!(template::last_convert_mesh_builds(), 1);
                let edit = template::prepare(
                    &base,
                    &file,
                    &[0],
                    &base.fabrics[0].id,
                    MeshingSettings::default(),
                    DVec3::new(3., 1.5, 0.),
                )
                .unwrap();
                assert!(edit.template.compile().is_ok());
            }
        }
    }

    // ADV_A2: curved multi-segment polyline (~21 mm arc) vs 2-point straight diverging line at
    // 2.5°, 4°, 6° in BOTH entity orders.
    for deg in [2.5_f64, 4.0, 6.0] {
        let r = 200.0_f64;
        let curved: Vec<(f64, f64)> = (0..=20)
            .map(|i| {
                let theta = (i as f64 / 20.0) * (6.0_f64).to_radians();
                (100.0 + r * theta.sin(), 150.0 + r * (1.0 - theta.cos()))
            })
            .collect();
        let rad = deg.to_radians();
        let straight_2pt = vec![
            (100.0, 150.0),
            (100.0 + 20.0 * rad.cos(), 150.0 - 20.0 * rad.sin()),
        ];
        for curved_first in [false, true] {
            let mut entities = String::new();
            entities.push_str(&square);
            if curved_first {
                entities.push_str(&dxf_polyline(8, &curved, false));
                entities.push_str(&dxf_polyline(8, &straight_2pt, false));
            } else {
                entities.push_str(&dxf_polyline(8, &straight_2pt, false));
                entities.push_str(&dxf_polyline(8, &curved, false));
            }
            entities.push_str(grain);
            let text = handmade_metric_block("ADV_A2", "AdvA2", &entities);
            let file = read(&text, ReadOptions::default()).unwrap();
            let converted = template::convert(&file.pieces[0]).unwrap();
            assert_eq!(
                converted.polygon.lines.len(),
                2,
                "ADV_A2 deg={deg} curved_first={curved_first} must keep both lines; notes={:?}",
                converted.notes
            );
            assert!(
                !converted.notes.iter().any(|n| n.contains("too close")),
                "ADV_A2 deg={deg} curved_first={curved_first} unexpected note: {:?}",
                converted.notes
            );
            assert_eq!(template::last_convert_mesh_builds(), 1);
            let edit = template::prepare(
                &base,
                &file,
                &[0],
                &base.fabrics[0].id,
                MeshingSettings::default(),
                DVec3::new(3., 1.5, 0.),
            )
            .unwrap();
            assert!(edit.template.compile().is_ok());
        }
    }

    // ADV_B: 3-point 2.1° corridor with y offsets [20.0, 56.67, 64.00] µm extending longitudinally
    // past a 1.0 mm straight line MUST be dropped as a corridor in BOTH entity orders.
    let slope = (2.1_f64).to_radians().tan();
    let l_short = vec![(100.0, 150.0), (101.0, 150.0)];
    let l_corridor = vec![
        (100.0, 150.020),
        (101.0, 150.020 + 1.0 * slope),
        (101.2, 150.020 + 1.2 * slope),
    ];
    for swap_order in [false, true] {
        let mut entities = String::new();
        entities.push_str(&square);
        if swap_order {
            entities.push_str(&dxf_polyline(8, &l_corridor, false));
            entities.push_str(&dxf_polyline(8, &l_short, false));
        } else {
            entities.push_str(&dxf_polyline(8, &l_short, false));
            entities.push_str(&dxf_polyline(8, &l_corridor, false));
        }
        entities.push_str(grain);
        let text = handmade_metric_block("ADV_B", "AdvB", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            1,
            "ADV_B swap={swap_order} must drop the 20..64 µm longitudinal corridor; notes={:?}",
            converted.notes
        );
        assert!(
            converted.notes.iter().any(|n| n.contains("too close")),
            "ADV_B swap={swap_order} must emit a corridor 'too close' note; notes={:?}",
            converted.notes
        );
        assert_eq!(template::last_convert_mesh_builds(), 1);
    }

    // ADV_B_long: even when `l_corridor` extends far past `l_short` (e.g. 5 mm reaching 203 µm),
    // within `l_short`'s overlapping projection [0, 1 mm] its perpendicular clearance never
    // reaches 100 µm, so it must still be dropped as a corridor in BOTH entity orders.
    let l_corridor_long = vec![
        (100.0, 150.020),
        (101.0, 150.020 + 1.0 * slope),
        (105.0, 150.020 + 5.0 * slope),
    ];
    for swap_order in [false, true] {
        let mut entities = String::new();
        entities.push_str(&square);
        if swap_order {
            entities.push_str(&dxf_polyline(8, &l_corridor_long, false));
            entities.push_str(&dxf_polyline(8, &l_short, false));
        } else {
            entities.push_str(&dxf_polyline(8, &l_short, false));
            entities.push_str(&dxf_polyline(8, &l_corridor_long, false));
        }
        entities.push_str(grain);
        let text = handmade_metric_block("ADV_B_LONG", "AdvBLong", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            1,
            "ADV_B_long swap={swap_order} must drop corridor that only clears 100 µm past endpoint; notes={:?}",
            converted.notes
        );
        assert!(converted.notes.iter().any(|n| n.contains("too close")));
    }

    // ADV_B2: same 3-point 2.1° 20..64 µm corridor alongside an outer edge (`y = 0`) MUST be
    // dropped with a corridor note.
    {
        let mut entities = String::new();
        entities.push_str(&square);
        entities.push_str(&dxf_polyline(
            8,
            &[
                (100.0, 0.020),
                (101.0, 0.020 + 1.0 * slope),
                (101.2, 0.020 + 1.2 * slope),
            ],
            false,
        ));
        entities.push_str(grain);
        let text = handmade_metric_block("ADV_B2", "AdvB2", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert!(
            converted.polygon.lines.is_empty(),
            "ADV_B2 outer 20..64 µm corridor must be dropped; kept={:?} notes={:?}",
            converted.polygon.lines,
            converted.notes
        );
        assert!(
            converted.notes.iter().any(|n| n.contains("too close")),
            "ADV_B2 must emit 'too close' note; notes={:?}",
            converted.notes
        );
        assert_eq!(template::last_convert_mesh_builds(), 1);
    }
}

/// Review Medium 2, Low 1 & Low 2:
/// - `ADV_C1_away_hook`: interior orthogonal projection must never snap an end backwards past
///   the next vertex.
/// - `ADV_C2_ray_self_cross`: interior forward ray extension must never cross a later segment of
///   the same polyline.
/// - Low 1 (`EXT_STUB_*`): pure exterior `<= 10 µm` stubs ending on the outline drop in Stage 1
///   with `"The internal line must stay inside the fabric"` and zero extra mesh builds (`builds=1`).
/// - Low 2: exact `10.0 µm` and `100.0 µm` corridor boundaries are invariant to absolute offsets.
#[test]
fn dxf_review_b5c_interior_snap_guards_stubs_and_offset_invariance() {
    let base = sample();
    let square = dxf_polyline(1, &[(0., 0.), (300., 0.), (300., 300.), (0., 300.)], true);
    let grain = "0\nLINE\n8\n7\n10\n200\n20\n20\n30\n0\n11\n200\n21\n280\n31\n0\n";

    // ADV_C1_away_hook: P0=(0.14, 100.0) -> P1=(0.02, 100.05) -> P2=(20.0, 100.05) in both
    // polyline directions: P0 points away from x=0, so orthogonal projection must NOT pull it
    // backwards to x=0.
    for rev in [false, true] {
        let mut pts = vec![(0.14, 100.0), (0.02, 100.05), (20.0, 100.05)];
        if rev {
            pts.reverse();
        }
        let mut entities = String::new();
        entities.push_str(&square);
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str(grain);
        let text = handmade_metric_block("ADV_C1", "AdvC1", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(converted.polygon.lines.len(), 1, "ADV_C1 rev={rev}");
        let end = if rev {
            *converted.polygon.lines[0].points.last().unwrap()
        } else {
            converted.polygon.lines[0].points[0]
        };
        assert!(
            end.x > 0.00010,
            "ADV_C1 rev={rev}: P0 must not snap backwards to x=0, got {end:?}"
        );
        assert_eq!(template::last_convert_mesh_builds(), 1);
    }

    // ADV_C2_ray_self_cross: P0=(0.14, 100.0), P1=(5.0, 100.0), P2=(5.0, 105.0),
    // P3=(0.11, 105.0), P4=(0.11, 95.0): (P3, P4) sits at 110 µm from x=0 (valid, outside the
    // 10..100 µm corridor band), while P0 is 0.14 mm <= 0.15 mm from x=0 and its forward ray along
    // (-1, 0) hits x=0 within FIT_BAND_M (0.14 mm <= 0.30 mm) AND crosses segment (P3, P4) at
    // x=0.11. Guard must skip both ray extension and orthogonal projection that would cross
    // (P3, P4), keeping the valid interior polyline cleanly.
    for rev in [false, true] {
        let mut pts = vec![
            (0.14, 100.0),
            (5.0, 100.0),
            (5.0, 105.0),
            (0.11, 105.0),
            (0.11, 95.0),
        ];
        if rev {
            pts.reverse();
        }
        let mut entities = String::new();
        entities.push_str(&square);
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str(grain);
        let text = handmade_metric_block("ADV_C2", "AdvC2", &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            1,
            "ADV_C2 rev={rev} must keep valid interior polyline without creating a self-crossing; notes={:?}",
            converted.notes
        );
        assert!(
            !converted
                .notes
                .iter()
                .any(|n| n.contains("intersects itself")),
            "ADV_C2 rev={rev}: unexpected self-intersection note: {:?}",
            converted.notes
        );
        assert_eq!(template::last_convert_mesh_builds(), 1);
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            MeshingSettings::default(),
            DVec3::new(3., 1.5, 0.),
        )
        .unwrap();
        assert!(edit.template.compile().is_ok());
    }

    // Low 1: pure exterior `<= 10 µm` stubs ending on the outline drop in Stage 1 with zero extra
    // mesh builds (`builds == 1`) and `"The internal line must stay inside the fabric"`.
    for (name, pts) in [
        ("EXT_STUB_CORNER_5UM", vec![(-0.005, -0.005), (0.0, 0.0)]),
        ("EXT_STUB_EDGE_5UM", vec![(-0.005, 100.0), (0.0, 100.0)]),
        (
            "EXT_STUB_3PT_5UM",
            vec![(-0.005, 100.0), (-0.002, 100.0), (0.0, 100.0)],
        ),
    ] {
        let mut entities = String::new();
        entities.push_str(&square);
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str(grain);
        let text = handmade_metric_block(name, name, &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert!(
            converted.polygon.lines.is_empty(),
            "{name} must be dropped; kept={:?}",
            converted.polygon.lines
        );
        assert!(
            converted
                .notes
                .iter()
                .any(|n| n.contains("The internal line must stay inside the fabric")),
            "{name} must emit out-of-fabric note; notes={:?}",
            converted.notes
        );
        assert_eq!(
            template::last_convert_mesh_builds(),
            1,
            "{name} must drop in Stage 1 without an extra PolygonPattern::build"
        );
    }

    // Low 2: `10.0 µm` and `100.0 µm` thresholds must be invariant to absolute panel/line offset.
    let big_square = dxf_polyline(1, &[(0., 0.), (600., 0.), (600., 600.), (0., 600.)], true);
    for y_mm in [50.0_f64, 128.0, 150.0, 237.3, 500.0] {
        for (gap_mm, expect_kept, label) in [
            (0.00999, true, "9.99um"),
            (0.010, false, "exact_10um"),
            (0.01001, false, "10.01um"),
            (0.09999, false, "99.99um"),
            (0.100, true, "exact_100um"),
            (0.10001, true, "100.01um"),
        ] {
            let mut entities = String::new();
            entities.push_str(&big_square);
            entities.push_str(&dxf_polyline(8, &[(50.0, y_mm), (250.0, y_mm)], false));
            entities.push_str(&dxf_polyline(
                8,
                &[(50.0, y_mm + gap_mm), (250.0, y_mm + gap_mm)],
                false,
            ));
            entities.push_str(grain);
            let text = handmade_metric_block("LOW2", "Low2", &entities);
            let file = read(&text, ReadOptions::default()).unwrap();
            let converted = template::convert(&file.pieces[0]).unwrap();
            let expected_count = if expect_kept { 2 } else { 1 };
            assert_eq!(
                converted.polygon.lines.len(),
                expected_count,
                "Low 2 offset y={y_mm} mm {label}: expected {expected_count} kept, got {} (notes={:?})",
                converted.polygon.lines.len(),
                converted.notes
            );
        }
    }
}

/// Review Low 1 (`review-v029-b5d.md`): detached (`!any_on_boundary`) non-collinear `<= 10 µm`
/// exterior stubs (outside `outer` or inside a `hole`) must drop in Stage 1 (`builds == 1`) with
/// `"The internal line must stay inside the fabric"`, while collinear `< 2.0°` `<= 10 µm` exterior
/// lines continue to project cleanly onto `outer`/`hole` in `PlanarArrangement::build` Step 3
/// (`kept == 1`, `builds == 1`, `prepare + compile` succeed).
#[test]
fn dxf_review_b5d_detached_exterior_stubs_drop_in_stage1_while_collinear_project() {
    let base = sample();
    let square = dxf_polyline(1, &[(0., 0.), (200., 0.), (200., 200.), (0., 200.)], true);
    let hole = dxf_polyline(
        11,
        &[(60., 60.), (140., 60.), (140., 140.), (60., 140.)],
        true,
    );
    let grain = "0\nLINE\n8\n7\n10\n170\n20\n20\n30\n0\n11\n170\n21\n180\n31\n0\n";

    // Detached non-collinear `<= 10 µm` exterior stubs: must drop in Stage 1 (`builds == 1`).
    for (name, with_hole, pts) in [
        (
            "EXT_DETACHED_PAR_5UM",
            false,
            vec![(-0.008, 100.0), (-0.002, 100.0)],
        ),
        (
            "EXT_DETACHED_PAR_5UM_REV",
            false,
            vec![(-0.002, 100.0), (-0.008, 100.0)],
        ),
        (
            "EXT_DETACHED_TILTED_10DEG_5UM",
            false,
            vec![(-0.008, 100.0), (-0.002, 100.034)],
        ),
        (
            "EXT_DETACHED_CORNER_OUTSIDE_5UM",
            false,
            vec![(-0.005, -0.008), (-0.005, -0.002)],
        ),
        (
            "EXT_DETACHED_HOLE_STUB_5UM",
            true,
            vec![(60.002, 100.0), (60.008, 100.0)],
        ),
    ] {
        let mut entities = String::new();
        entities.push_str(&square);
        if with_hole {
            entities.push_str(&hole);
        }
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str(grain);
        let text = handmade_metric_block(name, name, &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert!(
            converted.polygon.lines.is_empty(),
            "{name} must be dropped; kept={:?}",
            converted.polygon.lines
        );
        assert!(
            converted
                .notes
                .iter()
                .any(|n| n.contains("The internal line must stay inside the fabric")),
            "{name} must emit out-of-fabric note; notes={:?}",
            converted.notes
        );
        assert_eq!(
            template::last_convert_mesh_builds(),
            1,
            "{name} must drop in Stage 1 without an extra mesh build"
        );
    }

    // Detached collinear `< 2.0°` `<= 10 µm` lines outside `outer` or inside `hole`: must keep
    // projecting cleanly onto the boundary (`kept == 1`, `builds == 1`, `prepare + compile` Ok).
    for (name, with_hole, pts) in [
        (
            "EXT_DETACHED_ORTHO_5UM",
            false,
            vec![(-0.005, 50.0), (-0.005, 150.0)],
        ),
        (
            "EXT_DETACHED_3PT_5UM",
            false,
            vec![(-0.005, 50.0), (-0.005, 100.0), (-0.005, 150.0)],
        ),
        (
            "EXT_DETACHED_3PT_8UM_2UM_8UM",
            false,
            vec![(-0.008, 50.0), (-0.002, 100.0), (-0.008, 150.0)],
        ),
        (
            "EXT_DETACHED_IN_HOLE_5UM",
            true,
            vec![(60.005, 75.0), (60.005, 125.0)],
        ),
    ] {
        let mut entities = String::new();
        entities.push_str(&square);
        if with_hole {
            entities.push_str(&hole);
        }
        entities.push_str(&dxf_polyline(8, &pts, false));
        entities.push_str(grain);
        let text = handmade_metric_block(name, name, &entities);
        let file = read(&text, ReadOptions::default()).unwrap();
        let converted = template::convert(&file.pieces[0]).unwrap();
        assert_eq!(
            converted.polygon.lines.len(),
            1,
            "{name} collinear <= 10 µm line must project and stay kept; notes={:?}",
            converted.notes
        );
        assert_eq!(
            template::last_convert_mesh_builds(),
            1,
            "{name} must compile in a single mesh build"
        );
        let edit = template::prepare(
            &base,
            &file,
            &[0],
            &base.fabrics[0].id,
            MeshingSettings::default(),
            DVec3::new(3., 1.5, 0.),
        )
        .unwrap_or_else(|e| panic!("{name}: prepare failed: {e}"));
        edit.template
            .compile()
            .unwrap_or_else(|e| panic!("{name}: compile failed: {e}"));
    }
}
