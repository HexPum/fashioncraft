//! Existing seam selection/deletion is available independently of sewing mode.
use super::{authoring_ui::Tool, board::same_edge, *};
use fashioncraft::{authoring::Command, garment::seam::BoundaryRef};

/// Where a new tear opens a seam: its middle fifth.
const NEW_TEAR: [f64; 2] = [0.4, 0.6];

/// Whether `seam` references `piece` on any segment (including chain tails), or matches
/// all seams when `piece` is `None`.
pub(super) fn seam_matches_piece(
    seam: &fashioncraft::garment::seam::SeamSpec,
    piece: Option<&str>,
) -> bool {
    piece.is_none_or(|p| seam.references().any(|r| r.panel == p))
}

/// Boundary reference selected when clicking a row for `seam` while `chosen_piece` is selected:
/// picks the first reference in `seam.references()` (`a`, `a_tail`, `b`, `b_tail`) matching
/// `chosen_piece`, falling back to `seam.a` when no piece is chosen or none matches.
pub(super) fn seam_row_reference(
    seam: &fashioncraft::garment::seam::SeamSpec,
    chosen_piece: Option<&str>,
) -> BoundaryRef {
    chosen_piece
        .and_then(|piece| seam.references().find(|r| r.panel == piece))
        .unwrap_or(&seam.a)
        .clone()
}

/// Applies the `todo.select` selection transition from the Piece seam table.
pub(super) fn select_seam_row_in(authoring: &mut AuthoringUi, edge: BoundaryRef, id: String) {
    authoring.tool = Tool::Edit;
    authoring.ends.clear();
    authoring.ends_t.clear();
    super::board::select_boundary_in(authoring, edge);
    authoring.selection.seam = Some(id);
    authoring.selection.all_seams = false;
    authoring.selection.seam_card = None;
}

impl Atelier {
    pub(super) fn edge_seams(&self) -> Vec<String> {
        self.project
            .template
            .seams
            .iter()
            .filter(|s| {
                self.authoring
                    .edge
                    .as_ref()
                    .is_some_and(|e| s.references().any(|r| same_edge(e, r)))
            })
            .map(|s| s.id.clone())
            .collect()
    }
    pub(super) fn seam_edge_highlighted(&self, edge: &BoundaryRef) -> bool {
        if self.authoring.selection.all_seams {
            return self
                .project
                .template
                .seams
                .iter()
                .any(|s| s.references().any(|r| same_edge(edge, r)));
        }
        if let Some(id) = &self.authoring.selection.seam
            && let Some(seam) = self.project.template.seams.iter().find(|s| &s.id == id)
        {
            return seam.references().any(|r| same_edge(edge, r));
        }
        self.authoring.edge.as_ref().is_some_and(|selected| {
            same_edge(selected, edge)
                || self.project.template.seams.iter().any(|s| {
                    s.references().any(|r| same_edge(selected, r))
                        && s.references().any(|r| same_edge(edge, r))
                })
        })
    }
    pub(super) fn remove_seam(&mut self, seam: String) -> bool {
        let ui_lang = self.prefs.language;
        if self.edit(Command::RemoveSeam { seam }) {
            self.authoring.selection.seam = None;
            self.authoring.selection.seam_card = None;
            self.status =
                i18n::tr(ui_lang, "Seam removed · drape preserved · Ctrl+Z to undo").into();
            true
        } else {
            false
        }
    }
    /// Properties › Piece › Seams: every seam as one compact row (its colour, name, the
    /// pieces it joins and its kind), and the chosen seam's settings below in two columns,
    /// names on the left and values on the right, as desktop cloth tools lay them out.
    pub(super) fn existing_seams(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        let mut todo = SeamActions::default();
        // With a piece chosen, its own seams; otherwise all of them.
        let piece = self.authoring.selected.clone();
        let shown = self
            .project
            .template
            .seams
            .iter()
            .filter(|s| seam_matches_piece(s, piece.as_deref()))
            .count();
        egui::CollapsingHeader::new(super::workspace::section(format!(
            "{} ({shown})",
            i18n::tr(
                ui_lang,
                if piece.is_some() {
                    "Seams of this piece"
                } else {
                    "Seams"
                }
            ),
        )))
        .id_salt("existing_seams")
        .default_open(true)
        .open(self.authoring.selection.all_seams.then_some(true))
        .show(ui, |ui| {
            if self.project.template.seams.is_empty() {
                ui.small(i18n::tr(ui_lang, "No seams. Sewing links two boundaries."));
                return;
            }
            if self.authoring.selection.all_seams {
                self.all_seams_actions(ui, &mut todo);
            }
            self.seam_table(ui, &mut todo);
        });
        for id in self.edge_seams() {
            self.seam_details(ui, &id, &mut todo);
        }
        self.apply_seam_actions(todo);
        ui.separator();
    }

