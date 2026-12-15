//! Fabric controls convert user units to the existing SI material model.
use super::*;
use fashioncraft::{
    authoring::Command,
    fabrics::{self, PRESETS},
    garment::{
        template::{FabricProperties, Panel},
        texture_set,
    },
};
use std::path::PathBuf;

pub(super) struct FabricDraft {
    panel: String,
    name: String,
    properties: FabricProperties,
    extension: [f64; 2],
    preset: Option<usize>,
    /// The preset the person chose in this draft. Only this records `preset` provenance: values
    /// that merely equal a preset say nothing of their source. It stays when values are edited
    /// afterwards, since they still started from that preset; saving then marks it `edited`.
    picked_preset: Option<usize>,
    all_panels: bool,
    this_piece_only: bool,
    pub(super) appearance: Option<fashioncraft::garment::appearance::FabricAppearance>,
    /// Texture sets found in the last folder or files picked, when there was more than one to
    /// choose from.
    texture_sets: Vec<fashioncraft::garment::texture_set::TextureSet>,
}

impl FabricDraft {
    /// The edit Apply makes. A preset picked in this draft is the fabric's source, even after
    /// its values were changed; with none picked, the fabric keeps its own.
    fn command(&self) -> Command {
        Command::Fabric {
            panel: self.panel.clone(),
            name: self.name.clone(),
            properties: self.properties.clone(),
            all_panels: self.all_panels,
            provenance: self
                .picked_preset
                .map(|i| fashioncraft::garment::template::FabricProvenance::preset(PRESETS[i].id)),
        }
    }

    fn for_panel(
        template: &fashioncraft::garment::GarmentTemplate,
        panel: &Panel,
        fabric: &fashioncraft::garment::template::Fabric,
    ) -> Self {
        Self {
            panel: panel.id.clone(),
            name: fabric.name.clone(),
            extension: [
                fabrics::extension_percent(fabric.properties.warp, &fabric.properties),
                fabrics::extension_percent(fabric.properties.weft, &fabric.properties),
            ],
            properties: fabric.properties.clone(),
            preset: PRESETS
                .iter()
                .position(|p| p.properties() == fabric.properties),
            picked_preset: None,
            all_panels: false,
            this_piece_only: true,
            appearance: template.fabric_appearance.get(&fabric.id).cloned(),
            texture_sets: vec![],
        }
    }
}

