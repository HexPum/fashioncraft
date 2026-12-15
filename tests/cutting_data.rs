//! Cutting data of a piece (how many as drawn and mirrored, the fold boundary, the cutting
//! category and notes): stored with the document, absent from older ones and from pieces
//! that keep the default, and never part of the physics, the mesh or the saved drape.
use fashioncraft::{
    authoring::{self, Command},
    fitting::FittingProject,
    garment::{
        GarmentTemplate,
        presets::GarmentKind,
        template::{CutInfo, Panel},
    },
};
use glam::DVec2;

fn lined_pair() -> CutInfo {
    CutInfo {
        right: 1,
        left: 1,
        fold_edge: Some("left".into()),
        category: "Lining".into(),
        notes: vec!["Nap up".into(), "Match the stripes".into()],
    }
}

fn set(t: &GarmentTemplate, panel: &str, cutting: CutInfo) -> Result<authoring::Edit, String> {
    authoring::apply(
        t,
        Command::SetPanelCutting {
            panel: panel.into(),
            cutting,
        },
    )
}

#[test]
fn older_documents_load_with_the_default_and_save_byte_for_byte() {
    let source = GarmentTemplate::two_panel_demo();
    let old = serde_json::to_string_pretty(&source).unwrap();
    assert!(!old.contains("\"cutting\""));
    let reloaded: GarmentTemplate = serde_json::from_str(&old).unwrap();
    assert!(reloaded.panels.iter().all(|p| p.cutting.is_default()));
    assert_eq!(serde_json::to_string_pretty(&reloaded).unwrap(), old);
    // Only what differs from the default is written.
    let mut one = source.clone();
    one.panels[0].cutting.left = 1;
    let json = serde_json::to_value(&one).unwrap();
    assert_eq!(
        json["panels"][0]["cutting"],
        serde_json::json!({ "left": 1 })
    );
    assert!(json["panels"][1].get("cutting").is_none());
}

#[test]
fn cutting_data_survives_a_document_round_trip() {
    let source = GarmentTemplate::two_panel_demo();
    let id = source.panels[0].id.clone();
    let edit = set(&source, &id, lined_pair()).unwrap();
    let json = serde_json::to_string(&edit.template).unwrap();
    let reloaded: GarmentTemplate = serde_json::from_str(&json).unwrap();
    assert_eq!(reloaded.panels[0].cutting, lined_pair());
    reloaded.compile().unwrap();
}

#[test]
fn changing_cutting_data_keeps_the_physics_and_the_drape() {
    let source = GarmentTemplate::two_panel_demo();
    let before = source.compile().unwrap();
    let id = source.panels[0].id.clone();
    let edit = set(&source, &id, lined_pair()).unwrap();
    assert!(
        !edit.reset_simulation,
        "cutting data must not reset the drape"
    );
    assert!(authoring::same_physics(&source, &edit.template));
    assert!(authoring::only_appearance_changed(&source, &edit.template));
    assert_eq!(edit.garment.mesh.uv, before.mesh.uv);
    assert_eq!(
        edit.garment.mesh.triangles.len(),
        before.mesh.triangles.len()
    );
    // The rest geometry and the grain are untouched.
    for (a, b) in source.panels.iter().zip(&edit.template.panels) {
        assert_eq!(a.grain_degrees, b.grain_degrees);
        assert_eq!(
            serde_json::to_value(&a.polygon).unwrap(),
            serde_json::to_value(&b.polygon).unwrap()
        );
        assert_eq!(a.pattern.width, b.pattern.width);
        assert_eq!(a.pattern.height, b.pattern.height);
    }
}

#[test]
fn the_saved_drape_keeps_its_signature_when_cutting_data_changes() {
    let dir = tempfile::tempdir().unwrap();
    let avatar = dir.path().join("avatar.obj");
    std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
    let file = dir.path().join("garment.fashioncraft");
    let mut p = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
    p.template = GarmentTemplate::two_panel_demo();
    let mut state = p.template.compile().unwrap().initial_state;
    state.time = 2.;
    p.state = Some(state.clone());
    p.save(&file).unwrap();
    let mut before = FittingProject::load(&file).unwrap();
    let signature = before.mesh_signature.clone();
    assert!(signature.is_some());
    before.template.panels[1].cutting = lined_pair();
    let scene = before.compile().unwrap();
    assert_eq!(scene.state.x, state.x, "the drape is kept");
    before.save(&file).unwrap();
    let reopened = FittingProject::load(&file).unwrap();
    assert_eq!(reopened.mesh_signature, signature);
    assert_eq!(reopened.template.panels[1].cutting, lined_pair());
}

#[test]
fn invalid_cutting_data_is_refused_and_leaves_the_document_alone() {
    let source = GarmentTemplate::two_panel_demo();
    let id = source.panels[0].id.clone();
    let none = CutInfo {
        right: 0,
        left: 0,
        ..Default::default()
    };
    assert!(set(&source, &id, none).is_err());
    let too_many = CutInfo {
        right: CutInfo::MAX_COUNT + 1,
        ..Default::default()
    };
    assert!(set(&source, &id, too_many).is_err());
    let long = CutInfo {
        category: "x".repeat(CutInfo::MAX_CATEGORY + 1),
        ..Default::default()
    };
    assert!(set(&source, &id, long).is_err());
    let two_lines = CutInfo {
        notes: vec!["a\nb".into()],
        ..Default::default()
    };
    assert!(set(&source, &id, two_lines).is_err());
    assert!(set(&source, "ghost", lined_pair()).is_err());
    // Setting what is there already is no edit.
    assert!(set(&source, &id, CutInfo::default()).is_err());
    // A document that holds invalid data does not compile.
    let mut broken = source.clone();
    broken.panels[0].cutting.right = 0;
    assert!(broken.compile().is_err());
}

fn rectangle(width: f64, height: f64) -> Panel {
    let mut panel = GarmentTemplate::two_panel_demo().panels[0].clone();
    panel.pattern.width = width;
    panel.pattern.height = height;
    panel
}

#[test]
fn the_fold_line_is_a_straight_boundary_or_nothing() {
    // A rectangle folds along one of its sides.
    let mut panel = rectangle(0.4, 0.6);
    assert_eq!(panel.fold_candidates(), ["top", "right", "bottom", "left"]);
    assert_eq!(panel.fold_line(), None);
    panel.cutting.fold_edge = Some("left".into());
    assert_eq!(
        panel.fold_line(),
        Some([DVec2::new(0., 0.6), DVec2::new(0., 0.)])
    );
    panel.cutting.fold_edge = Some("diagonal".into());
    assert_eq!(panel.fold_line(), None, "an unknown boundary is ignored");

    // A polygon folds along a straight boundary, never a curved one.
    let t = fashioncraft::garment::presets::basic(GarmentKind::Tshirt, 1);
    let mut front = t.panels[0].clone();
    let polygon = front.polygon.clone().unwrap();
    let straight = polygon
        .edges
        .iter()
        .position(|e| !polygon.curves.contains_key(e))
        .unwrap();
    front.cutting.fold_edge = Some(polygon.edges[straight].clone());
    let n = polygon.points.len();
    assert_eq!(
        front.fold_line(),
        Some([polygon.points[straight], polygon.points[(straight + 1) % n]])
    );
    let mut curved = front.clone();
    let edge = polygon.edges[straight].clone();
    curved.polygon.as_mut().unwrap().curves.insert(
        edge.clone(),
        [polygon.points[straight], polygon.points[(straight + 1) % n]],
    );
    assert_eq!(curved.fold_line(), None);
    assert!(!curved.fold_candidates().contains(&edge));
}
