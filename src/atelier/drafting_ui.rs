//! Drafting tools only issue CPU transactions; they never touch the solver.
use super::{authoring_ui::Tool, *};
use fashioncraft::{
    authoring::{self, Command, SpreadSide},
    garment::{
        meshing::MeshingSettings,
        shapes::{BooleanOp, MirrorAxis, Primitive},
        template::Panel,
    },
};
use glam::DVec2;

pub(super) fn select_created_internal_line(
    authoring: &mut AuthoringUi,
    panel: String,
    line: String,
) {
    authoring.selection.seam = None;
    authoring.selection.seam_card = None;
    authoring.edge = Some(fashioncraft::garment::seam::BoundaryRef {
        reversed: false,
        panel,
        edge: Some(line),
        side: fashioncraft::garment::seam::Side::Top,
        range: [0., 1.],
    });
}

pub(super) struct DraftingUi {
    kind: Primitive,
    size_mm: [f64; 2],
    pub sweep: f64,
    operand: String,
    keep_tool: bool,
    width_mm: f64,
    ratio: f64,
    pub line_panel: Option<String>,
    /// Slash and spread: the wedge's angle and which part turns.
    spread_degrees: f64,
    spread_side: SpreadSide,
}
impl Default for DraftingUi {
    fn default() -> Self {
        Self {
            kind: Primitive::Ellipse,
            size_mm: [300., 300.],
            sweep: 180.,
            operand: String::new(),
            keep_tool: false,
            width_mm: 80.,
            ratio: 1.5,
            line_panel: None,
            spread_degrees: 10.,
            spread_side: SpreadSide::Right,
        }
    }
}
impl Atelier {
    /// 2D Pattern › Shapes › Shape by size: a rectangle, ellipse or arc sector of an exact
    /// size, added at the board's centre.
    pub(super) fn primitive_menu_body(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        {
            let d = &mut self.authoring.drafting;
            ui.horizontal(|ui| {
                for (kind, label) in [
                    (Primitive::Rectangle, "Rectangle"),
                    (Primitive::Ellipse, "Circle / ellipse"),
                    (Primitive::Sector, "Arc sector"),
                ] {
                    ui.selectable_value(&mut d.kind, kind, i18n::tr(ui_lang, label));
                }
            });
            for (label, value) in ["Width", "Height"].into_iter().zip(d.size_mm.iter_mut()) {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.add(
                        egui::DragValue::new(value)
                            .range(5. ..=10_000.)
                            .suffix(" mm"),
                    );
                });
            }
            if d.kind == Primitive::Ellipse
                && ui
                    .small_button(i18n::tr(ui_lang, "Circle: H = W"))
                    .clicked()
            {
                d.size_mm[1] = d.size_mm[0];
            }
            if d.kind == Primitive::Sector {
                super::workspace::slim(
                    ui,
                    egui::Slider::new(&mut d.sweep, 5. ..=355.).text(i18n::tr(ui_lang, "Angle")),
                );
                ui.small(i18n::tr(
                    ui_lang,
                    "Size of the supporting ellipse. The sector is closed by two radii.",
                ));
            }
            if ui
                .button(i18n::tr(ui_lang, "Add at board center"))
                .clicked()
            {
                let size = DVec2::from_array(d.size_mm) / 1000.;
                let command = Command::Primitive {
                    kind: d.kind,
                    size,
                    sweep_degrees: d.sweep,
                    origin: self.authoring.board.center - size * 0.5,
                    meshing: MeshingSettings {
                        target_edge_m: self.mesh_mm * 0.001,
                        anisotropy: self.anisotropy,
                        axis_degrees: self.mesh_axis,
                        ..Default::default()
                    },
                    fabric: self.project.template.fabrics[0].id.clone(),
                    replace: false,
                };
                if self.edit(command) {
                    self.set_authoring_tool(Tool::Edit, false);
                    ui.close();
                }
            }
            self.spiral_menu(ui);
        }
    }
    pub(super) fn drafting_properties(&mut self, ui: &mut egui::Ui, panel: &Panel) {
        let ui_lang = self.prefs.language;
        self.linked_mirror_properties(ui, &panel.id);
        ui.collapsing(
            super::workspace::section(i18n::tr(ui_lang, "Mirrors and booleans")),
            |ui| {
                ui.small(i18n::tr(
                    ui_lang,
                    "X: left / right · Y: up / down in local pattern coordinates.",
                ));
                ui.horizontal_wrapped(|ui| {
                    for (axis, label) in [(MirrorAxis::X, "Mirror X"), (MirrorAxis::Y, "Mirror Y")]
                    {
                        if ui.button(i18n::tr(ui_lang, label)).clicked() {
                            self.edit(Command::Mirror {
                                panel: panel.id.clone(),
                                axis,
                                copy_side: None,
                            });
                        }
                    }
                });
                ui.label(i18n::tr(ui_lang, "Create an independent mirrored copy"));
                ui.horizontal(|ui| {
                    for (axis, side, label) in [
                        (MirrorAxis::X, -1, "−X"),
                        (MirrorAxis::X, 1, "+X"),
                        (MirrorAxis::Y, -1, "−Y"),
                        (MirrorAxis::Y, 1, "+Y"),
                    ] {
                        if ui.button(label).clicked() {
                            self.edit(Command::Mirror {
                                panel: panel.id.clone(),
                                axis,
                                copy_side: Some(side),
                            });
                        }
                    }
                });
                ui.separator();
                self.boolean_properties(ui, panel);
            },
        );
        self.internal_shape_properties(ui, panel);
        self.piece_line_tools(ui, panel);
    }
    pub(super) fn linked_mirror_properties(&mut self, ui: &mut egui::Ui, panel: &str) {
        let ui_lang = self.prefs.language;
        let link = self
            .project
            .template
            .mirror_links
            .iter()
            .find(|l| l.a == panel || l.b == panel)
            .cloned();
        if let Some(link) = link {
            let partner = if link.a == panel { link.b } else { link.a };
            ui.strong(i18n::trf!("Linked mirror {:?} · {partner}", link.axis));
            ui.small(i18n::tr(ui_lang, "Edit either piece. Shape, curves, internal lines and grain update together on release. Placement and fabric stay independent."));
            if ui.button(i18n::tr(ui_lang, "Unlink mirror")).clicked() {
                self.edit(Command::UnlinkMirror {
                    panel: panel.into(),
                });
            }
        } else {
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Linked copy"), |ui| {
                for (axis, name) in [(MirrorAxis::X, "X"), (MirrorAxis::Y, "Y")] {
                    let button = ui.button(name).on_hover_text(i18n::tr(ui_lang, "Create a mirrored partner. Later shape edits update both pieces; undo restores both."));
                    self.smoke_target_ui(ui, &format!("linked_mirror_{name}"), button.rect);
                    if button.clicked() {
                        self.edit(Command::LinkedMirror {
                            panel: panel.into(),
                            axis,
                        });
                    }
                }
            });
        }
    }
    fn boolean_properties(&mut self, ui: &mut egui::Ui, panel: &Panel) {
        let ui_lang = self.prefs.language;
        ui.label(i18n::tr(ui_lang, "Boolean · A = active panel"));
        let choices: Vec<_> = self
            .project
            .template
            .panels
            .iter()
            .filter(|p| p.id != panel.id)
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let d = &mut self.authoring.drafting;
        if !choices.iter().any(|(id, _)| id == &d.operand) {
            d.operand = choices.first().map(|p| p.0.clone()).unwrap_or_default();
        }
        egui::ComboBox::from_id_salt("boolean_b")
            .selected_text(
                choices
                    .iter()
                    .find(|p| p.0 == d.operand)
                    .map_or(i18n::tr(ui_lang, "Choose B"), |p| p.1.as_str()),
            )
            .show_ui(ui, |ui| {
                for (id, name) in choices {
                    ui.selectable_value(&mut d.operand, id, name);
                }
            });
        ui.checkbox(&mut d.keep_tool, i18n::tr(ui_lang, "Keep B"));
        ui.small(i18n::tr(
            ui_lang,
            "Overlap the pieces on the 2D board. A supplies fabric and placement.",
        ));
        ui.small(i18n::tr(
            ui_lang,
            "Remove seams, pins, internal lines and target lengths first.",
        ));
        ui.horizontal_wrapped(|ui| {
            for (op, label) in [
                (BooleanOp::Union, "Union"),
                (BooleanOp::Difference, "A − B"),
                (BooleanOp::Intersection, "Intersection"),
            ] {
                if ui
                    .add_enabled(
                        !self.authoring.drafting.operand.is_empty(),
                        egui::Button::new(i18n::tr(ui_lang, label)),
                    )
                    .clicked()
                {
                    self.edit(Command::Boolean {
                        a: panel.id.clone(),
                        b: self.authoring.drafting.operand.clone(),
                        op,
                        keep_tool: self.authoring.drafting.keep_tool,
                    });
                }
            }
        });
    }
    pub(super) fn finish_internal_line(&mut self) {
        self.finish_internal_line_closed(false);
    }
    pub(super) fn finish_internal_line_closed(&mut self, mut closed: bool) {
        let Some(id) = self.authoring.drafting.line_panel.clone() else {
            self.authoring.error =
                Some(i18n::tr_ui("Select a panel before using Internal line").into());
            return;
        };
        let Some(i) = self.project.template.panels.iter().position(|p| p.id == id) else {
            self.authoring.error = Some(i18n::tr_ui(
                "The target panel no longer exists; select a piece and activate Internal line again",
            ).into());
            return;
        };
        let origin = authoring::layout(&self.project.template, i);
        let angle = self.project.template.panels[i].layout_rotation_degrees;
        let mut pts: Vec<DVec2> = Vec::with_capacity(self.authoring.draft.len());
        let mut tangents: Vec<DVec2> = Vec::with_capacity(self.authoring.draft.len());
        for (idx, p) in self.authoring.draft.iter().enumerate() {
            let local = authoring::rotate_2d(*p - origin, -angle);
            let tangent = self
                .authoring
                .tangents
                .get(idx)
                .copied()
                .map_or(DVec2::ZERO, |t| authoring::rotate_2d(t, -angle));
            if pts.last().is_some_and(|prev| local.distance(*prev) < 1e-9) {
                continue;
            }
            pts.push(local);
            tangents.push(tangent);
        }
        if !closed && pts.len() >= 4 && pts[0].distance(*pts.last().unwrap()) < 1e-6 {
            pts.pop();
            tangents.pop();
            closed = true;
        } else if !closed && pts.len() == 3 && pts[0].distance(pts[2]) < 1e-6 {
            pts.pop();
            tangents.pop();
        }
        let command = if closed {
            Command::InternalPolygon {
                panel: id,
                points: pts,
                tangents,
            }
        } else {
            Command::InternalLine {
                panel: id,
                points: pts,
                tangents,
            }
        };
        if self.edit(command) {
            let panel = self.authoring.selected.clone().unwrap();
            let line = self
                .project
                .template
                .panels
                .iter()
                .find(|p| p.id == panel)
                .unwrap()
                .polygon
                .as_ref()
                .unwrap()
                .lines
                .last()
                .unwrap()
                .id
                .clone();
            self.set_authoring_tool(Tool::Edit, false);
            select_created_internal_line(&mut self.authoring, panel, line);
            self.status = if closed {
                "Internal shape created · Cut as a hole or sew in the inspector"
            } else {
                "Internal line created · Sew to a boundary or add a ruffle in the inspector"
            }
            .into();
        }
    }
    /// Slash and spread along the selected straight internal line, with the inspector's angle
    /// and side, as one undo step.
    pub(super) fn slash_spread_selected_line(&mut self) -> bool {
        let ui_lang = self.prefs.language;
        let Some((panel, line)) = self
            .authoring
            .edge
            .as_ref()
            .and_then(|e| Some((e.panel.clone(), e.edge.clone()?)))
        else {
            self.status = i18n::tr(ui_lang, "Select a straight internal line first").into();
            return false;
        };
        let d = &self.authoring.drafting;
        let command = Command::SlashSpread {
            panel,
            line,
            degrees: d.spread_degrees,
            side: d.spread_side,
        };
        if self.edit(command) {
            self.authoring.edge = None;
            self.status = super::authoring_ui::status_with_archived_notice(
                "Wedge opened along the line",
                self.authoring.last_dropped_archived_seams,
            );
            return true;
        }
        false
    }

    /// Make the selected closed internal shape its piece's outline, as one undo step.
    pub(super) fn replace_outline_with_selected_shape(&mut self) -> bool {
        let ui_lang = self.prefs.language;
        let Some((panel, line)) = self
            .authoring
            .edge
            .as_ref()
            .and_then(|e| Some((e.panel.clone(), e.edge.clone()?)))
        else {
            self.status = i18n::tr(ui_lang, "Select a closed internal shape first").into();
            return false;
        };
        if self.edit(Command::ReplaceOutline { panel, line }) {
            self.authoring.edge = None;
            self.status = super::authoring_ui::status_with_archived_notice(
                "Outline replaced by the shape",
                self.authoring.last_dropped_archived_seams,
            );
            return true;
        }
        false
    }

    /// Cut and sew along the selected internal line, as one undo step.
    pub(super) fn cut_and_sew_selected_line(&mut self) -> bool {
        let ui_lang = self.prefs.language;
        let Some((panel, line)) = self
            .authoring
            .edge
            .as_ref()
            .and_then(|e| Some((e.panel.clone(), e.edge.clone()?)))
        else {
            self.status = i18n::tr(ui_lang, "Select a straight internal line first").into();
            return false;
        };
        if self.edit(Command::CutAndSew { panel, line }) {
            self.authoring.edge = None;
            self.status = super::authoring_ui::status_with_archived_notice(
                "Cut in two and sewn along the cut",
                self.authoring.last_dropped_archived_seams,
            );
            return true;
        }
        false
    }

    pub(super) fn internal_line_properties(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        let Some(edge) = self.authoring.edge.clone() else {
            return;
        };
        let Some(name) = edge.edge.clone() else {
            return;
        };
        let Some(line) = self
            .project
            .template
            .panels
            .iter()
            .find(|p| p.id == edge.panel)
            .and_then(|p| p.polygon.as_ref())
            .and_then(|p| p.lines.iter().find(|l| l.id == name))
            .cloned()
        else {
            return;
        };
        ui.strong(i18n::trf!("Internal line · {name}", name = name));
        let length: f64 = line
            .samples()
            .unwrap_or_default()
            .windows(2)
            .map(|p| p[0].distance(p[1]))
            .sum();
        ui.small(i18n::trf!(
            "{:.1} mm · sew in 2D / 3D · draggable points and tangents",
            length * 1000.
        ));
        if line.closed
            && ui
                .button(i18n::tr(ui_lang, "Cut out as hole"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Remove the cloth inside this closed shape",
                ))
                .clicked()
            && self.edit(Command::ConvertToHole {
                panel: edge.panel.clone(),
                line: name.clone(),
            })
        {
            self.authoring.edge = None;
            self.status = super::authoring_ui::status_with_archived_notice(
                "Hole cut · fill it back in from the piece inspector",
                self.authoring.last_dropped_archived_seams,
            );
            return;
        }
        if line.closed && line.points.len() >= 3 {
            let id = egui::Id::new(("open_shape_segment", &edge.panel, &name));
            let segments = line.points.len();
            let mut at: usize = ui.data_mut(|d| *d.get_temp_mut_or(id, 1));
            at = at.clamp(1, segments);
            let mut open = false;
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Open at segment"), |ui| {
                ui.add(egui::DragValue::new(&mut at).range(1..=segments));
                open = ui
                    .small_button(i18n::tr(ui_lang, "Open"))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Remove this segment of the shape, leaving it an open line",
                    ))
                    .clicked();
            });
            ui.data_mut(|d| d.insert_temp(id, at));
            if open
                && self.edit(Command::TrimLine {
                    panel: edge.panel.clone(),
                    line: name.clone(),
                    segment: at - 1,
                })
            {
                return;
            }
        }
        if line.closed
            && ui
                .button(i18n::tr(ui_lang, "Make this the outline"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Replace the piece's outline with this shape; what lies inside keeps its place",
                ))
                .clicked()
        {
            self.replace_outline_with_selected_shape();
            return;
        }
        if line.closed
            && ui
                .button(i18n::tr(ui_lang, "Clone as piece"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "A new piece of the same fabric with this outline, next to this one",
                ))
                .clicked()
            && let Some(origin) = self.clone_origin(&edge.panel, &name)
        {
            if self.edit(Command::CloneShapeAsPanel {
                panel: edge.panel.clone(),
                line: name.clone(),
                origin,
            }) {
                // Show the new piece rather than the shape it was copied from.
                self.authoring.edge = None;
                self.status =
                    i18n::tr(ui_lang, "Shape cloned as a piece of the same fabric").into();
            }
            return;
        }
        let straight = !line.closed
            && line.points.len() == 2
            && line.tangents.iter().all(|t| t.length() < 1e-12);
        if straight
            && ui
                .button(i18n::tr(ui_lang, "Cut and sew along this line"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Split the piece in two along this line, carried on to the outline, and sew \
                     the halves together; seams crossing the cut are split, not lost",
                ))
                .clicked()
        {
            self.cut_and_sew_selected_line();
            return;
        }
        if straight {
            let d = &mut self.authoring.drafting;
            let mut open = false;
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Slash and spread"), |ui| {
                ui.add(
                    egui::DragValue::new(&mut d.spread_degrees)
                        .range(0.1..=90.)
                        .fixed_decimals(1)
                        .suffix("°"),
                );
                for (label, side) in [
                    ("Left", SpreadSide::Left),
                    ("Right", SpreadSide::Right),
                    ("Both", SpreadSide::Both),
                ] {
                    ui.selectable_value(&mut d.spread_side, side, i18n::tr(ui_lang, label));
                }
                open = ui
                    .button(i18n::tr(ui_lang, "Open"))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Slash the piece along this line and turn the chosen part about where the \
                         line leaves the outline past its end, opening a wedge at its start",
                    ))
                    .clicked();
            });
            if open && self.slash_spread_selected_line() {
                return;
            }
        }
        if !line.closed {
            let mut command = None;
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Extend to outline"), |ui| {
                for (label, at_start) in [("Start", true), ("End", false)] {
                    if ui
                        .small_button(i18n::tr(ui_lang, label))
                        .on_hover_text(i18n::tr(
                            ui_lang,
                            "Carry this end on straight up to the outline or the nearest line",
                        ))
                        .clicked()
                    {
                        command = Some(Command::ExtendLine {
                            panel: edge.panel.clone(),
                            line: name.clone(),
                            at_start,
                        });
                    }
                }
            });
            if line.points.len() >= 3 {
                let id = egui::Id::new(("split_line_at", &edge.panel, &name));
                let mut at: usize = ui.data_mut(|d| *d.get_temp_mut_or(id, 1));
                at = at.clamp(1, line.points.len() - 2);
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Split at point"), |ui| {
                    ui.add(egui::DragValue::new(&mut at).range(1..=line.points.len() - 2));
                    if ui
                        .small_button(i18n::tr(ui_lang, "Split"))
                        .on_hover_text(i18n::tr(ui_lang, "Cut the line in two at this point"))
                        .clicked()
                    {
                        command = Some(Command::SplitLine {
                            panel: edge.panel.clone(),
                            line: name.clone(),
                            point: at,
                        });
                    }
                });
                ui.data_mut(|d| d.insert_temp(id, at));
                let id = egui::Id::new(("trim_line_segment", &edge.panel, &name));
                let segments = line.points.len() - 1;
                let mut at: usize = ui.data_mut(|d| *d.get_temp_mut_or(id, 1));
                at = at.clamp(1, segments);
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Trim segment"), |ui| {
                    ui.add(egui::DragValue::new(&mut at).range(1..=segments));
                    if ui
                        .small_button(i18n::tr(ui_lang, "Cut away"))
                        .on_hover_text(i18n::tr(
                            ui_lang,
                            "Remove this segment of the line; the parts on either side stay",
                        ))
                        .clicked()
                    {
                        command = Some(Command::TrimLine {
                            panel: edge.panel.clone(),
                            line: name.clone(),
                            segment: at - 1,
                        });
                    }
                });
                ui.data_mut(|d| d.insert_temp(id, at));
            }
            if let Some(command) = command {
                self.edit(command);
                return;
            }
        }
        self.line_group_controls(ui, &edge.panel, &name);
        self.line_spring_controls(ui, &edge.panel, &name);
        self.line_fold_controls(ui, &edge.panel, &name);
        if !line.closed {
            self.internal_line_offsets(ui, &edge.panel, &name);
        }
        if ui
            .small_button(i18n::tr(ui_lang, "Smooth tangents"))
            .clicked()
        {
            let mut poly = self
                .project
                .template
                .panels
                .iter()
                .find(|p| p.id == edge.panel)
                .unwrap()
                .polygon
                .clone()
                .unwrap();
            let l = poly.lines.iter_mut().find(|l| l.id == name).unwrap();
            for k in 0..l.points.len() {
                l.tangents[k] = (l.points[(k + 1).min(l.points.len() - 1)]
                    - l.points[k.saturating_sub(1)])
                    / 6.;
            }
            self.edit(Command::Shape {
                panel: edge.panel.clone(),
                polygon: poly,
            });
        }
        let d = &mut self.authoring.drafting;
        super::workspace::prop_row(ui, i18n::tr(ui_lang, "Ruffle width"), |ui| {
            ui.add(
                egui::DragValue::new(&mut d.width_mm)
                    .range(5. ..=1000.)
                    .suffix(" mm"),
            );
        });
        super::workspace::slim(
            ui,
            egui::Slider::new(&mut d.ratio, 1. ..=4.).text(i18n::tr(ui_lang, "Length ×")),
        );
        if ui
            .button(i18n::tr(ui_lang, "Create and sew a ruffle"))
            .clicked()
        {
            let command = Command::Ruffle {
                panel: edge.panel.clone(),
                line: name.clone(),
                width: d.width_mm * 0.001,
                ratio: d.ratio,
            };
            if self.edit(command) {
                self.authoring.edge = None;
                self.set_authoring_tool(Tool::Place, false);
                self.status =
                    "Ruffle created with ease · adjust its 3D placement before simulation".into();
            }
        }
        ui.small(i18n::tr(
            ui_lang,
            "A ratio > 1 adds ease. Adjust the initial placement, especially along a curve.",
        ));
        if ui.small_button(i18n::tr(ui_lang, "Delete line")).clicked() {
            self.edit(Command::RemoveLine {
                panel: edge.panel,
                line: name,
            });
        }
        ui.separator();
    }
    pub(super) fn online_patterns(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        ui.menu_button(i18n::tr(ui_lang, "Free patterns · Web"), |ui| {
            ui.label(i18n::tr(ui_lang, "FreeSewing · parametric patterns"));
            for (label,url) in [("Teagan · T-shirt","https://freesewing.eu/designs/teagan/"),("Titan · trouser block","https://freesewing.eu/designs/titan/"),("Jett · bomber","https://freesewing.eu/designs/jett/")] {
                ui.hyperlink_to(i18n::tr(ui_lang, label),url);
            }
            ui.separator();
            ui.small(i18n::tr(ui_lang, "Open the website to generate a pattern from your measurements. FreeSewing / SVG import is planned; these links do not add pieces to the scene."));
            ui.hyperlink_to(i18n::tr(ui_lang, "FreeSewing terms of use"),"https://freesewing.eu/docs/about/faq/commercial-use/");
        });
    }
}

