//! Shared sewing draft for 2D/3D: ranges and ordered sides remain material references.
use super::{authoring_ui::Tool, board::same_edge, *};
use fashioncraft::{
    authoring::Command,
    garment::seam::{BoundaryCurve, BoundaryRef, audit},
};

/// An explicit snapshot, independent of the editable sewing draft. Generation
/// invalidation is conservative: even placement/tool changes can make it stale.
#[derive(Default)]
pub(super) struct SewingAuditUi {
    generation: Option<u64>,
    result: Option<Result<audit::SewingAudit, String>>,
    /// Open the audit section on the next frame (Sewing › Check sewing length).
    reveal: bool,
}

/// A seam whose two sides differ by more than this, in metres, is reported as uneven.
const UNEVEN_M: f64 = 0.001;

#[derive(Debug, PartialEq)]
enum AuditAction {
    Refresh,
    Inspect(String),
}

impl SewingAuditUi {
    fn refresh(&mut self, template: &fashioncraft::garment::GarmentTemplate, generation: u64) {
        // Replace a previous successful report even when compilation fails.
        self.result = Some(audit::report(template));
        self.generation = Some(generation);
    }

    fn is_current(&self, generation: u64) -> bool {
        self.result.is_some() && self.generation == Some(generation)
    }

    fn show(
        &self,
        ui: &mut egui::Ui,
        generation: u64,
        panels: &[fashioncraft::garment::template::Panel],
    ) -> Option<AuditAction> {
        let lang = i18n::ui_language(ui.ctx());
        let t = |text| i18n::tr(lang, text);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let warning = ui.visuals().warn_fg_color;
        let error_color = ui.visuals().error_fg_color;
        let mut action = None;
        let refresh = ui.button(t(if self.result.is_some() {
            "Refresh audit"
        } else {
            "Run audit"
        }));
        #[cfg(test)]
        super::authoring_smoke::widget_harness::named(ui, &refresh, "audit.refresh");
        if refresh.clicked() {
            action = Some(AuditAction::Refresh);
        }
        ui.small(t(
            "Material rest lengths · not draped gaps or simulation stress.",
        ));
        let Some(result) = &self.result else {
            ui.small(t("Check authored sewing without changing the garment."));
            return action;
        };
        let current = self.is_current(generation);
        if !current {
            ui.colored_label(warning, t("Out of date — refresh before inspecting seams."));
        }
        let report = match result {
            Ok(report) => report,
            Err(error) => {
                ui.colored_label(error_color, format!("{}: {error}", t("Audit unavailable")));
                return action;
            }
        };
        ui.label(format!(
            "{} {} · {} {}",
            report.seams.len(),
            t("seams"),
            report.junctions.len(),
            t("shared material endpoints")
        ));
        ui.colored_label(
            if !current {
                warning
            } else if report.valid {
                if ui.visuals().dark_mode {
                    Color32::LIGHT_GREEN
                } else {
                    Color32::from_rgb(20, 110, 55)
                }
            } else {
                error_color
            },
            t(if report.valid {
                "Snapshot: no authored-sewing errors"
            } else {
                "Snapshot: authored-sewing errors"
            }),
        );
        ui.small(t(
            "Positive B − A means extra material on side B. Easing may be intentional.",
        ));
        egui::ScrollArea::vertical().id_salt("sewing_audit_rows").max_height(300.).show(ui, |ui| {
            for seam in &report.seams {
                ui.push_id(seam.seam_index, |ui| {
                    let mismatch = seam.difference_m.map_or_else(|| t("unresolved").into(), |d| format!("{:+.2} mm", d * 1000.));
                    let display_seam = i18n::seam_display_name(lang, &seam.seam_id);
                    let _header = egui::CollapsingHeader::new(super::workspace::section(format!("{display_seam} · B − A {mismatch}"))).show(ui, |ui| {
                        if let Some([a, b]) = seam.lengths_m {
                            ui.label(format!("A {:.2} mm · B {:.2} mm", a * 1000., b * 1000.));
                        }
                        ui.label(format!("{}: {}", t("Easing"), t(if seam.allow_ease { "allowed" } else { "not allowed" })));
                        ui.label(format!("{}: {}", t("B direction"), t(if seam.reverse_b { "reversed" } else { "forward" })));
                        for error in &seam.errors {
                            ui.colored_label(error_color, &error.message);
                        }
                        for (side, segments) in [("A", &seam.a), ("B", &seam.b)] {
                            for segment in segments {
                                let raw_panel = panels
                                    .iter()
                                    .find(|p| p.id == segment.panel_id)
                                    .map_or(segment.panel_id.as_str(), |p| p.name.as_str());
                                let piece = i18n::piece_display_name(lang, raw_panel);
                                let boundary = segment.edge.as_deref().map_or_else(
                                    || segment.rectangle_side.map_or_else(|| i18n::tr_ui("unresolved boundary").into(), |side| format!("{side:?}")),
                                    |edge| i18n::boundary_display_name(lang, edge),
                                );
                                ui.label(format!("{side}: {piece} / {boundary}"));
                                for error in &segment.errors {
                                    ui.colored_label(error_color, &error.message);
                                }
                            }
                        }
                        for (i, interval) in seam.intervals.iter().enumerate() {
                            ui.label(format!("{} {}: A {:.2} / B {:.2} mm · B − A {:+.2} mm{}", t("Interval"), i + 1,
                                interval.lengths_m[0] * 1000., interval.lengths_m[1] * 1000., interval.difference_m * 1000.,
                                if interval.requires_easing { format!(" · {}", t("easing required")) } else { String::new() }));
                        }
                        // Duplicate IDs cannot navigate unambiguously through the existing editor.
                        let unique = report.seams.iter().filter(|s| s.seam_id == seam.seam_id).count() == 1;
                        let inspect = ui.add_enabled(current && unique, egui::Button::new(t("Inspect seam")))
                            .on_hover_text(t("Open the existing sewing draft. The document changes only on Apply."))
                            .on_disabled_hover_text(t(if current { "Several seams share this id: rename one first" } else { "Refresh the audit first" }));
                        #[cfg(test)]
                        super::authoring_smoke::widget_harness::named(ui, &inspect, format!("audit.seam.{}.inspect", seam.seam_id));
                        if inspect.clicked() {
                            action = Some(AuditAction::Inspect(seam.seam_id.clone()));
                        }
                    });
                    #[cfg(test)]
                    super::authoring_smoke::widget_harness::named(ui, &_header.header_response, format!("audit.seam.{}.toggle", seam.seam_id));
                });
            }
        });
        action
    }
}

#[derive(Default)]
pub(super) struct SewingDraft {
    pub card: Option<egui::Pos2>,
    pub chain_mode: bool,
    pub sides: [Vec<BoundaryRef>; 2],
    pub active: usize,
    pub editing: Option<String>,
    pub partial: bool,
    pub start: Option<(BoundaryRef, f64)>,
}
impl SewingDraft {
    fn from_spec(seam: &fashioncraft::garment::seam::SeamSpec) -> Self {
        Self {
            chain_mode: !seam.a_tail.is_empty() || !seam.b_tail.is_empty(),
            sides: [
                seam.side(false).cloned().collect(),
                seam.side(true).cloned().collect(),
            ],
            editing: Some(seam.id.clone()),
            ..Default::default()
        }
    }
}
/// Use the same relative tolerance as the seam compiler. Display rounding must
/// not suggest that two edges can sew without easing when compilation rejects it.
fn needs_easing(lengths: [f64; 2]) -> bool {
    (lengths[0] - lengths[1]).abs() > 1e-8 * lengths[0].max(lengths[1])
}

/// The primary action deliberately includes consent to unequal-length sewing.
/// Return whether that consent was given; unrelated clicks do not change it.
fn sewing_primary_action(ui: &mut egui::Ui, editing: bool, easing_needed: bool) -> Option<bool> {
    let lang = i18n::ui_language(ui.ctx());
    let label = i18n::tr(
        lang,
        match (editing, easing_needed) {
            (false, false) => "Sew these edges",
            (false, true) => "Sew with easing",
            (true, false) => "Apply seam changes",
            (true, true) => "Apply with easing",
        },
    );
    let button = ui.add_sized(
        [ui.available_width(), 34.],
        egui::Button::new(egui::RichText::new(i18n::tr_ui(label)).strong())
            .fill(super::workspace::accent(ui.visuals())),
    );
    super::demo::mark(ui.ctx(), "sew.confirm", button.rect);
    button.clicked().then_some(easing_needed)
}

/// Consumes `Enter` in pair mode, or `Cmd+Enter` / `Ctrl+Enter` in M:N chain mode.
fn consume_commit_seam_key(chain_mode: bool, ctx: &egui::Context) -> bool {
    if chain_mode {
        ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter)
        })
    } else {
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
    }
}

