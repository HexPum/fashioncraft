use fashioncraft::{
    authoring::{self, Command},
    garment::{
        GarmentTemplate,
        appearance::{self, FabricAppearance},
    },
};

#[test]
fn optics_are_validated_and_do_not_change_mechanics_or_legacy_bytes() {
    let source = GarmentTemplate::two_panel_demo();
    let old = serde_json::to_value(&source).unwrap();
    assert!(old.get("fabric_appearance").is_none());
    let g = source.compile().unwrap();
    let optics = FabricAppearance {
        color_srgb: [255, 0, 128],
        roughness: 0.3,
        ..Default::default()
    };
    let edit = authoring::apply(
        &source,
        Command::FabricAppearance {
            fabric: source.fabrics[0].id.clone(),
            appearance: Some(optics.clone()),
        },
    )
    .unwrap();
    assert!(!edit.reset_simulation);
    assert!(authoring::only_appearance_changed(&source, &edit.template));
    assert_eq!(edit.garment.mesh.uv, g.mesh.uv);
    assert_eq!(edit.garment.mesh.masses, g.mesh.masses);
    assert_eq!(edit.garment.initial_state.x, g.initial_state.x);
    assert_eq!(
        appearance::bind(&edit.template, &g),
        vec![Some(optics); g.materials.len()]
    );
    for roughness in [f64::NAN, -0.1, 1.1] {
        assert!(
            authoring::apply(
                &source,
                Command::FabricAppearance {
                    fabric: source.fabrics[0].id.clone(),
                    appearance: Some(FabricAppearance {
                        roughness,
                        ..Default::default()
                    })
                }
            )
            .is_err()
        );
    }
    assert_eq!(serde_json::to_value(&source).unwrap(), old);
    let reset = authoring::apply(
        &edit.template,
        Command::FabricAppearance {
            fabric: source.fabrics[0].id.clone(),
            appearance: None,
        },
    )
    .unwrap();
    assert_eq!(serde_json::to_value(reset.template).unwrap(), old);
    let color = FabricAppearance {
        color_srgb: [0, 255, 128],
        ..Default::default()
    }
    .linear_color();
    assert_eq!(color[0], 0.);
    assert_eq!(color[1], 1.);
    assert!((color[2] - 0.21586).abs() < 0.00001);
}

#[test]
fn cached_drape_reopens_after_appearance_change_with_identical_signature() {
    use fashioncraft::{fitting::FittingProject, garment::presets::GarmentKind};
    let dir = tempfile::tempdir().unwrap();
    let avatar = dir.path().join("avatar.obj");
    std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
    let file = dir.path().join("garment.fashioncraft");
    let mut p = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
    p.template = GarmentTemplate::two_panel_demo();
    let mut state = p.template.compile().unwrap().initial_state;
    state.time = 3.;
    state.v.fill(glam::DVec3::X);
    p.state = Some(state.clone());
    p.save(&file).unwrap();
    let mut before = FittingProject::load(&file).unwrap();
    let signature = before.mesh_signature.clone();
    before
        .template
        .fabric_appearance
        .insert(before.template.fabrics[0].id.clone(), Default::default());
    let scene = before.compile().unwrap();
    assert_eq!(scene.state.x, state.x);
    assert_eq!(scene.state.v, state.v);
    assert_eq!(scene.state.time, state.time);
    before.save(&file).unwrap();
    let reopened = FittingProject::load(&file).unwrap();
    assert_eq!(reopened.mesh_signature, signature);
    assert_eq!(
        reopened.template.fabric_appearance,
        before.template.fabric_appearance
    );
}