fn appearance_apply_command(
    template: &fashioncraft::garment::GarmentTemplate,
    fabric: &str,
    target_panels: Vec<String>,
    isolate_piece: bool,
    appearance: Option<fashioncraft::garment::appearance::FabricAppearance>,
) -> Option<Command> {
    if template.fabric_appearance.get(fabric) == appearance.as_ref() {
        return None;
    }
    if isolate_piece {
        Some(Command::PanelFabricAppearance {
            panels: target_panels,
            appearance,
        })
    } else {
        Some(Command::FabricAppearance {
            fabric: fabric.to_owned(),
            appearance,
        })
    }
}
impl Atelier {
    pub(super) fn fabric_properties(&mut self, ui: &mut egui::Ui, panel: &Panel) {
        let ui_lang = self.prefs.language;
        let Some(fabric) = self
            .project
            .template
            .fabrics
            .iter()
            .find(|f| f.id == panel.fabric)
            .cloned()
        else {
            return;
        };
        let fabric = &fabric;
        if self
            .authoring
            .fabric_draft
            .as_ref()
            .is_none_or(|d| d.panel != panel.id)
        {
            self.authoring.fabric_draft = Some(FabricDraft::for_panel(
                &self.project.template,
                panel,
                fabric,
            ));
        }
        let mut appearance_targets = Vec::new();
        let texture_name = self
            .authoring
            .fabric_draft
            .as_ref()
            .and_then(|d| d.appearance.as_ref()?.texture.as_ref())
            .and_then(|t| {
                self.project
                    .image_assets
                    .iter()
                    .find(|a| a.id == t.asset_id)
            })
            .and_then(|a| a.path.file_stem())
            .map(|s| s.to_string_lossy().into_owned());
        let set_names: Vec<String> = self
            .authoring
            .fabric_draft
            .as_ref()
            .map(|d| {
                d.texture_sets
                    .iter()
                    .map(|s| {
                        let name = if s.name.is_empty() { "—" } else { &s.name };
                        format!("{name} ({})", s.len())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let shared_count = self
            .project
            .template
            .panels
            .iter()
            .filter(|p| p.fabric == fabric.id)
            .count();
        let mut target_panels: Vec<String> = self
            .selected_panels()
            .into_iter()
            .filter(|id| {
                self.project
                    .template
                    .panels
                    .iter()
                    .any(|p| &p.id == id && p.fabric == fabric.id)
            })
            .collect();
        if target_panels.is_empty() {
            target_panels.push(panel.id.clone());
        }
        let can_isolate = shared_count > 1 && target_panels.len() < shared_count;
        let eyedropper_before = self.authoring.eyedropper;
        let (
            appearance_action,
            pick_texture,
            pick_map,
            eyedropper,
            pick_set,
            chosen_set,
            isolate_piece,
        ) = {
            let draft = self.authoring.fabric_draft.as_mut().unwrap();
            let mut extras = AppearanceExtras {
                texture_name,
                pick_texture: false,
                pick_map: None,
                pick_set: None,
                set_names,
                chosen_set: None,
                palette: Some(&mut self.project.color_palette),
                eyedropper: eyedropper_before,
                language: ui_lang,
                shared_count,
                selected_count: target_panels.len(),
                this_piece_only: can_isolate.then_some(&mut draft.this_piece_only),
            };
            let action = appearance_controls(
                ui,
                &mut draft.appearance,
                &mut appearance_targets,
                &mut extras,
            );
            let flags = (
                extras.pick_texture,
                extras.pick_map,
                extras.eyedropper,
                extras.pick_set,
                extras.chosen_set,
            );
            let isolate = extras.this_piece_only.as_deref().copied().unwrap_or(false);
            (action, flags.0, flags.1, flags.2, flags.3, flags.4, isolate)
        };
        if eyedropper != self.authoring.eyedropper {
            if eyedropper {
                self.clear_3d_modal_tools();
                self.cancel_preview();
            }
            self.authoring.eyedropper = eyedropper;
            self.status = if eyedropper {
                "Eyedropper: click a piece in the 3D view".into()
            } else {
                String::new()
            };
        }
        if pick_texture {
            self.pick_fabric_texture();
        }
        if let Some(slot) = pick_map {
            self.pick_fabric_map(slot);
        }
        if let Some(folder) = pick_set {
            self.pick_texture_set(folder);
        }
        if let Some(k) = chosen_set
            && let Some(d) = self.authoring.fabric_draft.as_mut()
            && k < d.texture_sets.len()
        {
            let set = d.texture_sets.remove(k);
            d.texture_sets.clear();
            self.stage_texture_set(set);
        }
        for (name, rect) in appearance_targets {
            super::demo::mark(ui.ctx(), name, rect);
            if let Some(smoke) = &mut self.authoring_smoke {
                smoke.target_rect(ui, name, rect);
            }
        }
        if let Some(appearance) = appearance_action {
            let fabric = fabric.id.clone();
            match appearance_apply_command(
                &self.project.template,
                &fabric,
                target_panels,
                isolate_piece,
                appearance,
            ) {
                Some(command) => {
                    self.edit(command);
                }
                None => {
                    self.status = i18n::tr(ui_lang, "Fabric appearance is unchanged").into();
                }
            }
            return;
        }
        let panel_mass: f64 = self
            .scene
            .garment
            .panels
            .iter()
            .find(|p| p.id == panel.id)
            .map(|p| {
                self.scene.garment.mesh.masses[p.vertices.clone()]
                    .iter()
                    .sum()
            })
            .unwrap_or(0.);
        ui.small(format!(
            "{} · {:.0} g/m²",
            i18n::fabric_display_name(ui_lang, &fabric.name),
            fabric.properties.density * 1000.
        ));
        ui.small(format!(
            "{} {:.1} g · {} {:.1} g",
            i18n::tr(ui_lang, "Mass: panel"),
            panel_mass * 1000.,
            i18n::tr(ui_lang, "garment"),
            self.scene.garment.mesh.masses.iter().sum::<f64>() * 1000.
        ));
        let mut apply = false;
        let mut discard = false;
        let mut measure = false;
        let mut targets = vec![];
        let scene_gap = self.settings.contact.radius;
        let scene_friction = self.settings.friction;
        let header = egui::CollapsingHeader::new(super::workspace::section(i18n::tr(ui_lang, "Fabric · weight and stretch")))
            .id_salt("fabric_controls").default_open(true).show(ui, |ui| {
                let d = self.authoring.fabric_draft.as_mut().unwrap();
                let old = d.preset;
                let combo = super::workspace::prop_row(ui, i18n::tr(ui_lang, "Fabric type"), |ui| {
                    egui::ComboBox::from_id_salt("fabric_preset")
                        .selected_text(
                            d.preset
                                .map(|i| i18n::tr_any(ui_lang, PRESETS[i].name))
                                .unwrap_or(i18n::tr(ui_lang, "Choose a fabric type")),
                        )
                        .show_ui(ui, |ui| {
                            for (i, p) in PRESETS.iter().enumerate() {
                                let response = ui.selectable_value(
                                    &mut d.preset,
                                    Some(i),
                                    i18n::tr_any(ui_lang, p.name),
                                );
                                targets.push((format!("fabric_preset_{}", p.id), response.rect.center()));
                            }
                        })
                })
                .inner;
                targets.push(("fabric_presets".into(), combo.response.rect.center()));
                if d.preset != old && let Some(i) = d.preset {
                    let preset = &PRESETS[i];
                    d.name = format!("{} (approx.)", preset.name);
                    d.properties = preset.properties();
                    d.extension = preset.extension;
                    d.picked_preset = Some(i);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.small(i18n::tr(ui_lang, "Indicative presets. Elasticity and bending must be calibrated on your fabric."));
                    measure = ui
                        .small_button(i18n::tr(ui_lang, "Measure fabric…"))
                        .on_hover_text(i18n::tr(ui_lang, "Fit a fabric to a workshop's tests of your own"))
                        .clicked();
                });
                if let Some(i) = d.preset {
                    ui.small(PRESETS[i].evidence);
                    ui.hyperlink_to(i18n::tr(ui_lang, "Measurement source"), PRESETS[i].source);
                }
                let name = super::workspace::prop_row(ui, i18n::tr(ui_lang, "Name"), |ui| {
                    ui.text_edit_singleline(&mut d.name)
                })
                .inner;
                if let Some(smoke) = &mut self.authoring_smoke {
                    smoke.appearance_text_target(ui, &name);
                }
                let p = &mut d.properties;
                let before_properties = p.clone();
                let mut gsm = p.density * 1000.;
                if value(ui, i18n::tr(ui_lang, "Area weight"), &mut gsm, 1., 10., 2000., " g/m²") { p.density = gsm / 1000.; }
                let mut thickness = p.thickness * 1000.;
                if value(ui, i18n::tr(ui_lang, "Thickness"), &mut thickness, 0.01, 0.02, 5., " mm") { p.thickness = thickness / 1000.; }
                let mut own = p.collision_distance.is_some();
                let own_changed = super::workspace::prop_row(ui, i18n::tr(ui_lang, "Own collision distance"), |ui| {
                    ui.checkbox(&mut own, "")
                        .on_hover_text(
                            i18n::tr(ui_lang, "Gap the simulator keeps between this fabric and the avatar, the floor or \
                             other cloth; two fabrics keep the mean of theirs. Off: the scene's \
                             Collision distance in Simulation"),
                        )
                        .changed()
                })
                .inner;
                if own_changed {
                    p.collision_distance = own.then_some(scene_gap);
                }
                if let Some(gap) = p.collision_distance.as_mut() {
                    let mut mm = *gap * 1000.;
                    if value(ui, i18n::tr(ui_lang, "Collision distance"), &mut mm, 0.05, 0.5, 20., " mm") { *gap = mm / 1000.; }
                }
                let mut own = p.friction.is_some();
                let own_changed = super::workspace::prop_row(ui, i18n::tr(ui_lang, "Own friction"), |ui| {
                    ui.checkbox(&mut own, "")
                        .on_hover_text(
                            i18n::tr(ui_lang, "Coulomb friction coefficient of this fabric on the avatar, the floor and \
                             other cloth; two fabrics rub with the mean of theirs. Off: the scene's \
                             Friction in Simulation"),
                        )
                        .changed()
                })
                .inner;
                if own_changed {
                    p.friction = own.then_some(scene_friction);
                }
                if let Some(mu) = p.friction.as_mut() {
                    value(ui, i18n::tr(ui_lang, "Friction"), mu, 0.01, 0., 1.5, "");
                }
                let mut damping_ms = p.internal_damping * 1000.;
                if value(ui, i18n::tr(ui_lang, "Internal damping"), &mut damping_ms, 0.1, 0., 100., " ms") {
                    p.internal_damping = damping_ms / 1000.;
                }
                ui.small(i18n::tr(ui_lang, "Internal damping settles stretching and bending; the piece as a whole still moves freely."));
                super::workspace::group_title(ui, i18n::tr(ui_lang, "Stretch under 5 N on a 5 cm strip"));
                ui.small(i18n::tr(ui_lang, "The larger the %, the more the fabric stretches. This is not the strain at failure."));
                for (axis, label) in ["Warp", "Weft"].iter().enumerate() {
                    if value(ui, i18n::tr(ui_lang, label), &mut d.extension[axis], 0.1, 0.1, 100., " %")
                        && let Ok(k) = fabrics::stiffness_for_extension(d.extension[axis], p) {
                            if axis == 0 { p.warp = k; } else { p.weft = k; }
                        }
                }
                ui.collapsing(super::workspace::section(i18n::tr(ui_lang, "Advanced stiffness")), |ui| {
                    value(ui, i18n::tr(ui_lang, "Shear"), &mut p.shear, 1., 0.1, 10000., " N/m");
                    for (label, b) in [("Bending warp", &mut p.bend_warp), ("Bending weft", &mut p.bend_weft)] {
                        let mut micro = *b * 1e6;
                        if value(ui, i18n::tr(ui_lang, label), &mut micro, 1., 0., 100000., " µN·m") { *b = micro * 1e-6; }
                    }
                    ui.small(format!("{}: {:.0} / {:.0} N/m", i18n::tr(ui_lang, "Warp/weft membrane"), p.warp, p.weft));
                    ui.small(i18n::tr(ui_lang, "Without its own collision distance a fabric uses the scene's, in Simulation."));
                    ui.small(i18n::tr(ui_lang, "Without its own friction a fabric uses the scene's, in Simulation."));
                });
                if d.properties != before_properties { d.preset = None; }
                let all = ui.checkbox(&mut d.all_panels, i18n::tr(ui_lang, "Apply to all panels"));
                targets.push(("fabric_all".into(), all.rect.center()));
                let button = ui.button(i18n::tr(ui_lang, "Apply fabric"));
                targets.push(("fabric_apply".into(), button.rect.center()));
                apply = button.clicked();
                discard = ui.button(i18n::tr(ui_lang, "Discard settings")).clicked();
            });
        self.smoke_target("fabric_panel", header.header_response.rect.center());
        for (name, p) in targets {
            self.smoke_target(&name, p);
        }
        if apply {
            let command = self.authoring.fabric_draft.as_ref().unwrap().command();
            self.edit(command);
        } else if discard {
            self.authoring.fabric_draft = None;
        }
        if measure {
            self.open_fabric_kit();
        }
    }
}
impl Atelier {
    /// Stage an image as one of the drafted fabric texture's maps.
    fn pick_fabric_map(&mut self, slot: fashioncraft::garment::appearance::MapSlot) {
        let dialog =
            rfd::AsyncFileDialog::new().add_filter("Image", &texture_set::IMAGE_EXTENSIONS);
        self.spawn_pick_file(dialog, move |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            if let Err(e) = image::image_dimensions(&path) {
                atelier.status = format!("Cannot open {}: {e}", path.display());
                return;
            }
            let asset_id = atelier.asset_for(path);
            let Some(texture) = atelier
                .authoring
                .fabric_draft
                .as_mut()
                .and_then(|d| d.appearance.as_mut())
                .and_then(|a| a.texture.as_mut())
            else {
                return;
            };
            *texture.map_mut(slot) = Some(asset_id);
            if slot == fashioncraft::garment::appearance::MapSlot::Displacement
                && texture.displacement_mm == 0.
            {
                texture.displacement_mm = DEFAULT_DISPLACEMENT_MM;
            }
            atelier.status = i18n::tr(
                atelier.prefs.language,
                "Map staged · Apply appearance to show it",
            )
            .into();
        });
    }

    /// Stage an image as the drafted fabric's texture; its height follows the image's aspect.
    fn pick_fabric_texture(&mut self) {
        let dialog =
            rfd::AsyncFileDialog::new().add_filter("Image", &texture_set::IMAGE_EXTENSIONS);
        self.spawn_pick_file(dialog, |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            if atelier.stage_fabric_image(path).is_some() {
                atelier.status = i18n::tr(
                    atelier.prefs.language,
                    "Texture staged · Apply appearance to show it",
                )
                .into();
            }
        });
    }

    /// Make `path` the drafted fabric's texture image, keeping the repeat's width, its angle,
    /// relief and maps; its height follows the image's aspect. None when it cannot be read.
    fn stage_fabric_image(&mut self, path: PathBuf) -> Option<()> {
        let (w, h) = match image::image_dimensions(&path) {
            Ok(size) => size,
            Err(e) => {
                self.status = format!("Cannot open {}: {e}", path.display());
                return None;
            }
        };
        let asset_id = self.asset_for(path);
        let appearance = self
            .authoring
            .fabric_draft
            .as_mut()
            .and_then(|d| d.appearance.as_mut())?;
        let previous = appearance.texture.take();
        let width_mm = previous.as_ref().map_or(100., |t| t.width_mm);
        appearance.texture = Some(fashioncraft::garment::appearance::FabricTexture {
            asset_id,
            width_mm,
            height_mm: (width_mm * f64::from(h) / f64::from(w.max(1))).clamp(1., 5000.),
            ..previous.unwrap_or_default()
        });
        Some(())
    }

    /// Pick a folder (or files) holding a texture set exported from a texture tool, and stage
    /// it.
    fn pick_texture_set(&mut self, folder: bool) {
        if folder {
            let dialog = rfd::AsyncFileDialog::new();
            self.spawn_pick_folder(dialog, |atelier, _ctx, folder| {
                let Some(folder) = folder else {
                    return;
                };
                match texture_set::folder_files(&folder) {
                    Ok(files) => atelier.texture_set_from_files(&files),
                    Err(e) => {
                        atelier.status = format!("Cannot read {}: {e}", folder.display());
                    }
                }
            });
        } else {
            let mut extensions = texture_set::IMAGE_EXTENSIONS.to_vec();
            extensions.push("sbsar");
            let dialog = rfd::AsyncFileDialog::new().add_filter("Texture maps", &extensions);
            self.spawn_pick_files(dialog, |atelier, _ctx, files| {
                if let Some(files) = files {
                    atelier.texture_set_from_files(&files);
                }
            });
        }
    }

    /// Stage the texture set among `paths` (a folder's files or the files picked); when they
    /// hold several materials' sets, list them to choose from.
    pub(super) fn texture_set_from_files(&mut self, paths: &[PathBuf]) {
        let ui_lang = self.prefs.language;
        let found = texture_set::group(paths);
        if found.sets.is_empty() {
            self.status = if paths.iter().any(|p| texture_set::is_substance_archive(p)) {
                i18n::tr(ui_lang, SBSAR_NOTE).into()
            } else {
                i18n::tr(ui_lang, "No texture maps recognised: their names need a map suffix such as _BaseColor or _Normal").into()
            };
            return;
        }
        if found.sets.len() == 1 {
            let set = found.sets.into_iter().next().unwrap();
            self.stage_texture_set(set);
            return;
        }
        if let Some(d) = self.authoring.fabric_draft.as_mut() {
            d.texture_sets = found.sets;
        }
        self.status = i18n::tr(
            ui_lang,
            "Several materials found · choose one under Texture set",
        )
        .into();
    }

    /// Stage every map of `set` on the drafted fabric's texture.
    fn stage_texture_set(&mut self, set: texture_set::TextureSet) {
        use fashioncraft::garment::appearance::MapSlot;
        let ui_lang = self.prefs.language;
        let has_texture = self
            .authoring
            .fabric_draft
            .as_ref()
            .and_then(|d| d.appearance.as_ref())
            .is_some_and(|a| a.texture.is_some());
        match set.base_color.clone() {
            Some(path) => {
                if self.stage_fabric_image(path).is_none() {
                    return;
                }
            }
            None if has_texture => {}
            None => {
                self.status = i18n::tr(
                    ui_lang,
                    "The texture set has no base colour map: add a texture image first",
                )
                .into();
                return;
            }
        }
        let maps = [
            (MapSlot::Normal, set.normal.clone()),
            (MapSlot::Roughness, set.roughness.clone()),
            (MapSlot::Metalness, set.metalness.clone()),
            (MapSlot::Opacity, set.opacity.clone()),
            (MapSlot::Displacement, set.height.clone()),
            (MapSlot::Occlusion, set.occlusion.clone()),
        ];
        let assets: Vec<(MapSlot, String)> = maps
            .into_iter()
            .filter_map(|(slot, path)| Some((slot, self.asset_for(path?))))
            .collect();
        let Some(texture) = self
            .authoring
            .fabric_draft
            .as_mut()
            .and_then(|d| d.appearance.as_mut())
            .and_then(|a| a.texture.as_mut())
        else {
            return;
        };
        // The set replaces the maps the texture had.
        for slot in MapSlot::ALL {
            *texture.map_mut(slot) = None;
        }
        for (slot, asset) in assets {
            *texture.map_mut(slot) = Some(asset);
        }
        texture.normal_directx = set.normal_directx();
        texture.roughness_is_glossiness = set.roughness_is_glossiness;
        if set.height.is_some() && texture.displacement_mm == 0. {
            texture.displacement_mm = DEFAULT_DISPLACEMENT_MM;
        }
        self.status = format!(
            "{} · {} {} · {}",
            i18n::tr(ui_lang, "Texture set staged"),
            set.len(),
            i18n::tr(ui_lang, "maps"),
            i18n::tr(ui_lang, "Apply appearance to show it"),
        );
    }
}

/// Height a new displacement map draws, mm.
const DEFAULT_DISPLACEMENT_MM: f64 = 1.;

/// Why `.sbsar` files cannot be opened, and what to do instead.
const SBSAR_NOTE: &str = "Substance .sbsar files cannot be opened: they need Adobe's proprietary engine. Export the maps as images from Substance and pick those";

fn value(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f64,
    speed: f64,
    min: f64,
    max: f64,
    suffix: &str,
) -> bool {
    super::workspace::prop_row(ui, label, |ui| {
        ui.add(
            egui::DragValue::new(v)
                .speed(speed)
                .range(min..=max)
                .suffix(suffix),
        )
        .changed()
    })
    .inner
}

/// What the appearance controls need beyond the draft: the texture's image name, the
/// project palette and whether the eyedropper is on; and what they ask for in return.
#[derive(Default)]
struct AppearanceExtras<'a> {
    texture_name: Option<String>,
    /// Set when a new texture image was asked for.
    pick_texture: bool,
    /// Set when an image for one of the texture's maps was asked for.
    pick_map: Option<fashioncraft::garment::appearance::MapSlot>,
    /// Set when a texture set was asked for: from a folder (true) or from files (false).
    pick_set: Option<bool>,
    /// Texture sets to choose from (names and map counts), and the one chosen.
    set_names: Vec<String>,
    chosen_set: Option<usize>,
    palette: Option<&'a mut Vec<[u8; 3]>>,
    /// Whether the eyedropper is waiting for a click on the 3D view; the controls toggle it.
    eyedropper: bool,
    /// Interface language of the labels.
    language: super::i18n::Language,
    /// Number of pieces currently sharing this fabric.
    shared_count: usize,
    /// Number of selected pieces sharing this fabric that will receive the edit.
    selected_count: usize,
    /// Optional checkbox toggle to clone the shared fabric for the selected piece(s) only.
    this_piece_only: Option<&'a mut bool>,
}