impl Atelier {
    pub(super) fn sewing_audit_controls(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        let reveal = std::mem::take(&mut self.authoring.sewing_audit.reveal);
        let action = egui::CollapsingHeader::new(super::workspace::section(i18n::tr(
            ui_lang,
            "Sewing audit",
        )))
        .open(reveal.then_some(true))
        .show(ui, |ui| {
            self.authoring
                .sewing_audit
                .show(ui, self.generation, &self.project.template.panels)
        })
        .body_returned
        .flatten();
        match action {
            Some(AuditAction::Refresh) => self
                .authoring
                .sewing_audit
                .refresh(&self.project.template, self.generation),
            Some(AuditAction::Inspect(id)) => self.begin_seam_edit(&id),
            None => {}
        }
    }
    /// Sewing › Check sewing length: audit every seam, open the report in the inspector and
    /// sum up the uneven ones in the status bar.
    pub(super) fn check_sewing_lengths(&mut self) -> Result<(), String> {
        if self.project.template.seams.is_empty() {
            return Err("The garment has no seams to check".into());
        }
        let audit = &mut self.authoring.sewing_audit;
        audit.refresh(&self.project.template, self.generation);
        audit.reveal = true;
        self.prefs.workspace.show_inspector();
        self.inspector_tab = super::chrome::InspectorTab::Piece;
        let report = match &self.authoring.sewing_audit.result {
            Some(Ok(report)) => report,
            Some(Err(error)) => return Err(format!("Sewing audit unavailable: {error}")),
            None => return Ok(()),
        };
        let ui_lang = self.prefs.language;
        let uneven: Vec<String> = report
            .seams
            .iter()
            .filter(|s| s.difference_m.is_some_and(|d| d.abs() > UNEVEN_M))
            .map(|s| {
                format!(
                    "{} {:+.1} mm",
                    i18n::seam_display_name(ui_lang, &s.seam_id),
                    s.difference_m.unwrap_or_default() * 1000.
                )
            })
            .collect();
        let broken = report.seams.iter().filter(|s| !s.errors.is_empty()).count();
        let total = report.seams.len();
        self.status = match (uneven.len(), broken) {
            (0, 0) => format!("All {total} seams match within 1 mm"),
            (0, b) => format!("{b} of {total} seams could not be measured · see the audit"),
            (n, _) => format!(
                "{n} of {total} seams differ by more than 1 mm: {}",
                uneven.join(", ")
            ),
        };
        Ok(())
    }
    /// A deliberate third click confirms the visible pair. Widget clicks and
    /// endpoint drags keep their own ownership; no underlying edge is selected.
    pub(super) fn sewing_canvas_confirm(&mut self, response: &egui::Response) -> bool {
        if self.authoring.tool == Tool::Sew
            && self.sewing_sides().iter().all(|s| !s.is_empty())
            && (!self.authoring.sewing.chain_mode || response.ctx.input(|i| i.modifiers.command))
            && response.clicked()
        {
            self.commit_seam();
            return true;
        }
        false
    }
    pub(super) fn sewing_context(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !matches!(self.authoring.tool, Tool::Edit | Tool::Sew)
            || self.quick.blocked
            || self.authoring.radial.blocked
            || self.authoring.selection.board_menu_blocked
        {
            return;
        }
        let sides = self.sewing_sides();
        let drafting = self.authoring.tool == Tool::Sew
            && (sides.iter().any(|s| !s.is_empty()) || self.authoring.sewing.start.is_some());
        let ready = drafting && sides.iter().all(|s| !s.is_empty());
        let seams = self.edge_seams();
        let at = if drafting {
            self.authoring.sewing.card
        } else {
            self.authoring.selection.seam_card
        };
        let Some(at) = at.filter(|_| drafting || !seams.is_empty()) else {
            return;
        };
        // Keep the card inside a canvas. Covering the inspector makes its
        // range/chain controls impossible to click near the board's right edge.
        let bounds = [
            self.authoring.selection.board_rect,
            self.authoring.selection.garment_rect,
        ]
        .into_iter()
        .flatten()
        .find(|r| r.contains(at))
        .unwrap_or_else(|| ctx.content_rect())
        .intersect(ctx.content_rect());
        let x = if at.x + 306. <= bounds.right() {
            at.x + 22.
        } else {
            at.x - 306.
        };
        let at = if ready {
            egui::pos2(
                x.clamp(bounds.left(), (bounds.right() - 306.).max(bounds.left())),
                (at.y + 18.).clamp(bounds.top(), (bounds.bottom() - 330.).max(bounds.top())),
            )
        } else {
            // Only a hint while the next edge is picked: in the view's corner, not beside the
            // pointer, where it would cover the pieces the next click is for.
            bounds.left_top() + egui::vec2(8., 8.)
        };
        egui::Window::new(i18n::tr(ui_lang, "Sewing at cursor"))
            .id(egui::Id::new("sewing-context"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_pos(at)
            .default_width(280.)
            .max_width(280.)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if ready {
                    let lengths = sides
                        .each_ref()
                        .map(|s| self.sewing_curve(s, false).map_or(0., |c| c.length * 1000.));
                    ui.strong(if self.authoring.sewing.editing.is_some() {
                        i18n::tr(ui_lang, "EDIT SEAM")
                    } else {
                        i18n::tr(ui_lang, "3 · CONFIRM SEAM")
                    });
                    for (side, refs) in sides.iter().enumerate() {
                        let details = format!(
                            "{}: {}",
                            if side == 0 { "A" } else { "B" },
                            refs.iter()
                                .map(|r| {
                                    let raw_panel = self
                                        .project
                                        .template
                                        .panels
                                        .iter()
                                        .find(|p| p.id == r.panel)
                                        .map_or(r.panel.as_str(), |p| p.name.as_str());
                                    let piece = i18n::piece_display_name(ui_lang, raw_panel);
                                    let edge = r.edge.as_deref().map_or_else(
                                        || i18n::tr(ui_lang, "boundary").to_owned(),
                                        |e| i18n::boundary_display_name(ui_lang, e),
                                    );
                                    format!("{piece} / {edge}")
                                })
                                .collect::<Vec<_>>()
                                .join(" + ")
                        );
                        ui.add(egui::Label::new(egui::RichText::new(&details).small()).truncate())
                            .on_hover_text(details);
                    }
                    ui.label(format!("A {:.1} mm  ↔  B {:.1} mm", lengths[0], lengths[1]));
                    ui.small(i18n::trf!(
                        "Difference {:.1} mm",
                        (lengths[0] - lengths[1]).abs()
                    ));
                    ui.separator();
                    let flip = ui.checkbox(&mut self.authoring.reverse, i18n::tr(ui_lang, "Swap seam ends · F"));
                    self.smoke_target_ui(ui, "cursor_flip", flip.rect);
                    let ease = ui.checkbox(&mut self.authoring.ease, i18n::tr(ui_lang, "Allow different lengths · E"));
                    self.smoke_target_ui(ui, "cursor_ease", ease.rect);
                    if flip.changed() || ease.changed() {
                        self.authoring.error = None;
                    }
                    if let Some(error) = &self.authoring.error {
                        ui.colored_label(Color32::from_rgb(225, 120, 75), error);
                    }
                    let easing_needed = needs_easing(lengths) && !self.authoring.ease;
                    if easing_needed {
                        ui.colored_label(Color32::from_rgb(225, 155, 65),
                            i18n::tr(ui_lang, "Different lengths: easing gathers the longer side. It does not soften the fabric."));
                    }
                    if let Some(allow_ease) = sewing_primary_action(
                        ui, self.authoring.sewing.editing.is_some(), easing_needed,
                    ) {
                        self.authoring.ease |= allow_ease;
                        self.commit_seam();
                    }
                    if self.authoring.sewing.chain_mode {
                        ui.small(super::keymap::shown(i18n::tr(
                            ui_lang,
                            "Keep adding edges, or Cmd+Enter to apply",
                        )));
                    } else if !easing_needed {
                        ui.small(i18n::tr(ui_lang, "Or click either canvas / press Enter to sew"));
                    }
                    ui.small(i18n::tr(ui_lang, "F / Shift+wheel: flip direction · Esc: cancel"));
                    if ui.small_button(i18n::tr(ui_lang, "Cancel · Esc")).clicked() {
                        self.authoring.ends.clear();
                        self.authoring.sewing = Default::default();
                    }
                } else if drafting {
                    ui.strong(if self.authoring.sewing.partial && self.authoring.sewing.start.is_some() {
                        i18n::tr(ui_lang, "PICK THE END OF THIS RANGE")
                    } else if self.authoring.sewing.chain_mode {
                        i18n::tr(ui_lang, "BUILD THE TWO SEAM SIDES")
                    } else {
                        i18n::tr(ui_lang, "2 · CLICK THE SECOND EDGE")
                    });
                    ui.label(i18n::tr(ui_lang, "Choose a boundary in either the 2D or 3D view."));
                    if !self.authoring.sewing.chain_mode && self.authoring.sewing.start.is_none() {
                        ui.small(i18n::tr(ui_lang, "The highlighted edge is side A. The next edge becomes side B."));
                    }
                    if self.authoring.sewing.chain_mode {
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.authoring.sewing.active, 0, i18n::tr(ui_lang, "Add to A"));
                            ui.selectable_value(&mut self.authoring.sewing.active, 1, i18n::tr(ui_lang, "Add to B"));
                        });
                    }
                    if ui.small_button(i18n::tr(ui_lang, "Cancel · Esc")).clicked() {
                        self.authoring.ends.clear();
                        self.authoring.sewing = Default::default();
                    }
                } else {
                    ui.strong(i18n::tr(ui_lang, "SELECTED SEAM"));
                    for id in seams {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(
                                    self.authoring.selection.seam.as_ref() == Some(&id),
                                    &id,
                                )
                                .clicked()
                            {
                                self.authoring.selection.seam = Some(id.clone());
                            }
                            if ui.small_button(i18n::tr(ui_lang, "Edit")).clicked() {
                                self.begin_seam_edit(&id);
                                self.authoring.sewing.card = Some(at);
                            }
                            let delete = ui.small_button(i18n::tr(ui_lang, "Delete"));
                            self.smoke_target_ui(ui, "cursor_delete_seam", delete.rect);
                            if delete.clicked() {
                                self.remove_seam(id);
                            }
                        });
                    }
                    if let Some(edge) = self.authoring.edge.clone()
                        && ui.small_button(i18n::tr(ui_lang, "+ Add layer")).clicked()
                    {
                        self.begin_add_seam_layer(edge, at);
                    }
                    ui.small(super::keymap::shown(i18n::tr(
                        ui_lang,
                        "Del removes the selected seam · Cmd+Z restores it",
                    )));
                }
            });
    }
    pub(super) fn sewing_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F)) {
            self.authoring.reverse = !self.authoring.reverse;
            self.authoring.error = None;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::E)) {
            self.authoring.ease = !self.authoring.ease;
            self.authoring.error = None;
        }
        let commit = consume_commit_seam_key(self.authoring.sewing.chain_mode, ctx);
        if commit {
            self.commit_seam();
        }
    }

    pub(super) fn sewing_wheel(&mut self, response: &egui::Response) {
        if self.authoring.tool != Tool::Sew || !response.hovered() {
            return;
        }
        let flipped = response.ctx.input_mut(|i| {
            let mut count = 0;
            i.events.retain(|e| {
                if matches!(e, egui::Event::MouseWheel { modifiers, delta, .. } if modifiers.shift && delta.length_sq() > 0.) {
                    count += 1; false
                } else { true }
            });
            if count > 0 { i.smooth_scroll_delta = Vec2::ZERO; }
            count % 2 == 1
        });
        if flipped {
            self.authoring.reverse = !self.authoring.reverse;
            self.authoring.error = None;
        }
    }

    /// The sewing tool's step, lengths and options, in the floating capsule of one view (the
    /// 2D board when it is on screen, else the 3D view) instead of rows that pushed both views
    /// down. `garment` says which view is asking.
    pub(super) fn sewing_strip(&mut self, ui: &mut egui::Ui, garment: bool) {
        let ui_lang = self.prefs.language;
        if self.authoring.tool != Tool::Sew {
            return;
        }
        let host_3d = self.prefs.workspace.mode == super::layout::ViewMode::Garment;
        if garment != host_3d {
            return;
        }
        let sides = self.sewing_sides();
        let lengths = sides
            .each_ref()
            .map(|s| self.sewing_curve(s, false).map_or(0., |c| c.length * 1000.));
        let ready = sides.iter().all(|s| !s.is_empty());
        {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.;
                let step = if ready {
                    i18n::tr(ui_lang, "3 · Confirm seam")
                } else if sides.iter().any(|s| !s.is_empty()) {
                    i18n::tr(ui_lang, "2 · Pick second edge")
                } else {
                    i18n::tr(ui_lang, "1 · Pick first edge")
                };
                ui.label(egui::RichText::new(step).strong()).on_hover_text(i18n::tr(
                    ui_lang,
                    "F / Shift+wheel: direction · E: easing · Q: quick actions",
                ));
                ui.label(
                    egui::RichText::new(format!("A {:.1} · B {:.1} mm", lengths[0], lengths[1]))
                        .weak(),
                );
                if self.authoring.sewing.chain_mode {
                    ui.selectable_value(
                        &mut self.authoring.sewing.active,
                        0,
                        i18n::tr(ui_lang, "Add to A"),
                    );
                    ui.selectable_value(
                        &mut self.authoring.sewing.active,
                        1,
                        i18n::tr(ui_lang, "Add to B"),
                    );
                }
                let flip = ui
                    .selectable_label(self.authoring.reverse, i18n::tr(ui_lang, "Flip · F"))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Reverse side B · F or Shift + wheel over either canvas",
                    ));
                self.smoke_target_ui(ui, "quick_flip", flip.rect);
                if flip.clicked() {
                    self.authoring.reverse = !self.authoring.reverse;
                    self.authoring.error = None;
                }
                let ease = ui
                    .selectable_label(self.authoring.ease, i18n::tr(ui_lang, "Ease · E"))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Explicitly allow unequal lengths. This changes correspondence, not the fabric's elasticity.",
                    ));
                self.smoke_target_ui(ui, "quick_ease", ease.rect);
                if ease.clicked() {
                    self.authoring.ease = !self.authoring.ease;
                    self.authoring.error = None;
                }
                let label = if self.authoring.sewing.editing.is_some() {
                    i18n::tr(ui_lang, "Apply")
                } else {
                    i18n::tr(ui_lang, "Sew")
                };
                let mut button = egui::Button::new(if ready {
                    egui::RichText::new(label).strong().color(if ui.visuals().dark_mode {
                        Color32::from_rgb(0x1b, 0x1b, 0x1f)
                    } else {
                        Color32::WHITE
                    })
                } else {
                    egui::RichText::new(label)
                });
                if ready {
                    button = button.fill(super::workspace::accent(ui.visuals()));
                }
                if ui
                    .add_enabled(ready, button)
                    .on_hover_text(super::keymap::shown(i18n::tr(
                        ui_lang,
                        "Enter commits a pair · Cmd+Enter commits a chain",
                    )))
                    .clicked()
                {
                    self.commit_seam();
                }
            });
            if ready && needs_easing(lengths) && !self.authoring.ease {
                ui.label(
                    egui::RichText::new(i18n::tr(
                        ui_lang,
                        "Different lengths · click Sew with easing beside the cursor, or press E",
                    ))
                    .small()
                    .color(Color32::from_rgb(0xe8, 0x9a, 0x4a)),
                );
            }
        }
    }
    /// Closest point in screen space, converted back to normalized rest arclength.
    /// In Free sewing (`partial`), clicks within [`super::board::SNAP_POINT_PX`] (10 px) of an
    /// internal-shape corner or contour endpoint snap to that exact corner.
    pub(super) fn boundary_parameter(
        &self,
        edge: &BoundaryRef,
        rect: egui::Rect,
        pointer: egui::Pos2,
        in_3d: bool,
    ) -> f64 {
        let snap_corners = self.authoring.tool == Tool::Sew
            && self.authoring.sewing.partial
            && self.authoring.board.snap_pattern;
        self.boundary_parameter_with_snap(edge, rect, pointer, in_3d, snap_corners)
    }

    pub(super) fn boundary_parameter_with_snap(
        &self,
        edge: &BoundaryRef,
        rect: egui::Rect,
        pointer: egui::Pos2,
        in_3d: bool,
        snap_corners: bool,
    ) -> f64 {
        let Some(i) = self
            .scene
            .garment
            .panels
            .iter()
            .position(|p| p.id == edge.panel)
        else {
            return 0.;
        };
        let panel = &self.scene.garment.panels[i];
        let ids = if let Some(name) = &edge.edge {
            panel.boundaries.get(name).cloned().unwrap_or_default()
        } else {
            self.project.template.panels[i].boundary_vertices(edge.side, panel.vertices.start)
        };
        let matrix = self.camera.matrix(rect.width() / rect.height());
        let project = |id: usize| {
            if in_3d {
                super::gizmo::project_matrix(matrix, rect, self.scene.state.x[id])
            } else {
                Some(self.authoring.board.screen(
                    rect,
                    self.board_origin(i)
                        + fashioncraft::authoring::rotate_2d(
                            self.scene.garment.mesh.uv[id],
                            self.board_angle(i),
                        ),
                ))
            }
        };
        let perspective_w = |id: usize| {
            if in_3d {
                Some((matrix * self.scene.state.x[id].as_vec3().extend(1.)).w)
            } else {
                None
            }
        };
        boundary_parameter_for(
            &self.project.template.panels[i],
            edge,
            &ids,
            &self.scene.garment.mesh.uv,
            pointer,
            project,
            perspective_w,
            snap_corners.then_some(super::board::SNAP_POINT_PX),
        )
    }

    /// True if `pointer` on the 2D board lies within [`super::board::SNAP_POINT_PX`] of any
    /// corner of `edge` (respecting piece and internal-line locks).
    pub(super) fn pointer_near_boundary_corner_2d(
        &self,
        edge: &BoundaryRef,
        rect: egui::Rect,
        pointer: egui::Pos2,
    ) -> bool {
        if !self.authoring.board.snap_pattern || self.board_locked(&edge.panel) {
            return false;
        }
        let Some(i) = self
            .scene
            .garment
            .panels
            .iter()
            .position(|p| p.id == edge.panel)
        else {
            return false;
        };
        let panel = &self.project.template.panels[i];
        if self.project.template.internal_lines_locked
            && let Some(name) = edge.edge.as_deref()
            && panel
                .polygon
                .as_ref()
                .is_some_and(|poly| poly.lines.iter().any(|l| l.id == name))
        {
            return false;
        }
        let compiled = &self.scene.garment.panels[i];
        let ids = if let Some(name) = &edge.edge {
            compiled.boundaries.get(name).cloned().unwrap_or_default()
        } else {
            panel.boundary_vertices(edge.side, compiled.vertices.start)
        };
        let origin = self.board_origin(i);
        let angle = self.board_angle(i);
        boundary_corners(panel, edge, &ids, &self.scene.garment.mesh.uv)
            .into_iter()
            .any(|(vertex_id, _)| {
                let pos = self.authoring.board.screen(
                    rect,
                    origin
                        + fashioncraft::authoring::rotate_2d(
                            self.scene.garment.mesh.uv[vertex_id],
                            angle,
                        ),
                );
                pos.distance(pointer) <= super::board::SNAP_POINT_PX
            })
    }
    pub(super) fn paint_sewing_ranges(&mut self, ui: &egui::Ui, rect: egui::Rect, in_3d: bool) {
        let painter = ui.painter().with_clip_rect(rect);
        let mut sides = self.sewing_sides();
        let draft = sides.iter().enumerate().flat_map(|(s, rs)| {
            rs.iter().enumerate().map(move |(i, r)| {
                (
                    r.clone(),
                    Color32::from_rgb(248, 117, 188),
                    Some((s, i)),
                    true,
                )
            })
        });
        let stored = self.project.template.seams.iter().flat_map(|s| {
            s.references().map(|r| {
                (
                    r.clone(),
                    super::seam_links::seam_color(
                        &self.project.template.seams,
                        &s.id,
                        !in_3d && self.prefs.pattern_display.paper,
                    ),
                    None,
                    self.authoring.selection.seam.as_ref() == Some(&s.id),
                )
            })
        });
        let ranges: Vec<_> = stored.chain(draft).collect();
        let mut updated = false;
        for (r, color, handle, selected) in ranges {
            if in_3d && !self.panel_shown_3d(&r.panel) {
                continue;
            }
            let Some(curve) = self.display_boundary(&r, false) else {
                continue;
            };
            let i = self
                .scene
                .garment
                .panels
                .iter()
                .position(|p| p.id == r.panel)
                .unwrap();
            let matrix = self.camera.matrix(rect.width() / rect.height());
            let screen = |t| {
                let weights = curve.point(t);
                if in_3d {
                    let p: glam::DVec3 = weights
                        .iter()
                        .map(|(v, w)| self.scene.state.x[*v] * *w)
                        .sum();
                    let (origin, dir) = self
                        .camera
                        .ray(super::gizmo::project_matrix(matrix, rect, p)?, rect);
                    if self
                        .scene
                        .collider
                        .occludes_ray(origin, dir, p.distance(origin) - 0.0001)
                    {
                        return None;
                    }
                    super::gizmo::project_matrix(matrix, rect, p)
                } else {
                    let uv: glam::DVec2 = weights
                        .iter()
                        .map(|(v, w)| self.scene.garment.mesh.uv[*v] * *w)
                        .sum();
                    Some(self.authoring.board.screen(
                        rect,
                        self.board_origin(i)
                            + fashioncraft::authoring::rotate_2d(uv, self.board_angle(i)),
                    ))
                }
            };
            let points: Vec<_> = (0..=32).map(|k| screen(k as f64 / 32.)).collect();
            // On the 3D garment stored seams stay quiet: only the chosen one shows, as a fine
            // dashed accent line, and all of them thinly while sewing. The board keeps the
            // coloured seam lines a pattern maker reads at a glance.
            let quiet_3d = in_3d && handle.is_none();
            if quiet_3d && !selected && self.authoring.tool != Tool::Sew {
                continue;
            }
            if quiet_3d && selected {
                let accent = super::workspace::accent(ui.visuals());
                for pair in points.windows(2) {
                    if let [Some(a), Some(b)] = pair {
                        painter.extend(egui::Shape::dashed_line(
                            &[*a, *b],
                            Stroke::new(1.8, accent),
                            4.,
                            3.,
                        ));
                    }
                }
                continue;
            }
            for pair in points.windows(2) {
                if let [Some(a), Some(b)] = pair {
                    if quiet_3d {
                        painter.line_segment([*a, *b], Stroke::new(1.2, color));
                        continue;
                    }
                    if selected {
                        painter.line_segment([*a, *b], Stroke::new(6., Color32::WHITE));
                    }
                    painter.line_segment([*a, *b], Stroke::new(3., color));
                }
            }
            for end in 0..2 {
                let Some(pos) = screen(end as f64) else {
                    continue;
                };
                if quiet_3d {
                    continue;
                }
                painter.circle_filled(pos, if handle.is_some() { 5. } else { 3. }, color);
                if let Some((side, index)) = handle {
                    let label = format!(
                        "{}{}.{}",
                        if side == 0 { "A" } else { "B" },
                        index + 1,
                        if side == 1 && self.authoring.reverse {
                            1 - end
                        } else {
                            end
                        }
                    );
                    painter.text(
                        pos + Vec2::new(7., -7.),
                        egui::Align2::LEFT_BOTTOM,
                        label,
                        egui::FontId::proportional(12.),
                        color,
                    );
                    if !self.authoring.radial.blocked
                        && self.authoring.tool == Tool::Sew
                        && rect.contains(pos)
                    {
                        let response = ui.interact(
                            egui::Rect::from_center_size(pos, Vec2::splat(14.)).intersect(rect),
                            ui.id().with(("sew-end", side, index, end)),
                            egui::Sense::drag(),
                        );
                        if response.dragged()
                            && let Some(pointer) = response.interact_pointer_pos()
                        {
                            let t = self.boundary_parameter_with_snap(
                                &r,
                                rect,
                                pointer,
                                in_3d,
                                self.authoring.board.snap_pattern,
                            );
                            let physical_end = if r.reversed { 1 - end } else { end };
                            let range = &mut sides[side][index].range;
                            if physical_end == 0 {
                                range[0] = t.min(range[1] - 1e-6).max(0.);
                            } else {
                                range[1] = t.max(range[0] + 1e-6).min(1.);
                            }
                            updated = true;
                        }
                    }
                }
            }
        }
        if updated {
            if self.authoring.sewing.chain_mode {
                self.authoring.sewing.sides = sides;
            } else {
                self.authoring.ends = sides.into_iter().flatten().collect();
            }
        }
    }
    pub(super) fn sewing_sides(&self) -> [Vec<BoundaryRef>; 2] {
        sewing_sides_in(&self.authoring)
    }
    pub(super) fn sewing_curve(
        &self,
        refs: &[BoundaryRef],
        reverse: bool,
    ) -> Option<BoundaryCurve> {
        sewing_curve_in(&self.project.template, &self.scene.garment, refs, reverse)
    }
    pub(super) fn begin_add_seam_layer(&mut self, edge: BoundaryRef, at: egui::Pos2) {
        self.set_authoring_tool(Tool::Sew, false);
        self.cancel_preview();
        start_add_seam_layer(&mut self.authoring, edge, at);
    }
    pub(super) fn pick_sewing_boundary(
        &mut self,
        edge: BoundaryRef,
        t: f64,
        pointer: egui::Pos2,
        shift_held: bool,
    ) {
        let cancel_preview = pick_sewing_boundary_in(
            &self.project.template,
            &self.scene.garment,
            &self.scene.state.x,
            &mut self.authoring,
            &mut self.status,
            self.prefs.language,
            edge,
            t,
            pointer,
            shift_held,
        );
        if cancel_preview {
            self.cancel_preview();
        }
    }
    /// Sewing › Auto sewing: sew the unsewn segments that pair up on the pieces as they are
    /// laid around the body; openings the body passes through stay open.
    pub(super) fn auto_sew(&mut self) -> Result<(), String> {
        let no_body = fashioncraft::avatar::SurfaceMesh {
            vertices: vec![],
            triangles: vec![],
        };
        let found = fashioncraft::garment::auto_sew::auto_sew(
            &self.project.template,
            &self.scene.garment,
            &self.scene.state.x,
            if self.project.avatar_removed {
                &no_body
            } else {
                &self.scene.collider.surface
            },
        );
        if found.is_empty() {
            return Err(
                "Nothing to sew: no unsewn segments of equal length face each other around the body (lay the pieces around it first)"
                    .into(),
            );
        }
        let added: Vec<String> = found
            .iter()
            .map(|seam| {
                format!(
                    "{} ↔ {}",
                    seam.a.edge.clone().unwrap_or_default(),
                    seam.b.edge.clone().unwrap_or_default()
                )
            })
            .collect();
        let seams = found
            .into_iter()
            .map(|seam| {
                let ease = (seam.lengths_m[0] - seam.lengths_m[1]).abs() > 1e-6;
                (seam.a, seam.b, seam.reverse, ease)
            })
            .collect();
        if !self.edit(Command::SewMany { seams }) {
            return Err(self.status.clone());
        }
        self.status = format!(
            "Auto sewing: {} added ({}) · openings the body passes through stay open",
            super::garment_display::counted(added.len(), "seam", "seams"),
            added.join(", ")
        );
        Ok(())
    }
    pub(super) fn begin_seam_edit(&mut self, id: &str) {
        let Some(s) = self
            .project
            .template
            .seams
            .iter()
            .find(|s| s.id == id)
            .cloned()
        else {
            return;
        };
        self.set_authoring_tool(Tool::Sew, false);
        self.authoring.reverse = s.reverse_b;
        self.authoring.ease = s.allow_ease;
        self.authoring.ends = vec![s.a.clone(), s.b.clone()];
        self.authoring.sewing = SewingDraft::from_spec(&s);
        self.prefs.workspace.show_inspector();
    }
    /// Open the Sew tool in one of its modes: several segments per side (`chain`, the M:N
    /// sewing) and/or two clicks per segment for a part of it (`partial`, the free sewing).
    pub(super) fn sewing_mode(&mut self, chain: bool, partial: bool) -> Result<(), String> {
        self.set_authoring_tool(Tool::Sew, false);
        let sewing = &self.authoring.sewing;
        if chain != sewing.chain_mode {
            let sides = self.sewing_sides();
            if chain {
                self.authoring.sewing.sides = sides;
            } else if sides.iter().any(|s| s.len() > 1) {
                return Err("Remove extra segments before switching to single-edge sewing".into());
            } else {
                self.authoring.ends = sides.into_iter().flatten().collect();
            }
            self.authoring.sewing.chain_mode = chain;
        }
        if partial != self.authoring.sewing.partial {
            self.authoring.sewing.partial = partial;
            self.authoring.sewing.start = None;
        }
        Ok(())
    }

    /// Whether the Sew tool is open in this mode, for the Sewing menu's highlight.
    pub(super) fn in_sewing_mode(&self, chain: bool, partial: bool) -> bool {
        self.authoring.tool == Tool::Sew
            && self.authoring.sewing.chain_mode == chain
            && self.authoring.sewing.partial == partial
    }

    pub(super) fn sewing_controls(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        super::workspace::group_title(ui, i18n::tr(ui_lang, "Sewing"));
        if let Some(id) = &self.authoring.sewing.editing {
            ui.label(i18n::trf!("Editing {id} · apply to commit"));
        }
        let mut chain = self.authoring.sewing.chain_mode;
        let chain_button = ui.checkbox(&mut chain, i18n::tr(ui_lang, "Multiple edges per side"));
        self.smoke_target_ui(ui, "sew_chain", chain_button.rect);
        if chain_button.changed() {
            let sides = self.sewing_sides();
            if chain {
                self.authoring.sewing.sides = sides;
            } else if sides.iter().any(|s| s.len() > 1) {
                self.status = i18n::tr(
                    ui_lang,
                    "Remove extra segments before switching to single-edge sewing",
                )
                .into();
                chain = true;
            } else {
                self.authoring.ends = sides.into_iter().flatten().collect();
            }
            self.authoring.sewing.chain_mode = chain;
        }
        if ui
            .checkbox(
                &mut self.authoring.sewing.partial,
                i18n::tr(ui_lang, "Pick partial range (two clicks)"),
            )
            .changed()
        {
            self.authoring.sewing.start = None;
        }
        if chain {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.authoring.sewing.active,
                    0,
                    i18n::tr(ui_lang, "Add to A"),
                );
                let button = ui.selectable_value(
                    &mut self.authoring.sewing.active,
                    1,
                    i18n::tr(ui_lang, "Add to B"),
                );
                self.smoke_target_ui(ui, "sew_side_b", button.rect);
            });
            ui.small(i18n::tr(
                ui_lang,
                "Click edges in sewing order. Enter switches A/B. Reverse changes one segment.",
            ));
        } else {
            ui.small(i18n::tr(
                ui_lang,
                "Select A then B in either view. Ranges use rest length, in mm.",
            ));
        }
        let mut sides = self.sewing_sides();
        for (side, refs) in sides.iter_mut().enumerate() {
            let mut remove = None;
            let mut move_up = None;
            for (i, r) in refs.iter_mut().enumerate() {
                ui.push_id((side, i), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{}{} · {} / {}",
                            if side == 0 { "A" } else { "B" },
                            i + 1,
                            r.panel,
                            r.edge.as_deref().unwrap_or(i18n::tr_ui("edge"))
                        ));
                        if chain
                            && i > 0
                            && ui
                                .small_button(i18n::tr(ui_lang, "Up"))
                                .on_hover_text(i18n::tr(ui_lang, "Move earlier in the chain"))
                                .clicked()
                        {
                            move_up = Some(i);
                        }
                        if ui
                            .small_button("×")
                            .on_hover_text(i18n::tr(ui_lang, "Remove this segment from the draft"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                    let mut full = r.clone();
                    full.range = [0., 1.];
                    if let Some(c) = self.display_boundary(&full, false) {
                        let length = c.length * 1000.;
                        let mut mm = r.range.map(|t| t * length);
                        super::workspace::prop_row(ui, i18n::tr(ui_lang, "From"), |ui| {
                            ui.add(
                                egui::DragValue::new(&mut mm[0])
                                    .range(0. ..=length)
                                    .speed(0.5)
                                    .suffix(" mm"),
                            );
                            ui.label(i18n::tr(ui_lang, "To"));
                            let to = ui.add(
                                egui::DragValue::new(&mut mm[1])
                                    .range(0. ..=length)
                                    .speed(0.5)
                                    .suffix(" mm"),
                            );
                            self.smoke_target_ui(ui, &format!("sew_to_{side}_{i}"), to.rect);
                        });
                        if mm[1] > mm[0] + 1e-5 {
                            r.range = mm.map(|m| m / length);
                        }
                        ui.horizontal(|ui| {
                            let mut selected = (r.range[1] - r.range[0]) * length;
                            ui.label(i18n::tr(ui_lang, "Length"));
                            if ui
                                .add(
                                    egui::DragValue::new(&mut selected)
                                        .range(0.01..=(length * (1. - r.range[0])))
                                        .speed(0.5)
                                        .suffix(" mm"),
                                )
                                .changed()
                            {
                                r.range[1] = r.range[0] + selected / length;
                            }
                            ui.checkbox(&mut r.reversed, i18n::tr(ui_lang, "Reverse"));
                        });
                    }
                });
            }
            if let Some(i) = remove {
                refs.remove(i);
            } else if let Some(i) = move_up {
                refs.swap(i, i - 1);
            }
        }
        let lengths = sides
            .each_ref()
            .map(|s| self.sewing_curve(s, false).map_or(0., |c| c.length));
        ui.label(format!(
            "A {:.1} mm / B {:.1} mm",
            lengths[0] * 1000.,
            lengths[1] * 1000.
        ));
        ui.checkbox(
            &mut self.authoring.reverse,
            i18n::tr(ui_lang, "Reverse the entire B side"),
        );
        let easing = ui.checkbox(
            &mut self.authoring.ease,
            i18n::tr(ui_lang, "Allow easing (different lengths)"),
        );
        self.smoke_target_ui(ui, "sew_easing", easing.rect);
        if needs_easing(lengths) && !self.authoring.ease {
            ui.colored_label(
                Color32::GOLD,
                i18n::tr(
                    ui_lang,
                    "Lengths differ. Adjust the ranges or explicitly allow easing.",
                ),
            );
        }
        let ready = sides.iter().all(|s| !s.is_empty());
        if chain {
            self.authoring.sewing.sides = sides;
        } else {
            self.authoring.ends = sides.into_iter().flatten().collect();
        }
        ui.horizontal(|ui| {
            let button = ui.add_enabled(
                ready,
                egui::Button::new(if self.authoring.sewing.editing.is_some() {
                    i18n::tr(ui_lang, "Apply seam")
                } else {
                    i18n::tr(ui_lang, "Commit the seam")
                }),
            );
            self.smoke_target_ui(ui, "sew", button.rect);
            if button.clicked() {
                self.commit_seam();
            }
            if ui.button(i18n::tr(ui_lang, "Cancel draft")).clicked() {
                self.authoring.ends.clear();
                self.authoring.sewing = Default::default();
            }
        });
        ui.separator();
    }
    pub(super) fn commit_seam(&mut self) -> bool {
        let ui_lang = self.prefs.language;
        let Some(command) = build_commit_seam_command(
            &self.project.template,
            &self.scene.garment,
            &mut self.authoring,
            ui_lang,
        ) else {
            return false;
        };
        if self.edit(command) {
            finish_commit_seam_in(&mut self.authoring, &mut self.status, ui_lang);
            true
        } else {
            false
        }
    }
}

