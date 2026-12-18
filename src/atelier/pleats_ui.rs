//! Pleats window (2D Pattern › Pleats): lay knife, box or inverted box pleats across a piece
//! along its selected segment, as folded internal lines, optionally tacked shut at the segment.
use super::*;
use fashioncraft::garment::pleats::{DEPTH_RANGE_M, MAX_PLEATS, PleatKind};

pub(super) struct PleatsUi {
    pub open: bool,
    /// Opened as "Single pleat": one pleat, whatever `count` holds for the Pleats window.
    pub single: bool,
    pub count: usize,
    pub depth_mm: f64,
    pub kind: PleatKind,
    pub tack: bool,
}

impl Default for PleatsUi {
    fn default() -> Self {
        Self {
            open: false,
            single: false,
            count: 4,
            depth_mm: 20.,
            kind: PleatKind::Knife,
            tack: true,
        }
    }
}

impl PleatsUi {
    /// The window's English title: each menu entry names its own window.
    fn title(&self) -> &'static str {
        if self.single {
            "Single pleat"
        } else {
            "Pleats"
        }
    }

    /// How many pleats Lay pleats lays.
    fn laid_count(&self) -> usize {
        if self.single { 1 } else { self.count }
    }
}

impl Atelier {
    /// Open the pleats window, for one pleat when `single`.
    pub(super) fn open_pleats(&mut self, single: bool) {
        let ui = &mut self.authoring.pleats;
        ui.open = true;
        ui.single = single;
    }