/// What the Texture set button does, and why `.sbsar` files are not on the list.
const TEXTURE_SET_HOVER: &str = "Import the maps a texture tool exported (Substance Painter, Designer or Sampler, and others): pick a folder or the files. Names ending in BaseColor, Normal, Roughness or Glossiness, Metallic, Height, Opacity and AO are recognised. Substance .sbsar files are not supported: they need Adobe's proprietary engine, so export the maps as images instead";

fn appearance_controls(
    ui: &mut egui::Ui,
    draft: &mut Option<fashioncraft::garment::appearance::FabricAppearance>,
    targets: &mut Vec<(&'static str, egui::Rect)>,
    extras: &mut AppearanceExtras,
) -> Option<Option<fashioncraft::garment::appearance::FabricAppearance>> {
    let lang = extras.language;
    let tr = |text: &'static str| super::i18n::tr(lang, text);
    super::workspace::group_title(ui, tr("Fabric appearance"));
    ui.small(tr(
        "Shared by panels using this fabric. Does not change its mechanics.",
    ));
    let mut custom = draft.is_some();
    let enable = ui.checkbox(&mut custom, tr("Custom color and roughness"));
    #[cfg(test)]
    super::authoring_smoke::widget_harness::named(ui, &enable, "appearance.enabled");
    targets.push(("appearance.enabled", enable.rect));
    if enable.changed() {
        *draft = custom.then(Default::default);
    }
    if let Some(value) = draft {
        super::workspace::prop_row(ui, tr("Color (sRGB)"), |ui| {
            let swatch = ui.color_edit_button_srgb(&mut value.color_srgb);
            #[cfg(test)]
            super::authoring_smoke::widget_harness::named(ui, &swatch, "appearance.color");
            targets.push(("appearance.color", swatch.rect));
            if ui
                .selectable_label(extras.eyedropper, tr("Pick"))
                .on_hover_text(tr(
                    "Eyedropper: click a piece in the 3D view to take its colour",
                ))
                .clicked()
            {
                extras.eyedropper = !extras.eyedropper;
            }
        });
        if let Some(palette) = extras.palette.as_deref_mut() {
            super::palette_ui::palette_row(ui, palette, &mut value.color_srgb);
        }
        ui.horizontal(|ui| {
            for (channel, label, key) in [
                (0, "R", "appearance.color.red"),
                (1, "G", "appearance.color.green"),
                (2, "B", "appearance.color.blue"),
            ] {
                let response = ui
                    .add(
                        egui::DragValue::new(&mut value.color_srgb[channel])
                            .range(0..=255)
                            .speed(1.0)
                            .prefix(format!("{label} ")),
                    )
                    .on_hover_text(tr("sRGB byte (0-255). Apply appearance to commit."));
                #[cfg(test)]
                super::authoring_smoke::widget_harness::named(ui, &response, key);
                targets.push((key, response.rect));
            }
        });
        let roughness = super::workspace::prop_row(ui, tr("Roughness"), |ui| {
            super::workspace::slim(ui, egui::Slider::new(&mut value.roughness, 0.0..=1.0))
        })
        .inner;
        #[cfg(test)]
        super::authoring_smoke::widget_harness::named(ui, &roughness, "appearance.roughness");
        targets.push((
            "appearance.roughness.low",
            egui::Rect::from_center_size(
                egui::pos2(roughness.rect.left() + 8., roughness.rect.center().y),
                egui::vec2(4., 4.),
            ),
        ));
        ui.horizontal(|ui| {
            let mut back = value.back_color_srgb.is_some();
            if ui
                .checkbox(&mut back, tr("Back color"))
                .on_hover_text(tr("A different colour on the fabric's back face, as on a lining or a two-tone fabric"))
                .changed()
            {
                value.back_color_srgb = back.then_some(value.color_srgb);
            }
            if let Some(color) = value.back_color_srgb.as_mut() {
                ui.color_edit_button_srgb(color);
            }
        });
        use fashioncraft::garment::appearance::{Weave, WeaveKind};
        super::workspace::prop_row(ui, tr("Weave"), |ui| {
            let label = value
                .weave
                .as_ref()
                .map_or(tr("None"), |w| tr(w.kind.label()));
            egui::ComboBox::from_id_salt("appearance_weave")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(value.weave.is_none(), tr("None"))
                        .clicked()
                    {
                        value.weave = None;
                    }
                    for kind in WeaveKind::ALL {
                        let on = value.weave.as_ref().is_some_and(|w| w.kind == kind);
                        if ui.selectable_label(on, tr(kind.label())).clicked() {
                            let mut w = value.weave.clone().unwrap_or_default();
                            w.kind = kind;
                            value.weave = Some(w);
                        }
                    }
                });
        });
        if let Some(w) = value.weave.as_mut() {
            super::workspace::prop_row(ui, tr("Thread spacing"), |ui| {
                ui.add(
                    egui::DragValue::new(&mut w.spacing_mm)
                        .range(0.05..=20.0)
                        .speed(0.02)
                        .fixed_decimals(2)
                        .suffix(" mm"),
                );
            });
            super::workspace::prop_row(ui, tr("Weave contrast"), |ui| {
                super::workspace::slim(ui, egui::Slider::new(&mut w.contrast, 0.0..=1.0));
            });
            let _: &Weave = w;
        }
        super::workspace::prop_row(ui, tr("Look thickness"), |ui| {
            ui.add(
                egui::DragValue::new(&mut value.render_thickness_mm)
                    .range(0.0..=fashioncraft::garment::appearance::MAX_RENDER_THICKNESS_MM)
                    .speed(0.05)
                    .fixed_decimals(2)
                    .suffix(" mm"),
            )
            .on_hover_text(
                tr("Draw the cloth this thick, with a rim along its outline; the simulation is unchanged"),
            );
        });
        super::workspace::prop_row(ui, tr("Metalness"), |ui| {
            super::workspace::slim(ui, egui::Slider::new(&mut value.metalness, 0.0..=1.0))
                .on_hover_text(tr(
                    "0 for cloth, 1 for bare metal (foil, lamé); a metalness map replaces it",
                ));
        });
        super::workspace::prop_row(ui, tr("Texture"), |ui| {
            if value.texture.is_some() {
                ui.label(extras.texture_name.as_deref().unwrap_or(tr("image")));
            }
            let pick = if value.texture.is_some() {
                tr("Replace…")
            } else {
                tr("Image…")
            };
            extras.pick_texture = ui
                .button(pick)
                .on_hover_text(tr("Repeat an image over the fabric along its grain"))
                .clicked();
            if value.texture.is_some() && ui.small_button(tr("Remove")).clicked() {
                value.texture = None;
            }
        });
        super::workspace::prop_row(ui, tr("Texture set"), |ui| {
            let hover = tr(TEXTURE_SET_HOVER);
            let menu = ui.menu_button(tr("Import…"), |ui| {
                if ui.button(tr("From a folder…")).clicked() {
                    extras.pick_set = Some(true);
                    ui.close();
                }
                if ui.button(tr("From files…")).clicked() {
                    extras.pick_set = Some(false);
                    ui.close();
                }
            });
            menu.response.on_hover_text(hover);
        });
        if !extras.set_names.is_empty() {
            ui.small(tr("Choose the material to use:"));
            ui.horizontal_wrapped(|ui| {
                for (k, name) in extras.set_names.iter().enumerate() {
                    if ui.small_button(name).clicked() {
                        extras.chosen_set = Some(k);
                    }
                }
            });
        }
        if let Some(t) = value.texture.as_mut() {
            super::workspace::prop_row(ui, tr("Repeat"), |ui| {
                ui.add(
                    egui::DragValue::new(&mut t.width_mm)
                        .range(1.0..=5000.)
                        .speed(1.)
                        .fixed_decimals(1)
                        .prefix("W ")
                        .suffix(" mm"),
                );
                ui.add(
                    egui::DragValue::new(&mut t.height_mm)
                        .range(1.0..=5000.)
                        .speed(1.)
                        .fixed_decimals(1)
                        .prefix("H ")
                        .suffix(" mm"),
                );
            });
            super::workspace::prop_row(ui, tr("Angle"), |ui| {
                ui.add(
                    egui::DragValue::new(&mut t.rotation_degrees)
                        .range(-360.0..=360.)
                        .speed(0.5)
                        .suffix("°"),
                );
            });
            super::workspace::prop_row(ui, tr("Relief (mm)"), |ui| {
                super::workspace::slim(
                    ui,
                    egui::Slider::new(
                        &mut t.relief_mm,
                        0.0..=fashioncraft::garment::appearance::MAX_TEXTURE_RELIEF_MM,
                    ),
                )
                .on_hover_text(tr(
                    "Bright parts of the image stand out by this much; 0 is flat",
                ));
            });
            ui.small(tr("The colours tint the image: white shows it as it is."));
            use fashioncraft::garment::appearance::MapSlot;
            for slot in MapSlot::ALL {
                let hover = match slot {
                    MapSlot::Normal => {
                        "An image of the surface's normals over one repeat: red along it, green up it, blue out of the cloth"
                    }
                    MapSlot::Roughness => {
                        "A grey image of the roughness over one repeat: black glossy, white matt"
                    }
                    MapSlot::Metalness => {
                        "A grey image of the metalness over one repeat: black cloth, white metal"
                    }
                    MapSlot::Opacity => {
                        "A grey image of the opacity over one repeat, for lace and mesh: the cloth is cut away where it is dark"
                    }
                    MapSlot::Displacement => {
                        "A grey height image over one repeat, black low and white high, drawn as relief seen in depth"
                    }
                    MapSlot::Occlusion => {
                        "A grey ambient-occlusion image over one repeat: darkens the light from all around in its creases"
                    }
                };
                super::workspace::prop_row(ui, tr(slot.label()), |ui| {
                    let set = t.map(slot).is_some();
                    let pick = if set {
                        tr("Replace…")
                    } else {
                        tr("Image…")
                    };
                    if ui.small_button(pick).on_hover_text(tr(hover)).clicked() {
                        extras.pick_map = Some(slot);
                    }
                    if set && ui.small_button(tr("Remove")).clicked() {
                        *t.map_mut(slot) = None;
                    }
                });
                if t.map(slot).is_none() {
                    continue;
                }
                match slot {
                    MapSlot::Normal => {
                        ui.checkbox(&mut t.normal_directx, tr("DirectX normal map (flip green)"))
                            .on_hover_text(tr(
                                "Tick for maps made the DirectX way (Unreal, some Substance presets); OpenGL maps (Blender, glTF) stay unticked",
                            ));
                    }
                    MapSlot::Roughness => {
                        ui.checkbox(
                            &mut t.roughness_is_glossiness,
                            tr("Glossiness map (inverted)"),
                        )
                        .on_hover_text(tr(
                            "Tick when the map is glossiness: white glossy, black matt",
                        ));
                    }
                    MapSlot::Displacement => {
                        super::workspace::prop_row(ui, tr("Height"), |ui| {
                            ui.add(
                                egui::DragValue::new(&mut t.displacement_mm)
                                    .range(
                                        0.0..=fashioncraft::garment::appearance::MAX_DISPLACEMENT_MM,
                                    )
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix(" mm"),
                            )
                            .on_hover_text(tr(
                                "How far the map's white stands above its black; drawn only, the simulation is unchanged",
                            ));
                        });
                    }
                    _ => {}
                }
            }
        }
    }
    if extras.shared_count > 1 {
        ui.small(tr("Shared by {} pieces").replace("{}", &extras.shared_count.to_string()));
        if let Some(only) = extras.this_piece_only.as_deref_mut() {
            let label = if extras.selected_count > 1 {
                "Selected pieces only"
            } else {
                "This piece only"
            };
            let checkbox = ui.checkbox(only, tr(label)).on_hover_text(tr(
                "Clone this fabric for the selected piece so other pieces keep their current look. Uncheck to update every piece sharing this fabric.",
            ));
            #[cfg(test)]
            super::authoring_smoke::widget_harness::named(
                ui,
                &checkbox,
                "appearance.this_piece_only",
            );
            targets.push(("appearance.this_piece_only", checkbox.rect));
        }
    }
    let apply = ui.button(tr("Apply appearance"));
    #[cfg(test)]
    super::authoring_smoke::widget_harness::named(ui, &apply, "appearance.apply");
    targets.push(("appearance.apply", apply.rect));
    ui.separator();
    apply.clicked().then(|| draft.clone())
}