impl Atelier {
    /// 2D Pattern › Trace: the selected closed internal shape traced as a new piece of the
    /// same fabric, next to its piece.
    pub(super) fn trace_selected_shape(&mut self) -> Result<(), String> {
        let (panel, line) = self
            .selected_internal_line()
            .ok_or("Select a closed internal shape on the board first")?;
        let closed = self
            .project
            .template
            .panels
            .iter()
            .find(|p| p.id == panel)
            .and_then(|p| p.polygon.as_ref())
            .and_then(|poly| poly.lines.iter().find(|l| l.id == line))
            .is_some_and(|l| l.closed);
        if !closed {
            return Err("Trace makes a piece from a closed internal shape; select one".into());
        }
        let origin = self
            .clone_origin(&panel, &line)
            .ok_or("There is no room for the traced piece")?;
        if !self.edit(Command::CloneShapeAsPanel {
            panel,
            line,
            origin,
        }) {
            return Err(self.status.clone());
        }
        self.authoring.edge = None;
        self.status = "Shape traced as a new piece of the same fabric".into();
        Ok(())
    }

    /// 2D Pattern › Edit › Cut and extend: the selected open internal line prolonged from the
    /// end nearer the outline until it reaches it, and a point added to the outline there, so
    /// the piece can later be cut or sewn at that point — in a single atomic transaction.
    pub(super) fn cut_and_extend_selected(&mut self) -> Result<(), String> {
        let (panel, line) = self
            .selected_internal_line()
            .ok_or("Select an open internal line on the board first")?;
        let polygon = self
            .project
            .template
            .panels
            .iter()
            .find(|p| p.id == panel)
            .and_then(|p| p.polygon.clone())
            .ok_or("The piece has no outline")?;
        let (at_start, edge, at_m) = resolve_cut_and_extend_target(&polygon, &line)?;
        if !self.edit(Command::CutAndExtend {
            panel,
            line,
            at_start,
            edge: edge.clone(),
            at_m,
        }) {
            return Err(self.status.clone());
        }
        self.status = super::authoring_ui::status_with_archived_notice(
            format!("Line prolonged to {edge}, with a new point there"),
            self.authoring.last_dropped_archived_seams,
        );
        Ok(())
    }
}

