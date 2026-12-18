//! Spiral patterns, closed internal shapes with replication, and holes: the Shapes menu entry
//! and the piece inspector section. Every action is one `Command`, so one undo step.
use super::{authoring_ui::Tool, *};
use fashioncraft::{
    authoring::Command,
    garment::{
        meshing::MeshingSettings,
        shapes2d::{InternalShapeKind, Spiral},
        template::Panel,
    },
};
use glam::DVec2;

/// Values typed into the spiral and internal-shape forms, in millimetres and degrees.
pub(super) struct ShapesUi {
    spiral: Spiral,
    kind: InternalShapeKind,
    size_mm: [f64; 2],
    /// Centre of the first shape in a piece's material coordinates; `None` (or another
    /// piece) uses the middle of that piece.
    center_mm: Option<(String, [f64; 2])>,
    count: u32,
    interval_mm: f64,
    angle_degrees: f64,
}

impl Default for ShapesUi {
    fn default() -> Self {
        Self {
            spiral: Spiral::default(),
            kind: InternalShapeKind::Rectangle,
            size_mm: [100., 100.],
            center_mm: None,
            count: 1,
            interval_mm: 150.,
            angle_degrees: 90.,
        }
    }
}

fn mm_value(
    ui: &mut egui::Ui,
    label: &str,
    metres: &mut f64,
    range: std::ops::RangeInclusive<f64>,
) -> bool {
    let mut mm = *metres * 1000.;
    let changed = ui
        .horizontal(|ui| {
            ui.label(i18n::tr_ui(label));
            ui.add(
                egui::DragValue::new(&mut mm)
                    .range(range)
                    .speed(1.0)
                    .fixed_decimals(1)
                    .suffix(" mm"),
            )
            .changed()
        })
        .inner;
    if changed {
        *metres = mm / 1000.;
    }
    changed
}