#[cfg(test)]
mod appearance_tests {
    use super::super::authoring_smoke::widget_harness::Harness;
    use super::*;
    #[test]
    fn color_channel_drag_stages_only_that_channel_until_apply() {
        let initial = fashioncraft::garment::appearance::FabricAppearance::default();
        let mut state = (Some(initial.clone()), Vec::new());
        let mut draw = |ui: &mut egui::Ui,
                        state: &mut (
            Option<fashioncraft::garment::appearance::FabricAppearance>,
            Vec<Option<fashioncraft::garment::appearance::FabricAppearance>>,
        )| {
            if let Some(value) =
                appearance_controls(ui, &mut state.0, &mut Vec::new(), &mut Default::default())
            {
                state.1.push(value);
            }
        };
        let mut h = Harness::new(egui::vec2(800., 600.));
        h.frame(&mut state, &mut draw);
        h.drag(
            "appearance.color.red",
            egui::vec2(-40., 0.),
            5,
            &mut state,
            &mut draw,
        )
        .unwrap();
        let draft = state.0.as_ref().unwrap();
        assert!(draft.color_srgb[0] < initial.color_srgb[0]);
        assert_eq!(&draft.color_srgb[1..], &initial.color_srgb[1..]);
        assert_eq!(draft.roughness, initial.roughness);
        assert!(state.1.is_empty(), "editing the draft must not commit it");
        h.click("appearance.apply", &mut state, &mut draw).unwrap();
        assert_eq!(state.1, vec![state.0.clone()]);
    }
    #[test]
    fn named_appearance_controls_stage_before_explicit_apply() {
        let mut state = (None, Vec::new());
        let mut draw = |ui: &mut egui::Ui,
                        state: &mut (
            Option<fashioncraft::garment::appearance::FabricAppearance>,
            Vec<Option<fashioncraft::garment::appearance::FabricAppearance>>,
        )| {
            if let Some(value) =
                appearance_controls(ui, &mut state.0, &mut Vec::new(), &mut Default::default())
            {
                state.1.push(value);
            }
        };
        let mut h = Harness::new(egui::vec2(800., 600.));
        h.frame(&mut state, &mut draw);
        h.click("appearance.enabled", &mut state, &mut draw)
            .unwrap();
        assert!(state.0.is_some());
        assert!(state.1.is_empty());
        h.click("appearance.apply", &mut state, &mut draw).unwrap();
        assert_eq!(state.1, vec![state.0.clone()]);
        h.click("appearance.enabled", &mut state, &mut draw)
            .unwrap();
        h.click("appearance.apply", &mut state, &mut draw).unwrap();
        assert_eq!(state.1.last(), Some(&None));
    }