pub(super) fn is_closed_internal_line_in(
    template: &fashioncraft::garment::GarmentTemplate,
    edge: &BoundaryRef,
) -> bool {
    let Some(name) = edge.edge.as_deref() else {
        return false;
    };
    template
        .panels
        .iter()
        .find(|p| p.id == edge.panel)
        .and_then(|p| p.polygon.as_ref())
        .and_then(|poly| poly.lines.iter().find(|l| l.id == name))
        .is_some_and(|line| line.closed)
}

pub(super) fn sewing_sides_in(authoring: &AuthoringUi) -> [Vec<BoundaryRef>; 2] {
    if authoring.sewing.chain_mode {
        authoring.sewing.sides.clone()
    } else {
        [
            authoring.ends.first().cloned().into_iter().collect(),
            authoring.ends.get(1).cloned().into_iter().collect(),
        ]
    }
}

pub(super) fn sewing_curve_in(
    template: &fashioncraft::garment::GarmentTemplate,
    garment: &fashioncraft::garment::CompiledGarment,
    refs: &[BoundaryRef],
    reverse: bool,
) -> Option<BoundaryCurve> {
    BoundaryCurve::concatenate(
        refs.iter()
            .map(|r| super::seam_links::display_boundary_in(template, garment, r, false))
            .collect::<Option<Vec<_>>>()?,
        reverse,
    )
    .ok()
}