    /// What to do with seams once the panel is drawn.
    fn apply_seam_actions(&mut self, todo: SeamActions) {
        let ui_lang = self.prefs.language;
        if let Some((edge, id)) = todo.select {
            self.set_authoring_tool(Tool::Edit, false);
            self.cancel_preview();
            select_seam_row_in(&mut self.authoring, edge, id);
        }
        if let Some((seams, active)) = todo.switch {
            let count = seams.len();
            if self.edit(Command::SetSeamsActive { seams, active }) {
                self.status = format!(
                    "{} {}",
                    super::garment_display::counted(count, "seam", "seams"),
                    if active { "on" } else { "off" }
                );
            }
        }
        if todo.remove_all {
            let seams: Vec<String> = self
                .project
                .template
                .seams
                .iter()
                .map(|s| s.id.clone())
                .collect();
            if self.edit(Command::RemoveSeams { seams }) {
                self.authoring.selection.all_seams = false;
                self.authoring.selection.seam = None;
                self.status = i18n::tr(ui_lang, "Seams deleted · Ctrl+Z to undo").into();
            }
        }
        if let Some(seam) = todo.remove {
            self.remove_seam(seam);
        }
        if let Some(seam) = todo.merge {
            self.merge_along_seam(seam);
        }
        if let Some(id) = todo.edit {
            self.begin_seam_edit(&id);
        }
        if let Some(id) = todo.walk {
            self.start_seam_walk(id);
        }
    }

    /// Edit › Select all seams: switch them all on or off, or delete them.
    fn all_seams_actions(&mut self, ui: &mut egui::Ui, todo: &mut SeamActions) {
        let ui_lang = self.prefs.language;
        let all: Vec<String> = self
            .project
            .template
            .seams
            .iter()
            .map(|s| s.id.clone())
            .collect();
        ui.label(format!(
            "{} {}",
            all.len(),
            i18n::tr(ui_lang, "seams selected")
        ));
        ui.horizontal_wrapped(|ui| {
            if ui.button(i18n::tr(ui_lang, "Switch off")).clicked() {
                todo.switch = Some((all.clone(), false));
            }
            if ui.button(i18n::tr(ui_lang, "Switch on")).clicked() {
                todo.switch = Some((all.clone(), true));
            }
            if ui
                .button(i18n::tr(ui_lang, "Delete them"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Delete every seam in one step; Ctrl+Z brings them back",
                ))
                .clicked()
            {
                todo.remove_all = true;
            }
            if ui.button(i18n::tr(ui_lang, "Clear selection")).clicked() {
                self.authoring.selection.all_seams = false;
            }
        });
        ui.separator();
    }