    #[test]
    fn selected_piece_appearance_defaults_to_isolation_keeps_drape_undoes_and_reloads() {
        use fashioncraft::{
            authoring::{self, History},
            fitting::FittingProject,
            garment::{GarmentTemplate, appearance::FabricAppearance, presets::GarmentKind},
        };
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("avatar.obj");
        std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
        let mut project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
        project.template = GarmentTemplate::two_panel_demo();
        let shared_fabric_id = project.template.panels[0].fabric.clone();
        assert_eq!(project.template.panels[1].fabric, shared_fabric_id);

        // Give the project a non-trivial draped state so we can prove it is never reset.
        let mut scene = project.compile().unwrap();
        let mut draped = scene.state.clone();
        draped.time = 2.5;
        draped.x[0] += glam::DVec3::new(0.015, -0.025, 0.01);
        draped.v[0] = glam::DVec3::new(0.02, -0.03, 0.01);
        scene.state = draped.clone();
        project.state = Some(draped.clone());

        let panel0 = project.template.panels[0].clone();
        let fabric0 = project
            .template
            .fabrics
            .iter()
            .find(|f| f.id == panel0.fabric)
            .unwrap()
            .clone();
        let mut draft = FabricDraft::for_panel(&project.template, &panel0, &fabric0);
        let original_bytes = serde_json::to_vec(&project.template).unwrap();

        // Changing color on piece 0 with default settings (without toggling any checkbox)
        // must isolate piece 0 and leave piece 1 untouched.
        let crimson = FabricAppearance {
            color_srgb: [210, 40, 60],
            roughness: 0.35,
            ..Default::default()
        };
        draft.appearance = Some(crimson.clone());
        let cmd = appearance_apply_command(
            &project.template,
            &fabric0.id,
            vec![panel0.id.clone()],
            draft.this_piece_only,
            draft.appearance.clone(),
        )
        .expect("changing color must emit an appearance command");

        let mut history = History::default();
        history.record(project.template.clone());
        let edit = authoring::apply(&project.template, cmd).unwrap();
        assert!(!edit.reset_simulation);
        assert!(authoring::same_physics(&project.template, &edit.template));
        assert!(authoring::only_appearance_changed(
            &project.template,
            &edit.template
        ));

        // 1. Only piece 0 changes; piece 1 retains the original shared fabric and color.
        let piece0_fabric = edit.template.panels[0].fabric.clone();
        assert_ne!(
            piece0_fabric, shared_fabric_id,
            "editing one selected piece must isolate its fabric by default"
        );
        assert_eq!(edit.template.panels[1].fabric, shared_fabric_id);
        assert_eq!(
            edit.template.fabric_appearance.get(&piece0_fabric),
            Some(&crimson)
        );
        assert_eq!(edit.template.fabric_appearance.get(&shared_fabric_id), None);

        // 2. Installing the edit through EditorTransition keeps the compiled garment and drape.
        let mut authoring_ui = super::authoring_ui::AuthoringUi::default();
        let mut issue = super::issue_ui::IssueUi::default();
        let mut dirty = false;
        let mut generation = 7u64;
        let mut playing = true;
        let mut pending = true;
        let mut metrics = None;
        let mut grab = None;
        let mut drag_plane = None;
        let mut sim_error = None;
        let mut status = String::new();
        let retained_garment = scene.garment.clone();
        let mut transition = super::authoring_ui::EditorTransition {
            authoring: &mut authoring_ui,
            project: &mut project,
            scene: &mut scene,
            issue: &mut issue,
            dirty: &mut dirty,
            generation: &mut generation,
            playing: &mut playing,
            pending: &mut pending,
            metrics: &mut metrics,
            grab: &mut grab,
            drag_plane: &mut drag_plane,
            simulation_error: &mut sim_error,
            status: &mut status,
            dt: 1. / 60.,
        };
        transition.install(edit);
        assert!(std::sync::Arc::ptr_eq(
            &retained_garment,
            &transition.scene.garment
        ));
        assert_eq!(transition.scene.state.x, draped.x);
        assert_eq!(transition.scene.state.v, draped.v);
        assert_eq!(transition.scene.state.time, draped.time);
        assert_eq!(*transition.generation, 7);
        assert!(*transition.playing && *transition.pending);

        // 3. Saving and reopening preserves the isolated fabrics, colors, and draped state.
        let path = dir.path().join("isolated-appearance.fashioncraft.json");
        let mut to_save = transition.project.clone();
        to_save.state = Some(transition.scene.state.clone());
        to_save.save(&path).unwrap();
        let reopened = FittingProject::load(&path).unwrap();
        let reopened_scene = reopened.compile().unwrap();
        assert_eq!(reopened.template.panels[0].fabric, piece0_fabric);
        assert_eq!(reopened.template.panels[1].fabric, shared_fabric_id);
        assert_eq!(
            reopened.template.fabric_appearance.get(&piece0_fabric),
            Some(&crimson)
        );
        assert_eq!(
            reopened.template.fabric_appearance.get(&shared_fabric_id),
            None
        );
        assert_eq!(reopened_scene.state.x, draped.x);
        assert_eq!(reopened_scene.state.v, draped.v);
        assert_eq!(reopened_scene.state.time, draped.time);

        // 4. Undo re-shares the original fabric without resetting drape.
        let undone = history
            .restore(&transition.project.template, false)
            .unwrap();
        assert!(!undone.reset_simulation);
        assert!(authoring::only_appearance_changed(
            &transition.project.template,
            &undone.template
        ));
        transition.install(undone);
        assert_eq!(
            transition.project.template.panels[0].fabric,
            shared_fabric_id
        );
        assert_eq!(
            transition.project.template.panels[1].fabric,
            shared_fabric_id
        );
        assert_eq!(
            serde_json::to_vec(&transition.project.template).unwrap(),
            original_bytes
        );
        assert!(std::sync::Arc::ptr_eq(
            &retained_garment,
            &transition.scene.garment
        ));
        assert_eq!(transition.scene.state.x, draped.x);
        assert_eq!(*transition.generation, 7);

        // 5. Explicitly unchecking isolation still edits the shared fabric for every piece.
        draft.this_piece_only = false;
        let shared_cmd = appearance_apply_command(
            &transition.project.template,
            &fabric0.id,
            vec![panel0.id.clone()],
            draft.this_piece_only,
            Some(crimson.clone()),
        )
        .expect("explicit shared-fabric edit must emit a command");
        let shared_edit = authoring::apply(&transition.project.template, shared_cmd).unwrap();
        assert_eq!(shared_edit.template.panels[0].fabric, shared_fabric_id);
        assert_eq!(shared_edit.template.panels[1].fabric, shared_fabric_id);
        assert_eq!(
            shared_edit
                .template
                .fabric_appearance
                .get(&shared_fabric_id),
            Some(&crimson)
        );
    }