#[test]
fn clipboard_keeps_optical_identity_and_material_split_inherits_it() {
    use fashioncraft::authoring::clipboard::PatternClipboard;
    let source = GarmentTemplate::two_panel_demo();
    let id = source.fabrics[0].id.clone();
    let colored = authoring::apply(
        &source,
        Command::FabricAppearance {
            fabric: id.clone(),
            appearance: Some(FabricAppearance {
                color_srgb: [220, 30, 60],
                roughness: 0.4,
                ..Default::default()
            }),
        },
    )
    .unwrap()
    .template;
    let clip = PatternClipboard::capture(&colored, &[colored.panels[0].id.clone()]).unwrap();
    let clip = PatternClipboard::from_text(&clip.to_text().unwrap()).unwrap();
    let pasted = authoring::apply(
        &source,
        Command::Paste {
            clipboard: clip,
            center: glam::DVec2::new(2., 0.),
        },
    )
    .unwrap();
    let copy = pasted.template.panels.last().unwrap();
    assert_ne!(
        copy.fabric, id,
        "equal mechanics/name must not merge distinct optics"
    );
    assert_eq!(
        pasted.template.fabric_appearance.get(&copy.fabric),
        colored.fabric_appearance.get(&id)
    );
    assert!(!pasted.template.fabric_appearance.contains_key(&id));
    let edited = authoring::apply(
        &colored,
        Command::Fabric {
            panel: colored.panels[0].id.clone(),
            name: "Custom mechanical fabric".into(),
            properties: colored.fabrics[0].properties.clone(),
            all_panels: false,
            provenance: None,
        },
    )
    .unwrap();
    let split = &edited.template.panels[0].fabric;
    assert_ne!(split, &id);
    assert_eq!(
        edited.template.fabric_appearance.get(split),
        colored.fabric_appearance.get(&id)
    );
    let clip = PatternClipboard::capture(&edited.template, &[edited.template.panels[1].id.clone()])
        .unwrap();
    let text: serde_json::Value = serde_json::from_str(&clip.to_text().unwrap()).unwrap();
    assert!(text["template"]["fabric_appearance"].get(split).is_none());
}

#[test]
fn fabric_textures_are_validated_and_turn_with_their_angle() {
    use fashioncraft::garment::appearance::{FabricAppearance, FabricTexture};
    use glam::DVec2;
    let texture = FabricTexture {
        asset_id: "image_1".into(),
        width_mm: 40.,
        height_mm: 20.,
        rotation_degrees: 90.,
        relief_mm: 1.,
        normal_asset_id: None,
        roughness_asset_id: None,
        ..Default::default()
    };
    let mut a = FabricAppearance {
        texture: Some(texture.clone()),
        ..Default::default()
    };
    a.validate().unwrap();
    // Turned a quarter: the warp runs along the image's negative height.
    let uv = texture.image_uv(DVec2::new(0.04, 0.));
    assert!(uv.x.abs() < 1e-12 && (uv.y + 2.).abs() < 1e-12, "{uv:?}");
    for broken in [
        FabricTexture {
            width_mm: 0.,
            ..texture.clone()
        },
        FabricTexture {
            relief_mm: 6.,
            ..texture.clone()
        },
        FabricTexture {
            asset_id: "../escape".into(),
            ..texture.clone()
        },
        FabricTexture {
            rotation_degrees: f64::NAN,
            ..texture.clone()
        },
    ] {
        a.texture = Some(broken);
        assert!(a.validate().is_err());
    }
    // A fabric without a texture writes no texture key, as before.
    let text = serde_json::to_string(&FabricAppearance::default()).unwrap();
    assert!(!text.contains("texture"));
}

#[test]
fn look_thickness_is_bounded_and_absent_by_default() {
    use fashioncraft::garment::appearance::{FabricAppearance, MAX_RENDER_THICKNESS_MM};
    let mut a = FabricAppearance {
        render_thickness_mm: 3.,
        ..Default::default()
    };
    a.validate().unwrap();
    for broken in [-0.1, MAX_RENDER_THICKNESS_MM + 0.1, f64::NAN] {
        a.render_thickness_mm = broken;
        assert!(a.validate().is_err(), "{broken}");
    }
    let text = serde_json::to_string(&FabricAppearance::default()).unwrap();
    assert!(!text.contains("render_thickness"));
}