    /// The seams, one row each: a click chooses one; its pencil edits its ranges and its bin
    /// deletes it, both shown on the chosen row and under the pointer.
    fn seam_table(&mut self, ui: &mut egui::Ui, todo: &mut SeamActions) {
        let ui_lang = self.prefs.language;
        let names: std::collections::HashMap<&str, &str> = self
            .project
            .template
            .panels
            .iter()
            .map(|p| (p.id.as_str(), p.name.as_str()))
            .collect();
        let piece =
            |id: &str| i18n::piece_display_name(ui_lang, names.get(id).copied().unwrap_or(id));
        let chosen = self.edge_seams();
        let width = ui.available_width().max(220.);
        let columns = SeamColumns::new(width);
        let weak = ui.visuals().weak_text_color();
        let ink = ui.visuals().text_color();
        let accent = super::workspace::accent(ui.visuals());
        // Column titles.
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 20.), egui::Sense::hover());
        for (x, title) in [
            (columns.name, "Name"),
            (
                columns.joins,
                if columns.joins < columns.kind {
                    "Joins"
                } else {
                    ""
                },
            ),
            (columns.kind, "Type"),
        ] {
            ui.painter().text(
                egui::pos2(rect.left() + x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                i18n::tr(ui_lang, title),
                egui::FontId::proportional(11.),
                weak,
            );
        }
        let chosen_piece = self.authoring.selected.clone();
        let lengths = fashioncraft::garment::grading::apply::seam_lengths(&self.project.template);
        let seams: Vec<_> = self
            .project
            .template
            .seams
            .iter()
            .filter(|s| seam_matches_piece(s, chosen_piece.as_deref()))
            .cloned()
            .collect();
        for seam in &seams {
            let (rect, row) = ui.allocate_exact_size(Vec2::new(width, 26.), egui::Sense::click());
            let picked = self.authoring.selection.all_seams
                || self.authoring.selection.seam.as_ref() == Some(&seam.id)
                || chosen.contains(&seam.id);
            let off = self.project.template.inactive_seams.contains(&seam.id);
            let hovered = row.hovered() || ui.rect_contains_pointer(rect);
            if ui.is_rect_visible(rect) {
                let fill = if picked {
                    accent.gamma_multiply(0.16)
                } else if hovered {
                    ui.visuals().widgets.hovered.bg_fill
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(rect, 3., fill);
                let number = self
                    .project
                    .template
                    .seams
                    .iter()
                    .position(|s| s.id == seam.id)
                    .unwrap_or(0);
                paint_seam_chip(
                    ui.painter(),
                    egui::pos2(rect.left() + columns.dot, rect.center().y),
                    number,
                    &self.project.template.seams,
                    15.,
                );
                let text = |ui: &egui::Ui, text: String, color: Color32, x: f32, until: f32| {
                    let galley = egui::WidgetText::from(egui::RichText::new(text).color(color))
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            (until - x - 6.).max(10.),
                            egui::TextStyle::Body,
                        );
                    ui.painter().galley(
                        egui::pos2(rect.left() + x, rect.center().y - galley.size().y * 0.5),
                        galley,
                        color,
                    );
                };
                let base_name = i18n::seam_display_name(ui_lang, &seam.id);
                let name = if off {
                    format!("{base_name} ({})", i18n::tr(ui_lang, "off"))
                } else {
                    base_name
                };
                text(
                    ui,
                    name,
                    if off { weak } else { ink },
                    columns.name,
                    columns.joins,
                );
                if columns.joins < columns.kind {
                    text(
                        ui,
                        joined(&piece(&seam.a.panel), &piece(&seam.b.panel)),
                        weak,
                        columns.joins,
                        columns.kind,
                    );
                }
                // The kind, or the length difference when the sides differ with no ease.
                let mismatch = lengths
                    .get(&seam.id)
                    .filter(|l| super::board_display::seam_mismatched(**l, seam.allow_ease));
                match mismatch {
                    Some(l) => text(
                        ui,
                        super::board_display::delta_text(l.1 - l.0),
                        Color32::from_rgb(0xff, 0xc1, 0x4d),
                        columns.kind,
                        columns.actions,
                    ),
                    None => text(
                        ui,
                        format!("{}:{}", 1 + seam.a_tail.len(), 1 + seam.b_tail.len()),
                        weak,
                        columns.kind,
                        columns.actions,
                    ),
                }
            }
            let mut acted = false;
            if picked || hovered {
                let size = Vec2::splat(22.);
                let walk_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + columns.actions, rect.center().y - 11.),
                    size,
                );
                let edit_rect = walk_rect.translate(Vec2::new(24., 0.));
                let bin_rect = edit_rect.translate(Vec2::new(24., 0.));
                for (r, icon, tip, key) in [
                    (walk_rect, icons::Icon::Seam, "Walk seam", "walk"),
                    (edit_rect, icons::Icon::Edit, "Edit ranges / chain…", "edit"),
                    (
                        bin_rect,
                        icons::Icon::Trash,
                        "Delete this seam only",
                        "delete",
                    ),
                ] {
                    let response = ui
                        .interact(
                            r,
                            ui.id().with(("seam-row", &seam.id, key)),
                            egui::Sense::click(),
                        )
                        .on_hover_text(i18n::tr(ui_lang, tip));
                    if response.hovered() {
                        ui.painter()
                            .rect_filled(r, 3., ui.visuals().widgets.hovered.bg_fill);
                    }
                    icons::glyph(ui.painter(), r.shrink(4.), icon, ink, 1.4);
                    if response.clicked() {
                        acted = true;
                        match key {
                            "walk" => todo.walk = Some(seam.id.clone()),
                            "edit" => todo.edit = Some(seam.id.clone()),
                            _ => todo.remove = Some(seam.id.clone()),
                        }
                    }
                }
            }
            let edge_name = |edge: Option<&str>| {
                edge.map_or_else(
                    || i18n::tr(ui_lang, "boundary").to_owned(),
                    |e| i18n::boundary_display_name(ui_lang, e),
                )
            };
            let row = row.on_hover_text(format!(
                "{} · {} / {} ↔ {} / {} · {}:{}",
                i18n::seam_display_name(ui_lang, &seam.id),
                piece(&seam.a.panel),
                edge_name(seam.a.edge.as_deref()),
                piece(&seam.b.panel),
                edge_name(seam.b.edge.as_deref()),
                1 + seam.a_tail.len(),
                1 + seam.b_tail.len()
            ));
            if row.clicked() && !acted {
                todo.select = Some((
                    seam_row_reference(seam, chosen_piece.as_deref()),
                    seam.id.clone(),
                ));
            }
        }
    }

    /// The chosen seam's settings, names on the left and values on the right.
    fn seam_details(&mut self, ui: &mut egui::Ui, id: &str, todo: &mut SeamActions) {
        let ui_lang = self.prefs.language;
        let Some(seam) = self
            .project
            .template
            .seams
            .iter()
            .find(|s| s.id == id)
            .cloned()
        else {
            return;
        };
        let piece = |panel: &str| {
            let raw = self
                .project
                .template
                .panels
                .iter()
                .find(|p| p.id == panel)
                .map_or(panel, |p| p.name.as_str());
            i18n::piece_display_name(ui_lang, raw)
        };
        let edge_name = |edge: Option<&str>| {
            edge.map_or_else(
                || i18n::tr(ui_lang, "boundary").to_owned(),
                |e| i18n::boundary_display_name(ui_lang, e),
            )
        };
        let side_a = format!(
            "{} · {}",
            piece(&seam.a.panel),
            edge_name(seam.a.edge.as_deref())
        );
        let side_b = format!(
            "{} · {}",
            piece(&seam.b.panel),
            edge_name(seam.b.edge.as_deref())
        );
        let accent = super::workspace::accent(ui.visuals());
        ui.add_space(6.);
        ui.horizontal(|ui| {
            let number = self
                .project
                .template
                .seams
                .iter()
                .position(|s| s.id == id)
                .unwrap_or(0);
            seam_chip(ui, number, &self.project.template.seams, 15.);
            let seam_word = i18n::tr(ui_lang, "Seam");
            let display_id = i18n::seam_display_name(ui_lang, id);
            let detail = display_id
                .strip_prefix(seam_word)
                .map(str::trim_start)
                .filter(|rest| !rest.is_empty())
                .unwrap_or(display_id.as_str());
            ui.label(egui::RichText::new(seam_word).strong().color(accent));
            ui.label(egui::RichText::new(detail).weak());
        });
        let label = |ui: &mut egui::Ui, text: &'static str| {
            ui.label(egui::RichText::new(i18n::tr(ui_lang, text)).weak());
        };
        egui::Grid::new(("seam-details", id))
            .num_columns(2)
            .spacing([14., 6.])
            .min_col_width(96.)
            .show(ui, |ui| {
                label(ui, "Side A");
                ui.label(&side_a);
                ui.end_row();
                label(ui, "Side B");
                ui.label(&side_b);
                ui.end_row();
                label(ui, "Type");
                ui.label(format!(
                    "{}:{} {}",
                    1 + seam.a_tail.len(),
                    1 + seam.b_tail.len(),
                    i18n::tr(ui_lang, "segments")
                ));
                ui.end_row();
                label(ui, "Active");
                let mut active = !self.project.template.inactive_seams.contains(id);
                if ui
                    .checkbox(&mut active, "")
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "An inactive seam stays in the document but is not sewn",
                    ))
                    .changed()
                {
                    todo.switch = Some((vec![id.to_owned()], active));
                }
                ui.end_row();
                label(ui, "Fold angle");
                self.seam_fold_controls(ui, id);
                ui.end_row();
                label(ui, "Zipper");
                self.seam_zipper_controls(ui, id);
                ui.end_row();
                label(ui, "Breaks at");
                self.seam_strength_controls(ui, id);
                ui.end_row();
            });
        self.seam_tear_controls(ui, id);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(i18n::tr(ui_lang, "Walk seam"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Roll side B along stationary side A on the 2D board to check ease and notches",
                ))
                .clicked()
            {
                todo.walk = Some(id.to_owned());
            }
            let button = ui.button(i18n::tr(ui_lang, "Edit ranges / chain…"));
            self.smoke_target_ui(ui, "edit_seam", button.rect);
            if button.clicked() {
                todo.edit = Some(id.to_owned());
            }
            if ui
                .button(i18n::tr(ui_lang, "Merge the two pieces here"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Join the pieces this seam sews edge to edge into one piece; the seam goes away",
                ))
                .clicked()
            {
                todo.merge = Some(id.to_owned());
            }
            let button = ui.button(i18n::tr(ui_lang, "Delete the seam")).on_hover_text(
                i18n::tr(ui_lang, "Free both boundaries without deleting the fabric. Shortcut: Del. Undo: Ctrl+Z."),
            );
            self.smoke_target("remove_seam", button.rect.center());
            if button.clicked() {
                todo.remove = Some(id.to_owned());
            }
        });
    }
}