/// Choose the end of internal line `line` that reaches an obstacle soonest and resolve the outer
/// outline segment `(at_start, edge, at_m)` it meets, refusing ends that stop on another internal
/// line or hole rim (`> 2 mm` from `polygon.edges`).
pub(super) fn resolve_cut_and_extend_target(
    polygon: &fashioncraft::garment::polygon::PolygonPattern,
    line: &str,
) -> Result<(bool, String, f64), String> {
    use fashioncraft::garment::lines2d;
    let current = |at_start: bool| {
        let l = polygon.lines.iter().find(|l| l.id == line)?;
        if at_start {
            l.points.first().copied()
        } else {
            l.points.last().copied()
        }
    };
    let reach = |at_start: bool| {
        let to = lines2d::extended_end(polygon, line, at_start).ok()?;
        Some((to.distance(current(at_start)?), to, at_start))
    };
    let (_, end, at_start) = [reach(true), reach(false)]
        .into_iter()
        .flatten()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .ok_or("Neither end of this line can be prolonged")?;
    // The outline segment the prolonged end meets, and how far along it.
    let mut nearest: Option<(f64, String, f64)> = None;
    for edge in &polygon.edges {
        let Ok(path) = lines2d::path(polygon, edge) else {
            continue;
        };
        let mut along = 0.;
        for w in path.points.windows(2) {
            let d = w[1] - w[0];
            let length = d.length();
            if length < 1e-12 {
                continue;
            }
            let t = ((end - w[0]).dot(d) / (length * length)).clamp(0., 1.);
            let distance = (w[0] + d * t).distance(end);
            if nearest.as_ref().is_none_or(|n| distance < n.0) {
                nearest = Some((distance, edge.clone(), along + t * length));
            }
            along += length;
        }
    }
    let (distance, edge, at_m) = nearest.ok_or("The piece has no outline")?;
    if distance > 0.002 {
        return Err(
            "This line reaches another internal line, not the outline; use Extend line to outline"
                .into(),
        );
    }
    Ok((at_start, edge, at_m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fashioncraft::{
        authoring::History,
        garment::{
            domain::{Hole, InternalLine},
            presets::{self, GarmentKind},
        },
    };

    fn concave_top_panel() -> fashioncraft::garment::GarmentTemplate {
        let mut t = authoring::apply(
            &presets::basic(GarmentKind::Tshirt, 0),
            Command::Polygon {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.40, 0.0),
                    DVec2::new(0.40, 0.30),
                    DVec2::new(0.0, 0.30),
                ],
                tangents: vec![DVec2::ZERO; 4],
                meshing: MeshingSettings {
                    target_edge_m: 0.025,
                    ..Default::default()
                },
                fabric: "woven-reference".into(),
                replace: true,
            },
        )
        .unwrap()
        .template;
        let poly = t.panels[0].polygon.as_mut().unwrap();
        poly.edges = vec!["e_y0".into(), "e_xw".into(), "e_yh".into(), "e_x0".into()];
        poly.curves.insert(
            "e_y0".into(),
            [DVec2::new(0.13, 0.00024), DVec2::new(0.27, 0.00024)],
        );
        t
    }

    #[test]
    fn drafting_cut_and_extend_target_chooses_nearer_concave_end_and_single_history_entry() {
        let mut t = concave_top_panel();
        let panel_id = t.panels[0].id.clone();
        t.panels[0]
            .polygon
            .as_mut()
            .unwrap()
            .lines
            .push(InternalLine {
                id: "L_asym".into(),
                points: vec![DVec2::new(0.20, 0.03), DVec2::new(0.20, 0.22)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
        let before_bytes = serde_json::to_vec(&t).unwrap();
        let poly = t.panels[0].polygon.as_ref().unwrap();
        let expected_at_m = authoring::edge_length(poly, "e_y0").unwrap() * 0.5;
        let (at_start, edge, at_m) = resolve_cut_and_extend_target(poly, "L_asym").unwrap();
        assert!(at_start);
        assert_eq!(edge, "e_y0");
        assert!((at_m - expected_at_m).abs() < 1e-12);

        let mut history = History::default();
        let cmd = Command::CutAndExtend {
            panel: panel_id,
            line: "L_asym".into(),
            at_start,
            edge,
            at_m,
        };
        history.record_named(t.clone(), cmd.name());
        let edit = authoring::apply(&t, cmd).unwrap();
        assert_eq!(history.done().collect::<Vec<_>>(), vec!["Cut and extend"]);
        let undone = history.restore(&edit.template, false).unwrap();
        assert_eq!(serde_json::to_vec(&undone.template).unwrap(), before_bytes);
    }

    #[test]
    fn drafting_cut_and_extend_target_refuses_internal_line_and_hole_rim_obstacles() {
        // (i) Boxed between two horizontal internal lines > 2 mm from the outline.
        let mut t_box = concave_top_panel();
        let panel_id = t_box.panels[0].id.clone();
        {
            let poly = t_box.panels[0].polygon.as_mut().unwrap();
            poly.curves.clear();
            poly.lines.push(InternalLine {
                id: "bar_top".into(),
                points: vec![DVec2::new(0.05, 0.04), DVec2::new(0.35, 0.04)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            poly.lines.push(InternalLine {
                id: "bar_bot".into(),
                points: vec![DVec2::new(0.05, 0.26), DVec2::new(0.35, 0.26)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            poly.lines.push(InternalLine {
                id: "L_boxed".into(),
                points: vec![DVec2::new(0.20, 0.08), DVec2::new(0.20, 0.22)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
        }
        let err =
            resolve_cut_and_extend_target(t_box.panels[0].polygon.as_ref().unwrap(), "L_boxed")
                .unwrap_err();
        assert_eq!(
            err,
            "This line reaches another internal line, not the outline; use Extend line to outline"
        );
        assert!(
            authoring::apply(
                &t_box,
                Command::CutAndExtend {
                    panel: panel_id.clone(),
                    line: "L_boxed".into(),
                    at_start: true,
                    edge: "e_y0".into(),
                    at_m: 0.20,
                }
            )
            .is_err()
        );

        // (ii) Nearer end stops on a clockwise Hole rim > 2 mm from outer edges.
        let mut t_hole = concave_top_panel();
        {
            let poly = t_hole.panels[0].polygon.as_mut().unwrap();
            poly.curves.clear();
            poly.holes.push(Hole {
                points: vec![
                    DVec2::new(0.14, 0.05),
                    DVec2::new(0.14, 0.12),
                    DVec2::new(0.26, 0.12),
                    DVec2::new(0.26, 0.05),
                ],
                edges: vec!["h_l".into(), "h_b".into(), "h_r".into(), "h_t".into()],
            });
            poly.lines.push(InternalLine {
                id: "L_hole_hit".into(),
                points: vec![DVec2::new(0.20, 0.14), DVec2::new(0.20, 0.24)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
        }
        let err =
            resolve_cut_and_extend_target(t_hole.panels[0].polygon.as_ref().unwrap(), "L_hole_hit")
                .unwrap_err();
        assert_eq!(
            err,
            "This line reaches another internal line, not the outline; use Extend line to outline"
        );
        assert!(
            authoring::apply(
                &t_hole,
                Command::CutAndExtend {
                    panel: panel_id,
                    line: "L_hole_hit".into(),
                    at_start: true,
                    edge: "e_y0".into(),
                    at_m: 0.20,
                }
            )
            .is_err()
        );
    }

    #[test]
    fn drafting_cut_and_extend_toward_existing_corner_succeeds() {
        let mut t = concave_top_panel();
        let panel_id = t.panels[0].id.clone();
        {
            let poly = t.panels[0].polygon.as_mut().unwrap();
            let c0 = poly.points[0];
            poly.lines.push(InternalLine {
                id: "L_corner".into(),
                points: vec![c0 + DVec2::new(0.04, 0.04), c0 + DVec2::new(0.14, 0.14)],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
        }
        let poly = t.panels[0].polygon.as_ref().unwrap();
        let (at_start, edge, at_m) = resolve_cut_and_extend_target(poly, "L_corner").unwrap();
        let applied = authoring::apply(
            &t,
            Command::CutAndExtend {
                panel: panel_id,
                line: "L_corner".into(),
                at_start,
                edge,
                at_m,
            },
        )
        .expect("CutAndExtend toward an existing corner must succeed cleanly");
        let after = applied.template.panels[0].polygon.as_ref().unwrap();
        assert_eq!(after.edges.len(), poly.edges.len());
        let l = after.lines.iter().find(|l| l.id == "L_corner").unwrap();
        assert_eq!(l.points[0], after.points[0]);
    }
}