#[test]
fn panel_fabric_appearance_isolates_one_piece_without_resetting_drape() {
    let source = GarmentTemplate::two_panel_demo();
    assert_eq!(source.panels.len(), 2);
    assert_eq!(source.panels[0].fabric, source.panels[1].fabric);
    assert!(!authoring::only_appearance_changed(&source, &source));

    let shared_id = source.panels[0].fabric.clone();
    let shared_props = source.fabrics[0].properties.clone();
    let compiled_before = source.compile().unwrap();
    let before_bytes = serde_json::to_vec(&source).unwrap();

    let red = FabricAppearance {
        color_srgb: [210, 40, 60],
        roughness: 0.35,
        ..Default::default()
    };
    let edit = authoring::apply(
        &source,
        Command::PanelFabricAppearance {
            panels: vec![source.panels[0].id.clone()],
            appearance: Some(red.clone()),
        },
    )
    .unwrap();

    // Physics and compiled mesh stay identical; drape is preserved.
    assert!(!edit.reset_simulation);
    assert!(authoring::same_physics(&source, &edit.template));
    assert!(authoring::only_appearance_changed(&source, &edit.template));
    assert!(!authoring::only_appearance_changed(
        &edit.template,
        &edit.template
    ));
    assert_eq!(edit.garment.mesh.uv, compiled_before.mesh.uv);
    assert_eq!(edit.garment.mesh.masses, compiled_before.mesh.masses);
    assert_eq!(
        edit.garment.initial_state.x,
        compiled_before.initial_state.x
    );

    // Panel 0 gets a cloned fabric with identical FabricProperties and isolated optics;
    // panel 1 keeps the original shared fabric untouched.
    let cloned_id = &edit.template.panels[0].fabric;
    assert_ne!(cloned_id, &shared_id);
    assert_eq!(edit.template.panels[1].fabric, shared_id);
    let cloned_fabric = edit
        .template
        .fabrics
        .iter()
        .find(|f| &f.id == cloned_id)
        .unwrap();
    assert_eq!(cloned_fabric.properties, shared_props);
    assert_eq!(edit.template.fabric_appearance.get(cloned_id), Some(&red));
    assert_eq!(edit.template.fabric_appearance.get(&shared_id), None);

    // appearance::bind reflects the isolated look directly against the retained compiled garment.
    let bound = appearance::bind(&edit.template, &compiled_before);
    assert_eq!(bound[compiled_before.panels[0].material], Some(red.clone()));
    assert_eq!(bound[compiled_before.panels[1].material], None);

    // 1-step undo restores the original shared fabric and bytes exactly.
    let mut history = authoring::History::default();
    history.record(source.clone());
    let undone = history.restore(&edit.template, false).unwrap();
    assert_eq!(serde_json::to_vec(&undone.template).unwrap(), before_bytes);

    // Targeting all panels sharing the fabric updates it in place without cloning.
    let all_edit = authoring::apply(
        &source,
        Command::PanelFabricAppearance {
            panels: source.panels.iter().map(|p| p.id.clone()).collect(),
            appearance: Some(red.clone()),
        },
    )
    .unwrap();
    assert_eq!(all_edit.template.fabrics.len(), source.fabrics.len());
    assert_eq!(all_edit.template.panels[0].fabric, shared_id);
    assert_eq!(all_edit.template.panels[1].fabric, shared_id);
    assert_eq!(
        all_edit.template.fabric_appearance.get(&shared_id),
        Some(&red)
    );

    // Validation rejects empty panels, missing panels, and invalid appearance.
    assert!(
        authoring::apply(
            &source,
            Command::PanelFabricAppearance {
                panels: vec![],
                appearance: Some(red.clone()),
            },
        )
        .is_err()
    );
    assert!(
        authoring::apply(
            &source,
            Command::PanelFabricAppearance {
                panels: vec!["missing_panel".into()],
                appearance: Some(red),
            },
        )
        .is_err()
    );
    assert!(
        authoring::apply(
            &source,
            Command::PanelFabricAppearance {
                panels: vec![source.panels[0].id.clone()],
                appearance: Some(FabricAppearance {
                    roughness: f64::NAN,
                    ..Default::default()
                }),
            },
        )
        .is_err()
    );

    // Changing actual mechanical FabricProperties still invalidates physics/drape.
    let mut heavier = shared_props;
    heavier.density *= 2.0;
    let mech_edit = authoring::apply(
        &source,
        Command::Fabric {
            panel: source.panels[0].id.clone(),
            name: "Heavier".into(),
            properties: heavier,
            all_panels: false,
            provenance: None,
        },
    )
    .unwrap();
    assert!(mech_edit.reset_simulation);
    assert!(!authoring::same_physics(&source, &mech_edit.template));
    assert!(!authoring::only_appearance_changed(
        &source,
        &mech_edit.template
    ));
}