/// "front ↔ back" for pieces named "tshirt front" and "tshirt back": a first word both names
/// share says nothing in a narrow column.
fn joined(a: &str, b: &str) -> String {
    let shared = match (a.split_once(' '), b.split_once(' ')) {
        (Some((first_a, rest_a)), Some((first_b, rest_b))) if first_a == first_b => {
            Some((rest_a, rest_b))
        }
        _ => None,
    };
    let (a, b) = shared.unwrap_or((a, b));
    format!("{a} ↔ {b}")
}

/// What the seams panel was asked to do this frame, done once it is drawn.
#[derive(Default)]
struct SeamActions {
    select: Option<(BoundaryRef, String)>,
    switch: Option<(Vec<String>, bool)>,
    remove: Option<String>,
    remove_all: bool,
    merge: Option<String>,
    edit: Option<String>,
    walk: Option<String>,
}

/// Where the columns of the seams table start, from the row's left edge.
/// A numbered seam chip of `size` pixels at `centre`: the seam's place in the seam list from 1,
/// on its colour, the same chip the 2D board draws beside the sewn edges.
pub(super) fn paint_seam_chip(
    painter: &egui::Painter,
    centre: egui::Pos2,
    index: usize,
    seams: &[fashioncraft::garment::seam::SeamSpec],
    size: f32,
) {
    let tone = seams.get(index).map_or_else(
        || super::board_display::seam_tone(index, false),
        |s| super::seam_links::seam_color(seams, &s.id, false),
    );
    painter.circle_filled(centre, size * 0.5, tone);
    painter.text(
        centre,
        egui::Align2::CENTER_CENTER,
        (index + 1).to_string(),
        egui::FontId::monospace(size * 0.6),
        super::board_display::chip_ink(false),
    );
}