pub(super) fn natural_direction_in(
    template: &fashioncraft::garment::GarmentTemplate,
    garment: &fashioncraft::garment::CompiledGarment,
    x: &[glam::DVec3],
    authoring: &AuthoringUi,
) -> bool {
    if let [ta, tb] = authoring.ends_t[..]
        && (ta - 0.5).abs() > 0.2
        && (tb - 0.5).abs() > 0.2
    {
        return (ta < 0.5) != (tb < 0.5);
    }
    let [a, b] = sewing_sides_in(authoring);
    let (Some(ca), Some(cb)) = (
        sewing_curve_in(template, garment, &a, false),
        sewing_curve_in(template, garment, &b, false),
    ) else {
        return authoring.reverse;
    };
    let at = |c: &fashioncraft::garment::seam::BoundaryCurve, t: f64| -> glam::DVec3 {
        c.point(t)
            .iter()
            .filter_map(|(v, w)| x.get(*v).map(|p| *p * *w))
            .sum()
    };
    let (a0, a1, b0, b1) = (at(&ca, 0.), at(&ca, 1.), at(&cb, 0.), at(&cb, 1.));
    a0.distance(b1) + a1.distance(b0) < a0.distance(b0) + a1.distance(b1)
}

pub(super) fn start_add_seam_layer(authoring: &mut AuthoringUi, edge: BoundaryRef, at: egui::Pos2) {
    authoring.begin_tool_switch(Tool::Sew, false);
    authoring.clear_3d_modal_tools();
    authoring.tool = Tool::Sew;
    authoring.ends.clear();
    authoring.ends_t.clear();
    authoring.sewing = Default::default();
    authoring.selection.seam = None;
    authoring.selection.seam_card = None;
    authoring.selection.board_menu = None;
    authoring.reverse = false;
    authoring.ease = false;
    authoring.error = None;
    authoring.sewing.card = Some(at);
    super::board::select_boundary_in(authoring, edge);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn pick_sewing_boundary_in(
    template: &fashioncraft::garment::GarmentTemplate,
    garment: &fashioncraft::garment::CompiledGarment,
    x: &[glam::DVec3],
    authoring: &mut AuthoringUi,
    status: &mut String,
    ui_lang: i18n::Language,
    mut edge: BoundaryRef,
    t: f64,
    pointer: egui::Pos2,
    shift_held: bool,
) -> bool {
    authoring.sewing.card = Some(pointer);
    authoring.selection.seam_card = Some(pointer);
    let matches = super::board::seams_at_boundary(template, &edge, t);
    authoring.selection.seam = if matches.len() == 1 {
        Some(matches[0].clone())
    } else {
        None
    };
    if authoring.tool == Tool::Sew
        && authoring.ends.is_empty()
        && !authoring.sewing.chain_mode
        && !authoring.sewing.partial
        && !matches.is_empty()
        && !shift_held
    {
        authoring.selection.panels.clear();
        authoring.selected = Some(edge.panel.clone());
        authoring.edge = Some(edge);
        authoring.anchor = None;
        authoring.board.selection.clear();
        authoring.board.point_groups.clear();
        authoring.board.selection_panel = None;
        return true;
    }
    if authoring.tool == Tool::Sew && authoring.sewing.partial {
        if let Some((start, s)) = authoring.sewing.start.take() {
            if !same_edge(&start, &edge) {
                authoring.sewing.start = Some((edge, t));
                *status = i18n::tr(ui_lang, "Start moved to this boundary · click its end").into();
                return false;
            }
            let closed_loop = is_closed_internal_line_in(template, &edge);
            let Some((range, reversed)) = resolve_partial_range(s, t, closed_loop) else {
                *status =
                    i18n::tr(ui_lang, "Choose two different positions on the boundary").into();
                return false;
            };
            edge.range = range;
            edge.reversed = reversed;
        } else {
            authoring.sewing.start = Some((edge, t));
            *status = i18n::tr(
                ui_lang,
                "Partial sewing · click the other endpoint on this boundary",
            )
            .into();
            return false;
        }
    }
    authoring.error = None;
    super::board::select_boundary_in(authoring, edge);
    if authoring.tool == Tool::Sew {
        // A partial range already runs the way its two clicks went: keep that direction.
        if !authoring.sewing.chain_mode && !authoring.sewing.partial {
            authoring
                .ends_t
                .truncate(authoring.ends.len().saturating_sub(1));
            authoring.ends_t.push(t);
            if authoring.ends.len() == 2 {
                authoring.reverse = natural_direction_in(template, garment, x, authoring);
            }
        }
        *status = if sewing_sides_in(authoring).iter().all(|s| !s.is_empty()) {
            "Seam preview ready · click Sew beside the cursor or press Enter"
        } else {
            "First edge selected · click the second edge in either view"
        }
        .into();
    }
    true
}

pub(super) fn build_commit_seam_command(
    template: &fashioncraft::garment::GarmentTemplate,
    garment: &fashioncraft::garment::CompiledGarment,
    authoring: &mut AuthoringUi,
    ui_lang: i18n::Language,
) -> Option<Command> {
    let [a, b] = sewing_sides_in(authoring);
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let lengths = [&a, &b]
        .map(|side| sewing_curve_in(template, garment, side, false).map_or(0., |c| c.length));
    if needs_easing(lengths) && !authoring.ease {
        authoring.error = Some(
            i18n::tr(
                ui_lang,
                "These edges have different lengths. Click Sew with easing to gather the longer side, or adjust the ranges.",
            )
            .into(),
        );
        return None;
    }
    Some(Command::SewChain {
        seam: authoring.sewing.editing.clone(),
        a,
        b,
        reverse: authoring.reverse,
        ease: authoring.ease,
    })
}

pub(super) fn finish_commit_seam_in(
    authoring: &mut AuthoringUi,
    status: &mut String,
    ui_lang: i18n::Language,
) {
    authoring.ends.clear();
    authoring.ends_t.clear();
    authoring.sewing = Default::default();
    authoring.selection.seam_card = None;
    *status = i18n::tr(
        ui_lang,
        "Seam created · pick two more edges, or press Space to simulate",
    )
    .into();
}

/// Authored corner vertices along a compiled boundary `ids`, paired with their exact normalized
/// rest arclength in `0..=1`.
///
/// For an internal line or closed internal shape, every anchor in `line.points` is returned (with
/// a closed shape's first anchor at both `0.0` and `1.0`). For an outer contour edge, hole edge,
/// or legacy rectangle side, the two endpoints (`0.0` and `1.0`) are returned.
pub(super) fn boundary_corners(
    panel: &fashioncraft::garment::template::Panel,
    edge: &BoundaryRef,
    ids: &[usize],
    uv: &[glam::DVec2],
) -> Vec<(usize, f64)> {
    if ids.len() < 2 {
        return Vec::new();
    }
    let mut cum = Vec::with_capacity(ids.len());
    cum.push(0.0);
    for pair in ids.windows(2) {
        let len = uv[pair[0]].distance(uv[pair[1]]);
        cum.push(*cum.last().unwrap() + len);
    }
    let total = *cum.last().unwrap();
    if total <= 0.0 {
        return Vec::new();
    }
    if let Some(line) = edge.edge.as_deref().and_then(|name| {
        panel
            .polygon
            .as_ref()
            .and_then(|poly| poly.lines.iter().find(|l| l.id == name))
    }) {
        let mut corners = Vec::with_capacity(line.points.len() + usize::from(line.closed));
        corners.push((ids[0], 0.0));
        let search_end = if line.closed {
            ids.len().saturating_sub(1)
        } else {
            ids.len()
        };
        for anchor in line.points.iter().skip(1) {
            if let Some((idx, _)) = (1..search_end)
                .map(|k| (k, uv[ids[k]].distance(*anchor)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(_, d)| *d <= 1e-5)
            {
                corners.push((ids[idx], (cum[idx] / total).clamp(0.0, 1.0)));
            }
        }
        if line.closed {
            corners.push((ids[ids.len() - 1], 1.0));
        }
        return corners;
    }
    vec![(ids[0], 0.0), (ids[ids.len() - 1], 1.0)]
}

/// Closest point in screen space on boundary `ids`, converted back to normalized rest arclength.
/// When `snap_radius_px` is `Some(r)`, a pointer within `r` screen pixels of an authored boundary
/// corner (internal-shape anchor or contour endpoint) snaps to that exact corner's arclength.
#[allow(clippy::too_many_arguments)]
pub(super) fn boundary_parameter_for(
    panel: &fashioncraft::garment::template::Panel,
    edge: &BoundaryRef,
    ids: &[usize],
    uv: &[glam::DVec2],
    pointer: egui::Pos2,
    project: impl Fn(usize) -> Option<egui::Pos2>,
    perspective_w: impl Fn(usize) -> Option<f32>,
    snap_radius_px: Option<f32>,
) -> f64 {
    let mut total = 0.;
    let mut best = (f32::INFINITY, 0.);
    for pair in ids.windows(2) {
        let length = uv[pair[0]].distance(uv[pair[1]]);
        if let (Some(a), Some(b)) = (project(pair[0]), project(pair[1])) {
            let v = b - a;
            let mut t = ((pointer - a).dot(v) / v.length_sq().max(1e-12)).clamp(0., 1.);
            let distance = pointer.distance(a + v * t);
            if let (Some(wa), Some(wb)) = (perspective_w(pair[0]), perspective_w(pair[1])) {
                t = (t / wb) / ((1. - t) / wa + t / wb);
            }
            if distance < best.0 {
                best = (distance, total + length * f64::from(t));
            }
        }
        total += length;
    }
    let raw_t = if total > 0. {
        (best.1 / total).clamp(0., 1.)
    } else {
        0.
    };
    if let Some(radius_px) = snap_radius_px {
        let mut best_corner: Option<(f32, f64)> = None;
        for (vertex_id, corner_t) in boundary_corners(panel, edge, ids, uv) {
            let Some(pos) = project(vertex_id) else {
                continue;
            };
            let dist = pos.distance(pointer);
            if dist > radius_px {
                continue;
            }
            let replace = match best_corner {
                None => true,
                Some((best_d, best_t)) => {
                    dist < best_d - 1e-4
                        || ((dist - best_d).abs() <= 1e-4
                            && (corner_t - raw_t).abs() < (best_t - raw_t).abs())
                }
            };
            if replace {
                best_corner = Some((dist, corner_t));
            }
        }
        if let Some((_, corner_t)) = best_corner {
            return corner_t;
        }
    }
    raw_t
}

/// Pair two free-sewing clicks `(s, t)` on one boundary into `(range, reversed)`.
/// On a closed internal shape (`closed_loop`), the closing corner appears at both `0.0` and `1.0`,
/// so pairing it with another corner takes the shorter arc along the loop rather than wrapping
/// around the remaining sides.
pub(super) fn resolve_partial_range(
    mut s: f64,
    mut t: f64,
    closed_loop: bool,
) -> Option<([f64; 2], bool)> {
    if closed_loop {
        let is_closure = |u: f64| u <= 1e-9 || (1.0 - u).abs() <= 1e-9;
        match (is_closure(s), is_closure(t)) {
            (true, true) => return None,
            (true, false) => s = if (1.0 - t).abs() < t { 1.0 } else { 0.0 },
            (false, true) => t = if (1.0 - s).abs() < s { 1.0 } else { 0.0 },
            (false, false) => {}
        }
    }
    if (s - t).abs() < 1e-6 {
        return None;
    }
    Some(([s.min(t), s.max(t)], s > t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_widgets_audit_refresh_inspection_staleness_and_failure() {
        use super::super::authoring_smoke::widget_harness::Harness;
        struct Case {
            template: fashioncraft::garment::GarmentTemplate,
            audit: SewingAuditUi,
            draft: SewingDraft,
            generation: u64,
            refreshes: usize,
        }
        let mut case = Case {
            template: fashioncraft::garment::GarmentTemplate::two_panel_demo(),
            audit: Default::default(),
            draft: Default::default(),
            generation: 1,
            refreshes: 0,
        };
        // Equal total lengths with deliberately different local correspondence.
        case.template.seams[0].notches = vec![[0.25, 0.75]];
        case.template.seams[0].allow_ease = true;
        let before = serde_json::to_string(&case.template).unwrap();
        let id = case.template.seams[0].id.clone();
        let mut draw = |ui: &mut egui::Ui, c: &mut Case| match c.audit.show(
            ui,
            c.generation,
            &c.template.panels,
        ) {
            Some(AuditAction::Refresh) => {
                c.audit.refresh(&c.template, c.generation);
                c.refreshes += 1;
            }
            Some(AuditAction::Inspect(id)) => {
                let seam = c.template.seams.iter().find(|s| s.id == id).unwrap();
                c.draft = SewingDraft::from_spec(seam);
            }
            None => {}
        };
        let mut h = Harness::new(Vec2::new(650., 700.));
        h.frame(&mut case, &mut draw);
        assert_eq!(case.refreshes, 0);
        h.click("audit.refresh", &mut case, &mut draw).unwrap();
        assert_eq!(case.refreshes, 1);
        h.frame(&mut case, &mut draw);
        assert_eq!(case.refreshes, 1);
        assert!(
            case.audit.result.as_ref().unwrap().as_ref().unwrap().seams[0]
                .intervals
                .iter()
                .all(|i| i.requires_easing)
        );
        h.click(&format!("audit.seam.{id}.toggle"), &mut case, &mut draw)
            .unwrap();
        h.frame(&mut case, &mut draw);
        let inspect = format!("audit.seam.{id}.inspect");
        h.click(&inspect, &mut case, &mut draw).unwrap();
        assert_eq!(case.draft.editing.as_deref(), Some(id.as_str()));
        assert_eq!(case.draft.sides[0].len(), 1);
        assert_eq!(serde_json::to_string(&case.template).unwrap(), before);
        case.generation += 1;
        h.frame(&mut case, &mut draw);
        assert!(
            h.click(&inspect, &mut case, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        h.click("audit.refresh", &mut case, &mut draw).unwrap();
        assert!(case.audit.is_current(case.generation));
        case.template.version = u32::MAX;
        case.generation += 1;
        h.frame(&mut case, &mut draw);
        h.click("audit.refresh", &mut case, &mut draw).unwrap();
        assert!(case.audit.result.as_ref().unwrap().is_err());
        h.frame(&mut case, &mut draw);
        assert!(
            h.click(&inspect, &mut case, &mut draw)
                .unwrap_err()
                .contains("missing")
        );
    }

    #[test]
    fn sewing_audit_snapshot_preserves_document_and_replaces_success_on_error() {
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        let before = serde_json::to_string(&template).unwrap();
        let mut cache = SewingAuditUi::default();
        assert!(!cache.is_current(0));
        cache.refresh(&template, 7);
        assert!(cache.is_current(7));
        assert!(!cache.is_current(8));
        assert!(cache.result.as_ref().unwrap().as_ref().unwrap().valid);
        assert_eq!(serde_json::to_string(&template).unwrap(), before);
        template.version = u32::MAX;
        cache.refresh(&template, 8);
        assert!(cache.is_current(8));
        assert!(cache.result.as_ref().unwrap().is_err());
    }

    #[test]
    fn sewing_audit_keeps_local_easing_even_with_equal_total_lengths() {
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        template.seams[0].notches = vec![[0.25, 0.75]];
        let mut cache = SewingAuditUi::default();
        cache.refresh(&template, 1);
        let report = cache.result.as_ref().unwrap().as_ref().unwrap();
        assert!(!report.valid);
        assert_eq!(report.seams[0].difference_m, Some(0.));
        assert!(report.seams[0].intervals.iter().all(|i| i.requires_easing));
    }

    #[test]
    fn sewing_audit_button_requests_refresh_without_compiling_during_render() {
        let ctx = egui::Context::default();
        let cache = SewingAuditUi::default();
        let frame = |events| {
            let mut action = None;
            let mut at = egui::Pos2::ZERO;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(400., 500.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        at = ui.next_widget_position() + Vec2::new(30., 9.);
                        action = cache.show(ui, 1, &[]);
                    });
                },
            );
            output.textures_delta.clear();
            (action, at)
        };
        let (action, at) = frame(vec![]);
        assert_eq!(action, None);
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(
            frame(vec![egui::Event::PointerMoved(at), click(true)]).0,
            None
        );
        assert_eq!(frame(vec![click(false)]).0, Some(AuditAction::Refresh));
        assert_eq!(frame(vec![]).0, None);
        assert!(cache.result.is_none());
    }

    #[test]
    fn unequal_length_primary_action_requires_an_explicit_click() {
        let ctx = egui::Context::default();
        let mut center = egui::Pos2::ZERO;
        let mut frame = |events| {
            let mut consent = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(320., 240.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        center = ui.next_widget_position() + Vec2::new(120., 17.);
                        consent = sewing_primary_action(ui, false, true);
                    });
                },
            );
            output.textures_delta.clear();
            (consent, center)
        };
        let (initial, at) = frame(vec![]);
        assert_eq!(initial, None);
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(
            frame(vec![egui::Event::PointerMoved(at), click(true)]).0,
            None
        );
        assert_eq!(frame(vec![click(false)]).0, Some(true));
        assert_eq!(frame(vec![]).0, None);
    }

    #[test]
    fn commit_seam_key_supports_command_and_ctrl_in_chain_mode() {
        let press = |modifiers| {
            vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ]
        };

        for (chain_mode, mods, expected_commit) in [
            (false, egui::Modifiers::NONE, true),
            (false, egui::Modifiers::COMMAND, false),
            (true, egui::Modifiers::NONE, false),
            (true, egui::Modifiers::COMMAND, true),
            (true, egui::Modifiers::CTRL, true),
        ] {
            let ctx = egui::Context::default();
            let mut committed = false;
            let mut retained = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: press(mods),
                    ..Default::default()
                },
                |_| {
                    committed = consume_commit_seam_key(chain_mode, &ctx);
                    retained = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                },
            );
            output.textures_delta.clear();
            assert_eq!(
                committed, expected_commit,
                "chain={chain_mode} mods={mods:?}"
            );
            assert_eq!(retained, !expected_commit);
        }
    }

    fn pentagon_panel_template() -> (fashioncraft::garment::GarmentTemplate, Vec<glam::DVec2>) {
        use fashioncraft::garment::{
            GarmentTemplate, domain::InternalLine, polygon::PolygonPattern,
        };
        use glam::DVec2;
        let mut template = GarmentTemplate::two_panel_demo();
        template.version = 2;
        template.seams.clear();
        template.panels.truncate(1);
        template.panels[0].pins.clear();
        let center = DVec2::new(0.20, 0.20);
        let radius = 0.08;
        let pentagon: Vec<DVec2> = (0..5)
            .map(|k| {
                let angle = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (k as f64) / 5.0;
                center + DVec2::new(radius * angle.cos(), radius * angle.sin())
            })
            .collect();
        template.panels[0].polygon = Some(PolygonPattern {
            points: vec![
                DVec2::new(0.0, 0.0),
                DVec2::new(0.4, 0.0),
                DVec2::new(0.4, 0.4),
                DVec2::new(0.0, 0.4),
            ],
            edges: vec!["top".into(), "right".into(), "bottom".into(), "left".into()],
            subdivisions: 2,
            meshing: None,
            curves: Default::default(),
            holes: vec![],
            lines: vec![InternalLine {
                id: "pentagon".into(),
                points: pentagon.clone(),
                tangents: vec![DVec2::ZERO; 5],
                closed: true,
                group: None,
            }],
            target_lengths: Default::default(),
            seam_allowances: Default::default(),
            notches: Default::default(),
            corner_treatments: Default::default(),
        });
        (template, pentagon)
    }

    #[test]
    fn free_sewing_snaps_to_internal_pentagon_corners_and_exact_side_length() {
        use super::super::board::{Board, SNAP_POINT_PX};
        use fashioncraft::garment::seam::{BoundaryCurve, BoundaryRef, Side};
        use glam::DVec2;

        let (template, pentagon) = pentagon_panel_template();
        let garment = template.compile().unwrap();
        let panel = &template.panels[0];
        let compiled_panel = &garment.panels[0];
        let ids = &compiled_panel.boundaries["pentagon"];

        let mut board = Board::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800., 800.));
        board.scale = 1200.; // 3 mm = 3.6 px <= SNAP_POINT_PX (10 px)
        board.center = DVec2::new(0.20, 0.20);
        let project = |id: usize| Some(board.screen(rect, garment.mesh.uv[id]));
        let edge = BoundaryRef {
            reversed: false,
            panel: panel.id.clone(),
            side: Side::Top,
            edge: Some("pentagon".into()),
            range: [0., 1.],
        };

        // Test every consecutive side of the pentagon, including the closing side 4 -> 0 and 0 -> 4.
        for (i, j) in [(0, 1), (1, 2), (2, 3), (3, 4), (4, 0), (0, 4)] {
            let a = pentagon[i];
            let b = pentagon[j];
            let along = (b - a).normalize();
            // Click 3 mm inward along the side from each corner (3.6 px <= SNAP_POINT_PX).
            let click_a = board.screen(rect, a + along * 0.003);
            let click_b = board.screen(rect, b - along * 0.003);
            let s = boundary_parameter_for(
                panel,
                &edge,
                ids,
                &garment.mesh.uv,
                click_a,
                project,
                |_| None,
                Some(SNAP_POINT_PX),
            );
            let t = boundary_parameter_for(
                panel,
                &edge,
                ids,
                &garment.mesh.uv,
                click_b,
                project,
                |_| None,
                Some(SNAP_POINT_PX),
            );
            let (range, reversed) =
                resolve_partial_range(s, t, true).expect("distinct consecutive corners");
            let curve = BoundaryCurve::new(&garment.mesh, ids.clone(), range, reversed).unwrap();
            let start_uv: DVec2 = curve
                .point(0.)
                .iter()
                .map(|&(v, w)| garment.mesh.uv[v] * w)
                .sum();
            let end_uv: DVec2 = curve
                .point(1.)
                .iter()
                .map(|&(v, w)| garment.mesh.uv[v] * w)
                .sum();
            let expected_len = a.distance(b);
            assert!(
                start_uv.distance(a) <= 1e-9,
                "side {i}->{j}: start {start_uv} != corner {a} (err {:.3e} m)",
                start_uv.distance(a)
            );
            assert!(
                end_uv.distance(b) <= 1e-9,
                "side {i}->{j}: end {end_uv} != corner {b} (err {:.3e} m)",
                end_uv.distance(b)
            );
            assert!(
                (curve.length - expected_len).abs() <= 1e-9,
                "side {i}->{j}: sewn length {:.9} m != side length {:.9} m (err {:.3e} m)",
                curve.length,
                expected_len,
                (curve.length - expected_len).abs()
            );
        }

        // Off-axis click 2.5 mm from a corner (3.0 px <= SNAP_POINT_PX) also snaps to that corner,
        // and clicking the closing corner twice (0.0 and 1.0) is rejected as the same position.
        let off_axis = board.screen(rect, pentagon[2] + DVec2::new(0.002, -0.0015));
        let snapped_c2 = boundary_parameter_for(
            panel,
            &edge,
            ids,
            &garment.mesh.uv,
            off_axis,
            project,
            |_| None,
            Some(SNAP_POINT_PX),
        );
        assert!((snapped_c2 - 0.4).abs() <= 1e-9);
        assert_eq!(resolve_partial_range(0.0, 1.0, true), None);
        assert_eq!(resolve_partial_range(1.0, 0.0, true), None);
    }

    #[test]
    fn free_sewing_snaps_to_outer_contour_corners_and_leaves_interior_clicks_unsnapped() {
        use super::super::board::{Board, SNAP_POINT_PX};
        use fashioncraft::garment::seam::{BoundaryCurve, BoundaryRef, Side};
        use glam::DVec2;

        let (template, pentagon) = pentagon_panel_template();
        let garment = template.compile().unwrap();
        let panel = &template.panels[0];
        let compiled_panel = &garment.panels[0];

        let mut board = Board::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800., 800.));
        board.scale = 1200.;
        board.center = DVec2::new(0.20, 0.20);
        let project = |id: usize| Some(board.screen(rect, garment.mesh.uv[id]));

        // 1. Outer contour edge: clicks 3 mm from start/end corners snap to exact endpoints 0 and 1.
        let top_ids = &compiled_panel.boundaries["top"];
        let top_edge = BoundaryRef {
            reversed: false,
            panel: panel.id.clone(),
            side: Side::Top,
            edge: Some("top".into()),
            range: [0., 1.],
        };
        let s_top = boundary_parameter_for(
            panel,
            &top_edge,
            top_ids,
            &garment.mesh.uv,
            board.screen(rect, DVec2::new(0.003, 0.0)),
            project,
            |_| None,
            Some(SNAP_POINT_PX),
        );
        let t_top = boundary_parameter_for(
            panel,
            &top_edge,
            top_ids,
            &garment.mesh.uv,
            board.screen(rect, DVec2::new(0.397, 0.0)),
            project,
            |_| None,
            Some(SNAP_POINT_PX),
        );
        assert_eq!(s_top, 0.0, "click near start outer corner must snap to 0.0");
        assert_eq!(t_top, 1.0, "click near end outer corner must snap to 1.0");
        let curve =
            BoundaryCurve::new(&garment.mesh, top_ids.clone(), [s_top, t_top], false).unwrap();
        assert!((curve.length - 0.4).abs() <= 1e-9);

        // 2. Click far from corners on the pentagon (midpoint of side 1 -> 2, > SNAP_POINT_PX from
        // every corner) behaves exactly as before without snapping.
        let pent_ids = &compiled_panel.boundaries["pentagon"];
        let pent_edge = BoundaryRef {
            reversed: false,
            panel: panel.id.clone(),
            side: Side::Top,
            edge: Some("pentagon".into()),
            range: [0., 1.],
        };
        let mid_pt = pentagon[1].lerp(pentagon[2], 0.37);
        let click_mid = board.screen(rect, mid_pt);
        for corner in &pentagon {
            assert!(
                board.screen(rect, *corner).distance(click_mid) > SNAP_POINT_PX * 2.0,
                "precondition: test click must be well outside snap radius"
            );
        }
        let snapped = boundary_parameter_for(
            panel,
            &pent_edge,
            pent_ids,
            &garment.mesh.uv,
            click_mid,
            project,
            |_| None,
            Some(SNAP_POINT_PX),
        );
        let unsnapped = boundary_parameter_for(
            panel,
            &pent_edge,
            pent_ids,
            &garment.mesh.uv,
            click_mid,
            project,
            |_| None,
            None,
        );
        assert_eq!(
            snapped, unsnapped,
            "click far from corners must not snap (got {snapped} vs {unsnapped})"
        );
        let expected_t = (1.0 + 0.37) / 5.0;
        assert!(
            (snapped - expected_t).abs() < 1e-4,
            "interior click {snapped} != expected {expected_t}"
        );
    }

    // ----- Step 4 multi-layer seams hostile tests (Constructions 14, 17-19, 22) -------------

    fn a4_sewing_template(
        specs: &[(&str, f64, f64, glam::DVec3, glam::DVec3)],
    ) -> fashioncraft::garment::GarmentTemplate {
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::{
            GarmentTemplate, meshing::MeshingSettings, template::Placement,
        };
        use glam::DVec2;
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        for (i, &(name, w, h, pos, rot)) in specs.iter().enumerate() {
            let edit = authoring::apply(
                &t,
                Command::Polygon {
                    points: vec![
                        DVec2::new(0.0, 0.0),
                        DVec2::new(w, 0.0),
                        DVec2::new(w, h),
                        DVec2::new(0.0, h),
                    ],
                    tangents: vec![],
                    meshing: MeshingSettings::default(),
                    fabric: fabric.clone(),
                    replace: false,
                },
            )
            .unwrap();
            t = edit.template;
            let p = t.panels.last_mut().unwrap();
            p.id = name.into();
            p.name = name.into();
            p.layout_2d = Some(DVec2::new(i as f64 * 0.6, 0.0));
            p.placement = Placement {
                translation: pos,
                rotation_degrees: rot,
            };
        }
        t
    }

    fn a4_same_ref(a: &BoundaryRef, b: &BoundaryRef) -> bool {
        a.panel == b.panel
            && a.side == b.side
            && a.edge == b.edge
            && a.reversed == b.reversed
            && (a.range[0] - b.range[0]).abs() < 1e-12
            && (a.range[1] - b.range[1]).abs() < 1e-12
    }

    fn a4_assert_blocked(res: super::super::selection::DeleteResolution, expected: &str) {
        match res {
            super::super::selection::DeleteResolution::Blocked(msg) => {
                assert_eq!(msg, expected);
            }
            other => panic!("expected Blocked({expected:?}), got {other:?}"),
        }
    }

    fn a4_ref(panel: &str, edge: &str, range: [f64; 2]) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side: fashioncraft::garment::seam::Side::Top,
            edge: Some(edge.into()),
            range,
            reversed: false,
        }
    }

    fn a4_seam_spec(
        id: &str,
        a: BoundaryRef,
        b: BoundaryRef,
        reverse_b: bool,
        allow_ease: bool,
    ) -> fashioncraft::garment::seam::SeamSpec {
        fashioncraft::garment::seam::SeamSpec {
            id: id.into(),
            a,
            a_tail: vec![],
            b,
            b_tail: vec![],
            reverse_b,
            allow_ease,
            notches: vec![],
            stiffness: fashioncraft::garment::seam::DEFAULT_SEAM_STIFFNESS,
        }
    }

    #[test]
    fn hostile_a4_14_3d_viewport_boundary_picking_stacked_delete_block_and_shift_new_layer() {
        use super::super::gizmo;
        use super::super::selection::resolve_delete_for;
        use fashioncraft::authoring;
        use glam::{DVec3, Vec3};

        let mut t = a4_sewing_template(&[
            ("host", 0.40, 0.30, DVec3::new(0.0, 1.0, 0.0), DVec3::ZERO),
            (
                "partner_a",
                0.40,
                0.30,
                DVec3::new(0.40, 1.0, 0.005),
                DVec3::ZERO,
            ),
            (
                "partner_b",
                0.40,
                0.30,
                DVec3::new(0.40, 1.0, 0.010),
                DVec3::ZERO,
            ),
            (
                "partner_c",
                0.40,
                0.30,
                DVec3::new(0.40, 1.0, 0.015),
                DVec3::ZERO,
            ),
        ]);
        t.seams = vec![
            a4_seam_spec(
                "seam_a",
                a4_ref("host", "edge_2", [0.0, 1.0]),
                a4_ref("partner_a", "edge_4", [0.0, 1.0]),
                false,
                false,
            ),
            a4_seam_spec(
                "seam_b",
                a4_ref("host", "edge_2", [0.0, 1.0]),
                a4_ref("partner_b", "edge_4", [0.0, 1.0]),
                false,
                false,
            ),
        ];
        let garment = t.compile().unwrap();
        let x = &garment.initial_state.x;
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800., 600.));
        let cam = fashioncraft::render::Camera {
            target: Vec3::new(0.4, 0.85, 0.0),
            distance: 1.4,
            yaw: 0.0,
            pitch: 0.0,
            ..Default::default()
        };
        let matrix = cam.matrix(800.0 / 600.0);

        let host_e2 = a4_ref("host", "edge_2", [0.0, 1.0]);
        let ids_h = &garment.panels[0].boundaries["edge_2"];
        let mid_3d = 0.5 * (x[ids_h[0]] + x[*ids_h.last().unwrap()]);
        let pointer_3d = gizmo::project_matrix(matrix, rect, mid_3d).unwrap();
        let t_3d = boundary_parameter_for(
            &t.panels[0],
            &host_e2,
            ids_h,
            &garment.mesh.uv,
            pointer_3d,
            |id| gizmo::project_matrix(matrix, rect, x[id]),
            |id| Some((matrix * x[id].as_vec3().extend(1.0)).w),
            None,
        );
        assert!((t_3d - 0.5).abs() < 0.05, "t_3d={t_3d}");

        // 14a: 3D click without Shift in Tool::Edit and Tool::Sew blocks Delete.
        for tool in [Tool::Edit, Tool::Sew] {
            let mut authoring = AuthoringUi {
                tool,
                ..Default::default()
            };
            let mut status = String::new();
            pick_sewing_boundary_in(
                &t,
                &garment,
                x,
                &mut authoring,
                &mut status,
                i18n::Language::English,
                host_e2.clone(),
                t_3d,
                pointer_3d,
                false,
            );
            assert!(
                authoring
                    .edge
                    .as_ref()
                    .is_some_and(|e| a4_same_ref(e, &host_e2))
            );
            assert_eq!(authoring.selection.seam, None);
            assert!(authoring.ends.is_empty());
            a4_assert_blocked(
                resolve_delete_for(&t, &authoring, false, false, i18n::Language::English),
                "Select one seam in the seam list to delete it",
            );
            a4_assert_blocked(
                resolve_delete_for(&t, &authoring, true, false, i18n::Language::Chinese),
                i18n::tr(
                    i18n::Language::Chinese,
                    "Select one seam in the seam list to delete it",
                ),
            );
        }

        // 14b: 3D Shift+click in Tool::Sew starts a new layer directly, then second 3D click commits.
        let mut authoring = AuthoringUi {
            tool: Tool::Sew,
            ..Default::default()
        };
        let mut status = String::new();
        pick_sewing_boundary_in(
            &t,
            &garment,
            x,
            &mut authoring,
            &mut status,
            i18n::Language::English,
            host_e2.clone(),
            t_3d,
            pointer_3d,
            true,
        );
        assert_eq!(authoring.ends.len(), 1);
        assert!(a4_same_ref(&authoring.ends[0], &host_e2));
        assert_eq!(authoring.ends_t, vec![t_3d]);

        let pc_e4 = a4_ref("partner_c", "edge_4", [0.0, 1.0]);
        let ids_c = &garment.panels[3].boundaries["edge_4"];
        let mid_c_3d = 0.5 * (x[ids_c[0]] + x[*ids_c.last().unwrap()]);
        let pointer_c_3d = gizmo::project_matrix(matrix, rect, mid_c_3d).unwrap();
        let t_c_3d = boundary_parameter_for(
            &t.panels[3],
            &pc_e4,
            ids_c,
            &garment.mesh.uv,
            pointer_c_3d,
            |id| gizmo::project_matrix(matrix, rect, x[id]),
            |id| Some((matrix * x[id].as_vec3().extend(1.0)).w),
            None,
        );
        pick_sewing_boundary_in(
            &t,
            &garment,
            x,
            &mut authoring,
            &mut status,
            i18n::Language::English,
            pc_e4,
            t_c_3d,
            pointer_c_3d,
            false,
        );
        let cmd = build_commit_seam_command(&t, &garment, &mut authoring, i18n::Language::English)
            .expect("commit command ready");
        t = authoring::apply(&t, cmd).unwrap().template;
        finish_commit_seam_in(&mut authoring, &mut status, i18n::Language::English);
        assert_eq!(t.seams.len(), 3);
        assert!(t.compile().is_ok());
    }

    #[test]
    fn hostile_a4_17_add_layer_from_edit_and_sew_cleans_stale_draft_and_preserves_3d_direction() {
        use fashioncraft::authoring::{self, History};
        use glam::DVec3;

        let mut t = a4_sewing_template(&[
            ("host", 0.40, 0.30, DVec3::new(0.0, 1.0, 0.0), DVec3::ZERO),
            ("p_a", 0.40, 0.30, DVec3::new(0.40, 1.0, 0.005), DVec3::ZERO),
            // Rotated 180 deg around Y -> p_b.edge_4 runs bottom-to-top while host.edge_2 runs top-to-bottom.
            (
                "p_b",
                0.40,
                0.30,
                DVec3::new(0.40, 1.0, 0.005),
                DVec3::new(0.0, 180.0, 0.0),
            ),
            ("p_c", 0.40, 0.30, DVec3::new(0.40, 1.0, 0.015), DVec3::ZERO),
        ]);
        t.seams = vec![a4_seam_spec(
            "seam_1",
            a4_ref("host", "edge_2", [0.0, 1.0]),
            a4_ref("p_a", "edge_4", [0.0, 1.0]),
            true,
            false,
        )];
        let snap1 = serde_json::to_value(&t).unwrap();
        let mut history = History::default();
        let host_e2 = a4_ref("host", "edge_2", [0.0, 1.0]);
        let at = egui::pos2(220., 180.);

        // 17a: From Tool::Edit on 1-seam edge, with stale ends_t = [0.05, 0.05] trap.
        let g1 = t.compile().unwrap();
        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            ..Default::default()
        };
        let mut status = String::new();
        pick_sewing_boundary_in(
            &t,
            &g1,
            &g1.initial_state.x,
            &mut authoring,
            &mut status,
            i18n::Language::English,
            host_e2.clone(),
            0.5,
            at,
            false,
        );
        assert!(authoring.tool == Tool::Edit);
        assert!(
            authoring
                .edge
                .as_ref()
                .is_some_and(|e| a4_same_ref(e, &host_e2))
        );
        assert_eq!(authoring.selection.seam.as_deref(), Some("seam_1"));
        authoring.ends_t = vec![0.05, 0.05];
        authoring.ease = true;
        authoring.error = Some("stale".into());

        start_add_seam_layer(&mut authoring, host_e2.clone(), at);
        assert!(authoring.tool == Tool::Sew);
        assert_eq!(authoring.selection.seam, None);
        assert_eq!(authoring.ends.len(), 1);
        assert!(a4_same_ref(&authoring.ends[0], &host_e2));
        let [sa, sb] = sewing_sides_in(&authoring);
        assert_eq!(sa.len(), 1);
        assert!(a4_same_ref(&sa[0], &host_e2));
        assert!(sb.is_empty());
        assert_eq!(authoring.sewing.card, Some(at));
        assert_eq!(authoring.sewing.editing, None);
        assert!(!authoring.sewing.chain_mode);
        assert!(!authoring.sewing.partial);
        assert!(authoring.sewing.start.is_none());
        assert!(authoring.ends_t.is_empty());

        // Click p_b.edge_4 near t = 0.05: without stale ends_t[0], natural_direction uses 3D -> reverse = true.
        // Wait: check 3D endpoints of host.edge_2 vs p_b.edge_4:
        // host.edge_2: (0.40, 1.0, 0) -> (0.40, 0.70, 0)
        // p_b.edge_4 rotated 180 deg Y at (0.40, 1.0, 0.005): local (0,-0.3,0) -> (0,0,0) => (0.40, 0.70, 0.005) -> (0.40, 1.0, 0.005)
        // a0=(0.40,1.0,0) is near b1=(0.40,1.0,0.005), a1=(0.40,0.70,0) is near b0=(0.40,0.70,0.005) -> reverse == true!
        let pb_e4 = a4_ref("p_b", "edge_4", [0.0, 1.0]);
        pick_sewing_boundary_in(
            &t,
            &g1,
            &g1.initial_state.x,
            &mut authoring,
            &mut status,
            i18n::Language::English,
            pb_e4,
            0.05,
            egui::pos2(360., 180.),
            false,
        );
        assert!(
            authoring.reverse,
            "natural_direction must use 3D placement (reverse=true), not stale ends_t"
        );
        let cmd2 = build_commit_seam_command(&t, &g1, &mut authoring, i18n::Language::English)
            .expect("seam_2 command");
        history.record(t.clone());
        t = authoring::apply(&t, cmd2).unwrap().template;
        finish_commit_seam_in(&mut authoring, &mut status, i18n::Language::English);
        assert_eq!(t.seams.len(), 2);
        assert_eq!(t.seams[0].id, "seam_1");
        assert!(t.seams[1].reverse_b);

        // 17b: From BOTH Tool::Sew and Tool::Edit on 2-seam stacked edge with poisoned sewing.editing.
        let g2 = t.compile().unwrap();
        for start_tool in [Tool::Sew, Tool::Edit] {
            let mut a = AuthoringUi {
                tool: start_tool,
                ..Default::default()
            };
            a.sewing.editing = Some("seam_1".into());
            a.sewing.chain_mode = true;
            a.sewing.partial = true;
            a.sewing.start = Some((host_e2.clone(), 0.2));
            start_add_seam_layer(&mut a, host_e2.clone(), at);
            assert_eq!(a.sewing.editing, None);
            assert!(!a.sewing.chain_mode);
            assert!(!a.sewing.partial);
            assert!(a.sewing.start.is_none());
            assert_eq!(a.selection.seam, None);
            assert!(a.tool == Tool::Sew);
            assert_eq!(a.ends.len(), 1);
            assert!(a4_same_ref(&a.ends[0], &host_e2));
        }
        // Commit 3rd layer from poisoned Tool::Sew state.
        let mut a3 = AuthoringUi {
            tool: Tool::Sew,
            ..Default::default()
        };
        a3.sewing.editing = Some("seam_1".into());
        a3.sewing.chain_mode = true;
        a3.sewing.partial = true;
        a3.sewing.start = Some((host_e2.clone(), 0.2));
        start_add_seam_layer(&mut a3, host_e2, at);
        pick_sewing_boundary_in(
            &t,
            &g2,
            &g2.initial_state.x,
            &mut a3,
            &mut status,
            i18n::Language::English,
            a4_ref("p_c", "edge_4", [0.0, 1.0]),
            0.5,
            egui::pos2(360., 180.),
            false,
        );
        let cmd3 = build_commit_seam_command(&t, &g2, &mut a3, i18n::Language::English)
            .expect("seam_3 command");
        history.record(t.clone());
        t = authoring::apply(&t, cmd3).unwrap().template;
        finish_commit_seam_in(&mut a3, &mut status, i18n::Language::English);
        assert_eq!(t.seams.len(), 3);
        assert_eq!(t.seams[0].id, "seam_1");
        assert!(t.compile().is_ok());
        let snap3 = serde_json::to_value(&t).unwrap();

        // 17c: Undo twice -> [seam_1], Redo twice -> [seam_1, seam_2, seam_3].
        t = history.restore(&t, false).unwrap().template;
        t = history.restore(&t, false).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap1);
        t = history.restore(&t, true).unwrap().template;
        t = history.restore(&t, true).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap3);
    }

    #[test]
    fn hostile_a4_18_shift_click_in_tool_sew_starts_new_layer_and_partial_corner_snap() {
        use fashioncraft::authoring::{self, History};
        use glam::DVec3;

        let mut t = a4_sewing_template(&[
            ("host", 0.40, 0.30, DVec3::new(0.0, 1.0, 0.0), DVec3::ZERO),
            ("p_a", 0.40, 0.30, DVec3::new(0.40, 1.0, 0.005), DVec3::ZERO),
            ("p_b", 0.40, 0.30, DVec3::new(0.40, 1.0, 0.010), DVec3::ZERO),
            ("p_c", 0.40, 0.30, DVec3::new(0.40, 1.0, 0.015), DVec3::ZERO),
        ]);
        t.seams = vec![
            a4_seam_spec(
                "seam_1",
                a4_ref("host", "edge_2", [0.0, 1.0]),
                a4_ref("p_a", "edge_4", [0.0, 1.0]),
                true,
                false,
            ),
            a4_seam_spec(
                "seam_2",
                a4_ref("host", "edge_2", [0.0, 1.0]),
                a4_ref("p_b", "edge_4", [0.0, 1.0]),
                true,
                false,
            ),
        ];
        let g = t.compile().unwrap();
        let snap_before = serde_json::to_value(&t).unwrap();
        let mut history = History::default();
        let host_e2 = a4_ref("host", "edge_2", [0.0, 1.0]);
        let pa_e4 = a4_ref("p_a", "edge_4", [0.0, 1.0]);
        let pb_e4 = a4_ref("p_b", "edge_4", [0.0, 1.0]);
        let pc_e4 = a4_ref("p_c", "edge_4", [0.0, 1.0]);
        let pos_a = egui::pos2(120., 120.);
        let pos_c = egui::pos2(260., 120.);

        // 18a: Shift+click on 2-seam stacked host.edge_2 in Tool::Sew, then plain click p_c.edge_4.
        let mut authoring = AuthoringUi {
            tool: Tool::Sew,
            ..Default::default()
        };
        let mut status = String::new();
        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut authoring,
            &mut status,
            i18n::Language::English,
            host_e2.clone(),
            0.5,
            pos_a,
            true,
        );
        assert_eq!(authoring.ends.len(), 1);
        assert!(a4_same_ref(&authoring.ends[0], &host_e2));
        assert_eq!(authoring.ends_t, vec![0.5]);
        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut authoring,
            &mut status,
            i18n::Language::English,
            pc_e4.clone(),
            0.5,
            pos_c,
            false,
        );
        assert_eq!(authoring.ends.len(), 2);
        assert!(a4_same_ref(&authoring.ends[0], &host_e2));
        assert!(a4_same_ref(&authoring.ends[1], &pc_e4));
        let cmd =
            build_commit_seam_command(&t, &g, &mut authoring, i18n::Language::English).unwrap();
        history.record(t.clone());
        t = authoring::apply(&t, cmd).unwrap().template;
        finish_commit_seam_in(&mut authoring, &mut status, i18n::Language::English);
        assert_eq!(t.seams.len(), 3);
        let snap_after = serde_json::to_value(&t).unwrap();

        // 18b: Shift+click 1-seam p_a.edge_4, then plain click already-sewn p_b.edge_4 as side B.
        let mut a18b = AuthoringUi {
            tool: Tool::Sew,
            ..Default::default()
        };
        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut a18b,
            &mut status,
            i18n::Language::English,
            pa_e4.clone(),
            0.5,
            pos_a,
            true,
        );
        assert_eq!(a18b.ends.len(), 1);
        assert!(a4_same_ref(&a18b.ends[0], &pa_e4));
        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut a18b,
            &mut status,
            i18n::Language::English,
            pb_e4.clone(),
            0.5,
            pos_c,
            false,
        );
        assert_eq!(a18b.ends.len(), 2);
        assert!(a4_same_ref(&a18b.ends[0], &pa_e4));
        assert!(a4_same_ref(&a18b.ends[1], &pb_e4));

        // 18c: Partial-range two-click sewing on stacked host.edge_2 (corner snap t=1.0, both shift=true/false).
        for second_shift in [true, false] {
            let mut a18c = AuthoringUi {
                tool: Tool::Sew,
                ..Default::default()
            };
            a18c.sewing.partial = true;
            pick_sewing_boundary_in(
                &t,
                &g,
                &g.initial_state.x,
                &mut a18c,
                &mut status,
                i18n::Language::English,
                host_e2.clone(),
                0.25,
                pos_a,
                false,
            );
            assert!(
                a18c.sewing
                    .start
                    .as_ref()
                    .is_some_and(|(r, s)| a4_same_ref(r, &host_e2) && (*s - 0.25).abs() < 1e-12)
            );
            pick_sewing_boundary_in(
                &t,
                &g,
                &g.initial_state.x,
                &mut a18c,
                &mut status,
                i18n::Language::English,
                host_e2.clone(),
                1.0,
                pos_c,
                second_shift,
            );
            assert_eq!(a18c.ends.len(), 1);
            assert_eq!(a18c.ends[0].range, [0.25, 1.0]);
            assert!(!a18c.ends[0].reversed);
        }

        // 18d: Undo/Redo of 18a.
        t = history.restore(&t, false).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap_before);
        t = history.restore(&t, true).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap_after);
    }

    #[test]
    fn hostile_a4_19_shift_held_without_tool_sew_never_starts_draft() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::Command;
        use glam::DVec3;

        let mut t = a4_sewing_template(&[
            ("host", 0.40, 0.30, DVec3::new(0.0, 1.0, 0.0), DVec3::ZERO),
            ("p_a", 0.40, 0.30, DVec3::new(0.40, 1.0, 0.005), DVec3::ZERO),
            ("p_b", 0.40, 0.30, DVec3::new(0.40, 1.0, 0.010), DVec3::ZERO),
        ]);
        t.seams = vec![
            a4_seam_spec(
                "seam_1",
                a4_ref("host", "edge_2", [0.0, 1.0]),
                a4_ref("p_a", "edge_4", [0.0, 1.0]),
                true,
                false,
            ),
            a4_seam_spec(
                "seam_2",
                a4_ref("host", "edge_2", [0.0, 1.0]),
                a4_ref("p_b", "edge_4", [0.0, 1.0]),
                true,
                false,
            ),
            a4_seam_spec(
                "seam_top",
                a4_ref("host", "edge_1", [0.0, 1.0]),
                a4_ref("p_a", "edge_1", [0.0, 1.0]),
                false,
                false,
            ),
        ];
        let g = t.compile().unwrap();
        let pos = egui::pos2(100., 100.);
        let mut status = String::new();

        // 19a: Tool::Edit + Shift+click on stacked host.edge_2.
        let host_e2 = a4_ref("host", "edge_2", [0.0, 1.0]);
        let mut a = AuthoringUi {
            tool: Tool::Edit,
            ..Default::default()
        };
        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut a,
            &mut status,
            i18n::Language::English,
            host_e2.clone(),
            0.5,
            pos,
            true,
        );
        assert!(a.tool == Tool::Edit);
        assert!(a.ends.is_empty());
        assert!(a.edge.as_ref().is_some_and(|e| a4_same_ref(e, &host_e2)));
        assert_eq!(a.selection.seam, None);
        a4_assert_blocked(
            resolve_delete_for(&t, &a, true, true, i18n::Language::English),
            "Select one seam in the seam list to delete it",
        );

        // 19b: Tool::Edit + Shift+click on 1-seam host.edge_1 and unsewn host.edge_3.
        let host_e1 = a4_ref("host", "edge_1", [0.0, 1.0]);
        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut a,
            &mut status,
            i18n::Language::English,
            host_e1,
            0.5,
            pos,
            true,
        );
        assert!(a.tool == Tool::Edit);
        assert!(a.ends.is_empty());
        assert_eq!(a.selection.seam.as_deref(), Some("seam_top"));
        assert!(matches!(
            resolve_delete_for(&t, &a, true, true, i18n::Language::English),
            DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == "seam_top")
        ));

        let host_e3 = a4_ref("host", "edge_3", [0.0, 1.0]);
        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut a,
            &mut status,
            i18n::Language::English,
            host_e3,
            0.5,
            pos,
            true,
        );
        assert!(a.tool == Tool::Edit);
        assert!(a.ends.is_empty());
        assert_eq!(a.selection.seam, None);
        a4_assert_blocked(
            resolve_delete_for(&t, &a, true, true, i18n::Language::English),
            "An outer contour edge cannot be deleted directly",
        );

        // 19c: Tool::Edit + Shift+click additive point selection unchanged.
        a.board.select_point("host".into(), 0, false);
        a.board.select_point("host".into(), 2, true);
        assert_eq!(a.board.point_count(), 2);
        assert!(a.tool == Tool::Edit);
        assert!(a.ends.is_empty());
    }

    #[test]
    fn hostile_a4_22_agent_vs_desktop_ui_template_and_physics_equivalence() {
        use super::super::seams_ui::select_seam_row_in;
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::agent_ops;
        use fashioncraft::authoring::{self, History};
        use glam::DVec3;
        use serde_json::json;

        let mut t_base = a4_sewing_template(&[
            (
                "waistband",
                0.40,
                0.08,
                DVec3::new(0.0, 1.00, 0.0),
                DVec3::ZERO,
            ),
            (
                "skirt",
                0.40,
                0.30,
                DVec3::new(0.0, 0.92, 0.005),
                DVec3::ZERO,
            ),
            (
                "facing_rot",
                0.40,
                0.08,
                DVec3::new(0.40, 1.00, -0.005),
                DVec3::new(0.0, 180.0, 0.0),
            ),
            (
                "pleat",
                0.24,
                0.24,
                DVec3::new(0.08, 0.92, -0.010),
                DVec3::ZERO,
            ),
            (
                "yoke_l",
                0.20,
                0.12,
                DVec3::new(0.0, 1.08, 0.005),
                DVec3::ZERO,
            ),
            (
                "yoke_r",
                0.20,
                0.12,
                DVec3::new(0.20, 1.08, 0.005),
                DVec3::ZERO,
            ),
        ]);
        t_base.seams = vec![a4_seam_spec(
            "seam_1",
            a4_ref("waistband", "edge_1", [0.0, 1.0]),
            a4_ref("skirt", "edge_1", [0.0, 1.0]),
            false,
            false,
        )];
        t_base.compile().unwrap();

        let mut t_agent = t_base.clone();
        let mut h_agent = History::default();
        let mut t_card = t_base.clone();
        let mut h_card = History::default();
        let mut t_shift = t_base.clone();
        let mut h_shift = History::default();

        let wb_e1 = a4_ref("waistband", "edge_1", [0.0, 1.0]);
        let facing_e1 = a4_ref("facing_rot", "edge_1", [0.0, 1.0]);
        let pleat_e1 = a4_ref("pleat", "edge_1", [0.0, 1.0]);
        let yl_e3 = a4_ref("yoke_l", "edge_3", [0.0, 1.0]);
        let yr_e3 = a4_ref("yoke_r", "edge_3", [0.0, 1.0]);
        let pos = egui::pos2(160., 160.);

        let assert_eq_templates = |stage: &str,
                                   a: &fashioncraft::garment::GarmentTemplate,
                                   b: &fashioncraft::garment::GarmentTemplate,
                                   c: &fashioncraft::garment::GarmentTemplate,
                                   normalize_partial_ulp: bool| {
            let jb = serde_json::to_string_pretty(b).unwrap();
            let jc = serde_json::to_string_pretty(c).unwrap();
            assert_eq!(jb, jc, "{stage}: card vs shift mismatch");
            let ja = if normalize_partial_ulp {
                let mut a_norm = a.clone();
                if let Some(s) = a_norm.seams.iter_mut().find(|s| s.id == "seam_3") {
                    assert!(
                        (s.a.range[0] - 0.20).abs() < 1e-15,
                        "{stage}: {:?}",
                        s.a.range
                    );
                    assert!(
                        (s.a.range[1] - 0.70).abs() < 1e-15,
                        "{stage}: {:?}",
                        s.a.range
                    );
                    s.a.range = [0.20, 0.70];
                }
                serde_json::to_string_pretty(&a_norm).unwrap()
            } else {
                serde_json::to_string_pretty(a).unwrap()
            };
            assert_eq!(ja, jb, "{stage}: agent vs card mismatch");
        };

        // --- Stage 1: 1:1 full-edge auto-reversed 3rd layer (waistband.edge_1 <-> facing_rot.edge_1) ---
        {
            let p = agent_ops::plan(
                &t_agent,
                "sew",
                &json!({"a": {"piece": "waistband", "segment": "edge_1"}, "b": {"piece": "facing_rot", "segment": "edge_1"}, "stack": true}),
            )
            .unwrap();
            h_agent.record(t_agent.clone());
            t_agent = authoring::apply(&t_agent, p.command).unwrap().template;
            assert!(
                t_agent.seams[1].reverse_b,
                "Stage 1 agent auto-reverse must be true"
            );

            let g_card = t_card.compile().unwrap();
            let mut a_card = AuthoringUi {
                tool: Tool::Edit,
                ..Default::default()
            };
            let mut st = String::new();
            pick_sewing_boundary_in(
                &t_card,
                &g_card,
                &g_card.initial_state.x,
                &mut a_card,
                &mut st,
                i18n::Language::English,
                wb_e1.clone(),
                0.5,
                pos,
                false,
            );
            start_add_seam_layer(&mut a_card, wb_e1.clone(), pos);
            pick_sewing_boundary_in(
                &t_card,
                &g_card,
                &g_card.initial_state.x,
                &mut a_card,
                &mut st,
                i18n::Language::English,
                facing_e1.clone(),
                0.5,
                pos,
                false,
            );
            assert!(
                a_card.reverse,
                "Stage 1 card natural_direction must be true"
            );
            let cmd =
                build_commit_seam_command(&t_card, &g_card, &mut a_card, i18n::Language::English)
                    .unwrap();
            h_card.record(t_card.clone());
            t_card = authoring::apply(&t_card, cmd).unwrap().template;
            finish_commit_seam_in(&mut a_card, &mut st, i18n::Language::English);

            let g_shift = t_shift.compile().unwrap();
            let mut a_shift = AuthoringUi {
                tool: Tool::Sew,
                ..Default::default()
            };
            pick_sewing_boundary_in(
                &t_shift,
                &g_shift,
                &g_shift.initial_state.x,
                &mut a_shift,
                &mut st,
                i18n::Language::English,
                wb_e1.clone(),
                0.5,
                pos,
                true,
            );
            pick_sewing_boundary_in(
                &t_shift,
                &g_shift,
                &g_shift.initial_state.x,
                &mut a_shift,
                &mut st,
                i18n::Language::English,
                facing_e1,
                0.5,
                pos,
                false,
            );
            assert!(
                a_shift.reverse,
                "Stage 1 shift natural_direction must be true"
            );
            let cmd = build_commit_seam_command(
                &t_shift,
                &g_shift,
                &mut a_shift,
                i18n::Language::English,
            )
            .unwrap();
            h_shift.record(t_shift.clone());
            t_shift = authoring::apply(&t_shift, cmd).unwrap().template;
            finish_commit_seam_in(&mut a_shift, &mut st, i18n::Language::English);

            assert_eq_templates("stage1", &t_agent, &t_card, &t_shift, false);
        }

        // --- Stage 2: 1:1 partial-range [0.20, 0.70] eased 4th layer ---
        {
            let p = agent_ops::plan(
                &t_agent,
                "sew",
                &json!({
                    "a": {"piece": "waistband", "segment": "edge_1", "from_cm": 8.0, "to_cm": 28.0},
                    "b": {"piece": "pleat", "segment": "edge_1"},
                    "ease": true,
                    "reverse": false,
                    "stack": true
                }),
            )
            .unwrap();
            h_agent.record(t_agent.clone());
            t_agent = authoring::apply(&t_agent, p.command).unwrap().template;

            let g_card = t_card.compile().unwrap();
            let mut a_card = AuthoringUi {
                tool: Tool::Edit,
                ..Default::default()
            };
            let mut st = String::new();
            pick_sewing_boundary_in(
                &t_card,
                &g_card,
                &g_card.initial_state.x,
                &mut a_card,
                &mut st,
                i18n::Language::English,
                wb_e1.clone(),
                0.5,
                pos,
                false,
            );
            start_add_seam_layer(&mut a_card, wb_e1.clone(), pos);
            a_card.ends[0].range = [0.20, 0.70];
            pick_sewing_boundary_in(
                &t_card,
                &g_card,
                &g_card.initial_state.x,
                &mut a_card,
                &mut st,
                i18n::Language::English,
                pleat_e1.clone(),
                0.5,
                pos,
                false,
            );
            a_card.reverse = false;
            a_card.ease = true;
            let cmd =
                build_commit_seam_command(&t_card, &g_card, &mut a_card, i18n::Language::English)
                    .unwrap();
            h_card.record(t_card.clone());
            t_card = authoring::apply(&t_card, cmd).unwrap().template;
            finish_commit_seam_in(&mut a_card, &mut st, i18n::Language::English);

            let g_shift = t_shift.compile().unwrap();
            let mut a_shift = AuthoringUi {
                tool: Tool::Sew,
                ..Default::default()
            };
            a_shift.sewing.partial = true;
            pick_sewing_boundary_in(
                &t_shift,
                &g_shift,
                &g_shift.initial_state.x,
                &mut a_shift,
                &mut st,
                i18n::Language::English,
                wb_e1.clone(),
                0.20,
                pos,
                true,
            );
            pick_sewing_boundary_in(
                &t_shift,
                &g_shift,
                &g_shift.initial_state.x,
                &mut a_shift,
                &mut st,
                i18n::Language::English,
                wb_e1.clone(),
                0.70,
                pos,
                false,
            );
            a_shift.sewing.partial = false;
            pick_sewing_boundary_in(
                &t_shift,
                &g_shift,
                &g_shift.initial_state.x,
                &mut a_shift,
                &mut st,
                i18n::Language::English,
                pleat_e1,
                0.5,
                pos,
                false,
            );
            a_shift.reverse = false;
            a_shift.ease = true;
            let cmd = build_commit_seam_command(
                &t_shift,
                &g_shift,
                &mut a_shift,
                i18n::Language::English,
            )
            .unwrap();
            h_shift.record(t_shift.clone());
            t_shift = authoring::apply(&t_shift, cmd).unwrap().template;
            finish_commit_seam_in(&mut a_shift, &mut st, i18n::Language::English);

            assert_eq_templates("stage2", &t_agent, &t_card, &t_shift, true);
        }

        // --- Stage 3: 1:2 M:N chain 5th layer ---
        {
            let p = agent_ops::plan(
                &t_agent,
                "sew",
                &json!({
                    "a": {"piece": "waistband", "segment": "edge_1"},
                    "b": [
                        {"piece": "yoke_l", "segment": "edge_3"},
                        {"piece": "yoke_r", "segment": "edge_3"}
                    ],
                    "reverse": true,
                    "ease": false,
                    "stack": true
                }),
            )
            .unwrap();
            h_agent.record(t_agent.clone());
            t_agent = authoring::apply(&t_agent, p.command).unwrap().template;

            let g_card = t_card.compile().unwrap();
            let mut a_card = AuthoringUi {
                tool: Tool::Edit,
                ..Default::default()
            };
            let mut st = String::new();
            pick_sewing_boundary_in(
                &t_card,
                &g_card,
                &g_card.initial_state.x,
                &mut a_card,
                &mut st,
                i18n::Language::English,
                wb_e1.clone(),
                0.5,
                pos,
                false,
            );
            start_add_seam_layer(&mut a_card, wb_e1.clone(), pos);
            a_card.sewing.sides = sewing_sides_in(&a_card);
            a_card.sewing.chain_mode = true;
            a_card.sewing.active = 1;
            pick_sewing_boundary_in(
                &t_card,
                &g_card,
                &g_card.initial_state.x,
                &mut a_card,
                &mut st,
                i18n::Language::English,
                yl_e3.clone(),
                0.5,
                pos,
                false,
            );
            pick_sewing_boundary_in(
                &t_card,
                &g_card,
                &g_card.initial_state.x,
                &mut a_card,
                &mut st,
                i18n::Language::English,
                yr_e3.clone(),
                0.5,
                pos,
                false,
            );
            a_card.reverse = true;
            a_card.ease = false;
            let cmd =
                build_commit_seam_command(&t_card, &g_card, &mut a_card, i18n::Language::English)
                    .unwrap();
            h_card.record(t_card.clone());
            t_card = authoring::apply(&t_card, cmd).unwrap().template;
            finish_commit_seam_in(&mut a_card, &mut st, i18n::Language::English);

            let g_shift = t_shift.compile().unwrap();
            let mut a_shift = AuthoringUi {
                tool: Tool::Sew,
                ..Default::default()
            };
            pick_sewing_boundary_in(
                &t_shift,
                &g_shift,
                &g_shift.initial_state.x,
                &mut a_shift,
                &mut st,
                i18n::Language::English,
                wb_e1.clone(),
                0.5,
                pos,
                true,
            );
            a_shift.sewing.sides = sewing_sides_in(&a_shift);
            a_shift.sewing.chain_mode = true;
            a_shift.sewing.active = 1;
            pick_sewing_boundary_in(
                &t_shift,
                &g_shift,
                &g_shift.initial_state.x,
                &mut a_shift,
                &mut st,
                i18n::Language::English,
                yl_e3,
                0.5,
                pos,
                false,
            );
            pick_sewing_boundary_in(
                &t_shift,
                &g_shift,
                &g_shift.initial_state.x,
                &mut a_shift,
                &mut st,
                i18n::Language::English,
                yr_e3,
                0.5,
                pos,
                false,
            );
            a_shift.reverse = true;
            a_shift.ease = false;
            let cmd = build_commit_seam_command(
                &t_shift,
                &g_shift,
                &mut a_shift,
                i18n::Language::English,
            )
            .unwrap();
            h_shift.record(t_shift.clone());
            t_shift = authoring::apply(&t_shift, cmd).unwrap().template;
            finish_commit_seam_in(&mut a_shift, &mut st, i18n::Language::English);

            assert_eq_templates("stage3", &t_agent, &t_card, &t_shift, true);

            let ga = t_agent.compile().unwrap();
            let gc = t_card.compile().unwrap();
            let gs = t_shift.compile().unwrap();
            assert_eq!(
                ga.contact_exclusions().collect::<Vec<_>>(),
                gc.contact_exclusions().collect::<Vec<_>>()
            );
            assert_eq!(
                ga.contact_exclusions().collect::<Vec<_>>(),
                gs.contact_exclusions().collect::<Vec<_>>()
            );
            assert_eq!(ga.extra_seam_exclusions, gc.extra_seam_exclusions);
            assert_eq!(ga.extra_seam_exclusions, gs.extra_seam_exclusions);
            for k in 0..ga.seams.len() {
                assert_eq!(ga.seams[k].weld_pairs, gc.seams[k].weld_pairs);
                assert_eq!(ga.seams[k].weld_pairs, gs.seams[k].weld_pairs);
            }
        }

        // --- Stage 4: Delete only Stage-2 partial layer (seam_3) ---
        let seam_3_id = t_agent.seams[2].id.clone();
        {
            let p = agent_ops::plan(
                &t_agent,
                "seam_edit",
                &json!({"seam": &seam_3_id, "operation": "remove"}),
            )
            .unwrap();
            h_agent.record(t_agent.clone());
            t_agent = authoring::apply(&t_agent, p.command).unwrap().template;

            // Path 2: click stacked edge -> Blocked -> pick seam_3 in sewing_card -> Delete.
            let g_card = t_card.compile().unwrap();
            let mut a_card = AuthoringUi {
                tool: Tool::Edit,
                ..Default::default()
            };
            let mut st = String::new();
            pick_sewing_boundary_in(
                &t_card,
                &g_card,
                &g_card.initial_state.x,
                &mut a_card,
                &mut st,
                i18n::Language::English,
                wb_e1.clone(),
                0.5,
                pos,
                false,
            );
            assert_eq!(a_card.selection.seam, None);
            assert!(matches!(
                resolve_delete_for(&t_card, &a_card, true, true, i18n::Language::English),
                DeleteResolution::Blocked(_)
            ));
            a_card.selection.seam = Some(seam_3_id.clone());
            let cmd =
                match resolve_delete_for(&t_card, &a_card, true, true, i18n::Language::English) {
                    DeleteResolution::Command(cmd) => *cmd,
                    other => panic!("expected RemoveSeam, got {other:?}"),
                };
            h_card.record(t_card.clone());
            t_card = authoring::apply(&t_card, cmd).unwrap().template;

            // Path 3: select seam_3 via Piece tab -> Delete.
            let mut a_shift = AuthoringUi::default();
            let s3_a = t_shift
                .seams
                .iter()
                .find(|s| s.id == seam_3_id)
                .unwrap()
                .a
                .clone();
            select_seam_row_in(&mut a_shift, s3_a, seam_3_id.clone());
            let cmd =
                match resolve_delete_for(&t_shift, &a_shift, true, true, i18n::Language::English) {
                    DeleteResolution::Command(cmd) => *cmd,
                    other => panic!("expected RemoveSeam, got {other:?}"),
                };
            h_shift.record(t_shift.clone());
            t_shift = authoring::apply(&t_shift, cmd).unwrap().template;

            assert_eq_templates("stage4", &t_agent, &t_card, &t_shift, false);

            let ga = t_agent.compile().unwrap();
            let gc = t_card.compile().unwrap();
            let gs = t_shift.compile().unwrap();
            assert_eq!(
                ga.contact_exclusions().collect::<Vec<_>>(),
                gc.contact_exclusions().collect::<Vec<_>>()
            );
            assert_eq!(
                ga.contact_exclusions().collect::<Vec<_>>(),
                gs.contact_exclusions().collect::<Vec<_>>()
            );
            assert_eq!(ga.extra_seam_exclusions, gc.extra_seam_exclusions);
            assert_eq!(ga.extra_seam_exclusions, gs.extra_seam_exclusions);
            for k in 0..ga.seams.len() {
                assert_eq!(ga.seams[k].weld_pairs, gc.seams[k].weld_pairs);
                assert_eq!(ga.seams[k].weld_pairs, gs.seams[k].weld_pairs);
            }
        }

        // Undo & Redo across all 4 stages stay byte-identical across all three paths.
        for step in 1..=4 {
            t_agent = h_agent.restore(&t_agent, false).unwrap().template;
            t_card = h_card.restore(&t_card, false).unwrap().template;
            t_shift = h_shift.restore(&t_shift, false).unwrap().template;
            assert_eq_templates(
                &format!("undo_{step}"),
                &t_agent,
                &t_card,
                &t_shift,
                matches!(step, 1 | 2),
            );
        }
        for step in 1..=4 {
            t_agent = h_agent.restore(&t_agent, true).unwrap().template;
            t_card = h_card.restore(&t_card, true).unwrap().template;
            t_shift = h_shift.restore(&t_shift, true).unwrap().template;
            assert_eq_templates(
                &format!("redo_{step}"),
                &t_agent,
                &t_card,
                &t_shift,
                matches!(step, 2 | 3),
            );
        }
    }

    #[test]
    fn add_seam_layer_clears_3d_modal_tools_and_cards_like_tool_switch() {
        use super::super::measure3d_ui::MeasureKind;

        let edge = a4_ref("host", "edge_2", [0.0, 1.0]);
        let at = egui::pos2(200., 160.);

        // Reproducer (review L1): active 3D modal tools (eyedropper, measure3d) plus open
        // seam_card / board_menu in both Tool::Edit and Tool::Sew must be cleared cleanly.
        for (tool_label, start_tool) in [("Edit", Tool::Edit), ("Sew", Tool::Sew)] {
            for modal in ["eyedropper", "measure3d", "none"] {
                let mut a = AuthoringUi {
                    tool: start_tool,
                    ..Default::default()
                };
                match modal {
                    "eyedropper" => a.eyedropper = true,
                    "measure3d" => a.measure3d.kind = Some(MeasureKind::BodyTape),
                    _ => {}
                }
                a.trim_placement = Some(true);
                a.selection.seam = Some("seam_1".into());
                a.selection.seam_card = Some(at);
                a.selection.board_menu = Some((egui::pos2(40., 40.), 1));

                // Mirror Atelier::begin_add_seam_layer: set_authoring_tool(Tool::Sew, false)
                // enters via begin_tool_switch(Tool::Sew, false), then calls start_add_seam_layer.
                let switched = a.begin_tool_switch(Tool::Sew, false);
                assert_eq!(
                    switched,
                    start_tool != Tool::Sew || modal != "none",
                    "tool={tool_label} modal={modal}"
                );
                if switched {
                    a.tool = Tool::Sew;
                }
                start_add_seam_layer(&mut a, edge.clone(), at);

                assert!(a.tool == Tool::Sew, "tool={tool_label} modal={modal}");
                assert!(!a.eyedropper, "tool={tool_label} modal={modal}");
                assert!(
                    a.measure3d.kind.is_none(),
                    "tool={tool_label} modal={modal}"
                );
                assert!(!a.has_3d_modal_tool(), "tool={tool_label} modal={modal}");
                assert!(
                    a.trim_placement.is_none(),
                    "tool={tool_label} modal={modal}"
                );
                assert!(
                    a.selection.seam.is_none(),
                    "tool={tool_label} modal={modal}"
                );
                assert!(
                    a.selection.seam_card.is_none(),
                    "tool={tool_label} modal={modal}"
                );
                assert!(
                    a.selection.board_menu.is_none(),
                    "tool={tool_label} modal={modal}"
                );
                assert_eq!(a.sewing.card, Some(at));
                assert_eq!(a.ends.len(), 1);
                assert!(a4_same_ref(&a.ends[0], &edge));
            }
        }
    }

    #[test]
    fn edit_tool_edge_click_preserves_ends_t_and_status_while_sew_tool_updates_them() {
        use glam::DVec3;

        let mut t = a4_sewing_template(&[
            ("host", 0.40, 0.30, DVec3::new(0.0, 1.0, 0.0), DVec3::ZERO),
            ("p_a", 0.40, 0.30, DVec3::new(0.40, 1.0, 0.005), DVec3::ZERO),
        ]);
        t.seams = vec![a4_seam_spec(
            "seam_1",
            a4_ref("host", "edge_1", [0.0, 1.0]),
            a4_ref("p_a", "edge_1", [0.0, 1.0]),
            false,
            false,
        )];
        let g = t.compile().unwrap();
        let unsewn_a = a4_ref("host", "edge_2", [0.0, 1.0]);
        let unsewn_b = a4_ref("p_a", "edge_4", [0.0, 1.0]);
        let sewn_e = a4_ref("host", "edge_1", [0.0, 1.0]);
        let pos = egui::pos2(120., 120.);

        // Review L2: in Tool::Edit, clicking an edge (unsewn or sewn, with or without Shift)
        // must leave ends_t, reverse, ends, and status completely untouched.
        for (edge, shift) in [
            (unsewn_a.clone(), false),
            (unsewn_a.clone(), true),
            (sewn_e.clone(), false),
        ] {
            let mut a = AuthoringUi {
                tool: Tool::Edit,
                ends: vec![unsewn_a.clone(), unsewn_b.clone()],
                ends_t: vec![0.3, 0.8],
                reverse: true,
                ..Default::default()
            };
            let mut status = "Prior status".to_string();
            pick_sewing_boundary_in(
                &t,
                &g,
                &g.initial_state.x,
                &mut a,
                &mut status,
                i18n::Language::English,
                edge,
                0.75,
                pos,
                shift,
            );
            assert_eq!(a.ends_t, vec![0.3, 0.8]);
            assert!(a.reverse);
            assert_eq!(a.ends.len(), 2);
            assert_eq!(status, "Prior status");
        }

        // The same clicks in Tool::Sew still update ends_t, reverse, and sewing status.
        let mut sew_ui = AuthoringUi {
            tool: Tool::Sew,
            ..Default::default()
        };
        let mut status = "Prior status".to_string();
        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut sew_ui,
            &mut status,
            i18n::Language::English,
            unsewn_a,
            0.75,
            pos,
            false,
        );
        assert_eq!(sew_ui.ends.len(), 1);
        assert_eq!(sew_ui.ends_t, vec![0.75]);
        assert_eq!(
            status,
            "First edge selected · click the second edge in either view"
        );

        pick_sewing_boundary_in(
            &t,
            &g,
            &g.initial_state.x,
            &mut sew_ui,
            &mut status,
            i18n::Language::English,
            unsewn_b,
            0.25,
            pos,
            false,
        );
        assert_eq!(sew_ui.ends.len(), 2);
        assert_eq!(sew_ui.ends_t, vec![0.75, 0.25]);
        assert_eq!(
            status,
            "Seam preview ready · click Sew beside the cursor or press Enter"
        );
    }
}