    #[test]
    fn picking_another_preset_then_editing_records_that_preset_as_edited() {
        use fashioncraft::{
            authoring,
            fitting::FittingProject,
            garment::{GarmentTemplate, presets::GarmentKind, template::FabricProvenance},
        };
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("avatar.obj");
        std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
        let mut project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
        project.template = GarmentTemplate::two_panel_demo();
        let index = |id: &str| PRESETS.iter().position(|p| p.id == id).unwrap();
        // The fabric is denim, from the library.
        let denim = &PRESETS[index("denim")];
        project.template.fabrics[0].properties = denim.properties();
        project.template.fabrics[0].provenance = Some(FabricProvenance::preset("denim"));
        let panel = project.template.panels[0].clone();
        let fabric = project.template.fabrics[0].clone();

        // The person picks cotton, as the preset menu does, then changes one value.
        let mut draft = FabricDraft::for_panel(&project.template, &panel, &fabric);
        let cotton = index("cotton");
        draft.preset = Some(cotton);
        draft.properties = PRESETS[cotton].properties();
        draft.picked_preset = Some(cotton);
        draft.properties.density *= 1.2;
        draft.preset = None;
        draft.all_panels = true;
        project.template = authoring::apply(&project.template, draft.command())
            .unwrap()
            .template;
        assert_eq!(
            project.template.fabrics[0].provenance,
            Some(FabricProvenance::preset("cotton"))
        );

        // Saved, the file names cotton and says the values were changed from it.
        let path = dir.path().join("cotton.json");
        project.save(&path).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            json["template"]["fabrics"][0]["provenance"],
            serde_json::json!({"kind": "preset", "preset": "cotton", "edited": true})
        );
    }
}