/// [`paint_seam_chip`] laid out in a row.
pub(super) fn seam_chip(
    ui: &mut egui::Ui,
    index: usize,
    seams: &[fashioncraft::garment::seam::SeamSpec],
    size: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint_seam_chip(ui.painter(), rect.center(), index, seams, size);
}

struct SeamColumns {
    dot: f32,
    name: f32,
    joins: f32,
    kind: f32,
    actions: f32,
}

impl SeamColumns {
    /// Below this width the Joins column gives its room to the names (it stays in the row's
    /// tooltip).
    const JOINS_FROM: f32 = 360.;

    fn new(width: f32) -> Self {
        let actions = width - 74.;
        let kind = actions - 38.;
        let name = 26.;
        let joins = if width < Self::JOINS_FROM {
            kind
        } else {
            name + (kind - name) * 0.56
        };
        Self {
            dot: 11.,
            name,
            joins,
            kind,
            actions,
        }
    }
}

impl Atelier {
    /// Tears of a seam (3D Garment › Tear): stretches left unsewn, as a rip, each from and to
    /// a share of the seam's length; tear another stretch, change one, or mend them.
    pub(super) fn seam_tear_controls(&mut self, ui: &mut egui::Ui, id: &str) {
        let ui_lang = self.prefs.language;
        let tears = self
            .project
            .template
            .seam_tears
            .get(id)
            .cloned()
            .unwrap_or_default();
        let mut wanted: Option<Vec<[f64; 2]>> = None;
        super::workspace::prop_row(ui, i18n::tr(ui_lang, "Tears"), |ui| {
            if ui
                .small_button(i18n::tr(ui_lang, "Tear"))
                .on_hover_text(i18n::tr(ui_lang, "Open a stretch of this seam, as a rip"))
                .clicked()
            {
                let mut next = tears.clone();
                next.push(NEW_TEAR);
                wanted = Some(next);
            }
            if !tears.is_empty() && ui.small_button(i18n::tr(ui_lang, "Mend all")).clicked() {
                wanted = Some(vec![]);
            }
        });
        for (k, tear) in tears.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_space(12.);
                let mut edited = tear.map(|s| s * 100.);
                let mut commit = false;
                for (n, value) in edited.iter_mut().enumerate() {
                    if n == 1 {
                        ui.label("–");
                    }
                    let r = ui.add(
                        egui::DragValue::new(value)
                            .range(0.0..=100.0)
                            .speed(0.5)
                            .fixed_decimals(0)
                            .suffix(" %"),
                    );
                    commit |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
                if commit && edited[1] > edited[0] {
                    let mut next = tears.clone();
                    next[k] = edited.map(|s| s / 100.);
                    wanted = Some(next);
                }
                if ui
                    .small_button(i18n::tr(ui_lang, "Mend"))
                    .on_hover_text(i18n::tr(ui_lang, "Sew this stretch again"))
                    .clicked()
                {
                    let mut next = tears.clone();
                    next.remove(k);
                    wanted = Some(next);
                }
            });
        }
        if let Some(tears) = wanted {
            self.edit(Command::SetSeamTears {
                seam: id.into(),
                tears,
            });
        }
    }

    /// 3D Garment › Tear › Tear seam: open the middle fifth of the chosen seam.
    pub(super) fn tear_chosen_seam(&mut self) -> Result<(), String> {
        let seam = self
            .chosen_seam()
            .ok_or("Select a seam (or a sewn segment) first")?;
        let mut tears = self
            .project
            .template
            .seam_tears
            .get(&seam.id)
            .cloned()
            .unwrap_or_default();
        tears.push(NEW_TEAR);
        if !self.edit(Command::SetSeamTears {
            seam: seam.id.clone(),
            tears,
        }) {
            return Err(self.status.clone());
        }
        self.authoring
            .select_seam_in(&self.project.template, seam.id.clone());
        self.prefs.workspace.show_inspector();
        self.status = format!(
            "Seam {} torn from 40 to 60 % · change it under Tears · simulate to see it open",
            seam.id
        );
        Ok(())
    }

    /// 3D Garment › Tear › Edit tears: show the chosen seam's tears in the inspector.
    pub(super) fn edit_tears(&mut self) -> Result<(), String> {
        let seam = self
            .chosen_seam()
            .ok_or("Select a seam (or a sewn segment) first")?;
        self.authoring
            .select_seam_in(&self.project.template, seam.id.clone());
        self.prefs.workspace.show_inspector();
        self.status = format!("Tears of seam {} are under Tears in the inspector", seam.id);
        Ok(())
    }

    /// Merge the pieces a seam joins into one, as one undo step.
    pub(super) fn merge_along_seam(&mut self, seam: String) -> bool {
        if self.edit(fashioncraft::authoring::Command::MergeAlongSeam { seam }) {
            self.authoring.edge = None;
            self.authoring.selection.seam = None;
            self.status = super::authoring_ui::status_with_archived_notice(
                "Pieces merged along the seam",
                self.authoring.last_dropped_archived_seams,
            );
            return true;
        }
        false
    }

    /// A zipper along the selected seam: put it on or take it off, slide it closed or open (only
    /// the closed share is sewn) and set its tape width.
    fn seam_zipper_controls(&mut self, ui: &mut egui::Ui, seam: &str) {
        let ui_lang = self.prefs.language;
        use fashioncraft::garment::template::SeamZipper;
        let current = self.project.template.seam_zippers.get(seam).cloned();
        let mut wanted: Option<Option<SeamZipper>> = None;
        ui.horizontal_wrapped(|ui| {
            let mut on = current.is_some();
            if ui
                .checkbox(&mut on, "")
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "A zipper along this seam: only the share its slider has closed is sewn",
                ))
                .clicked()
            {
                wanted = Some(current.is_none().then(SeamZipper::default));
            }
            if let Some(zipper) = &current {
                let mut edited = zipper.clone();
                let mut closed = edited.closed * 100.;
                let r = super::workspace::slim(
                    ui,
                    egui::Slider::new(&mut closed, 0.0..=100.0)
                        .fixed_decimals(0)
                        .suffix(" %"),
                )
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "How far the slider has closed it, from the seam's start: 0 % open and \
                         apart, 100 % closed",
                ));
                let mut commit = r.drag_stopped() || (r.changed() && !r.dragged());
                edited.closed = (closed / 100.).clamp(0., 1.);
                let mut width = edited.width_m * 1000.;
                let r = ui
                    .add(
                        egui::DragValue::new(&mut width)
                            .range(2.0..=50.0)
                            .speed(0.2)
                            .fixed_decimals(1)
                            .suffix(" mm"),
                    )
                    .on_hover_text(i18n::tr(ui_lang, "Tape width"));
                commit |= r.drag_stopped() || (r.changed() && !r.dragged());
                edited.width_m = width / 1000.;
                if commit && &edited != zipper {
                    wanted = Some(Some(edited));
                }
            }
        });
        if let Some(zipper) = wanted {
            self.edit(fashioncraft::authoring::Command::SetSeamZipper {
                seam: seam.into(),
                zipper,
            });
        }
    }

    /// The angle at which the selected seam's pieces meet (180° flat) and its strength.
    fn seam_fold_controls(&mut self, ui: &mut egui::Ui, seam: &str) {
        let ui_lang = self.prefs.language;
        use fashioncraft::garment::template::SeamFold;
        let current = self.project.template.seam_folds.get(seam).cloned();
        let mut wanted: Option<Option<SeamFold>> = None;
        ui.horizontal(|ui| {
            let mut on = current.is_some();
            if ui
                .checkbox(&mut on, "")
                .on_hover_text(i18n::tr(ui_lang, "Make the two pieces meet at an angle across this seam, like a pressed collar or a turned facing"))
                .clicked()
            {
                wanted = Some(current.is_none().then_some(SeamFold {
                    angle: 90.,
                    strength: 10.,
                }));
            }
            if let Some(fold) = &current {
                let mut edited = fold.clone();
                let mut commit = false;
                let r = ui
                    .add(
                        egui::DragValue::new(&mut edited.angle)
                            .range(0.0..=360.0)
                            .speed(1.0)
                            .fixed_decimals(0)
                            .suffix("°"),
                    )
                    .on_hover_text(i18n::tr(ui_lang, "180° is flat; less folds toward the pieces' front, more away from it"));
                commit |= r.drag_stopped() || (r.changed() && !r.dragged());
                let r = ui
                    .add(
                        egui::DragValue::new(&mut edited.strength)
                            .range(1.0..=1000.0)
                            .speed(0.5)
                            .fixed_decimals(0)
                            .prefix("×"),
                    )
                    .on_hover_text(i18n::tr(ui_lang, "Bending stiffness across the seam, times the fabric's"));
                commit |= r.drag_stopped() || (r.changed() && !r.dragged());
                if commit && &edited != fold {
                    wanted = Some(Some(edited));
                }
            }
        });
        if let Some(fold) = wanted {
            self.edit(fashioncraft::authoring::Command::SetSeamFold {
                seam: seam.into(),
                fold,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_shared_first_word_is_left_out_of_the_joins_column() {
        assert_eq!(super::joined("tshirt front", "tshirt back"), "front ↔ back");
        assert_eq!(super::joined("Delantero", "Espalda"), "Delantero ↔ Espalda");
        assert_eq!(
            super::joined("sleeve left", "cuff left"),
            "sleeve left ↔ cuff left"
        );
    }

    #[test]
    fn hostile_a4_20_piece_seam_inspector_lists_tails_and_stacked_seams_with_count_parity() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use super::{seam_matches_piece, select_seam_row_in};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::{
            GarmentTemplate,
            meshing::MeshingSettings,
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
        };
        use glam::DVec2;

        let mut template = GarmentTemplate::two_panel_demo();
        template.version = 2;
        template.panels.clear();
        template.seams.clear();
        let fabric = template.fabrics[0].id.clone();
        for name in [
            "collar",
            "front_yoke",
            "left_back",
            "right_back",
            "facing",
            "pocket",
        ] {
            let edit = authoring::apply(
                &template,
                Command::Polygon {
                    points: vec![
                        DVec2::new(0.0, 0.0),
                        DVec2::new(0.20, 0.0),
                        DVec2::new(0.20, 0.20),
                        DVec2::new(0.0, 0.20),
                    ],
                    tangents: vec![],
                    meshing: MeshingSettings::default(),
                    fabric: fabric.clone(),
                    replace: false,
                },
            )
            .unwrap();
            template = edit.template;
            let p = template.panels.last_mut().unwrap();
            p.id = name.into();
            p.name = name.into();
        }
        let r = |panel: &str, edge: &str| BoundaryRef {
            panel: panel.into(),
            side: Side::Top,
            edge: Some(edge.into()),
            range: [0.0, 1.0],
            reversed: false,
        };
        template.seams = vec![
            SeamSpec {
                id: "s_neck_chain".into(),
                a: r("collar", "edge_3"),
                a_tail: vec![r("front_yoke", "edge_1")],
                b: r("left_back", "edge_1"),
                b_tail: vec![r("right_back", "edge_1")],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_facing_stack".into(),
                a: r("facing", "edge_3"),
                a_tail: vec![],
                b: r("left_back", "edge_1"),
                b_tail: vec![r("right_back", "edge_1")],
                reverse_b: false,
                allow_ease: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_right_trim".into(),
                a: r("right_back", "edge_1"),
                a_tail: vec![],
                b: r("pocket", "edge_1"),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_pocket_wrap".into(),
                a: r("pocket", "edge_2"),
                a_tail: vec![r("pocket", "edge_3")],
                b: r("left_back", "edge_2"),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
            },
        ];
        template.compile().unwrap();

        let filter_ids = |piece: Option<&str>| -> Vec<&str> {
            template
                .seams
                .iter()
                .filter(|s| seam_matches_piece(s, piece))
                .map(|s| s.id.as_str())
                .collect()
        };

        let yoke = filter_ids(Some("front_yoke"));
        assert_eq!(yoke, vec!["s_neck_chain"]);
        assert_eq!(yoke.len(), 1);

        let rback = filter_ids(Some("right_back"));
        assert_eq!(
            rback,
            vec!["s_neck_chain", "s_facing_stack", "s_right_trim"]
        );
        assert_eq!(rback.len(), 3);

        let pocket = filter_ids(Some("pocket"));
        assert_eq!(pocket, vec!["s_right_trim", "s_pocket_wrap"]);
        assert_eq!(pocket.len(), 2);

        let all = filter_ids(None);
        assert_eq!(
            all,
            vec![
                "s_neck_chain",
                "s_facing_stack",
                "s_right_trim",
                "s_pocket_wrap"
            ]
        );
        assert_eq!(all.len(), 4);

        let mut authoring = super::super::authoring_ui::AuthoringUi {
            tool: super::super::authoring_ui::Tool::Sew,
            ends: vec![r("collar", "edge_1")],
            ..Default::default()
        };
        let target_seam = template
            .seams
            .iter()
            .find(|s| s.id == "s_facing_stack")
            .unwrap();
        select_seam_row_in(
            &mut authoring,
            target_seam.a.clone(),
            "s_facing_stack".into(),
        );
        assert!(authoring.tool == super::super::authoring_ui::Tool::Edit);
        assert!(authoring.ends.is_empty());
        assert!(
            authoring.edge.as_ref().is_some_and(|e| {
                e.panel == target_seam.a.panel && e.edge == target_seam.a.edge
            })
        );
        assert_eq!(authoring.selection.seam.as_deref(), Some("s_facing_stack"));
        let del = resolve_delete_for(
            &template,
            &authoring,
            true,
            true,
            super::super::i18n::Language::English,
        );
        assert!(
            matches!(&del, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == "s_facing_stack")),
            "expected RemoveSeam(s_facing_stack), got {del:?}"
        );
    }

    #[test]
    fn hostile_afix_h14_clicking_seam_row_selects_chosen_piece_reference() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use super::{seam_row_reference, select_seam_row_in};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::{
            GarmentTemplate,
            meshing::MeshingSettings,
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
        };
        use glam::DVec2;

        let mut template = GarmentTemplate::two_panel_demo();
        template.version = 2;
        template.panels.clear();
        template.seams.clear();
        let fabric = template.fabrics[0].id.clone();
        for name in [
            "collar",
            "front_yoke",
            "left_back",
            "right_back",
            "facing",
            "pocket",
        ] {
            let edit = authoring::apply(
                &template,
                Command::Polygon {
                    points: vec![
                        DVec2::new(0.0, 0.0),
                        DVec2::new(0.20, 0.0),
                        DVec2::new(0.20, 0.20),
                        DVec2::new(0.0, 0.20),
                    ],
                    tangents: vec![],
                    meshing: MeshingSettings::default(),
                    fabric: fabric.clone(),
                    replace: false,
                },
            )
            .unwrap();
            template = edit.template;
            let p = template.panels.last_mut().unwrap();
            p.id = name.into();
            p.name = name.into();
        }
        let r = |panel: &str, edge: &str| BoundaryRef {
            panel: panel.into(),
            side: Side::Top,
            edge: Some(edge.into()),
            range: [0.0, 1.0],
            reversed: false,
        };
        template.seams = vec![
            SeamSpec {
                id: "s_neck_chain".into(),
                a: r("collar", "edge_3"),
                a_tail: vec![r("front_yoke", "edge_1")],
                b: r("left_back", "edge_1"),
                b_tail: vec![r("right_back", "edge_1")],
                reverse_b: false,
                allow_ease: false,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_facing_stack".into(),
                a: r("facing", "edge_3"),
                a_tail: vec![],
                b: r("left_back", "edge_1"),
                b_tail: vec![r("right_back", "edge_1")],
                reverse_b: false,
                allow_ease: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
            },
            SeamSpec {
                id: "s_pocket_wrap".into(),
                a: r("pocket", "edge_2"),
                a_tail: vec![r("pocket", "edge_3")],
                b: r("left_back", "edge_2"),
                b_tail: vec![],
                reverse_b: false,
                allow_ease: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
            },
        ];
        template.compile().unwrap();

        let click_row = |chosen_piece: Option<&str>, seam_id: &str| {
            let seam = template.seams.iter().find(|s| s.id == seam_id).unwrap();
            let mut authoring = super::super::authoring_ui::AuthoringUi {
                tool: super::super::authoring_ui::Tool::Sew,
                selected: chosen_piece.map(str::to_string),
                ends: vec![r("collar", "edge_1")],
                ..Default::default()
            };
            let edge = seam_row_reference(seam, authoring.selected.as_deref());
            select_seam_row_in(&mut authoring, edge, seam.id.clone());
            authoring
        };

        fn edge_id(a: &super::super::authoring_ui::AuthoringUi) -> Option<(&str, Option<&str>)> {
            a.edge
                .as_ref()
                .map(|e| (e.panel.as_str(), e.edge.as_deref()))
        }

        // 1. front_yoke in a_tail[0] of s_neck_chain
        let a1 = click_row(Some("front_yoke"), "s_neck_chain");
        assert_eq!(a1.selected.as_deref(), Some("front_yoke"));
        assert_eq!(edge_id(&a1), Some(("front_yoke", Some("edge_1"))));
        assert_eq!(a1.selection.seam.as_deref(), Some("s_neck_chain"));
        assert!(a1.tool == super::super::authoring_ui::Tool::Edit);

        // 2. left_back in b of s_facing_stack
        let a2 = click_row(Some("left_back"), "s_facing_stack");
        assert_eq!(a2.selected.as_deref(), Some("left_back"));
        assert_eq!(edge_id(&a2), Some(("left_back", Some("edge_1"))));
        assert_eq!(a2.selection.seam.as_deref(), Some("s_facing_stack"));

        // 3. right_back in b_tail[0] of s_facing_stack on 2-seam stacked edge + Delete resolution
        let a3 = click_row(Some("right_back"), "s_facing_stack");
        assert_eq!(a3.selected.as_deref(), Some("right_back"));
        assert_eq!(edge_id(&a3), Some(("right_back", Some("edge_1"))));
        assert_eq!(a3.selection.seam.as_deref(), Some("s_facing_stack"));
        let del = resolve_delete_for(
            &template,
            &a3,
            true,
            true,
            super::super::i18n::Language::English,
        );
        assert!(
            matches!(&del, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == "s_facing_stack")),
            "expected RemoveSeam(s_facing_stack), got {del:?}"
        );

        // 4. pocket appears in both a and a_tail[0] of s_pocket_wrap -> first match (edge_2)
        let a4 = click_row(Some("pocket"), "s_pocket_wrap");
        assert_eq!(a4.selected.as_deref(), Some("pocket"));
        assert_eq!(edge_id(&a4), Some(("pocket", Some("edge_2"))));
        assert_eq!(a4.selection.seam.as_deref(), Some("s_pocket_wrap"));

        // 5. None (global "Seams" list) -> falls back to seam.a
        let a5 = click_row(None, "s_facing_stack");
        assert_eq!(a5.selected.as_deref(), Some("facing"));
        assert_eq!(edge_id(&a5), Some(("facing", Some("edge_3"))));
        assert_eq!(a5.selection.seam.as_deref(), Some("s_facing_stack"));
    }
}