    pub(super) fn pleats_window(&mut self, ctx: &egui::Context) {
        if !self.authoring.pleats.open {
            return;
        }
        let ui_lang = self.prefs.language;
        let t = |text| i18n::tr(ui_lang, text);
        let target = self
            .authoring
            .edge
            .as_ref()
            .and_then(|e| Some((e.panel.clone(), e.edge.clone()?)));
        let single = self.authoring.pleats.single;
        let title = t(self.authoring.pleats.title());
        let mut open = true;
        let mut action = None;
        let shown = egui::Window::new(title)
            .id(egui::Id::new("pleats_window"))
            .open(&mut open)
            .default_width(280.)
            .show(ctx, |ui| {
                match &target {
                    Some((panel, edge)) => {
                        let name = self
                            .project
                            .template
                            .panels
                            .iter()
                            .find(|p| &p.id == panel)
                            .map_or(panel.as_str(), |p| p.name.as_str());
                        ui.label(format!("{} · {edge}", name));
                    }
                    None => {
                        ui.label(t("Select the segment the pleats start from (a waist, a yoke) on the board"));
                    }
                }
                let pleats = &mut self.authoring.pleats;
                egui::Grid::new("pleats").num_columns(2).show(ui, |ui| {
                    if !single {
                        ui.label(t("Number of pleats"));
                        ui.add(egui::DragValue::new(&mut pleats.count).range(1..=MAX_PLEATS));
                        ui.end_row();
                    }
                    ui.label(t("Depth"));
                    ui.add(
                        egui::DragValue::new(&mut pleats.depth_mm)
                            .range(DEPTH_RANGE_M.start() * 1000.0..=DEPTH_RANGE_M.end() * 1000.0)
                            .speed(0.5)
                            .suffix(" mm"),
                    )
                    .on_hover_text(t("Knife pleats take up twice their depth of fabric; box and inverted box pleats take up four times their depth"));
                    ui.end_row();
                    ui.label(t("Kind"));
                    ui.horizontal(|ui| {
                        for (kind, label) in [
                            (PleatKind::Knife, "Knife"),
                            (PleatKind::Box, "Box pleat"),
                            (PleatKind::InvertedBox, "Inverted box"),
                        ] {
                            ui.selectable_value(&mut pleats.kind, kind, t(label));
                        }
                    });
                    ui.end_row();
                });
                ui.checkbox(&mut pleats.tack, t("Close each pleat at the segment"));
                ui.separator();
                action = dialog_buttons(ui, ui_lang, target.is_some());
            });
        // The window stays open while the segment is picked on the board, where Enter closes a
        // shape or ends a line and Esc cancels a draft: the keys are the window's only while the
        // pointer is over it.
        let over_window = shown.is_some_and(|w| w.response.contains_pointer());
        if action.is_none() {
            action = window_keys(ctx, target.is_some(), over_window);
        }
        let lay = matches!(action, Some(DialogAction::Apply | DialogAction::Ok));
        if matches!(action, Some(DialogAction::Ok | DialogAction::Cancel)) {
            open = false;
        }
        if lay && let Some((panel, edge)) = target {
            let pleats = &self.authoring.pleats;
            let count = pleats.laid_count();
            let command = fashioncraft::authoring::Command::AddPleats {
                panel,
                edge,
                count,
                depth_m: pleats.depth_mm / 1000.,
                kind: pleats.kind,
                tack: pleats.tack,
            };
            if self.edit(command) {
                self.status = format!("{count} {}", t("pleats laid · simulate to fold them"));
            }
        }
        if !open {
            self.authoring.pleats.open = false;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogAction {
    /// Lay the pleats and keep the window open.
    Apply,
    /// Lay the pleats and close the window.
    Ok,
    /// Close the window without laying pleats.
    Cancel,
}

/// The window's keys, only while the pointer is over it: elsewhere Enter and Esc stay the
/// board's.
fn window_keys(ctx: &egui::Context, can_lay: bool, over_window: bool) -> Option<DialogAction> {
    if over_window {
        dialog_keys(ctx, can_lay)
    } else {
        None
    }
}

/// Enter lays the pleats and closes the window, Esc closes it; not while a field is typed in.
fn dialog_keys(ctx: &egui::Context, can_lay: bool) -> Option<DialogAction> {
    if ctx.memory(|m| m.focused().is_some()) {
        return None;
    }
    ctx.input_mut(|i| {
        if can_lay && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
            Some(DialogAction::Ok)
        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
            Some(DialogAction::Cancel)
        } else {
            None
        }
    })
}

/// The window's Cancel, Apply and Lay pleats buttons; the last two only with a segment chosen.
fn dialog_buttons(
    ui: &mut egui::Ui,
    language: i18n::Language,
    can_lay: bool,
) -> Option<DialogAction> {
    let t = |text| i18n::tr(language, text);
    let mut action = None;
    ui.horizontal(|ui| {
        if ui.button(t("Cancel")).clicked() {
            action = Some(DialogAction::Cancel);
        }
        if ui
            .add_enabled(can_lay, egui::Button::new(t("Apply")))
            .clicked()
        {
            action = Some(DialogAction::Apply);
        }
        if ui
            .add_enabled(can_lay, egui::Button::new(t("Lay pleats")))
            .on_hover_text(t("Lay the pleats and close the window"))
            .clicked()
        {
            action = Some(DialogAction::Ok);
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::{DialogAction, PleatsUi, dialog_buttons, dialog_keys, i18n, window_keys};
    use eframe::egui;

    /// One frame of the buttons and keys: what they asked for, and each label with its centre.
    fn frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        can_lay: bool,
    ) -> (Option<DialogAction>, Vec<(String, egui::Pos2)>) {
        let mut action = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                action = dialog_buttons(ui, i18n::Language::English, can_lay);
                if action.is_none() {
                    action = dialog_keys(ui.ctx(), can_lay);
                }
            },
        );
        output.textures_delta.clear();
        let labels = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.))
                }
                _ => None,
            })
            .collect();
        (action, labels)
    }

    fn click(ctx: &egui::Context, label: &str, can_lay: bool) -> Option<DialogAction> {
        let (_, labels) = frame(ctx, vec![], can_lay);
        let at = labels
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("no {label} in {labels:?}"))
            .1;
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            ctx,
            vec![egui::Event::PointerMoved(at), button(true)],
            can_lay,
        );
        frame(ctx, vec![button(false)], can_lay).0
    }

    fn key(ctx: &egui::Context, key: egui::Key, can_lay: bool) -> Option<DialogAction> {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(ctx, vec![event(true), event(false)], can_lay).0
    }

    #[test]
    fn the_window_can_always_be_confirmed_or_cancelled() {
        let ctx = egui::Context::default();
        let (_, labels) = frame(&ctx, vec![], true);
        for label in ["Cancel", "Apply", "Lay pleats"] {
            assert!(
                labels.iter().any(|(t, _)| t == label),
                "no {label} in {labels:?}"
            );
        }
        assert_eq!(click(&ctx, "Cancel", true), Some(DialogAction::Cancel));
        assert_eq!(click(&ctx, "Apply", true), Some(DialogAction::Apply));
        assert_eq!(click(&ctx, "Lay pleats", true), Some(DialogAction::Ok));
        assert_eq!(key(&ctx, egui::Key::Enter, true), Some(DialogAction::Ok));
        assert_eq!(
            key(&ctx, egui::Key::Escape, true),
            Some(DialogAction::Cancel)
        );
    }

    /// With the pointer on the board, Enter and Esc stay the board's (closing a shape, ending
    /// a line, cancelling a draft) and lay nothing.
    #[test]
    fn keys_pressed_off_the_window_reach_the_board() {
        let ctx = egui::Context::default();
        for key in [egui::Key::Enter, egui::Key::Escape] {
            let event = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let mut action = None;
            let mut left = false;
            ctx.run_ui(
                egui::RawInput {
                    events: vec![event(true), event(false)],
                    ..Default::default()
                },
                |ui| {
                    action = window_keys(ui.ctx(), true, false);
                    left = ui.input(|i| i.key_pressed(key));
                },
            )
            .textures_delta
            .clear();
            assert_eq!(action, None, "{key:?} laid or closed pleats off the window");
            assert!(left, "{key:?} was taken from the board");
        }
    }

    /// The window reads the pointer as over it only inside its own rectangle, as the board
    /// relies on: a real `egui::Window`, two frames per position (egui hit-tests against the
    /// previous frame's layout).
    #[test]
    fn the_window_knows_when_the_pointer_is_over_it() {
        let ctx = egui::Context::default();
        let over_at = |pos: egui::Pos2| {
            let mut over = false;
            for _ in 0..3 {
                ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::PointerMoved(pos)],
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 600.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        let shown = egui::Window::new("Pleats")
                            .id(egui::Id::new("pleats_window"))
                            .fixed_pos([100., 100.])
                            .fixed_size([200., 120.])
                            .show(ui.ctx(), |ui| {
                                ui.label("pleats");
                            });
                        over = shown.is_some_and(|w| w.response.contains_pointer());
                    },
                )
                .textures_delta
                .clear();
            }
            over
        };
        assert!(over_at(egui::pos2(180., 160.)), "pointer inside the window");
        assert!(!over_at(egui::pos2(600., 500.)), "pointer on the board");
        assert!(over_at(egui::pos2(150., 140.)), "back inside the window");
    }

    #[test]
    fn without_a_segment_only_cancel_acts() {
        let ctx = egui::Context::default();
        assert_eq!(click(&ctx, "Apply", false), None);
        assert_eq!(click(&ctx, "Lay pleats", false), None);
        assert_eq!(key(&ctx, egui::Key::Enter, false), None);
        assert_eq!(click(&ctx, "Cancel", false), Some(DialogAction::Cancel));
        assert_eq!(
            key(&ctx, egui::Key::Escape, false),
            Some(DialogAction::Cancel)
        );
    }

    #[test]
    fn single_pleat_has_its_own_title_and_keeps_the_pleats_count() {
        let mut ui = PleatsUi {
            count: 6,
            ..Default::default()
        };
        assert_eq!((ui.title(), ui.laid_count()), ("Pleats", 6));
        ui.single = true;
        assert_eq!((ui.title(), ui.laid_count()), ("Single pleat", 1));
        // Back to Pleats: the count chosen there is still there.
        ui.single = false;
        assert_eq!((ui.title(), ui.laid_count()), ("Pleats", 6));
        for language in i18n::Language::ALL {
            assert_ne!(
                i18n::tr(language, "Pleats"),
                i18n::tr(language, "Single pleat")
            );
        }
    }
}