impl Atelier {
    /// The spiral block of the Shapes menu.
    pub(super) fn spiral_menu(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        ui.separator();
        ui.strong(i18n::tr(ui_lang, "Spiral"));
        let s = &mut self.authoring.shapes.spiral;
        mm_value(ui, "Radius", &mut s.radius_m, 5.0..=5000.0);
        mm_value(ui, "Inner length", &mut s.inner_length_m, 10.0..=50_000.0);
        mm_value(ui, "Inner width", &mut s.inner_width_m, 2.0..=2000.0);
        mm_value(ui, "Outer width", &mut s.outer_width_m, 2.0..=2000.0);
        mm_value(ui, "Offset per turn", &mut s.offset_m, 5.0..=5000.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut s.clockwise, true, i18n::tr(ui_lang, "Clockwise"));
            ui.selectable_value(
                &mut s.clockwise,
                false,
                i18n::tr(ui_lang, "Counterclockwise"),
            );
        });
        let spiral = *s;
        match spiral.outer_length() {
            Ok(outer) => {
                ui.small(i18n::trf!(
                    "Outer edge {:.1} mm · {:.2} turns",
                    outer * 1000.,
                    spiral.end_angle().unwrap_or_default() / std::f64::consts::TAU
                ));
            }
            Err(error) => {
                ui.colored_label(Color32::LIGHT_RED, error);
            }
        }
        if ui
            .button(i18n::tr(ui_lang, "Add spiral at board center"))
            .on_hover_text(i18n::tr(
                ui_lang,
                "A spiral strip, e.g. for a ruffle or a cascade",
            ))
            .clicked()
            && self.add_spiral()
        {
            ui.close();
        }
    }

    /// The spiral of the form, at the middle of the board, then the edit tool.
    pub(super) fn add_spiral(&mut self) -> bool {
        let spiral = self.authoring.shapes.spiral;
        let size = spiral
            .polygon(MeshingSettings::default())
            .ok()
            .and_then(|p| p.points.iter().copied().reduce(DVec2::max))
            .unwrap_or(DVec2::ZERO);
        let command = Command::Spiral {
            spiral,
            origin: self.authoring.board.center - size * 0.5,
            meshing: MeshingSettings {
                target_edge_m: self.mesh_mm * 0.001,
                anisotropy: self.anisotropy,
                axis_degrees: self.mesh_axis,
                ..Default::default()
            },
            fabric: self.project.template.fabrics[0].id.clone(),
        };
        if !self.edit(command) {
            return false;
        }
        self.set_authoring_tool(Tool::Edit, false);
        true
    }

    /// An internal shape of the form's size at the middle of the selected piece.
    pub(super) fn add_internal_shape(&mut self, kind: InternalShapeKind) -> Result<(), String> {
        let panel = self
            .authoring
            .selected
            .clone()
            .ok_or("Select a piece first")?;
        let poly = self
            .project
            .template
            .panels
            .iter()
            .find(|p| p.id == panel)
            .and_then(|p| p.polygon.clone())
            .ok_or("The piece has no outline to draw in")?;
        let (lo, hi) = poly.points.iter().fold(
            (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        let state = &self.authoring.shapes;
        let size_mm = state.size_mm;
        let command = Command::InternalShape {
            panel,
            kind,
            center: (lo + hi) * 0.5,
            size: DVec2::from_array(size_mm) / 1000.,
            count: 1,
            interval_m: state.interval_mm / 1000.,
            angle_degrees: state.angle_degrees,
        };
        if !self.edit(command) {
            return Err(self.status.clone());
        }
        self.status = format!(
            "Internal {} ({:.0} × {:.0} mm) added at the middle of the piece · select it to cut it out as a hole",
            match kind {
                InternalShapeKind::Rectangle => "rectangle",
                InternalShapeKind::Ellipse => "ellipse",
            },
            size_mm[0],
            size_mm[1]
        );
        Ok(())
    }

    /// "Internal shapes & holes" in the piece inspector.
    pub(super) fn internal_shape_properties(&mut self, ui: &mut egui::Ui, panel: &Panel) {
        let ui_lang = self.prefs.language;
        let Some(poly) = panel.polygon.clone() else {
            return;
        };
        let others: Vec<(String, String)> = self
            .project
            .template
            .panels
            .iter()
            .filter(|p| p.id != panel.id && p.polygon.is_some())
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        egui::CollapsingHeader::new(super::workspace::section(i18n::tr(
            ui_lang,
            "Internal shapes & holes",
        )))
        .id_salt("internal-shapes")
        .show(ui, |ui| {
            let state = &mut self.authoring.shapes;
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut state.kind,
                    InternalShapeKind::Rectangle,
                    i18n::tr(ui_lang, "Rectangle"),
                );
                ui.selectable_value(
                    &mut state.kind,
                    InternalShapeKind::Ellipse,
                    i18n::tr(ui_lang, "Ellipse"),
                );
            });
            for (label, value) in ["Width", "Height"]
                .into_iter()
                .zip(state.size_mm.iter_mut())
            {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.add(
                        egui::DragValue::new(value)
                            .range(2.0..=10_000.0)
                            .fixed_decimals(1)
                            .suffix(" mm"),
                    );
                });
            }
            let (lo, hi) = poly.points.iter().fold(
                (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
                |(lo, hi), p| (lo.min(*p), hi.max(*p)),
            );
            let middle = ((lo + hi) * 500.).to_array();
            let mut centre = match &state.center_mm {
                Some((id, at)) if *id == panel.id => *at,
                _ => middle,
            };
            let mut moved = false;
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Centre"), |ui| {
                for value in centre.iter_mut() {
                    moved |= ui
                        .add(egui::DragValue::new(value).fixed_decimals(1).suffix(" mm"))
                        .on_hover_text(i18n::tr(
                            ui_lang,
                            "Position in the piece, from its top-left corner",
                        ))
                        .changed();
                }
            });
            if ui
                .small_button(i18n::tr(ui_lang, "Centre of the piece"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Put the first shape in the middle of the piece",
                ))
                .clicked()
            {
                state.center_mm = None;
                moved = false;
            }
            if moved {
                state.center_mm = Some((panel.id.clone(), centre));
            }
            ui.label(i18n::tr(ui_lang, "Replicate"));
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Copies"), |ui| {
                ui.add(egui::DragValue::new(&mut state.count).range(1..=50))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Shapes created in one go, the first one included",
                    ));
            });
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Interval"), |ui| {
                ui.add(
                    egui::DragValue::new(&mut state.interval_mm)
                        .range(-10_000.0..=10_000.0)
                        .fixed_decimals(1)
                        .suffix(" mm"),
                )
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Distance between the centres of neighbouring copies",
                ));
            });
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Angle"), |ui| {
                ui.add(
                    egui::DragValue::new(&mut state.angle_degrees)
                        .range(-360.0..=360.0)
                        .fixed_decimals(1)
                        .suffix("°"),
                )
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Direction of the copies: 0° up, 90° right",
                ));
            });
            let command = Command::InternalShape {
                panel: panel.id.clone(),
                kind: state.kind,
                center: DVec2::from_array(centre) / 1000.,
                size: DVec2::from_array(state.size_mm) / 1000.,
                count: state.count,
                interval_m: state.interval_mm / 1000.,
                angle_degrees: state.angle_degrees,
            };
            if ui.button(i18n::tr(ui_lang, "Add internal shape")).clicked() && self.edit(command) {
                self.status = i18n::tr(
                    ui_lang,
                    "Internal shape added · select it to cut it out as a hole",
                )
                .into();
            }
            if ui
                .button(i18n::tr(ui_lang, "Add diamond dart"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "A diamond hole of this width and height at Centre, its upper and lower \
                         legs sewn together: it closes into a dart along the height",
                ))
                .clicked()
                && self.edit(Command::DiamondDart {
                    panel: panel.id.clone(),
                    center: DVec2::from_array(centre) / 1000.,
                    width: self.authoring.shapes.size_mm[0] / 1000.,
                    height: self.authoring.shapes.size_mm[1] / 1000.,
                })
            {
                self.status = i18n::tr(ui_lang, "Diamond dart added and sewn").into();
            }
            if !others.is_empty() {
                ui.separator();
                let chosen = &mut self.authoring.segments.clone_source;
                if !chosen
                    .as_ref()
                    .is_some_and(|c| others.iter().any(|(id, _)| id == c))
                {
                    *chosen = Some(others[0].0.clone());
                }
                let label = others
                    .iter()
                    .find(|(id, _)| Some(id) == chosen.as_ref())
                    .map_or("", |(_, name)| name.as_str());
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Outline of"), |ui| {
                    egui::ComboBox::from_id_salt("clone-outline-source")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for (id, name) in &others {
                                ui.selectable_value(chosen, Some(id.clone()), name);
                            }
                        });
                });
                let source = chosen.clone();
                if ui
                    .button(i18n::tr(ui_lang, "Add as internal shape"))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Copy that piece's outline into this one, centred on Centre",
                    ))
                    .clicked()
                    && let Some(source) = source
                    && self.edit(Command::ClonePanelAsShape {
                        source,
                        target: panel.id.clone(),
                        center: DVec2::from_array(centre) / 1000.,
                    })
                {
                    self.status = i18n::tr(ui_lang, "Outline copied as an internal shape").into();
                }
            }
            if !poly.holes.is_empty() {
                ui.separator();
                for (index, hole) in poly.holes.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.small(i18n::trf!(
                            "Hole {} · {} points",
                            index + 1,
                            hole.points.len()
                        ));
                        if ui
                            .small_button(i18n::tr(ui_lang, "Fill"))
                            .on_hover_text(i18n::tr(
                                ui_lang,
                                "Fill the hole back in, leaving an internal shape along its rim",
                            ))
                            .clicked()
                            && self.edit(Command::ConvertToInternalShape {
                                panel: panel.id.clone(),
                                hole: index,
                            })
                        {
                            self.status = super::authoring_ui::status_with_archived_notice(
                                "Hole filled · an internal shape keeps its outline",
                                self.authoring.last_dropped_archived_seams,
                            );
                        }
                    });
                }
            }
        });
    }
}
