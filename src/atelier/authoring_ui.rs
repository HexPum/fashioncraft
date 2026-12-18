//! Egui adapter for the CPU authoring commands; no physical model lives here.
use super::*;
use fashioncraft::{
    authoring::{self, Command, ConstructionRef, Edit, History, PointConstruction},
    garment::{
        markings::{
            CornerTreatment, MAX_ALLOWANCE_M, Notch, NotchKind, polyline_length, validate_notch,
        },
        meshing::MeshingSettings,
        polygon::PolygonPattern,
        seam::BoundaryRef,
        template::Placement,
    },
};
use glam::{DVec2, DVec3};

/// Seam-allowance width shown for a boundary that has none stored yet.
const DEFAULT_ALLOWANCE_MM: f64 = 10.;
/// Notch length shown when the draft has not been set.
const DEFAULT_NOTCH_LENGTH_MM: f64 = 5.;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Tool {
    Grab,
    #[default]
    Edit,
    Place,
    Draw,
    Rectangle,
    InternalLine,
    Measure,
    Sew,
    /// Roll a ghost copy of side B along stationary side A by arclength.
    WalkSeam,
    Inspect,
    Ellipse,
    Sector,
    /// Move, scale and turn graphics on the 2D board.
    Graphic,
}
#[derive(Default)]
pub(super) struct AuthoringUi {
    /// Materials › Buttons › Button or Buttonhole: each click on a piece in 2D places one
    /// there (true for buttonholes) until Esc or another tool.
    pub trim_placement: Option<bool>,
    pub dart: Option<DartDraft>,
    /// Decoded images of the graphics on pieces.
    pub graphic_images: super::graphics_ui::GraphicImages,
    /// The fabric eyedropper waits for a click on the 3D view.
    pub eyedropper: bool,
    /// The 3D pen, tracing a piece on the body.
    pub trace_pen: Option<super::trace_pen::TracePen>,
    /// Selection and drag of the Transform graphic tool.
    pub graphic_tool: super::graphics_ui::GraphicTool,
    /// The library window.
    pub library: super::library_ui::LibraryUi,
    /// The avatar pose window and skeleton view.
    pub pose: super::pose_ui::PoseUi,
    /// The scene objects window.
    pub scene: super::scene_ui::SceneUi,
    /// The animation timeline and recording.
    pub animation: super::animation_ui::AnimationUi,
    /// Point caches, OBJ sequences and captures of the 3D view.
    pub media3d: super::animation_export::Media3d,
    /// The avatar editor: measurements and a reshaped avatar.
    pub avatar_shape: super::avatar_shape_ui::AvatarShapeUi,
    pub avatar_maker: super::avatar_maker_ui::AvatarMakerUi,
    /// Ready-made avatars with their looks.
    pub avatar_library: super::avatar_library_ui::AvatarLibraryUi,
    /// The current avatar's skin and parts, for the 3D view.
    pub avatar_look: super::avatar_library_ui::LookCache,
    /// Drafting a T-shirt from measurements.
    pub shirt_draft: super::avatar_shape_ui::DraftUi,
    pub skirt_draft: super::avatar_shape_ui::SkirtDraftUi,
    pub trousers_draft: super::avatar_shape_ui::TrousersDraftUi,
    pub history_ui: super::history_ui::HistoryUi,
    pub camera_props: super::camera_props_ui::CameraPropsUi,
    pub pleats: super::pleats_ui::PleatsUi,
    pub mesh_select: super::mesh_select::MeshSelect,
    pub seam_breaking: super::seam_break_ui::SeamBreaking,
    pub texture_edit: super::texture_ui::TextureEdit,
    /// The UV layout of exports and the baked atlas.
    pub uv_editor: super::uv_editor_ui::UvEditor,
    pub style_lines: super::style_lines::StyleLines,
    pub script: super::script_ui::ScriptUi,
    pub steam: super::steam_ui::SteamUi,
    /// Materials › Measure fabric: readings of a real fabric and the fabric fitted to them.
    pub fabric_kit: super::fabric_kit_ui::FabricKitUi,
    /// Render › Photoreal render.
    pub render: super::render_ui::RenderUi,
    pub grading: super::grading_ui::GradingUi,
    /// The drape on the avatar before the last one opened, for Re-drape and Auto fit.
    pub redrape_from: Option<super::redrape_ui::RedrapeSource>,
    /// File › Open › Trim: the object opened, waiting for a click on a piece.
    pub trim_place: Option<fashioncraft::garment::trims::TrimKind>,
    /// Graphic on the 3D garment: the PNG chosen, waiting for a click on the cloth.
    pub graphic_3d: Option<std::path::PathBuf>,
    pub object_browser: super::object_browser_ui::ObjectBrowserUi,
    pub arrangement: super::arrangement_ui::ArrangementUi,
    pub view3d: super::garment_display::View3d,
    pub camera_views: super::camera_views::CameraViewsUi,
    pub arrange: super::arrange_ui::ArrangeUi,
    pub construction: ConstructionDraft,
    pub sewing: super::sewing_ui::SewingDraft,
    pub sewing_audit: super::sewing_ui::SewingAuditUi,
    pub seam_walk: super::board::seam_walk::SeamWalkUi,
    pub radial: super::radial::Radial,
    pub selection: super::selection::Selection,
    pub tool: Tool,
    pub selected: Option<String>,
    pub history: History,
    pub draft: Vec<DVec2>,
    pub tangents: Vec<DVec2>,
    pub board: super::board::Board,
    pub measure: super::measure::Tape,
    pub edge: Option<BoundaryRef>,
    /// The boundary under the pointer in either view (see `hover.rs`).
    pub hover: super::hover::HoverState,
    /// The numbers typed beside the pointer while drawing (`Tab` on the 2D board).
    pub numeric_hud: Option<super::board_hud::CursorNumericHud>,
    pub replace: bool,
    pub ends: Vec<BoundaryRef>,
    /// Where each of `ends` was clicked, along its boundary (0 at its start, 1 at its end).
    pub ends_t: Vec<f64>,
    pub reverse: bool,
    pub ease: bool,
    pub preview: Option<Placement>,
    pub preview_state: Option<fashioncraft::model::State>,
    /// The edit being installed moves pieces in 3D: draped ones carry their drape along.
    pub carry_drape: bool,
    pub error: Option<String>,
    pub fabric_draft: Option<super::fabrics_ui::FabricDraft>,
    pub rotate: bool,
    pub drag: Option<super::gizmo::Drag>,
    pub drafting: super::drafting_ui::DraftingUi,
    pub shapes: super::shapes_ui::ShapesUi,
    /// Measuring on the body or the garment in the 3D view.
    pub measure3d: super::measure3d_ui::Measure3d,
    pub segments: super::segments_ui::SegmentsUi,
    pub pin_tool: super::pin_tool::PinTool,
    /// Contour point selected for numeric entry: (panel id, point index).
    pub anchor: Option<(String, usize)>,
    /// Panel the numeric size draft belongs to; `None` reloads from geometry.
    pub numeric_panel: Option<String>,
    pub width_mm: f64,
    pub height_mm: f64,
    pub numeric_anchor: Option<usize>,
    pub anchor_x_mm: f64,
    pub anchor_y_mm: f64,
    /// Boundary the target-length draft belongs to: (panel id, boundary name).
    pub target_edge: Option<(String, String)>,
    /// Target length draft, in millimetres. The document stores metres.
    pub target_mm: f64,
    /// Draft state for the selected boundary's manufacturing markings.
    pub markings: MarkingsDraft,
    /// Whether the empty-board "Start a pattern" card was closed by the user.
    pub welcome_dismissed: bool,
    /// Pre-edit `(history_depth, compiled_garment, state)` captured right before the most
    /// recent simulation-resetting edit was installed. Used by rejected-edit rollback so
    /// undoing a rejected edit restores the exact pre-edit 3D drape instead of re-transferring
    /// from a flattened fallback state.
    pub(super) pre_edit_snapshot: Option<(
        usize,
        std::sync::Arc<fashioncraft::garment::CompiledGarment>,
        fashioncraft::model::State,
    )>,
    /// Number of stored seams of archived pieces removed by the most recently installed edit
    /// (`0` on undo/redo, failed edits, or edits that dropped no archived seams).
    pub last_dropped_archived_seams: usize,
}

impl AuthoringUi {
    /// Whether any modal 3D viewport tool currently owns clicks and drags in the 3D view.
    pub(super) fn has_3d_modal_tool(&self) -> bool {
        self.eyedropper
            || self.trace_pen.is_some()
            || self.measure3d.kind.is_some()
            || self.trim_place.is_some()
            || self.style_lines.mode.is_some()
            || self.mesh_select.shape.is_some()
            || self.graphic_3d.is_some()
    }

    /// Clears every modal 3D tool so `Tool::Place` / `Tool::Grab` or another modal tool owns 3D input.
    pub(super) fn clear_3d_modal_tools(&mut self) {
        self.eyedropper = false;
        self.trace_pen = None;
        self.measure3d = Default::default();
        self.trim_place = None;
        self.pin_tool = Default::default();
        self.style_lines = Default::default();
        self.mesh_select.stop();
        self.graphic_3d = None;
    }

    /// Prepares a `set_authoring_tool` transition, returning `false` when `(tool, rotate)` already
    /// owns input with no freehand or modal 3D tool overriding it.
    pub(super) fn begin_tool_switch(&mut self, tool: Tool, rotate: bool) -> bool {
        self.trim_placement = None;
        if self.tool == tool
            && (tool != Tool::Place || self.rotate == rotate)
            && !self.board.freehand.enabled
            && !self.has_3d_modal_tool()
        {
            return false;
        }
        self.clear_3d_modal_tools();
        self.selection.seam = None;
        self.selection.seam_card = None;
        self.selection.board_menu = None;
        true
    }

    /// Selects `edge` (and optional `seam`) without mutating any in-progress sewing draft
    /// (`ends`, `ends_t`, `reverse`, M:N `sewing.sides`, Free sewing `sewing.start`, or `sewing.card`).
    pub(super) fn select_boundary_without_sewing_draft(
        &mut self,
        edge: BoundaryRef,
        seam: Option<String>,
    ) {
        self.selection.panels.clear();
        self.selected = Some(edge.panel.clone());
        self.edge = Some(edge);
        self.anchor = None;
        self.board.selection.clear();
        self.board.selection_panel = None;
        self.board.point_groups.clear();
        self.selection.seam = seam;
        self.selection.seam_card = None;
    }

    pub(super) fn focus_edit_drag(&mut self) {
        self.edge = None;
        self.selection.seam = None;
        self.selection.seam_card = None;
        self.selection.board_menu = None;
    }

    pub(super) fn focus_point_drag(&mut self, panel: String, k: usize) {
        self.anchor = Some((panel, k));
        self.focus_edit_drag();
    }

    pub(super) fn focus_body_drag(&mut self) {
        self.anchor = None;
        self.board.selection.clear();
        self.board.selection_panel = None;
        self.board.point_groups.clear();
        self.focus_edit_drag();
    }

    pub(super) fn select_seam_in(
        &mut self,
        template: &fashioncraft::garment::GarmentTemplate,
        seam_id: String,
    ) {
        let current = self.selected.as_deref();
        let edge = template.seams.iter().find(|s| s.id == seam_id).map(|s| {
            current
                .and_then(|panel| s.references().find(|r| r.panel == panel))
                .unwrap_or(&s.a)
                .clone()
        });
        self.selection.panels.clear();
        if let Some(ref e) = edge {
            self.selected = Some(e.panel.clone());
        }
        self.edge = edge;
        self.anchor = None;
        self.board.selection.clear();
        self.board.selection_panel = None;
        self.board.point_groups.clear();
        self.selection.seam = Some(seam_id);
        self.selection.seam_card = None;
        self.selection.board_menu = None;
    }

    /// Resets transient 2D pen draft state and centres the board for `2D Pattern › New sheet`.
    pub(super) fn reset_new_sheet_draft(&mut self) {
        self.dart = None;
        self.board.clear_preview();
        self.draft.clear();
        self.tangents.clear();
        self.ends.clear();
        self.ends_t.clear();
        self.edge = None;
        self.anchor = None;
        self.selection.seam = None;
        self.hover = Default::default();
        self.error = None;
        self.replace = true;
        self.board.center = DVec2::splat(0.5);
        self.board.scale = 400.;
        self.board.fitted = true;
    }

    /// Whether the empty-board welcome card is shown over the 2D canvas.
    pub(super) fn should_show_welcome(&self, panels_empty: bool) -> bool {
        panels_empty
            && !self.welcome_dismissed
            && self.draft.is_empty()
            && !self.board.freehand.enabled
            && !matches!(
                self.tool,
                Tool::Draw | Tool::Rectangle | Tool::Ellipse | Tool::Sector
            )
    }

    /// Resets transient tools, history and welcome dismissal when starting a new document.
    pub(super) fn reset_for_new_document(&mut self) {
        self.history = Default::default();
        self.welcome_dismissed = false;
        self.tool = Tool::Edit;
        self.rotate = false;
        self.trim_placement = None;
        self.dart = None;
        self.drafting.line_panel = None;
        self.measure = Default::default();
        self.seam_walk.clear();
        self.board.clear_preview();
        self.board.center = DVec2::ZERO;
        self.board.scale = 300.;
        self.board.view_rotation = 0.;
        self.board.fitted = false;
        self.draft.clear();
        self.tangents.clear();
        self.clear_3d_modal_tools();
    }

    /// Toggles `mode` in 3D style lines, clearing competing modal 3D tools when turning on.
    pub(super) fn toggle_style_lines(&mut self, mode: super::style_lines::StyleMode) -> bool {
        if self.style_lines.mode == Some(mode) {
            self.style_lines = Default::default();
            return false;
        }
        self.clear_3d_modal_tools();
        self.style_lines.mode = Some(mode);
        true
    }

    /// Toggles `shape` in 3D mesh selection, clearing competing modal 3D tools when turning on.
    pub(super) fn toggle_mesh_select(&mut self, shape: super::mesh_select::SelectShape) -> bool {
        if self.mesh_select.shape == Some(shape) {
            self.mesh_select.stop();
            return false;
        }
        self.clear_3d_modal_tools();
        self.mesh_select.shape = Some(shape);
        true
    }
}

/// Bounding-box center pivot of a pattern piece in local material coordinates (metres).
pub(super) fn placement_center_pivot(width: f64, height: f64) -> DVec3 {
    DVec3::new(width * 0.5, -height * 0.5, 0.)
}

/// Computes a piece `Placement` whose `pivot` sits at world `center` while preserving `p`'s rotation.
pub(super) fn placement_from_center(mut p: Placement, pivot: DVec3, center: DVec3) -> Placement {
    p.translation = center - p.rotation() * pivot;
    p
}

/// Editable seam-allowance and notch fields; no command runs until Apply/Add.
#[derive(Default)]
pub(super) struct MarkingsDraft {
    /// Boundary the draft belongs to: (panel id, boundary name).
    pub edge: Option<(String, String)>,
    /// Seam allowance draft, in millimetres.
    pub allowance_mm: f64,
    /// Notch position draft, measured in millimetres from the boundary start.
    pub notch_at_mm: f64,
    /// Notch marker length draft, in millimetres.
    pub notch_len_mm: f64,
    /// Notch marker shape for the next notch.
    pub notch_kind: NotchKind,
    /// Last rejected draft value, exposed for the CPU harness and diagnostics.
    pub error: Option<String>,
}

/// Transient material-space draft; no mesh is compiled while typing or painting.
pub(super) struct DartDraft {
    panel: String,
    edge: String,
    position_mm: String,
    width_mm: String,
    depth_mm: String,
}

fn dart_edge(
    template: &fashioncraft::garment::GarmentTemplate,
    panel: &str,
    edge: &str,
) -> Result<[DVec2; 2], String> {
    let p = template
        .panels
        .iter()
        .find(|p| p.id == panel)
        .ok_or("Dart panel no longer exists")?;
    let poly = p.polygon.as_ref().ok_or("Select an editable polygon")?;
    let k = poly
        .edges
        .iter()
        .position(|e| e == edge)
        .ok_or("Dart boundary no longer exists")?;
    if poly.curves.contains_key(edge) || poly.target_lengths.contains_key(edge) {
        return Err("Choose a straight boundary without a target length".into());
    }
    if template.seams.iter().any(|s| {
        s.references()
            .any(|r| r.panel == panel && r.edge.as_deref() == Some(edge))
    }) {
        return Err("Choose an unsewn boundary (including sewing-chain segments)".into());
    }
    if template
        .mirror_links
        .iter()
        .any(|l| l.a == panel || l.b == panel)
    {
        return Err("Unlink the mirrored pair before cutting a dart".into());
    }
    if !poly.holes.is_empty() || !poly.lines.is_empty() {
        return Err("Darts on panels with holes or internal lines are not supported yet".into());
    }
    let points = [poly.points[k], poly.points[(k + 1) % poly.points.len()]];
    if points[0].distance(points[1]) < 0.02 {
        return Err("The source boundary must be at least 20 mm long".into());
    }
    Ok(points)
}

impl DartDraft {
    fn new(
        template: &fashioncraft::garment::GarmentTemplate,
        panel: String,
        edge: String,
    ) -> Result<Self, String> {
        let [a, b] = dart_edge(template, &panel, &edge)?;
        let length = a.distance(b) * 1000.;
        Ok(Self {
            panel,
            edge,
            position_mm: format!("{:.3}", length * 0.5),
            width_mm: format!("{:.3}", (length * 0.1).clamp(3., 20.)),
            depth_mm: "60".into(),
        })
    }

    pub(super) fn preview(
        &self,
        template: &fashioncraft::garment::GarmentTemplate,
    ) -> Result<[DVec2; 3], String> {
        let [a, b] = dart_edge(template, &self.panel, &self.edge)?;
        let parse = |s: &str| {
            s.trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .map(authoring::mm_to_m)
                .ok_or_else(|| "Enter finite dimensions in mm".to_owned())
        };
        let position = parse(&self.position_mm)?;
        let width = parse(&self.width_mm)?;
        let depth = parse(&self.depth_mm)?;
        if !(0.003..=0.15).contains(&width) || !(0.008..=0.5).contains(&depth) {
            return Err("Intake: 3–150 mm. Depth: 8–500 mm.".into());
        }
        let length = a.distance(b);
        let left_t = (position - width * 0.5) / length;
        let right_t = (position + width * 0.5) / length;
        if left_t <= 0.01 || right_t >= 0.99 || right_t - left_t < 0.005 {
            return Err("Keep the intake inside the boundary, beyond its 1% end margins".into());
        }
        let direction = (b - a) / length;
        let left = a.lerp(b, left_t);
        let right = a.lerp(b, right_t);
        let apex = (left + right) * 0.5 + DVec2::new(-direction.y, direction.x) * depth;
        Ok([left, apex, right])
    }

    fn command(
        &self,
        template: &fashioncraft::garment::GarmentTemplate,
    ) -> Result<Command, String> {
        let [left, apex, right] = self.preview(template)?;
        let [a, b] = dart_edge(template, &self.panel, &self.edge)?;
        Ok(Command::DartCutSew {
            panel: self.panel.clone(),
            edge: self.edge.clone(),
            left_t: a.distance(left) / a.distance(b),
            right_t: a.distance(right) / a.distance(b),
            apex,
        })
    }

    pub(super) fn panel(&self) -> &str {
        &self.panel
    }

    pub(super) fn matches_boundary(&self, selected: Option<&BoundaryRef>) -> bool {
        selected.is_some_and(|r| r.panel == self.panel && r.edge.as_deref() == Some(&self.edge))
    }

    pub(super) fn boundary_start(
        &self,
        template: &fashioncraft::garment::GarmentTemplate,
    ) -> Option<DVec2> {
        dart_edge(template, &self.panel, &self.edge)
            .ok()
            .map(|points| points[0])
    }
}

/// Real inspector controls, also exercised with the CPU egui event harness.
fn dart_controls(
    ui: &mut egui::Ui,
    draft: &mut Option<DartDraft>,
    template: &fashioncraft::garment::GarmentTemplate,
    selected: Option<(&str, &str)>,
) -> Option<Command> {
    let lang = i18n::ui_language(ui.ctx());
    let t = |text: &'static str| i18n::tr(lang, text);
    if draft
        .as_ref()
        .is_some_and(|d| selected != Some((d.panel.as_str(), d.edge.as_str())))
    {
        *draft = None;
    }
    let (panel, edge) = selected?;
    let available = dart_edge(template, panel, edge);
    {
        // Retain this row while open so fields do not move after the opening click.
        let open = ui.add_enabled(
            available.is_ok() && draft.is_none(),
            egui::Button::new(t("Cut-and-sewn dart…")),
        );
        #[cfg(test)]
        super::authoring_smoke::widget_harness::named(ui, &open, "dart.open");
        let clicked = open.clicked();
        if let Err(reason) = available {
            open.on_disabled_hover_text(reason);
        }
        if clicked {
            *draft = DartDraft::new(template, panel.into(), edge.into()).ok();
        }
    }
    let d = draft.as_mut()?;
    for (id, label, value) in [
        ("position", "Center from edge start", &mut d.position_mm),
        ("width", "Intake width", &mut d.width_mm),
        ("depth", "Inward depth", &mut d.depth_mm),
    ] {
        ui.horizontal(|ui| {
            ui.label(t(label));
            let _field = ui.add(
                egui::TextEdit::singleline(value)
                    .id_salt(("dart", panel, edge, id))
                    .desired_width(65.),
            );
            ui.label("mm");
            #[cfg(test)]
            super::authoring_smoke::widget_harness::named(ui, &_field, format!("dart.{id}"));
            #[cfg(not(test))]
            let _ = id;
        });
    }
    let command = d.command(template);
    match &command {
        Ok(_) => {
            ui.small(t("Preview on the 2D board. Apply cuts away the triangle and sews its legs; the full contour is validated on Apply."));
        }
        Err(reason) => {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
    }
    let (apply, cancel) = ui
        .horizontal(|ui| {
            let apply = ui.add_enabled(command.is_ok(), egui::Button::new(t("Apply dart")));
            let cancel = ui.button(t("Cancel dart"));
            #[cfg(test)]
            {
                super::authoring_smoke::widget_harness::named(ui, &apply, "dart.apply");
                super::authoring_smoke::widget_harness::named(ui, &cancel, "dart.cancel");
            }
            (apply.clicked(), cancel.clicked())
        })
        .inner;
    if cancel {
        *draft = None;
        return None;
    }
    apply.then(|| command.ok()).flatten()
}

pub(super) fn segment_distance(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let d = b - a;
    p.distance(a + d * ((p - a).dot(d) / d.length_sq().max(1e-12)).clamp(0., 1.))
}

/// Shared millimetre entry: 0.1 mm steps and a ` mm` suffix. The document stores
/// metres; convert edits with `authoring::mm_to_m` (division by 1000).
pub(super) fn millimetre_field(ui: &mut egui::Ui, value_mm: &mut f64) -> bool {
    ui.add(
        egui::DragValue::new(value_mm)
            .speed(0.1)
            .max_decimals(1)
            .suffix(" mm"),
    )
    .changed()
}

fn markings_mark(
    ui: &egui::Ui,
    response: &egui::Response,
    name: impl Into<String>,
    targets: &mut Vec<(String, egui::Rect)>,
) {
    let name = name.into();
    #[cfg(test)]
    super::authoring_smoke::widget_harness::named(ui, response, &name);
    #[cfg(not(test))]
    let _ = ui;
    targets.push((name, response.rect));
}

fn markings_mm_field(
    ui: &mut egui::Ui,
    value_mm: &mut f64,
    name: &str,
    targets: &mut Vec<(String, egui::Rect)>,
) -> bool {
    let response = ui.add(
        egui::DragValue::new(value_mm)
            .speed(0.1)
            .max_decimals(1)
            .suffix(" mm"),
    );
    markings_mark(ui, &response, name, targets);
    response.changed()
}

/// The following closed boundary edge on the same outer or hole loop as `name`.
fn next_closed_edge<'a>(polygon: &'a PolygonPattern, name: &str) -> Option<&'a str> {
    if let Some(i) = polygon.edges.iter().position(|e| e == name) {
        return polygon
            .edges
            .get((i + 1) % polygon.edges.len())
            .map(String::as_str);
    }
    for hole in &polygon.holes {
        if let Some(i) = hole.edges.iter().position(|e| e == name) {
            return hole
                .edges
                .get((i + 1) % hole.edges.len())
                .map(String::as_str);
        }
    }
    None
}

/// Seam-allowance and notch inspector for one selected outer boundary. Draft
/// edits are local until Apply/Add/Clear/Remove returns a command; Cancel
/// restores the stored values. Keeping this independent of `Atelier` lets the
/// CPU named-widget harness exercise staging, cancellation and validation.
pub(super) fn marking_controls(
    ui: &mut egui::Ui,
    panel: &str,
    polygon: &PolygonPattern,
    name: &str,
    draft: &mut MarkingsDraft,
    targets: &mut Vec<(String, egui::Rect)>,
) -> Option<Command> {
    let lang = i18n::ui_language(ui.ctx());
    let t = |text: &'static str| i18n::tr(lang, text);
    let length = polygon
        .closed_boundary(name)
        .map(|p| polyline_length(&p))
        .unwrap_or(0.);
    if draft.edge.as_ref() != Some(&(panel.to_string(), name.to_string())) {
        draft.edge = Some((panel.to_string(), name.to_string()));
        draft.allowance_mm = if polygon.seam_allowances.contains_key(name) {
            polygon.allowance_of(name) * 1000.
        } else {
            DEFAULT_ALLOWANCE_MM
        };
        draft.notch_at_mm = length * 1000. * 0.5;
        if draft.notch_len_mm <= 0. {
            draft.notch_len_mm = DEFAULT_NOTCH_LENGTH_MM;
        }
        draft.error = None;
    }

    ui.separator();
    ui.strong(t("Seam allowance"));
    ui.horizontal(|ui| {
        ui.label(t("Width"));
        markings_mm_field(ui, &mut draft.allowance_mm, "markings.allowance", targets);
    });
    let allowance_m = authoring::mm_to_m(draft.allowance_mm);
    let allowance_ok =
        allowance_m.is_finite() && allowance_m > 0. && allowance_m <= MAX_ALLOWANCE_M;
    let allowance_error = (!allowance_ok)
        .then(|| i18n::trf!("Allowance must be in (0, {} mm]", MAX_ALLOWANCE_M * 1000.));
    if let Some(error) = &allowance_error {
        ui.colored_label(ui.visuals().warn_fg_color, error);
    }
    let stored = polygon.seam_allowances.contains_key(name);
    let (apply, clear) = ui
        .horizontal(|ui| {
            let apply = ui
                .add_enabled(allowance_ok, egui::Button::new(t("Apply allowance")))
                .on_hover_text(t("Offset this boundary outward to make the cutting line"));
            let clear = ui.add_enabled(stored, egui::Button::new(t("Clear allowance")));
            markings_mark(ui, &apply, "markings_allowance", targets);
            markings_mark(ui, &clear, "markings_clear", targets);
            (apply.clicked(), clear.clicked())
        })
        .inner;
    match polygon.cutting_contour() {
        Ok(Some(contour)) => {
            ui.small(i18n::trf!("Cutting line: {} points", contour.outer.len()));
        }
        Ok(None) => {}
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
    let current_start = polygon.corner_treatment_of(name);
    let mut selected_start = current_start;
    ui.horizontal(|ui| {
        ui.label(i18n::tr_ui("Start corner"));
        let combo = egui::ComboBox::from_id_salt(("markings-corner", panel, name))
            .selected_text(i18n::tr_ui(current_start.label()))
            .show_ui(ui, |ui| {
                for option in CornerTreatment::START_OPTIONS {
                    ui.selectable_value(&mut selected_start, option, i18n::tr_ui(option.label()));
                }
            });
        markings_mark(ui, &combo.response, "markings.corner", targets);
    });
    let next_edge = next_closed_edge(polygon, name).map(str::to_owned);
    let mut end_corner_change: Option<(String, CornerTreatment)> = None;
    if let Some(next) = &next_edge {
        let current_end = polygon.corner_treatment_of(next);
        let mut selected_end = current_end;
        ui.horizontal(|ui| {
            ui.label(i18n::tr_ui("End corner"));
            let combo = egui::ComboBox::from_id_salt(("markings-corner-end", panel, next))
                .selected_text(i18n::tr_ui(current_end.end_label()))
                .show_ui(ui, |ui| {
                    for option in CornerTreatment::END_OPTIONS {
                        ui.selectable_value(
                            &mut selected_end,
                            option,
                            i18n::tr_ui(option.end_label()),
                        );
                    }
                });
            markings_mark(ui, &combo.response, "markings.corner_end", targets);
        });
        if selected_end != current_end {
            end_corner_change = Some((next.clone(), selected_end));
        }
    }

    ui.strong(t("Notches"));
    ui.small(t("Marks the sewing line; the cut edge is drawn unmarked."));
    ui.horizontal_wrapped(|ui| {
        ui.label(t("At"));
        markings_mm_field(ui, &mut draft.notch_at_mm, "markings.notch_at", targets);
        ui.label(t("Length"));
        markings_mm_field(ui, &mut draft.notch_len_mm, "markings.notch_len", targets);
    });
    ui.horizontal(|ui| {
        let v = ui.selectable_value(&mut draft.notch_kind, NotchKind::V, "V");
        let slit = ui.selectable_value(&mut draft.notch_kind, NotchKind::Slit, i18n::tr_ui("Slit"));
        markings_mark(ui, &v, "markings.kind.v", targets);
        markings_mark(ui, &slit, "markings.kind.slit", targets);
    });
    let at = if length > 0. {
        authoring::mm_to_m(draft.notch_at_mm) / length
    } else {
        0.5
    };
    let notch = Notch::new(at, authoring::mm_to_m(draft.notch_len_mm), draft.notch_kind);
    let notch_error = if length <= 0. {
        Some(i18n::tr_ui("Boundary has no measurable length").to_owned())
    } else {
        validate_notch(&notch, length).err()
    };
    if let Some(error) = &notch_error {
        ui.colored_label(ui.visuals().warn_fg_color, error);
    }
    let add = ui
        .add_enabled(notch_error.is_none(), egui::Button::new(t("Add notch")))
        .on_hover_text(t("Slit: 1 mm from each end; V: its full span stays inside"));
    markings_mark(ui, &add, "markings_notch", targets);

    let mut command = None;
    let mut remove = None;
    if apply {
        command = Some(Command::SeamAllowance {
            panel: panel.to_string(),
            edge: name.to_string(),
            width_m: allowance_m,
        });
    } else if clear {
        command = Some(Command::SeamAllowance {
            panel: panel.to_string(),
            edge: name.to_string(),
            width_m: 0.,
        });
    } else if selected_start != current_start {
        command = Some(Command::SetCornerTreatment {
            panel: panel.to_string(),
            edge: name.to_string(),
            treatment: selected_start,
        });
    } else if let Some((edge, treatment)) = end_corner_change {
        command = Some(Command::SetCornerTreatment {
            panel: panel.to_string(),
            edge,
            treatment,
        });
    } else if add.clicked() {
        command = Some(Command::SetNotch {
            panel: panel.to_string(),
            edge: name.to_string(),
            index: None,
            notch,
        });
    }
    if let Some(list) = polygon.notches.get(name) {
        for (i, existing) in list.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.small(i18n::trf!(
                    "#{} at {:.1} mm · {:.1} mm · {}",
                    i + 1,
                    existing.at * length * 1000.,
                    existing.length_m * 1000.,
                    match existing.kind {
                        NotchKind::V => "V",
                        NotchKind::Slit => i18n::tr_ui("slit"),
                    }
                ));
                let button = ui.small_button(t("Remove"));
                markings_mark(ui, &button, format!("markings_remove_{i}"), targets);
                if button.clicked() {
                    remove = Some(Command::RemoveNotch {
                        panel: panel.to_string(),
                        edge: name.to_string(),
                        index: i,
                    });
                }
            });
        }
    } else {
        ui.small(t("No notches on this boundary."));
    }
    if command.is_none() {
        command = remove;
    }

    let cancel = ui.button(t("Cancel draft"));
    markings_mark(ui, &cancel, "markings.cancel", targets);
    if cancel.clicked() {
        draft.allowance_mm = if stored {
            polygon.allowance_of(name) * 1000.
        } else {
            DEFAULT_ALLOWANCE_MM
        };
        draft.notch_at_mm = length * 1000. * 0.5;
        draft.notch_len_mm = DEFAULT_NOTCH_LENGTH_MM;
        draft.notch_kind = NotchKind::V;
        draft.error = None;
        return None;
    }
    draft.error = allowance_error.or(notch_error);
    command
}

pub(super) struct ConstructionDraft {
    reference: Option<ConstructionRef>,
    second_reference: Option<ConstructionRef>,
    mode: usize,
    value_mm: String,
}
impl Default for ConstructionDraft {
    fn default() -> Self {
        Self {
            reference: None,
            second_reference: None,
            mode: 0,
            value_mm: "50".into(),
        }
    }
}
struct ConstructionControls {
    command: Option<Command>,
    field: egui::Response,
    apply: egui::Response,
}

/// Board-space reference endpoints, current corner and proposed corner.
/// Only semantic contour coordinates are read; this never compiles a mesh.
fn construction_preview_points(
    template: &fashioncraft::garment::GarmentTemplate,
    target: &ConstructionRef,
    reference: &ConstructionRef,
    result: DVec2,
) -> Option<[DVec2; 4]> {
    let resolve = |r: &ConstructionRef| {
        let i = template.panels.iter().position(|p| p.id == r.panel)?;
        let polygon = template.panels[i].polygon.as_ref()?;
        let k = polygon.edges.iter().position(|e| e == &r.edge)?;
        Some((i, k, polygon))
    };
    let (ri, rk, rp) = resolve(reference)?;
    let (ti, tk, tp) = resolve(target)?;
    let board = |i: usize, p: DVec2| {
        authoring::layout(template, i)
            + authoring::rotate_2d(p, template.panels[i].layout_rotation_degrees)
    };
    let points = [
        board(ri, *rp.points.get(rk)?),
        board(ri, *rp.points.get((rk + 1) % rp.points.len())?),
        board(ti, *tp.points.get(tk)?),
        board(ti, result),
    ];
    points.iter().all(|p| p.is_finite()).then_some(points)
}

fn paint_construction_preview(ui: &mut egui::Ui, points: [DVec2; 4], second: Option<[DVec2; 2]>) {
    let all = points.iter().chain(second.iter().flatten());
    let min = all.clone().copied().fold(points[0], DVec2::min);
    let max = all.copied().fold(points[0], DVec2::max);
    let span = max - min;
    if !span.is_finite() {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().clamp(80., 280.), 110.),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3., ui.visuals().extreme_bg_color);
    let inner = rect.shrink(14.);
    let scale =
        (inner.width() as f64 / span.x.max(1e-9)).min(inner.height() as f64 / span.y.max(1e-9));
    let screen = |p: DVec2| {
        let offset = ((p - min) - span * 0.5) * scale;
        inner.center() + Vec2::new(offset.x as f32, offset.y as f32)
    };
    let [a, b, current, proposed] = points.map(screen);
    let dark = ui.visuals().dark_mode;
    let reference = if dark {
        Color32::from_rgb(110, 180, 240)
    } else {
        Color32::from_rgb(0x1f, 0x6f, 0xd1)
    };
    let result = if dark {
        Color32::from_rgb(110, 220, 160)
    } else {
        Color32::from_rgb(0x0f, 0x7f, 0x58)
    };
    let current_ink = ui.visuals().warn_fg_color;
    let secondary = if dark {
        Color32::from_rgb(215, 150, 240)
    } else {
        Color32::from_rgb(0x84, 0x30, 0xb8)
    };
    painter.arrow(a, b - a, egui::Stroke::new(2., reference));
    if let Some(second) = second {
        let [c, d] = second.map(screen);
        painter.line_segment([a, proposed], egui::Stroke::new(1., reference));
        painter.line_segment([c, proposed], egui::Stroke::new(1., secondary));
        painter.arrow(c, d - c, egui::Stroke::new(2., secondary));
    }
    painter.line_segment(
        [current, proposed],
        egui::Stroke::new(1., ui.visuals().weak_text_color()),
    );
    painter.circle_stroke(current, 5., egui::Stroke::new(2., current_ink));
    painter.circle_filled(proposed, 3., result);
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(
            reference,
            if second.is_some() {
                i18n::tr_ui("→ Reference A")
            } else {
                i18n::tr_ui("→ Reference")
            },
        );
        if second.is_some() {
            ui.colored_label(secondary, i18n::tr_ui("→ Reference B"));
        }
        ui.colored_label(current_ink, i18n::tr_ui("○ Current"));
        ui.colored_label(result, i18n::tr_ui("● Proposed"));
    });
    ui.small(i18n::tr_ui(
        "Auto-scaled board view · Apply still validates the contour and seams.",
    ));
}
fn construction_reference_selector(
    ui: &mut egui::Ui,
    slot: &str,
    label: &str,
    selected: &mut Option<ConstructionRef>,
    choices: &[(ConstructionRef, String)],
) {
    ui.label(label);
    let text = choices
        .iter()
        .find(|(r, _)| Some(r) == selected.as_ref())
        .map(|(_, label)| label.as_str())
        .unwrap_or(i18n::tr_ui("Choose a straight edge"));
    let _combo = egui::ComboBox::from_id_salt(("construction-reference", slot))
        .selected_text(text)
        .width(220.)
        .show_ui(ui, |ui| {
            for (reference, label) in choices {
                let _response = ui.selectable_value(selected, Some(reference.clone()), label);
                if _response.clicked() {
                    ui.close();
                }
                #[cfg(test)]
                super::authoring_smoke::widget_harness::named(
                    ui,
                    &_response,
                    format!(
                        "construction.reference.{slot}.{}.{}",
                        reference.panel, reference.edge
                    ),
                );
            }
        });
    #[cfg(test)]
    super::authoring_smoke::widget_harness::named(
        ui,
        &_combo.response,
        format!("construction.reference.{slot}"),
    );
}

/// A UI-only draft. Typing and choosing a reference never mutate a document.
fn construction_controls(
    ui: &mut egui::Ui,
    draft: &mut ConstructionDraft,
    template: &fashioncraft::garment::GarmentTemplate,
    target: &ConstructionRef,
) -> ConstructionControls {
    let lang = i18n::ui_language(ui.ctx());
    let t = |text: &'static str| i18n::tr(lang, text);
    let choices: Vec<_> = template
        .panels
        .iter()
        .flat_map(|p| {
            p.polygon.iter().flat_map(move |poly| {
                poly.edges.iter().enumerate().filter_map(move |(i, e)| {
                    if poly.curves.contains_key(e) {
                        return None;
                    }
                    Some((
                        ConstructionRef {
                            panel: p.id.clone(),
                            edge: e.clone(),
                        },
                        format!(
                            "{} / {} · {} → {}",
                            i18n::piece_display_name(lang, &p.name),
                            e,
                            i + 1,
                            (i + 1) % poly.points.len() + 1
                        ),
                    ))
                })
            })
        })
        .collect();
    if draft.reference.is_none() {
        draft.reference = choices.first().map(|(r, _)| r.clone());
    }
    construction_reference_selector(
        ui,
        "a",
        i18n::tr_ui("Reference A · start → end"),
        &mut draft.reference,
        &choices,
    );
    ui.horizontal_wrapped(|ui| {
        for (i, label) in ["Project", "Distance", "Perpendicular", "Intersection"]
            .iter()
            .enumerate()
        {
            let _response = ui.selectable_value(&mut draft.mode, i, i18n::tr_ui(label));
            #[cfg(test)]
            super::authoring_smoke::widget_harness::named(
                ui,
                &_response,
                format!("construction.mode.{i}"),
            );
        }
    });
    if draft.mode == 3 {
        construction_reference_selector(
            ui,
            "b",
            i18n::tr_ui("Reference B · start → end"),
            &mut draft.second_reference,
            &choices,
        );
    }
    let field = ui
        .horizontal(|ui| {
            let response = ui.add_enabled(
                matches!(draft.mode, 1 | 2),
                egui::TextEdit::singleline(&mut draft.value_mm).desired_width(90.),
            );
            ui.label("mm");
            response
        })
        .inner;
    #[cfg(test)]
    super::authoring_smoke::widget_harness::named(ui, &field, "construction.value");
    ui.small(match draft.mode {
        0 => i18n::tr_ui("Project onto the infinite line; endpoints do not clamp it."),
        1 => i18n::tr_ui("Signed distance from the reference start toward its end."),
        3 => i18n::tr_ui(
            "Intersection of two infinite straight lines; not clamped to edge endpoints.",
        ),
        _ => i18n::tr_ui("Offset from the projection; + follows a 90° turn in board coordinates."),
    });
    let operation = if draft.mode == 0 {
        Ok(PointConstruction::Project)
    } else if draft.mode == 3 {
        draft
            .second_reference
            .clone()
            .map(PointConstruction::Intersection)
            .ok_or_else(|| "Choose a straight second reference edge".to_owned())
    } else {
        draft
            .value_mm
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| {
                if draft.mode == 1 {
                    PointConstruction::Distance(authoring::mm_to_m(v))
                } else {
                    PointConstruction::Perpendicular(authoring::mm_to_m(v))
                }
            })
            .ok_or_else(|| "Enter a finite signed distance in mm".to_owned())
    };
    let preview = operation.clone().and_then(|operation| {
        let reference = draft
            .reference
            .as_ref()
            .ok_or("Choose a straight reference edge")?;
        authoring::constructed_point(template, target, reference, operation)
    });
    match &preview {
        Ok(p) => {
            ui.small(i18n::trf!(
                "Local result: X {:.2} mm · Y {:.2} mm",
                p.x * 1000.,
                p.y * 1000.
            ));
            if let Some(points) = draft
                .reference
                .as_ref()
                .and_then(|reference| construction_preview_points(template, target, reference, *p))
            {
                let second = (draft.mode == 3)
                    .then_some(draft.second_reference.as_ref())
                    .flatten()
                    .and_then(|reference| {
                        construction_preview_points(template, target, reference, *p)
                    })
                    .map(|p| [p[0], p[1]]);
                paint_construction_preview(ui, points, second);
            }
        }
        Err(error) => {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
    }
    let apply = ui.add_enabled(preview.is_ok(), egui::Button::new(t("Apply construction")));
    #[cfg(test)]
    super::authoring_smoke::widget_harness::named(ui, &apply, "construction.apply");
    let command = if apply.clicked() {
        Some(Command::ConstructPoint {
            target: target.clone(),
            reference: draft.reference.clone().unwrap(),
            operation: operation.unwrap(),
        })
    } else {
        None
    };
    ConstructionControls {
        command,
        field,
        apply,
    }
}

impl Atelier {
    fn dart_properties(&mut self, ui: &mut egui::Ui) {
        if self.authoring.tool != Tool::Edit {
            self.authoring.dart = None;
            return;
        }
        let edge = self.authoring.edge.clone();
        let selected = edge
            .as_ref()
            .and_then(|e| e.edge.as_deref().map(|name| (e.panel.as_str(), name)));
        if self.authoring.dart.is_some()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.authoring.dart = None;
        }
        if let Some(command) = dart_controls(
            ui,
            &mut self.authoring.dart,
            &self.project.template,
            selected,
        ) {
            self.edit(command);
        }
    }

    fn editor_transition(&mut self) -> EditorTransition<'_> {
        EditorTransition {
            authoring: &mut self.authoring,
            project: &mut self.project,
            scene: &mut self.scene,
            issue: &mut self.issue,
            dirty: &mut self.document.dirty,
            generation: &mut self.generation,
            playing: &mut self.playing,
            pending: &mut self.pending,
            metrics: &mut self.metrics,
            grab: &mut self.grab,
            drag_plane: &mut self.drag_plane,
            simulation_error: &mut self.simulation_error,
            status: &mut self.status,
            dt: self.settings.dt,
        }
    }
    pub(super) fn install_edit(&mut self, edit: Edit) {
        self.editor_transition().install(edit);
    }
    pub(super) fn edit(&mut self, command: Command) -> bool {
        let language = self.prefs.language;
        self.editor_transition().edit(language, command)
    }
    /// [`Self::edit`], named `name` in the history.
    pub(super) fn edit_named(&mut self, command: Command, name: &'static str) -> bool {
        let language = self.prefs.language;
        self.editor_transition().edit_named(language, command, name)
    }
    /// Several edits applied one after another and recorded as one undo step named `name`
    /// (agents' compound changes, such as a pocket cut, stitched and sewn). `names` names the
    /// new pieces (id, name). Unlike one whole-document replacement, each piece keeps its
    /// drape as the edits that touch it allow.
    pub(super) fn edit_sequence(
        &mut self,
        commands: Vec<Command>,
        names: &[(String, String)],
        name: &'static str,
    ) -> bool {
        let language = self.prefs.language;
        self.editor_transition()
            .edit_sequence(language, commands, names, name)
    }
    pub(super) fn undo_edit(&mut self, redo: bool) {
        self.undo_steps(redo, 1);
    }
    /// Undo (or redo) several edits at once, as picking a step in the history does.
    pub(super) fn undo_steps(&mut self, redo: bool, steps: usize) {
        self.editor_transition().undo_steps(redo, steps);
    }
    /// Undo the most recent history entry and restore the exact pre-edit `(garment, state)`
    /// snapshot when one was captured at the current history depth.
    pub(super) fn rollback_last_edit(&mut self) {
        let depth = self.authoring.history.done().count();
        let snapshot = self
            .authoring
            .pre_edit_snapshot
            .take()
            .filter(|(d, _, _)| *d == depth);
        self.undo_edit(false);
        if self.authoring.history.done().count() < depth
            && let Some((_, garment, state)) = snapshot
        {
            self.restore_scene_snapshot(garment, state);
        }
    }
    /// Restore an exact pre-edit `(garment, state)` snapshot after undoing its template edit.
    pub(super) fn restore_scene_snapshot(
        &mut self,
        garment: std::sync::Arc<fashioncraft::garment::CompiledGarment>,
        state: fashioncraft::model::State,
    ) {
        if state.x.len() != garment.mesh.uv.len()
            || state.v.len() != state.x.len()
            || garment.panels.len() != self.project.template.panels.len()
            || !garment
                .panels
                .iter()
                .zip(&self.project.template.panels)
                .all(|(compiled, panel)| compiled.id == panel.id)
        {
            return;
        }
        self.scene.garment = garment;
        self.scene.state = state;
        self.issue.invalidate();
        self.generation += 1;
        self.metrics = None;
        self.grab = None;
        self.drag_plane = None;
        self.simulation_error = None;
        self.agent.blocker = None;
    }
    /// Put pieces back on their flat 3D arrangement, at rest, keeping every other piece's
    /// drape. A state change only: the document and its history are untouched.
    pub(super) fn reset_panels_3d(&mut self, ids: &[String]) {
        let ui_lang = self.prefs.language;
        let garment = self.scene.garment.clone();
        let mut count = 0;
        for range in garment.panels.iter().filter(|p| ids.contains(&p.id)) {
            for i in range.vertices.clone() {
                self.scene.state.x[i] = garment.initial_state.x[i];
                self.scene.state.v[i] = garment.initial_state.v[i];
            }
            count += 1;
        }
        if count == 0 {
            self.status = i18n::tr(ui_lang, "Select the pieces to reset").into();
            return;
        }
        self.issue.invalidate();
        self.generation += 1;
        self.metrics = None;
        self.grab = None;
        self.status = format!(
            "{} back on the arrangement · the rest keeps its drape",
            super::garment_display::counted(count, "piece", "pieces")
        );
    }
    pub(super) fn cancel_preview(&mut self) {
        self.editor_transition().cancel_preview();
    }
    pub(super) fn preview_placement(&mut self, placement: Placement) {
        let Some(id) = self.authoring.selected.clone() else {
            return;
        };
        if !self.scene.garment.panels.iter().any(|p| p.id == id) {
            return;
        }
        if self.authoring.preview.is_none() {
            self.authoring.preview_state = Some(self.scene.state.clone());
            self.generation += 1;
        }
        self.playing = false;
        self.show_panel_at(&id, &placement);
        self.authoring.preview = Some(placement);
    }
    /// Show a piece at `placement` while it is being moved: its drape as it was when the move
    /// began, carried along rigidly, or laid flat when it holds pins (those stay put).
    pub(super) fn show_panel_at(&mut self, id: &str, placement: &Placement) {
        let Some(range) = self
            .scene
            .garment
            .panels
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.vertices.clone())
        else {
            return;
        };
        let from = self
            .project
            .template
            .panels
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.placement.clone());
        let holds = self.scene.garment.authored_holds[range.clone()]
            .iter()
            .any(|h| *h);
        match (from, &self.authoring.preview_state) {
            (Some(from), Some(start)) if !holds && start.x.len() == self.scene.state.x.len() => {
                let (q, t) = from.motion_to(placement);
                for i in range {
                    self.scene.state.x[i] = q * start.x[i] + t;
                    self.scene.state.v[i] = DVec3::ZERO;
                }
            }
            _ => {
                for i in range {
                    let uv = self.scene.garment.mesh.uv[i];
                    self.scene.state.x[i] = placement.transform(DVec3::new(uv.x, -uv.y, 0.));
                    self.scene.state.v[i] = DVec3::ZERO;
                }
            }
        }
    }
    pub(super) fn commit_placement(&mut self) -> bool {
        if let (Some(panel), Some(placement)) = (
            self.authoring.selected.clone(),
            self.authoring.preview.clone(),
        ) {
            self.authoring.carry_drape = true;
            let done = self.edit(Command::Place { panel, placement });
            self.authoring.carry_drape = false;
            if !done {
                self.cancel_preview();
                return false;
            }
        }
        true
    }
    pub(super) fn authoring_toolbar(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        ui.vertical_centered(|ui| {
            if super::icons::icon_only(
                ui,
                super::icons::Icon::Grid,
                36.,
                self.template_browser_open(),
                i18n::tr(
                    ui_lang,
                    "Templates · browse original examples or import a native template",
                ),
            )
            .clicked()
            {
                self.open_template_browser(ui.ctx());
            }
            if ui
                .button("···")
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Right-click either canvas to choose a tool",
                ))
                .clicked()
            {
                self.authoring.radial.open(
                    ui.ctx(),
                    ui.ctx()
                        .pointer_hover_pos()
                        .unwrap_or(ui.max_rect().center()),
                );
            }
            // Keep smoke-target keys synchronized with authoring_smoke.rs.
            // `label` is the text shown on the button.
            for (tool, key, label, rotate, help) in [
                (
                    Tool::Edit,
                    "Edit",
                    "Edit",
                    false,
                    "Select, points and Bézier handles · 2D rotation with the round handle",
                ),
                (
                    Tool::Draw,
                    "Pen",
                    "Pen",
                    false,
                    "Click for a corner, click and drag for a curve",
                ),
                (
                    Tool::Rectangle,
                    "Rectangle",
                    "Rectangle",
                    false,
                    "Drag between two corners to create fabric",
                ),
                (
                    Tool::Sew,
                    "Sew",
                    "Sew",
                    false,
                    "Choose two boundaries in the 2D or 3D views",
                ),
                (
                    Tool::WalkSeam,
                    "walk_seam",
                    "Walk seam",
                    false,
                    "Roll side B along stationary side A by arclength to check ease and notches",
                ),
                (
                    Tool::InternalLine,
                    "Internal line",
                    "Internal line",
                    false,
                    "Click a boundary to choose its panel, then draw inside; Enter to finish",
                ),
                (
                    Tool::Measure,
                    "measure",
                    "Measure",
                    false,
                    "Click two points on the 2D board · Esc: clear",
                ),
                (
                    Tool::Graphic,
                    "graphic",
                    "Transform graphic",
                    false,
                    "Drag a graphic to move it, its corners to scale, its top handle to turn",
                ),
                (
                    Tool::Place,
                    "Move 3D",
                    "Move 3D",
                    false,
                    "Move the selected panel's flat arrangement · G and R switch move and turn",
                ),
                (
                    Tool::Place,
                    "Rotate 3D",
                    "Rotate 3D",
                    true,
                    "X/Y/Z rings · Shift for 15°",
                ),
                (
                    Tool::Grab,
                    "Grab",
                    "Grab",
                    false,
                    "Drag the simulated cloth with the mouse",
                ),
                (
                    Tool::Inspect,
                    "issue_brush",
                    "Mark issue",
                    false,
                    "Pause and paint problem faces; export a diagnostic report",
                ),
            ] {
                if tool == Tool::Sew || (tool == Tool::Place && !rotate) || tool == Tool::Grab {
                    ui.separator();
                }
                let active = self.authoring.tool == tool
                    && (tool != Tool::Place || self.authoring.rotate == rotate)
                    && !(matches!(tool, Tool::Place | Tool::Grab | Tool::Inspect)
                        && self.has_3d_modal_tool());
                let icon = match tool {
                    Tool::Edit => super::icons::Icon::Select,
                    Tool::Draw | Tool::InternalLine => super::icons::Icon::Pen,
                    Tool::Rectangle => super::icons::Icon::Rectangle,
                    Tool::Ellipse => super::icons::Icon::Ellipse,
                    Tool::Sector => super::icons::Icon::Arc,
                    Tool::Sew => super::icons::Icon::Sew,
                    Tool::WalkSeam => super::icons::Icon::Seam,
                    Tool::Place if rotate => super::icons::Icon::Rotate3d,
                    Tool::Place => super::icons::Icon::Move3d,
                    Tool::Grab => super::icons::Icon::Grab,
                    Tool::Inspect => super::icons::Icon::Warning,
                    Tool::Measure => super::icons::Icon::Measure,
                    Tool::Graphic => super::icons::Icon::Graphic,
                };
                let button = {
                    let key = tool_command(tool, rotate)
                        .map(|cmd| self.tool_keys(cmd))
                        .unwrap_or_default();
                    let key_suffix = if key.is_empty() {
                        String::new()
                    } else {
                        format!(" · {key}")
                    };
                    super::icons::icon_only(
                        ui,
                        icon,
                        36.,
                        active,
                        &format!(
                            "{}{key_suffix}\n{}",
                            i18n::tr(ui_lang, label),
                            i18n::tr(ui_lang, help)
                        ),
                    )
                };
                self.smoke_target(key, button.rect.center());
                if button.clicked() {
                    self.set_authoring_tool(tool, rotate);
                }
            }
            ui.separator();
            let undo_tip = format!(
                "{} · {}",
                i18n::tr(ui_lang, "Undo"),
                self.tool_keys(commands::CommandId::Undo)
            );
            let undo = ui
                .add_enabled_ui(self.authoring.history.can_undo(), |ui| {
                    super::icons::icon_only(ui, super::icons::Icon::Undo, 32., false, &undo_tip)
                })
                .inner;
            self.smoke_target("undo", undo.rect.center());
            if undo.clicked() {
                self.undo_edit(false);
            }
            let redo_tip = format!(
                "{} · {}",
                i18n::tr(ui_lang, "Redo"),
                self.tool_keys(commands::CommandId::Redo)
            );
            let redo = ui
                .add_enabled_ui(self.authoring.history.can_redo(), |ui| {
                    super::icons::icon_only(ui, super::icons::Icon::Redo, 32., false, &redo_tip)
                })
                .inner;
            self.smoke_target("redo", redo.rect.center());
            if redo.clicked() {
                self.undo_edit(true);
            }
        });
    }
    pub(super) fn has_3d_modal_tool(&self) -> bool {
        self.authoring.has_3d_modal_tool()
    }
    pub(super) fn clear_3d_modal_tools(&mut self) {
        self.authoring.clear_3d_modal_tools();
    }
    pub(super) fn set_authoring_tool(&mut self, tool: Tool, rotate: bool) {
        if !self.authoring.begin_tool_switch(tool, rotate) {
            return;
        }
        self.authoring.dart = None;
        self.cancel_preview();
        let replacing = self.authoring.replace
            && matches!(
                self.authoring.tool,
                Tool::Draw | Tool::Rectangle | Tool::Ellipse | Tool::Sector
            )
            && matches!(
                tool,
                Tool::Draw | Tool::Rectangle | Tool::Ellipse | Tool::Sector
            );
        self.authoring.board.clear_preview();
        self.authoring.draft.clear();
        self.authoring.tangents.clear();
        self.authoring.replace = replacing;
        self.authoring.drafting.line_panel = if tool == Tool::InternalLine {
            self.authoring
                .edge
                .as_ref()
                .map(|e| e.panel.clone())
                .or_else(|| self.authoring.selected.clone())
        } else {
            None
        };
        self.authoring.tool = tool;
        self.authoring.measure = Default::default();
        if tool != Tool::WalkSeam {
            self.authoring.seam_walk.clear();
        }
        if tool == Tool::Inspect && self.prefs.workspace.mode == super::layout::ViewMode::Patterns {
            self.prefs.workspace.mode = super::layout::ViewMode::Split;
        }
        self.inspector_tab = super::chrome::InspectorTab::Piece;
        self.authoring.rotate = rotate;
        self.grab = None;
        self.drag_plane = None;
        if tool != Tool::Grab {
            self.playing = false;
            self.pending = false;
            self.generation += 1;
            if tool != Tool::Inspect {
                self.metrics = None;
            }
            self.status = if tool == Tool::Inspect {
                "Simulation paused · paint problem faces, then Export report"
            } else if tool == Tool::Place {
                if rotate {
                    "Rotate mode · simulation paused · moved pieces keep their drape"
                } else {
                    "Move mode · simulation paused · moved pieces keep their drape"
                }
            } else {
                "Edit mode · simulation paused"
            }
            .into();
        }
    }
    pub(super) fn history_shortcuts(&mut self, ctx: &egui::Context) {
        if self.template_browser_open() {
            return;
        }
        if ctx.egui_wants_keyboard_input()
            || self.authoring.radial.blocked
            || self.quick.blocked
            || self.authoring.selection.board_menu_blocked
        {
            return;
        }
        if self.authoring.tool == Tool::WalkSeam {
            self.seam_walk_shortcuts(ctx);
        }
        if self.authoring.tool == Tool::Sew {
            self.sewing_shortcuts(ctx);
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.authoring.ends.clear();
                self.authoring.sewing = Default::default();
            }
            if self.authoring.sewing.chain_mode
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                self.authoring.sewing.active = 1 - self.authoring.sewing.active;
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
            self.select_all_pieces();
        }
        // In 3D (or while already using the 3D move/rotate gizmo outside the 2D board), G and R
        // activate 3D Move and Rotate rather than falling through to Compatible 2D Internal Line.
        let hover = ctx.input(|i| i.pointer.hover_pos());
        if gizmo_shortcuts_apply(
            self.prefs.workspace.mode,
            self.authoring.tool,
            self.has_3d_modal_tool(),
            self.authoring.selection.board_rect,
            self.authoring.selection.garment_rect,
            hover,
        ) {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::R)) {
                self.invoke_command(super::commands::CommandId::ToolRotate, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::G)) {
                self.invoke_command(super::commands::CommandId::ToolMove, ctx);
            }
        }
        for id in super::keymap::pressed(self.prefs.keymap, ctx) {
            self.invoke_command(id, ctx);
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z,
            )
        }) {
            self.undo_edit(true);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
            if self.authoring.dart.take().is_some() {
                return;
            }
            if !self.authoring.board.freehand.samples.is_empty() {
                self.authoring.board.clear_preview();
                return;
            }
            if matches!(self.authoring.tool, Tool::Draw | Tool::InternalLine)
                && !self.authoring.draft.is_empty()
            {
                self.authoring.draft.pop();
                self.authoring.tangents.pop();
                self.authoring.error = None;
            } else {
                self.undo_edit(false);
            }
        }
    }
    /// Target length of the selected boundary. The value is a specification in
    /// metres; the field edits millimetres and the readout shows the deviation
    /// from the measured material length. It is stored by `TargetLength` and is
    /// never enforced while loading a document.
    fn target_length_properties(
        &mut self,
        ui: &mut egui::Ui,
        panel: &fashioncraft::garment::template::Panel,
        polygon: &fashioncraft::garment::polygon::PolygonPattern,
    ) {
        let ui_lang = self.prefs.language;
        let Some(name) = self
            .authoring
            .edge
            .as_ref()
            .filter(|edge| edge.panel == panel.id)
            .and_then(|edge| edge.edge.clone())
        else {
            return;
        };
        let Ok(measured) = authoring::edge_length(polygon, &name) else {
            return;
        };
        if self.authoring.target_edge.as_ref() != Some(&(panel.id.clone(), name.clone())) {
            self.authoring.target_edge = Some((panel.id.clone(), name.clone()));
            // A stored specification reloads as typed; without one the field
            // starts from the measured length.
            self.authoring.target_mm = polygon
                .target_length(&name)
                .map(authoring::m_to_mm)
                .unwrap_or_else(|| authoring::m_to_mm(measured));
        }
        ui.separator();
        ui.strong(i18n::trf!("Boundary {name}", name = name));
        super::workspace::prop_row(ui, i18n::tr(ui_lang, "Target"), |ui| {
            millimetre_field(ui, &mut self.authoring.target_mm);
        });
        let target_m = authoring::mm_to_m(self.authoring.target_mm);
        let deviation = authoring::deviation_mm(measured, target_m);
        ui.small(i18n::trf!(
            "Measured {:.1} mm · deviation from target {:+.2} mm",
            authoring::m_to_mm(measured),
            deviation
        ));
        ui.horizontal(|ui| {
            if ui
                .button(i18n::tr(ui_lang, "Apply target"))
                .on_hover_text(i18n::tr(
                    ui_lang,
                    "Store this required length and set the boundary to it",
                ))
                .clicked()
            {
                self.edit(Command::TargetLength {
                    panel: panel.id.clone(),
                    edge: name.clone(),
                    target_m,
                });
            }
            let stored = polygon.target_lengths.contains_key(&name);
            if ui
                .add_enabled(stored, egui::Button::new(i18n::tr(ui_lang, "Clear target")))
                .clicked()
            {
                self.edit(Command::TargetLength {
                    panel: panel.id.clone(),
                    edge: name.clone(),
                    target_m: 0.,
                });
            }
        });
    }
    pub(super) fn authoring_properties(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        // What the current action needs comes first (sewing, the chosen edge, a dart, an
        // internal line); then the chosen piece, its simulation and its seams; the rest after.
        if self.authoring.tool == Tool::Sew || !self.authoring.ends.is_empty() {
            self.sewing_controls(ui);
        }
        if let Some(error) = &self.authoring.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                i18n::status(ui_lang, error).as_ref(),
            );
        }
        self.edge_properties(ui);
        self.dart_properties(ui);
        self.internal_line_properties(ui);
        super::workspace::group_title(ui, i18n::tr(ui_lang, "Piece"));
        let Some(panel) = self
            .project
            .template
            .panels
            .iter()
            .find(|p| Some(&p.id) == self.authoring.selected.as_ref())
            .cloned()
        else {
            ui.label(
                egui::RichText::new(i18n::tr(ui_lang, "Select a piece in the list or in a view. Pen / Rectangle to draw; Sew to assemble."))
                    .small()
                    .weak(),
            );
            self.existing_seams(ui);
            self.sewing_audit_controls(ui);
            return;
        };
        let rename_id = ui.make_persistent_id(("piece-name-edit", &panel.id));
        let rename_draft_id = egui::Id::new("piece-name-draft");
        let display_name = i18n::piece_display_name(ui_lang, &panel.name);
        let mut name_draft = ui
            .data(|d| d.get_temp::<(String, String)>(rename_draft_id))
            .filter(|(id, _)| id == &panel.id)
            .map(|(_, draft)| draft)
            .unwrap_or_else(|| display_name.clone());
        let mut commit_rename: Option<String> = None;
        let name_response = super::workspace::prop_row(ui, i18n::tr(ui_lang, "Name"), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut name_draft)
                    .id(rename_id)
                    .char_limit(80)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let cancelled = (name_response.has_focus() || name_response.lost_focus()) && escape;
        if cancelled {
            name_draft = display_name.clone();
            if name_response.has_focus() {
                name_response.surrender_focus();
            }
        } else {
            let enter = (name_response.lost_focus() || name_response.has_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if name_response.lost_focus() || enter {
                let trimmed = name_draft.trim();
                if !trimmed.is_empty() && trimmed != display_name && trimmed != panel.name {
                    commit_rename = Some(trimmed.to_owned());
                } else {
                    name_draft = display_name.clone();
                }
                if enter && name_response.has_focus() {
                    name_response.surrender_focus();
                }
            }
        }
        if name_response.has_focus() {
            ui.data_mut(|d| d.insert_temp(rename_draft_id, (panel.id.clone(), name_draft)));
        } else {
            ui.data_mut(|d| d.remove::<(String, String)>(rename_draft_id));
        }
        if let Some(new_name) = commit_rename {
            self.edit(Command::RenamePanel {
                panel: panel.id.clone(),
                name: new_name,
            });
        }
        if let Some(fabric) = self
            .project
            .template
            .fabrics
            .iter()
            .find(|f| f.id == panel.fabric)
        {
            let label = format!(
                "{} · {:.0} g/m²",
                i18n::fabric_display_name(ui_lang, &fabric.name),
                fabric.properties.density * 1000.
            );
            let swatch =
                super::object_browser_ui::fabric_swatch(&self.project.template, &fabric.id);
            let open = super::workspace::prop_row(ui, i18n::tr(ui_lang, "Fabric"), |ui| {
                // The fabric's colour beside its name, as a swatch card shows it.
                let (chip, _) = ui.allocate_exact_size(Vec2::splat(14.), egui::Sense::hover());
                ui.painter().rect_filled(chip, 3., swatch);
                ui.painter().rect_stroke(
                    chip,
                    3.,
                    egui::Stroke::new(1., ui.visuals().widgets.noninteractive.bg_stroke.color),
                    egui::StrokeKind::Inside,
                );
                ui.add(egui::Button::new(label).wrap())
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Open material, weight and stretch for this piece",
                    ))
                    .clicked()
            })
            .inner;
            if open {
                self.inspector_tab = super::chrome::InspectorTab::Fabric;
            }
        }
        let mut locked = self.board_locked(&panel.id);
        let changed = super::workspace::prop_row_help(
            ui,
            i18n::tr(ui_lang, "Locked in 2D"),
            i18n::tr(
                ui_lang,
                "A locked piece cannot be picked or box-selected on the 2D board; the 3D view still reaches it",
            ),
            |ui| ui.checkbox(&mut locked, "").changed(),
        )
        .inner;
        if changed {
            self.set_piece_locked(&panel.id, locked);
        }
        self.layer_properties(ui, &panel.id);
        self.activation_properties(ui, &panel);
        self.existing_seams(ui);
        self.sewing_audit_controls(ui);
        self.piece_cutting(ui, &panel);
        self.piece_trims(ui, &panel.id);
        self.piece_graphics(ui, &panel.id);
        self.arrangement_properties(ui, &panel);
        self.pin_properties(ui, &panel);
        if let Some(range) = self.scene.garment.panels.iter().find(|p| p.id == panel.id) {
            let area: f64 = self.scene.garment.mesh.triangles[range.triangles.clone()]
                .iter()
                .map(|t| t.area)
                .sum();
            ui.small(i18n::trf!(
                "Rest area {:.3} m² · {} triangles",
                area,
                range.triangles.len()
            ));
        }
        let (lo, hi) = super::board::outline_bounds(&panel);
        ui.small(format!(
            "{:.1} × {:.1} mm",
            (hi.x - lo.x) * 1000.,
            (hi.y - lo.y) * 1000.
        ))
        .on_hover_text(i18n::tr(ui_lang, "Size of the drawn outline"));
        // Numeric entry stays in a draft until Apply, so one click is exactly one
        // document edit and one history entry. Millimetres convert by division:
        // 400 mm / 1000 is the exact f64 0.4, unlike a 0.001 multiplication.
        if self.authoring.numeric_panel.as_deref() != Some(panel.id.as_str()) {
            self.authoring.numeric_panel = Some(panel.id.clone());
            self.authoring.width_mm = panel.pattern.width * 1000.;
            self.authoring.height_mm = panel.pattern.height * 1000.;
            self.authoring.numeric_anchor = None;
        }
        ui.collapsing(
            super::workspace::section(i18n::tr(ui_lang, "Dimensions and points")),
            |ui| {
                ui.strong(i18n::tr(ui_lang, "Dimensions (mm)"));
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Width"), |ui| {
                    millimetre_field(ui, &mut self.authoring.width_mm);
                    ui.label(i18n::tr(ui_lang, "Height"));
                    millimetre_field(ui, &mut self.authoring.height_mm);
                });
                if ui
                    .button(i18n::tr(ui_lang, "Apply dimensions"))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Exact millimetre size; invalid values leave the document unchanged",
                    ))
                    .clicked()
                {
                    self.edit(Command::Dimensions {
                        panel: panel.id.clone(),
                        width: authoring::mm_to_m(self.authoring.width_mm),
                        height: authoring::mm_to_m(self.authoring.height_mm),
                    });
                }
                if let Some(polygon) = panel.polygon.as_ref() {
                    if !polygon.target_diagnostics().is_empty() {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            i18n::tr(ui_lang, "A stored target length is invalid and is ignored."),
                        );
                    }
                    if let Some(k) = self
                        .authoring
                        .anchor
                        .as_ref()
                        .filter(|(id, k)| id == &panel.id && *k < polygon.points.len())
                        .map(|(_, k)| *k)
                    {
                        if self.authoring.numeric_anchor != Some(k) {
                            self.authoring.numeric_anchor = Some(k);
                            self.authoring.anchor_x_mm = authoring::m_to_mm(polygon.points[k].x);
                            self.authoring.anchor_y_mm = authoring::m_to_mm(polygon.points[k].y);
                        }
                        ui.strong(format!("{} {} (mm)", i18n::tr(ui_lang, "Point"), k + 1));
                        ui.horizontal_wrapped(|ui| {
                            ui.label("X");
                            millimetre_field(ui, &mut self.authoring.anchor_x_mm);
                            ui.label("Y");
                            millimetre_field(ui, &mut self.authoring.anchor_y_mm);
                        });
                        // Visible nudge buttons for discoverability. They dispatch the
                        // same `Command::Nudge` as the board's arrow keys, so the two
                        // paths cannot drift apart in behaviour.
                        for (label, steps) in [
                            (
                                "Nudge X",
                                [
                                    ("-1", DVec2::new(-1., 0.)),
                                    ("+1", DVec2::new(1., 0.)),
                                    ("-10", DVec2::new(-10., 0.)),
                                    ("+10", DVec2::new(10., 0.)),
                                ],
                            ),
                            (
                                "Nudge Y",
                                [
                                    ("-1", DVec2::new(0., -1.)),
                                    ("+1", DVec2::new(0., 1.)),
                                    ("-10", DVec2::new(0., -10.)),
                                    ("+10", DVec2::new(0., 10.)),
                                ],
                            ),
                        ] {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(i18n::tr(ui_lang, label));
                                for (step_label, step) in steps {
                                    if ui.small_button(step_label).clicked() {
                                        self.edit(Command::Nudge {
                                            panel: panel.id.clone(),
                                            points: vec![k],
                                            delta_mm: step,
                                        });
                                    }
                                }
                            });
                        }
                        if ui
                            .button(i18n::tr(ui_lang, "Apply point"))
                            .on_hover_text(i18n::tr(
                                ui_lang,
                                "Material coordinates in millimetres; the rest origin is re-based \
                         without moving the other points",
                            ))
                            .clicked()
                        {
                            let position = DVec2::new(
                                authoring::mm_to_m(self.authoring.anchor_x_mm),
                                authoring::mm_to_m(self.authoring.anchor_y_mm),
                            );
                            self.edit(Command::Anchor {
                                panel: panel.id.clone(),
                                anchor: k,
                                position,
                            });
                        }
                    } else {
                        ui.small(i18n::tr(
                            ui_lang,
                            "Click a point on the 2D board to edit its exact position.",
                        ));
                    }
                    self.target_length_properties(ui, &panel, polygon);
                }
            },
        );
        if let Some(polygon) = panel.polygon.as_ref() {
            self.segment_properties(ui, &panel, polygon);
        }
        if self.authoring.tool == Tool::Edit
            && let Some((_, k)) = self
                .authoring
                .anchor
                .as_ref()
                .filter(|(id, _)| id == &panel.id)
            && let Some(edge) = panel.polygon.as_ref().and_then(|poly| poly.edges.get(*k))
        {
            let target = ConstructionRef {
                panel: panel.id.clone(),
                edge: edge.clone(),
            };
            egui::CollapsingHeader::new(super::workspace::section(i18n::trf!(
                "Point {} · Construction",
                k + 1
            )))
            .default_open(true)
            .show(ui, |ui| {
                let controls = construction_controls(
                    ui,
                    &mut self.authoring.construction,
                    &self.project.template,
                    &target,
                );
                controls.field.on_hover_text(i18n::tr(
                    ui_lang,
                    "Signed millimetres; typing does not change the pattern",
                ));
                controls.apply.on_hover_text(i18n::tr(
                    ui_lang,
                    "Move this point only; invalid contours and incompatible seams are rejected",
                ));
                if let Some(command) = controls.command {
                    self.edit(command);
                }
            });
        }
        self.drafting_properties(ui, &panel);
        ui.horizontal(|ui| {
            let duplicate = ui.button(i18n::tr(ui_lang, "Duplicate"));
            self.smoke_target("duplicate", duplicate.rect.center());
            if duplicate.clicked() {
                self.edit(Command::Duplicate {
                    panel: panel.id.clone(),
                });
            }
            if ui.button(i18n::tr(ui_lang, "Delete panel")).clicked() {
                self.edit(Command::RemovePanel {
                    panel: panel.id.clone(),
                });
            }
        });
        if ui
            .button(i18n::tr(ui_lang, "Reset 3D arrangement"))
            .on_hover_text(i18n::tr(
                ui_lang,
                "Lay the selected pieces flat on their arrangement again; the rest keeps its drape",
            ))
            .clicked()
        {
            let ids = self.selected_panels();
            self.reset_panels_3d(&ids);
        }
        if self.authoring.tool != Tool::Place || self.has_3d_modal_tool() {
            ui.small(i18n::tr(
                ui_lang,
                "Move 3D (G) / Rotate 3D (R) in the toolbar.",
            ));
            return;
        }
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!self.authoring.rotate, i18n::tr(ui_lang, "Move (G)"))
                .clicked()
            {
                self.set_authoring_tool(Tool::Place, false);
            }
            if ui
                .selectable_label(self.authoring.rotate, i18n::tr(ui_lang, "Rotate (R)"))
                .clicked()
            {
                self.set_authoring_tool(Tool::Place, true);
            }
        });
        ui.small(i18n::tr(ui_lang, "Flat placement: this piece takes the shape of its pattern. The other pieces stay in place."));
        let pivot = placement_center_pivot(panel.pattern.width, panel.pattern.height);
        let focus = ui.button(i18n::tr(ui_lang, "Frame the panel"));
        self.smoke_target("focus", focus.rect.center());
        if focus.clicked() {
            let placement = self.authoring.preview.as_ref().unwrap_or(&panel.placement);
            self.camera.target = placement.transform(pivot).as_vec3();
            self.camera.distance =
                (panel.pattern.width.max(panel.pattern.height) * 3.).max(1.) as f32;
        }
        let mut p = self.authoring.preview.clone().unwrap_or(panel.placement);
        let mut center = p.transform(pivot);
        let mut changed = false;
        for (label, value, speed, suffix) in [
            ("X", &mut center.x, 0.005, " m"),
            ("Y", &mut center.y, 0.005, " m"),
            ("Z", &mut center.z, 0.005, " m"),
            ("RX", &mut p.rotation_degrees.x, 1., "°"),
            ("RY", &mut p.rotation_degrees.y, 1., "°"),
            ("RZ", &mut p.rotation_degrees.z, 1., "°"),
        ] {
            ui.horizontal(|ui| {
                ui.label(label);
                changed |= ui
                    .add(egui::DragValue::new(value).speed(speed).suffix(suffix))
                    .changed();
            });
        }
        if changed {
            self.preview_placement(placement_from_center(p, pivot, center));
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.authoring.preview.is_some(),
                    egui::Button::new(i18n::tr(ui_lang, "Apply")),
                )
                .clicked()
            {
                self.commit_placement();
            }
            if ui.button(i18n::tr(ui_lang, "Discard")).clicked() {
                self.cancel_preview();
            }
        });
        ui.small(i18n::tr(
            ui_lang,
            "Drag an axis / ring · Shift: 15° angles · release: commit · Escape: cancel.",
        ));
        ui.separator();
    }
    pub(super) fn create_polygon(&mut self) {
        if matches!(self.authoring.tool, Tool::Ellipse | Tool::Sector)
            && self.authoring.draft.len() == 4
        {
            use fashioncraft::garment::shapes::Primitive;
            let command = Command::Primitive {
                kind: if self.authoring.tool == Tool::Ellipse {
                    Primitive::Ellipse
                } else {
                    Primitive::Sector
                },
                size: self.authoring.draft[2] - self.authoring.draft[0],
                origin: self.authoring.draft[0],
                sweep_degrees: self.authoring.drafting.sweep,
                meshing: MeshingSettings {
                    target_edge_m: self.mesh_mm * 0.001,
                    anisotropy: self.anisotropy,
                    axis_degrees: self.mesh_axis,
                    ..Default::default()
                },
                fabric: self.project.template.fabrics[0].id.clone(),
                replace: self.authoring.replace,
            };
            if self.edit(command) {
                self.authoring.draft.clear();
                self.authoring.tangents.clear();
                self.authoring.replace = false;
                self.authoring.board.fitted = true;
                self.set_authoring_tool(Tool::Place, false);
            }
            return;
        }
        let command = Command::Polygon {
            tangents: self.authoring.tangents.clone(),
            points: self.authoring.draft.clone(),
            meshing: MeshingSettings {
                target_edge_m: self.mesh_mm * 0.001,
                anisotropy: self.anisotropy,
                axis_degrees: self.mesh_axis,
                ..Default::default()
            },
            fabric: self.project.template.fabrics[0].id.clone(),
            replace: self.authoring.replace,
        };
        if self.edit(command) {
            self.authoring.draft.clear();
            self.authoring.tangents.clear();
            self.authoring.replace = false;
            self.authoring.board.fitted = true;
            // The pen stays in hand, so the next piece can be drawn straight away.
        }
    }
    pub(super) fn prepare_simulation(&mut self) -> bool {
        let ui_lang = self.prefs.language;
        if !self.authoring.board.freehand.samples.is_empty() {
            self.status = i18n::tr(
                ui_lang,
                "Create or cancel the freehand panel before simulating",
            )
            .into();
            return false;
        }
        if self.authoring.sewing.chain_mode
            && self.authoring.sewing.sides.iter().any(|s| !s.is_empty())
        {
            self.status = i18n::tr(
                ui_lang,
                "Commit or cancel the multi-edge seam before simulating",
            )
            .into();
            return false;
        }
        if self.authoring.ends.len() == 2 && !self.commit_seam() {
            return false;
        }
        if !self.commit_placement() {
            return false;
        }
        self.authoring.tool = Tool::Grab;
        true
    }
}

/// Borrowed CPU state used by the real editor and headless transition fixtures.
/// Does not own or construct a viewport, device or simulation worker.
pub(super) struct EditorTransition<'a> {
    pub authoring: &'a mut AuthoringUi,
    pub project: &'a mut FittingProject,
    pub scene: &'a mut FittingScene,
    pub issue: &'a mut super::issue_ui::IssueUi,
    pub dirty: &'a mut bool,
    pub generation: &'a mut u64,
    pub playing: &'a mut bool,
    pub pending: &'a mut bool,
    pub metrics: &'a mut Option<VbdMetrics>,
    pub grab: &'a mut Option<Grab>,
    pub drag_plane: &'a mut Option<(DVec3, DVec3)>,
    pub simulation_error: &'a mut Option<String>,
    pub status: &'a mut String,
    pub dt: f64,
}
/// Append the canonical English bottom status-bar notice when `dropped > 0`,
/// leaving `base` unchanged when `dropped == 0`.
pub(super) fn status_with_archived_notice(base: impl Into<String>, dropped: usize) -> String {
    let base = base.into();
    match dropped {
        0 => base,
        1 => format!("{base} · 1 stored seam of archived pieces was removed"),
        n => format!("{base} · {n} stored seams of archived pieces were removed"),
    }
}

/// Execute the two-step `ExtendLineEnds` sequence (`at_start = true`, then `at_start = false`).
/// Accumulates `last_dropped_archived_seams` across committed ends and keeps `status` consistent
/// with `authoring.error` whenever the second end fails after the first end committed (preserving
/// the archived-seam notice suffix when `dropped > 0`).
pub(super) fn run_extend_line_ends<T>(
    ctx: &mut T,
    panel: &str,
    line: &str,
    mut apply: impl FnMut(&mut T, Command) -> bool,
    authoring: impl Fn(&mut T) -> &mut AuthoringUi,
    status: impl Fn(&mut T) -> &mut String,
) -> Result<(), String> {
    let mut extended = false;
    let mut dropped = 0usize;
    let mut last_ok_base: Option<String> = None;
    let mut second_error: Option<String> = None;
    for at_start in [true, false] {
        if apply(
            ctx,
            Command::ExtendLine {
                panel: panel.to_owned(),
                line: line.to_owned(),
                at_start,
            },
        ) {
            extended = true;
            second_error = None;
            let step_dropped = authoring(ctx).last_dropped_archived_seams;
            dropped += step_dropped;
            let cur = status(ctx);
            let base = if step_dropped > 0 {
                cur.rsplit_once(" · ")
                    .map_or(cur.as_str(), |(prefix, _)| prefix)
                    .to_owned()
            } else {
                cur.clone()
            };
            last_ok_base = Some(base);
        } else if extended {
            second_error = authoring(ctx)
                .error
                .clone()
                .or_else(|| Some(status(ctx).clone()));
        }
    }
    if !extended {
        return Err(status(ctx).clone());
    }
    authoring(ctx).last_dropped_archived_seams = dropped;
    if let Some(err) = second_error {
        *status(ctx) = status_with_archived_notice(err, dropped);
    } else if let Some(base) = last_ok_base {
        *status(ctx) = status_with_archived_notice(base, dropped);
    }
    Ok(())
}

impl EditorTransition<'_> {
    pub(super) fn edit(&mut self, language: i18n::Language, command: Command) -> bool {
        let name = command.name();
        self.edit_named(language, command, name)
    }
    pub(super) fn edit_named(
        &mut self,
        language: i18n::Language,
        command: Command,
        name: &'static str,
    ) -> bool {
        let applied = authoring::apply(&self.project.template, command);
        self.install_named(language, applied, name, &[])
    }
    pub(super) fn edit_sequence(
        &mut self,
        language: i18n::Language,
        commands: Vec<Command>,
        names: &[(String, String)],
        name: &'static str,
    ) -> bool {
        let mut edit: Option<authoring::Edit> = None;
        for command in commands {
            let base = edit
                .as_ref()
                .map_or(&self.project.template, |e| &e.template);
            match authoring::apply(base, command) {
                Ok(mut next) => {
                    if let Some(previous) = &edit {
                        next.reset_simulation |= previous.reset_simulation;
                        next.dropped_archived_seams += previous.dropped_archived_seams;
                    }
                    edit = Some(next);
                }
                Err(e) => return self.install_named(language, Err(e), name, names),
            }
        }
        let applied = edit.ok_or_else(|| "Nothing to change".to_owned());
        self.install_named(language, applied, name, names)
    }
    fn install_named(
        &mut self,
        language: i18n::Language,
        applied: Result<authoring::Edit, String>,
        name: &'static str,
        names: &[(String, String)],
    ) -> bool {
        match applied {
            Ok(mut edit) => {
                for (id, new_name) in names {
                    if let Some(p) = edit.template.panels.iter_mut().find(|p| &p.id == id) {
                        p.name = new_name.clone();
                    }
                }
                // Pieces a cut, a copy or a merge made get names of their own and free space
                // on the board.
                if names.is_empty() {
                    fashioncraft::agent_build::name_new_pieces(
                        &self.project.template,
                        &mut edit.template,
                    );
                }
                let new: Vec<String> = edit
                    .template
                    .panels
                    .iter()
                    .filter(|p| !self.project.template.panels.iter().any(|o| o.id == p.id))
                    .map(|p| p.id.clone())
                    .collect();
                fashioncraft::agent_build::spread_on_board(&mut edit.template, &new);
                // Copies and mirrored copies are named in the interface's language.
                {
                    let before: std::collections::BTreeSet<&str> = self
                        .project
                        .template
                        .panels
                        .iter()
                        .map(|p| p.id.as_str())
                        .collect();
                    for p in edit
                        .template
                        .panels
                        .iter_mut()
                        .filter(|p| !before.contains(p.id.as_str()))
                    {
                        if let Some(local) = i18n::copy_name(language, &p.name) {
                            p.name = local;
                        }
                    }
                }
                if edit.reset_simulation
                    && (!self.project.template.pin_targets.is_empty()
                        || !self.project.template.frozen_panels.is_empty()
                        || !edit.template.pin_targets.is_empty()
                        || !edit.template.frozen_panels.is_empty())
                    && let Err(error) = super::pins_ui::validate(
                        &edit,
                        &edit.state_after(&self.scene.garment, &self.scene.state),
                        Some(&self.scene.collider.surface),
                    )
                {
                    self.authoring.last_dropped_archived_seams = 0;
                    self.authoring.error = Some(error.clone());
                    *self.status = error;
                    return false;
                }
                self.authoring
                    .history
                    .record_named(self.project.template.clone(), name);
                self.install(edit);
                true
            }
            Err(e) => {
                self.authoring.last_dropped_archived_seams = 0;
                self.authoring.error = Some(e.clone());
                *self.status = e;
                false
            }
        }
    }
    pub(super) fn undo_steps(&mut self, redo: bool, steps: usize) {
        self.cancel_preview();
        self.authoring.board.clear_preview();
        self.authoring.replace = false;
        self.authoring.draft.clear();
        self.authoring.tangents.clear();
        self.authoring.last_dropped_archived_seams = 0;
        let previous = self.scene.garment.clone();
        let state = &self.scene.state;
        let avatar = &self.scene.collider.surface;
        let had_holds = !self.project.template.pin_targets.is_empty()
            || !self.project.template.frozen_panels.is_empty();
        match self.authoring.history.restore_steps_checked(
            &self.project.template,
            redo,
            steps,
            |edit| {
                if edit.reset_simulation
                    && (had_holds
                        || !edit.template.pin_targets.is_empty()
                        || !edit.template.frozen_panels.is_empty())
                {
                    super::pins_ui::validate(
                        edit,
                        &edit.state_after(&previous, state),
                        Some(avatar),
                    )?;
                }
                Ok(())
            },
        ) {
            Ok(edit) => {
                self.install(edit);
                self.authoring.pre_edit_snapshot = None;
            }
            Err(e) => {
                self.authoring.last_dropped_archived_seams = 0;
                *self.status = e;
            }
        }
    }
    pub(super) fn install(&mut self, edit: Edit) {
        let dropped = edit.dropped_archived_seams;
        self.authoring.last_dropped_archived_seams = dropped;
        if authoring::only_appearance_changed(&self.project.template, &edit.template) {
            self.project.template = edit.template;
            *self.dirty = true;
            self.authoring.fabric_draft = None;
            self.authoring.error = None;
            *self.status = status_with_archived_notice("Draft metadata updated", dropped);
            return;
        }
        self.authoring.dart = None;
        *self.simulation_error = None;
        *self.dirty = true;
        self.authoring.sewing = Default::default();
        let before_garment = std::sync::Arc::clone(&self.scene.garment);
        let before_state = self.scene.state.clone();
        let history_depth = self.authoring.history.done().count();
        let before_clear = fashioncraft::avatar::diagnostics::check_vbd_initialization(
            std::sync::Arc::clone(&before_garment),
            &self.scene.collider.surface,
            &before_state,
        )
        .is_ok();
        // Edited pieces keep their 3D shape when it is safe to start from it.
        let mut drape: Option<bool> = None;
        if edit.reset_simulation {
            self.issue.invalidate();
            let flat = edit.state_after(&self.scene.garment, &self.scene.state);
            let kept = match (self.authoring.carry_drape, &self.authoring.preview_state) {
                // A move in 3D: from the drape as it was before the move's preview.
                (true, Some(before)) if before.x.len() == self.scene.state.x.len() => {
                    edit.state_moving_drape(&self.project.template, &self.scene.garment, before)
                }
                (true, _) => edit.state_moving_drape(
                    &self.project.template,
                    &self.scene.garment,
                    &self.scene.state,
                ),
                (false, _) => edit.state_keeping_drape(&self.scene.garment, &self.scene.state),
            };
            self.scene.state = if kept.x == flat.x {
                flat
            } else {
                let candidate_garment = std::sync::Arc::new(edit.garment.clone());
                match fashioncraft::avatar::diagnostics::check_vbd_initialization(
                    std::sync::Arc::clone(&candidate_garment),
                    &self.scene.collider.surface,
                    &kept,
                ) {
                    Ok(()) => {
                        drape = Some(true);
                        kept
                    }
                    Err(_) => {
                        let changed_panels: Vec<String> = edit
                            .garment
                            .panels
                            .iter()
                            .filter(|new_panel| {
                                match self
                                    .scene
                                    .garment
                                    .panels
                                    .iter()
                                    .find(|old_panel| old_panel.id == new_panel.id)
                                {
                                    None => true,
                                    Some(old_panel) => {
                                        let a = old_panel.vertices.clone();
                                        let b = new_panel.vertices.clone();
                                        a.len() != b.len()
                                            || old_panel.triangles.len()
                                                != new_panel.triangles.len()
                                            || self.scene.garment.mesh.uv[a.clone()]
                                                != edit.garment.mesh.uv[b.clone()]
                                            || self.scene.garment.arrangement_positions[a]
                                                != edit.garment.arrangement_positions[b]
                                    }
                                }
                            })
                            .map(|p| p.id.clone())
                            .collect();
                        let active_collider = (!self.project.avatar_removed
                            && !self.scene.collider.surface.vertices.is_empty())
                        .then_some(&*self.scene.collider);
                        let mut sep = kept;
                        let draped_changed = changed_panels.iter().any(|id| {
                            edit.garment
                                .panels
                                .iter()
                                .find(|p| &p.id == id)
                                .is_some_and(|p| {
                                    p.vertices.clone().any(|v| {
                                        sep.x[v].distance(edit.garment.arrangement_positions[v])
                                            > 1e-6
                                    })
                                })
                        });
                        let mut opts = if draped_changed {
                            fashioncraft::garment::sdf_arrange::ArrangeOptions::for_draped_edit(
                                0.003,
                            )
                        } else {
                            fashioncraft::garment::sdf_arrange::ArrangeOptions::from_contact_radius(
                                0.003,
                            )
                        };
                        opts.max_wall_time = Some(std::time::Duration::from_millis(1200));
                        let separated = match fashioncraft::garment::sdf_arrange::separate_for_ogc(
                            &edit.template,
                            &edit.garment,
                            &mut sep,
                            active_collider,
                            &changed_panels,
                            opts,
                        ) {
                            Ok(report) if report.cleared => {
                                for id in &report.moved_panels {
                                    if let Some(range) =
                                        edit.garment.panels.iter().find(|p| &p.id == id)
                                    {
                                        sep.v[range.vertices.clone()].fill(DVec3::ZERO);
                                    }
                                }
                                fashioncraft::avatar::diagnostics::check_vbd_initialization(
                                    candidate_garment,
                                    &self.scene.collider.surface,
                                    &sep,
                                )
                                .is_ok()
                            }
                            _ => false,
                        };
                        if separated || !before_clear {
                            drape = Some(true);
                            sep
                        } else {
                            drape = Some(false);
                            flat
                        }
                    }
                }
            };
        }
        let point_order_unchanged = |id: &str| {
            let old = self
                .project
                .template
                .panels
                .iter()
                .find(|p| p.id == id)
                .and_then(|p| p.polygon.as_ref());
            let new = edit
                .template
                .panels
                .iter()
                .find(|p| p.id == id)
                .and_then(|p| p.polygon.as_ref());
            matches!((old, new), (Some(a), Some(b)) if a.edges == b.edges && a.points.len() == b.points.len())
        };
        let point_groups = self
            .authoring
            .board
            .point_selections()
            .into_iter()
            .filter(|(id, _)| point_order_unchanged(id))
            .collect();
        let point_selection = self
            .authoring
            .board
            .selection_panel
            .as_ref()
            .filter(|id| point_order_unchanged(id))
            .map(|id| (id.clone(), self.authoring.board.selection.clone()));
        if self
            .authoring
            .anchor
            .as_ref()
            .is_some_and(|(id, _)| !point_order_unchanged(id))
        {
            self.authoring.anchor = None;
        }
        self.project.template = edit.template;
        self.authoring
            .selection
            .panels
            .retain(|id| self.project.template.panels.iter().any(|p| &p.id == id));
        self.project.state = None;
        self.project.mesh_signature = None;
        self.project.prearrange = false;
        if edit.reset_simulation {
            self.scene.garment = std::sync::Arc::new(edit.garment);
        }
        self.authoring.pre_edit_snapshot = if edit.reset_simulation && history_depth > 0 {
            Some((history_depth, before_garment, before_state))
        } else {
            None
        };
        self.authoring.board.clear_preview();
        self.authoring.board.point_groups = point_groups;
        if let Some((id, indices)) = point_selection {
            self.authoring.board.selection_panel = Some(id);
            self.authoring.board.selection = indices;
        }
        self.scene.next_dt = self.dt;
        *self.generation += 1;
        *self.playing = false;
        *self.pending = false;
        *self.metrics = None;
        *self.grab = None;
        *self.drag_plane = None;
        self.authoring.preview = None;
        self.authoring.preview_state = None;
        self.authoring.error = None;
        self.authoring.fabric_draft = None;
        self.authoring.drag = None;
        // Force the numeric fields to re-read the edited geometry next frame.
        self.authoring.numeric_panel = None;
        self.authoring.numeric_anchor = None;
        self.authoring.target_edge = None;
        self.authoring.markings.edge = None;
        self.authoring.ends.clear();
        self.authoring.edge = self.authoring.edge.take().filter(|edge| {
            self.scene.garment.panels.iter().any(|p| {
                p.id == edge.panel
                    && edge
                        .edge
                        .as_ref()
                        .is_some_and(|name| p.boundaries.contains_key(name))
            })
        });
        let inserted = edit.new_point.zip(edit.selected.clone());
        if let Some(id) = edit.selected {
            self.authoring.selected = Some(id);
        }
        if !self
            .project
            .template
            .panels
            .iter()
            .any(|p| Some(&p.id) == self.authoring.selected.as_ref())
        {
            self.authoring.selected = self.project.template.panels.first().map(|p| p.id.clone());
        }
        // A split selects its new point, so the user keeps editing where they are.
        if let Some((index, id)) = inserted {
            self.authoring.board.select_point(id.clone(), index, false);
            self.authoring.anchor = Some((id, index));
        }
        let base = match (edit.reset_simulation, drape) {
            (true, Some(true)) => {
                "Edit applied · edited pieces keep their 3D shape · ready to simulate"
            }
            (true, Some(false)) => {
                "Edit applied · the edited piece starts flat again: keeping its 3D shape would start inside the avatar or itself"
            }
            (true, None) => "Edit applied · unchanged panels retained · ready to simulate",
            (false, _) => "2D layout changed · 3D state preserved",
        };
        *self.status = status_with_archived_notice(base, dropped);
    }
    pub(super) fn cancel_preview(&mut self) {
        if self.authoring.preview.take().is_some() {
            if let Some(state) = self.authoring.preview_state.take() {
                self.scene.state = state;
            }
            *self.generation += 1;
        }
        self.authoring.drag = None;
    }
}

#[cfg(test)]
mod construction_tests {
    use super::*;

    #[test]
    fn named_widgets_dart_minimum_inspector_width_keeps_fields_and_actions_visible() {
        use super::super::authoring_smoke::widget_harness::Harness;
        let template = super::construction_tests::template();
        let panel = &template.panels[0].id;
        let mut draft = None;
        let mut draw = |ui: &mut egui::Ui, draft: &mut Option<DartDraft>| {
            assert!(dart_controls(ui, draft, &template, Some((panel, "edge_1"))).is_none());
        };
        let mut h = Harness::new(Vec2::new(240., 650.));
        h.frame(&mut draft, &mut draw);
        h.click("dart.open", &mut draft, &mut draw).unwrap();
        for (name, value) in [("position", "200"), ("width", "20"), ("depth", "60")] {
            h.replace_text(&format!("dart.{name}"), value, &mut draft, &mut draw)
                .unwrap();
        }
        h.click("dart.cancel", &mut draft, &mut draw).unwrap();
        assert!(draft.is_none());
    }

    #[test]
    fn named_widgets_dart_preview_cancel_apply_history_and_reload() {
        use super::super::authoring_smoke::widget_harness::Harness;
        struct Case {
            template: fashioncraft::garment::GarmentTemplate,
            panel: String,
            draft: Option<DartDraft>,
            history: History,
            applies: usize,
        }
        let t = template();
        let before = serde_json::to_string(&t).unwrap();
        let mut c = Case {
            panel: t.panels[0].id.clone(),
            template: t,
            draft: None,
            history: History::default(),
            applies: 0,
        };
        let mut draw = |ui: &mut egui::Ui, c: &mut Case| {
            if let Some(command) =
                dart_controls(ui, &mut c.draft, &c.template, Some((&c.panel, "edge_1")))
            {
                let edit = authoring::apply(&c.template, command).unwrap();
                assert!(edit.reset_simulation);
                c.history.record(c.template.clone());
                c.template = edit.template;
                c.draft = None;
                c.applies += 1;
            }
        };
        let mut h = Harness::new(Vec2::new(600., 650.));
        h.frame(&mut c, &mut draw);
        h.click("dart.open", &mut c, &mut draw).unwrap();
        h.replace_text("dart.position", "160", &mut c, &mut draw)
            .unwrap();
        h.replace_text("dart.width", "40", &mut c, &mut draw)
            .unwrap();
        h.replace_text("dart.depth", "80", &mut c, &mut draw)
            .unwrap();
        let preview = c.draft.as_ref().unwrap().preview(&c.template).unwrap();
        assert!(preview[0].distance(DVec2::new(0.14, 0.)) < 1e-12);
        assert!(preview[1].distance(DVec2::new(0.16, 0.08)) < 1e-12);
        h.key(
            "dart.depth",
            egui::Key::Enter,
            egui::Modifiers::NONE,
            &mut c,
            &mut draw,
        )
        .unwrap();
        assert_eq!(c.applies, 0);
        assert!(!c.history.can_undo());
        assert_eq!(serde_json::to_string(&c.template).unwrap(), before);
        h.click("dart.cancel", &mut c, &mut draw).unwrap();
        assert!(c.draft.is_none());
        assert_eq!(serde_json::to_string(&c.template).unwrap(), before);

        h.frame(&mut c, &mut draw);
        h.click("dart.open", &mut c, &mut draw).unwrap();
        h.replace_text("dart.depth", "NaN", &mut c, &mut draw)
            .unwrap();
        assert!(
            h.click("dart.apply", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        h.replace_text("dart.depth", "80", &mut c, &mut draw)
            .unwrap();
        h.replace_text("dart.width", "40", &mut c, &mut draw)
            .unwrap();
        let before_mass: f64 = c.template.compile().unwrap().mesh.masses.iter().sum();
        h.click("dart.apply", &mut c, &mut draw).unwrap();
        h.frame(&mut c, &mut draw);
        assert_eq!(c.applies, 1);
        assert!(c.draft.is_none());
        assert_eq!(c.template.seams.len(), 1);
        assert!(c.template.seams[0].reverse_b);
        let after_mass: f64 = c.template.compile().unwrap().mesh.masses.iter().sum();
        assert!((after_mass / before_mass - (0.12 - 0.04 * 0.08 / 2.) / 0.12).abs() < 1e-10);
        let after = serde_json::to_string(&c.template).unwrap();
        let reloaded: fashioncraft::garment::GarmentTemplate =
            serde_json::from_str(&after).unwrap();
        reloaded.compile().unwrap();
        assert_eq!(serde_json::to_string(&reloaded).unwrap(), after);
        c.template = c.history.restore(&c.template, false).unwrap().template;
        assert_eq!(serde_json::to_string(&c.template).unwrap(), before);
        assert!(!c.history.can_undo());
        c.template = c.history.restore(&c.template, true).unwrap().template;
        assert_eq!(serde_json::to_string(&c.template).unwrap(), after);
    }

    #[test]
    fn dart_re_resolves_boundary_and_rejects_unsupported_geometry() {
        let mut t = template();
        let id = t.panels[0].id.clone();
        let mut draft = DartDraft::new(&t, id.clone(), "edge_1".into()).unwrap();
        draft.position_mm = "1".into();
        assert!(draft.preview(&t).is_err());
        draft.position_mm = "200".into();
        draft.depth_mm = "400".into();
        // Dimension-valid preview is not a claim that the whole contour is valid.
        let before = serde_json::to_string(&t).unwrap();
        assert!(authoring::apply(&t, draft.command(&t).unwrap()).is_err());
        assert_eq!(serde_json::to_string(&t).unwrap(), before);
        t.panels[0].polygon.as_mut().unwrap().edges[0] = "renamed".into();
        assert!(
            draft
                .command(&t)
                .err()
                .unwrap()
                .contains("no longer exists")
        );
        t.panels[0].polygon.as_mut().unwrap().edges[0] = "edge_1".into();
        t.panels[0]
            .polygon
            .as_mut()
            .unwrap()
            .target_lengths
            .insert("edge_1".into(), 0.4);
        assert!(draft.command(&t).err().unwrap().contains("target length"));
    }

    #[test]
    fn named_widgets_dart_selection_change_cancels_and_sewn_edge_disables_open() {
        use super::super::authoring_smoke::widget_harness::Harness;
        let mut t = template();
        let panel = t.panels[0].id.clone();
        let mut state = (None, Some("edge_1".to_owned()));
        let mut draw = |ui: &mut egui::Ui, state: &mut (Option<DartDraft>, Option<String>)| {
            assert!(
                dart_controls(
                    ui,
                    &mut state.0,
                    &t,
                    state.1.as_deref().map(|e| (panel.as_str(), e))
                )
                .is_none()
            );
        };
        let mut h = Harness::new(Vec2::new(600., 650.));
        h.frame(&mut state, &mut draw);
        h.click("dart.open", &mut state, &mut draw).unwrap();
        assert!(state.0.is_some());
        state.1 = Some("edge_2".into());
        h.frame(&mut state, &mut draw);
        assert!(state.0.is_none());
        assert!(h.click("dart.apply", &mut state, &mut draw).is_err());
        h.click("dart.open", &mut state, &mut draw).unwrap();
        state.1 = None;
        h.frame(&mut state, &mut draw);
        assert!(state.0.is_none());

        let draft = DartDraft::new(&t, panel.clone(), "edge_1".into()).unwrap();
        t = authoring::apply(&t, draft.command(&t).unwrap())
            .unwrap()
            .template;
        let leg = t.seams[0].a.edge.clone().unwrap();
        let mut draw = |ui: &mut egui::Ui, state: &mut (Option<DartDraft>, Option<String>)| {
            assert!(dart_controls(ui, &mut state.0, &t, Some((&panel, &leg))).is_none());
        };
        h.frame(&mut state, &mut draw);
        assert!(
            h.click("dart.open", &mut state, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
    }

    #[test]
    fn named_widgets_intersection_selects_edges_rejects_stale_and_applies_once() {
        use super::super::authoring_smoke::widget_harness::Harness;
        struct Case {
            template: fashioncraft::garment::GarmentTemplate,
            target: ConstructionRef,
            draft: ConstructionDraft,
            history: History,
            applies: usize,
            error: Option<String>,
        }
        let mut template = template();
        let mut reference = template.panels[0].clone();
        reference.id = "reference".into();
        reference.name = "Reference".into();
        reference.layout_2d = Some(DVec2::splat(-0.05));
        template.panels.push(reference);
        let target = ConstructionRef {
            panel: template.panels[0].id.clone(),
            edge: "edge_1".into(),
        };
        let before = serde_json::to_vec(&template).unwrap();
        let mut c = Case {
            template,
            target,
            draft: Default::default(),
            history: Default::default(),
            applies: 0,
            error: None,
        };
        let mut draw = |ui: &mut egui::Ui, c: &mut Case| {
            if let Some(command) =
                construction_controls(ui, &mut c.draft, &c.template, &c.target).command
            {
                match authoring::apply(&c.template, command) {
                    Ok(edit) => {
                        c.history.record(c.template.clone());
                        c.template = edit.template;
                        c.applies += 1;
                        c.error = None;
                    }
                    Err(e) => c.error = Some(e),
                }
            }
        };
        let mut h = Harness::new(egui::vec2(650., 800.));
        h.frame(&mut c, &mut draw);
        h.click("construction.mode.3", &mut c, &mut draw).unwrap();
        assert!(
            h.click("construction.apply", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        h.click("construction.reference.a", &mut c, &mut draw)
            .unwrap();
        h.frame(&mut c, &mut draw);
        h.click(
            "construction.reference.a.reference.edge_1",
            &mut c,
            &mut draw,
        )
        .unwrap();
        h.frame(&mut c, &mut draw);
        h.click("construction.reference.b", &mut c, &mut draw)
            .unwrap();
        h.frame(&mut c, &mut draw);
        h.click(
            "construction.reference.b.reference.edge_3",
            &mut c,
            &mut draw,
        )
        .unwrap();
        assert!(
            h.click("construction.apply", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        h.frame(&mut c, &mut draw);
        h.click("construction.reference.b", &mut c, &mut draw)
            .unwrap();
        h.frame(&mut c, &mut draw);
        h.click(
            "construction.reference.b.reference.edge_4",
            &mut c,
            &mut draw,
        )
        .unwrap();
        assert_eq!(serde_json::to_vec(&c.template).unwrap(), before);
        assert!(!c.history.can_undo());
        // External edits can invalidate either stable reference. No silent replacement.
        let reference = c.template.panels.pop().unwrap();
        h.frame(&mut c, &mut draw);
        assert!(
            h.click("construction.apply", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        assert_eq!(
            c.draft.second_reference.as_ref().unwrap().panel,
            "reference"
        );
        c.template.panels.push(reference);
        c.template.panels[1]
            .polygon
            .as_mut()
            .unwrap()
            .curves
            .insert("edge_4".into(), [DVec2::ZERO, DVec2::ONE]);
        h.frame(&mut c, &mut draw);
        assert!(
            h.click("construction.apply", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        c.template.panels[1]
            .polygon
            .as_mut()
            .unwrap()
            .curves
            .clear();
        // A finite preview is not an accepted edit: collapse of an edge is rejected.
        c.template.panels[1].layout_2d = Some(DVec2::new(0.4, 0.));
        let invalid_before = serde_json::to_vec(&c.template).unwrap();
        h.frame(&mut c, &mut draw);
        h.click("construction.apply", &mut c, &mut draw).unwrap();
        assert!(c.error.is_some());
        assert_eq!(c.applies, 0);
        assert!(!c.history.can_undo());
        assert_eq!(serde_json::to_vec(&c.template).unwrap(), invalid_before);
        c.template.panels[1].layout_2d = Some(DVec2::splat(-0.05));
        h.frame(&mut c, &mut draw);
        h.click("construction.apply", &mut c, &mut draw).unwrap();
        assert_eq!(c.applies, 1);
        assert!(c.error.is_none());
        let panel = &c.template.panels[0];
        let corner = authoring::layout(&c.template, 0)
            + authoring::rotate_2d(
                panel.polygon.as_ref().unwrap().points[0],
                panel.layout_rotation_degrees,
            );
        assert!(corner.distance(DVec2::splat(-0.05)) < 1e-10);
        let undo = c.history.restore(&c.template, false).unwrap();
        assert_eq!(serde_json::to_vec(&undo.template).unwrap(), before);
        assert!(!c.history.can_undo());
    }

    #[test]
    fn named_widgets_construction_types_validates_applies_and_undoes() {
        use super::super::authoring_smoke::widget_harness::Harness;
        struct Case {
            template: fashioncraft::garment::GarmentTemplate,
            target: ConstructionRef,
            draft: ConstructionDraft,
            history: History,
            applies: usize,
        }
        let template = super::construction_tests::template();
        let target = ConstructionRef {
            panel: template.panels[0].id.clone(),
            edge: "edge_4".into(),
        };
        let reference = ConstructionRef {
            edge: "edge_3".into(),
            ..target.clone()
        };
        let before = serde_json::to_string(&template).unwrap();
        let mut c = Case {
            template,
            target,
            draft: ConstructionDraft {
                reference: Some(reference),
                ..Default::default()
            },
            history: Default::default(),
            applies: 0,
        };
        let mut draw = |ui: &mut egui::Ui, c: &mut Case| {
            let controls = construction_controls(ui, &mut c.draft, &c.template, &c.target);
            if let Some(command) = controls.command {
                // Dispatch only the command actually emitted by the real Apply widget.
                let edit = authoring::apply(&c.template, command).unwrap();
                c.history.record(c.template.clone());
                c.template = edit.template;
                c.applies += 1;
            }
        };
        let mut h = Harness::new(Vec2::new(500., 650.));
        h.frame(&mut c, &mut draw);
        assert!(
            h.click("construction.value", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        h.click("construction.mode.1", &mut c, &mut draw).unwrap();
        h.replace_text("construction.value", "NaN", &mut c, &mut draw)
            .unwrap();
        assert!(
            h.click("construction.apply", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        h.replace_text("construction.value", "100", &mut c, &mut draw)
            .unwrap();
        h.key(
            "construction.value",
            egui::Key::Enter,
            egui::Modifiers::NONE,
            &mut c,
            &mut draw,
        )
        .unwrap();
        assert_eq!(c.applies, 0);
        assert!(!c.history.can_undo());
        assert_eq!(serde_json::to_string(&c.template).unwrap(), before);
        h.click("construction.apply", &mut c, &mut draw).unwrap();
        assert_eq!(c.applies, 1);
        assert!(c.history.can_undo());
        assert_ne!(serde_json::to_string(&c.template).unwrap(), before);
        let undo = c.history.restore(&c.template, false).unwrap();
        assert_eq!(serde_json::to_string(&undo.template).unwrap(), before);
    }
    pub(super) fn template() -> fashioncraft::garment::GarmentTemplate {
        use fashioncraft::garment::presets::{self, GarmentKind};
        authoring::apply(
            &presets::basic(GarmentKind::Tshirt, 0),
            Command::Polygon {
                points: vec![
                    DVec2::ZERO,
                    DVec2::new(0.4, 0.),
                    DVec2::new(0.4, 0.3),
                    DVec2::new(0., 0.3),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.1,
                    ..Default::default()
                },
                fabric: "woven-reference".into(),
                replace: true,
            },
        )
        .unwrap()
        .template
    }
    fn frame(
        ctx: &egui::Context,
        draft: &mut ConstructionDraft,
        t: &fashioncraft::garment::GarmentTemplate,
        events: Vec<egui::Event>,
    ) -> (ConstructionControls, Vec<String>) {
        let target = ConstructionRef {
            panel: t.panels[0].id.clone(),
            edge: "edge_4".into(),
        };
        let mut controls = None;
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
                    controls = Some(construction_controls(ui, draft, t, &target));
                });
            },
        );
        let labels = output
            .shapes
            .iter()
            .filter_map(|s| {
                if let egui::Shape::Text(text) = &s.shape {
                    Some(text.galley.job.text.clone())
                } else {
                    None
                }
            })
            .collect();
        output.textures_delta.clear(); // This CPU input test has no texture backend.
        (controls.unwrap(), labels)
    }
    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    #[test]
    fn construction_controls_show_units_and_dispatch_only_on_apply() {
        let t = template();
        let before = serde_json::to_vec(&t).unwrap();
        let ctx = egui::Context::default();
        let mut draft = ConstructionDraft {
            mode: 1,
            ..Default::default()
        };
        let (initial, labels) = frame(&ctx, &mut draft, &t, vec![]);
        assert!(initial.command.is_none());
        assert!(labels.iter().any(|s| s == "mm"));
        assert!(labels.iter().any(|s| s == "→ Reference"));
        assert!(labels.iter().any(|s| s == "● Proposed"));
        let at = initial.apply.rect.center();
        assert!(
            frame(
                &ctx,
                &mut draft,
                &t,
                vec![egui::Event::PointerMoved(at), button(at, true)]
            )
            .0
            .command
            .is_none()
        );
        let command = frame(&ctx, &mut draft, &t, vec![button(at, false)])
            .0
            .command
            .unwrap();
        assert!(
            matches!(command,Command::ConstructPoint {operation:PointConstruction::Distance(d),..} if d==0.05)
        );
        assert_eq!(serde_json::to_vec(&t).unwrap(), before);
        draft.value_mm = "NaN".into();
        let (invalid, _) = frame(&ctx, &mut draft, &t, vec![]);
        assert!(!invalid.apply.enabled());
        assert!(invalid.command.is_none());
    }
    #[test]
    fn construction_text_entry_owns_keyboard_and_does_not_apply() {
        let t = template();
        let ctx = egui::Context::default();
        let mut draft = ConstructionDraft {
            mode: 1,
            ..Default::default()
        };
        let (initial, _) = frame(&ctx, &mut draft, &t, vec![]);
        let at = initial.field.rect.center();
        frame(
            &ctx,
            &mut draft,
            &t,
            vec![egui::Event::PointerMoved(at), button(at, true)],
        );
        frame(&ctx, &mut draft, &t, vec![button(at, false)]);
        assert!(
            ctx.egui_wants_keyboard_input(),
            "Global editor shortcuts must yield to this field"
        );
        let (typed, _) = frame(&ctx, &mut draft, &t, vec![egui::Event::Text("g".into())]);
        assert!(draft.value_mm.contains('g'));
        assert!(typed.command.is_none());
        assert!(!typed.apply.enabled());
    }

    #[test]
    fn construction_diagram_tracks_rotated_board_geometry_and_stale_references() {
        let mut t = template();
        let target = ConstructionRef {
            panel: t.panels[0].id.clone(),
            edge: "edge_4".into(),
        };
        let reference = ConstructionRef {
            edge: "edge_1".into(),
            ..target.clone()
        };
        let operation = PointConstruction::Distance(0.05);
        let local =
            authoring::constructed_point(&t, &target, &reference, operation.clone()).unwrap();
        let initial = construction_preview_points(&t, &target, &reference, local).unwrap();
        let origin = authoring::layout(&t, 0);
        t.panels[0].layout_rotation_degrees = 90.;
        let local =
            authoring::constructed_point(&t, &target, &reference, operation.clone()).unwrap();
        let rotated = construction_preview_points(&t, &target, &reference, local).unwrap();
        let new_origin = authoring::layout(&t, 0);
        for (a, b) in initial.into_iter().zip(rotated) {
            assert!((b - (new_origin + authoring::rotate_2d(a - origin, 90.))).length() < 1e-12);
        }
        let missing = ConstructionRef {
            edge: "deleted".into(),
            ..reference
        };
        assert!(construction_preview_points(&t, &target, &missing, local).is_none());
    }
}

#[cfg(test)]
mod transition_tests {
    use super::*;
    #[test]
    fn production_cancel_restore_and_install_reset_are_cpu_only() {
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("avatar.obj");
        std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
        let mut project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
        let mut scene = project.compile().unwrap();
        for x in &mut scene.state.x {
            *x += DVec3::new(0.01, 0.02, 0.03);
        }
        scene.state.v.fill(DVec3::new(0.2, 0.3, 0.4));
        scene.state.time = 4.;
        let saved = scene.state.clone();
        let original = serde_json::to_vec(&project.template).unwrap();
        let mut authoring = AuthoringUi::default();
        let mut issue = super::super::issue_ui::IssueUi::default();
        let mut dirty = false;
        let mut generation = 12;
        let mut playing = false;
        let mut pending = true;
        let mut metrics = None;
        let mut grab = None;
        let mut plane = Some((DVec3::ZERO, DVec3::Y));
        let mut error = Some("old error".into());
        let mut status = String::new();
        let mut state = EditorTransition {
            authoring: &mut authoring,
            project: &mut project,
            scene: &mut scene,
            issue: &mut issue,
            dirty: &mut dirty,
            generation: &mut generation,
            playing: &mut playing,
            pending: &mut pending,
            metrics: &mut metrics,
            grab: &mut grab,
            drag_plane: &mut plane,
            simulation_error: &mut error,
            status: &mut status,
            dt: 1. / 60.,
        };
        // A visual edit must not discard an in-flight worker response or its
        // drape, including when history restores the original appearance.
        let retained_mesh = state.scene.garment.clone();
        *state.playing = true;
        state.project.state = Some(saved.clone());
        state.project.mesh_signature = Some("retained-cache".into());
        let optics = authoring::apply(
            &state.project.template,
            Command::FabricAppearance {
                fabric: state.project.template.fabrics[0].id.clone(),
                appearance: Some(Default::default()),
            },
        )
        .unwrap();
        assert!(!optics.reset_simulation);
        state
            .authoring
            .history
            .record(state.project.template.clone());
        state.install(optics);
        assert!(*state.playing && *state.pending);
        assert_eq!(*state.generation, 12);
        assert!(std::sync::Arc::ptr_eq(&retained_mesh, &state.scene.garment));
        assert_eq!(state.scene.state.x, saved.x);
        assert_eq!(state.scene.state.v, saved.v);
        assert_eq!(state.scene.state.time, saved.time);
        let undo = state
            .authoring
            .history
            .restore(&state.project.template, false)
            .unwrap();
        state.install(undo);
        assert!(*state.playing && *state.pending);
        assert_eq!(*state.generation, 12);
        assert_eq!(
            state.project.mesh_signature.as_deref(),
            Some("retained-cache")
        );
        assert_eq!(state.project.state.as_ref().unwrap().x, saved.x);
        assert_eq!(
            serde_json::to_vec(&state.project.template).unwrap(),
            original
        );
        for redo in [true, false] {
            let edit = state
                .authoring
                .history
                .restore(&state.project.template, redo)
                .unwrap();
            state.install(edit);
            assert!(*state.playing && *state.pending);
            assert_eq!(*state.generation, 12);
            assert!(std::sync::Arc::ptr_eq(&retained_mesh, &state.scene.garment));
            assert_eq!(state.scene.state.x, saved.x);
            assert_eq!(state.scene.state.v, saved.v);
            assert_eq!(state.scene.state.time, saved.time);
        }
        let placement = fashioncraft::garment::graphics::GraphicPlacement {
            id: "graphic_1".into(),
            panel_id: state.project.template.panels[0].id.clone(),
            asset_id: "asset_1".into(),
            center_m: DVec2::new(0.1, 0.1),
            size_m: DVec2::new(0.05, 0.05),
            rotation_degrees: 0.,
            side: fashioncraft::garment::graphics::GraphicSide::Front,
            opacity: 1.,
        };
        let mut updated = placement.clone();
        updated.center_m += glam::DVec2::new(0.02, -0.01);
        updated.rotation_degrees = 37.;
        updated.side = fashioncraft::garment::graphics::GraphicSide::Back;
        for (command, expected) in [
            (
                Command::SetGraphic {
                    placement: placement.clone(),
                },
                vec![placement.clone()],
            ),
            (
                Command::SetGraphic {
                    placement: updated.clone(),
                },
                vec![updated.clone()],
            ),
            (
                Command::RemoveGraphic {
                    id: placement.id.clone(),
                },
                vec![],
            ),
        ] {
            let edit = authoring::apply(&state.project.template, command).unwrap();
            assert!(!edit.reset_simulation);
            state
                .authoring
                .history
                .record(state.project.template.clone());
            state.install(edit);
            assert_eq!(state.project.template.graphics, expected);
            assert!(*state.playing && *state.pending);
            assert_eq!(*state.generation, 12);
            assert!(std::sync::Arc::ptr_eq(&retained_mesh, &state.scene.garment));
            assert_eq!(state.scene.state.x, saved.x);
            assert_eq!(state.scene.state.v, saved.v);
            assert_eq!(state.scene.state.time, saved.time);
            assert_eq!(
                state.project.mesh_signature.as_deref(),
                Some("retained-cache")
            );
        }
        for (redo, expected) in [
            (false, vec![updated.clone()]),
            (false, vec![placement.clone()]),
            (false, vec![]),
            (true, vec![placement.clone()]),
            (true, vec![updated.clone()]),
            (true, vec![]),
            (false, vec![updated.clone()]),
            (false, vec![placement]),
            (false, vec![]),
        ] {
            let edit = state
                .authoring
                .history
                .restore(&state.project.template, redo)
                .unwrap();
            state.install(edit);
            assert_eq!(state.project.template.graphics, expected);
            assert!(*state.playing && *state.pending);
            assert_eq!(*state.generation, 12);
            assert!(std::sync::Arc::ptr_eq(&retained_mesh, &state.scene.garment));
            assert_eq!(state.scene.state.x, saved.x);
            assert_eq!(state.scene.state.v, saved.v);
            assert_eq!(state.scene.state.time, saved.time);
            assert_eq!(
                state.project.mesh_signature.as_deref(),
                Some("retained-cache")
            );
        }
        assert!(state.project.template.graphics.is_empty());
        let mut trim = fashioncraft::garment::trims::Trim {
            id: "trim_1".into(),
            panel_id: state.project.template.panels[0].id.clone(),
            kind: fashioncraft::garment::trims::TrimKind::Button {
                center_m: glam::DVec2::new(0.1, 0.1),
                diameter_m: 0.018,
            },
        };
        let first_trim = trim.clone();
        let mut apply_trim = |command| {
            let edit = authoring::apply(&state.project.template, command).unwrap();
            assert!(!edit.reset_simulation);
            state
                .authoring
                .history
                .record(state.project.template.clone());
            state.install(edit);
        };
        apply_trim(Command::SetTrim { trim: trim.clone() });
        trim.kind = fashioncraft::garment::trims::TrimKind::Button {
            center_m: glam::DVec2::new(0.15, 0.1),
            diameter_m: 0.018,
        };
        apply_trim(Command::SetTrim { trim: trim.clone() });
        apply_trim(Command::RemoveTrim {
            id: trim.id.clone(),
        });
        for (redo, expected) in [
            (false, vec![trim.clone()]),
            (false, vec![first_trim.clone()]),
            (false, vec![]),
            (true, vec![first_trim]),
            (true, vec![trim]),
            (true, vec![]),
        ] {
            let edit = state
                .authoring
                .history
                .restore(&state.project.template, redo)
                .unwrap();
            state.install(edit);
            assert_eq!(state.project.template.trims, expected);
            assert!(*state.playing && *state.pending);
            assert_eq!(*state.generation, 12);
            assert!(std::sync::Arc::ptr_eq(&retained_mesh, &state.scene.garment));
            assert_eq!(state.scene.state.x, saved.x);
            assert_eq!(state.scene.state.v, saved.v);
            assert_eq!(state.scene.state.time, saved.time);
        }
        for _ in 0..3 {
            let edit = state
                .authoring
                .history
                .restore(&state.project.template, false)
                .unwrap();
            state.install(edit);
        }
        assert!(state.project.template.trims.is_empty());
        assert!(
            super::super::current_worker_result(
                Some(super::super::worker::Done {
                    generation: 12,
                    had_grab: false,
                    result: Err("in-flight response".into()),
                }),
                *state.generation
            )
            .is_some()
        );
        state.project.state = None;
        state.project.mesh_signature = None;
        *state.playing = false;
        *state.dirty = false;
        state.authoring.preview = Some(state.project.template.panels[0].placement.clone());
        state.authoring.preview_state = Some(saved.clone());
        state.scene.state.x.fill(DVec3::ZERO);
        state.cancel_preview();
        assert_eq!(state.scene.state.x, saved.x);
        assert_eq!(state.scene.state.v, saved.v);
        assert_eq!(state.scene.state.time, saved.time);
        assert_eq!(*state.generation, 13);
        assert!(!*state.dirty);
        assert!(state.authoring.preview_state.is_none());
        assert_eq!(
            serde_json::to_vec(&state.project.template).unwrap(),
            original
        );
        assert!(
            state
                .authoring
                .history
                .restore(&state.project.template, false)
                .is_err()
        );
        state.cancel_preview();
        assert_eq!(*state.generation, 13); // An idle cancel is a no-op.
        let command = Command::PlaceGroup {
            panels: state
                .project
                .template
                .panels
                .iter()
                .take(2)
                .map(|p| p.id.clone())
                .collect(),
            pivot: DVec3::new(0., 1., 0.),
            translation: DVec3::new(0.1, 0.05, 0.02),
            rotation: glam::DQuat::from_rotation_y(0.3),
        };
        let edit = authoring::apply(&state.project.template, command).unwrap();
        let expected = edit.state_after(&state.scene.garment, &state.scene.state);
        state
            .authoring
            .history
            .record(state.project.template.clone());
        state.install(edit);
        assert_eq!(state.scene.state.x, expected.x);
        assert_eq!(state.scene.state.v, expected.v);
        assert_eq!(state.scene.state.time, expected.time);
        assert_eq!(*state.generation, 14);
        let response = |generation| {
            Some(super::super::worker::Done {
                generation,
                had_grab: false,
                result: Err("test response".into()),
            })
        };
        assert!(super::super::current_worker_result(response(12), *state.generation).is_none());
        assert!(super::super::current_worker_result(response(13), *state.generation).is_none());
        assert!(super::super::current_worker_result(response(14), *state.generation).is_some());
        assert!(*state.dirty);
        assert!(!*state.playing && !*state.pending);
        assert!(state.simulation_error.is_none());
        assert!(state.drag_plane.is_none());
        assert!(state.project.state.is_none() && state.project.mesh_signature.is_none());
        assert!(!state.project.prearrange);
        assert_eq!(state.scene.next_dt, 1. / 60.);
        let undo = state
            .authoring
            .history
            .restore(&state.project.template, false)
            .unwrap();
        state.install(undo);
        assert_eq!(
            serde_json::to_vec(&state.project.template).unwrap(),
            original
        );
        assert_eq!(*state.generation, 15);
        assert!(super::super::current_worker_result(response(14), *state.generation).is_none());
        let unchanged = serde_json::to_vec(&state.project.template).unwrap();
        let invalid = authoring::apply(
            &state.project.template,
            Command::PlaceGroup {
                panels: vec!["missing-panel".into()],
                pivot: DVec3::ZERO,
                translation: DVec3::X,
                rotation: glam::DQuat::IDENTITY,
            },
        );
        assert!(invalid.is_err());
        assert_eq!(*state.generation, 15);
        assert_eq!(
            serde_json::to_vec(&state.project.template).unwrap(),
            unchanged
        );
        let old_mesh = state.scene.garment.clone();
        let old_state = state.scene.state.clone();
        let layout = authoring::apply(
            &state.project.template,
            Command::BoardTransform {
                panel: state.project.template.panels[0].id.clone(),
                origin: DVec2::new(2., 3.),
                rotation_degrees: 37.,
            },
        )
        .unwrap();
        assert!(!layout.reset_simulation);
        state.install(layout);
        assert!(std::sync::Arc::ptr_eq(&old_mesh, &state.scene.garment));
        assert_eq!(state.scene.state.x, old_state.x);
        assert_eq!(state.scene.state.v, old_state.v);
        assert_eq!(state.scene.state.time, old_state.time);
        assert_eq!(*state.generation, 16);
        // Exercise holds through the real installer, not a stand-in assignment.
        let panel = state.project.template.panels[0].id.clone();
        let before_freeze = state.scene.state.clone();
        let template_before = serde_json::to_vec(&state.project.template).unwrap();
        let (freeze, candidate) = authoring::prepare_freeze_edit(
            &state.project.template,
            &state.scene.garment,
            &state.scene.state,
            &panel,
            true,
        )
        .unwrap();
        super::super::pins_ui::validate(&freeze, &candidate, Some(&state.scene.collider.surface))
            .unwrap();
        state
            .authoring
            .history
            .record(state.project.template.clone());
        state.install(freeze);
        assert_eq!(*state.generation, 17);
        assert_eq!(state.scene.state.x, before_freeze.x);
        assert_eq!(state.scene.state.time, before_freeze.time);
        let held = state
            .scene
            .garment
            .panels
            .iter()
            .find(|p| p.id == panel)
            .unwrap()
            .vertices
            .clone();
        for i in 0..state.scene.state.v.len() {
            assert_eq!(
                state.scene.state.v[i],
                if held.contains(&i) {
                    DVec3::ZERO
                } else {
                    before_freeze.v[i]
                }
            );
        }
        assert!(super::super::current_worker_result(response(16), *state.generation).is_none());
        assert_eq!(state.project.template.frozen_panels.len(), 1);

        // An invalid endpoint must not pop Undo or install a new generation.
        let t = state.scene.garment.mesh.triangles[0].vertices;
        let touching = fashioncraft::avatar::SurfaceMesh {
            vertices: t.map(|i| state.scene.state.x[i]).to_vec(),
            triangles: vec![[0, 1, 2]],
        };
        let previous = state.scene.garment.clone();
        let frozen_state = state.scene.state.clone();
        let rejected =
            state
                .authoring
                .history
                .restore_checked(&state.project.template, false, |edit| {
                    super::super::pins_ui::validate(
                        edit,
                        &edit.state_after(&previous, &frozen_state),
                        Some(&touching),
                    )
                });
        assert!(rejected.is_err());
        assert_eq!(*state.generation, 17);
        assert_eq!(state.scene.state.x, frozen_state.x);
        assert_eq!(state.scene.state.v, frozen_state.v);
        assert_eq!(state.project.template.frozen_panels.len(), 1);
        let undo = state
            .authoring
            .history
            .restore_checked(&state.project.template, false, |edit| {
                super::super::pins_ui::validate(
                    edit,
                    &edit.state_after(&previous, &frozen_state),
                    Some(&state.scene.collider.surface),
                )
            })
            .unwrap();
        state.install(undo);
        assert_eq!(*state.generation, 18);
        assert!(super::super::current_worker_result(response(17), *state.generation).is_none());
        assert_eq!(
            serde_json::to_vec(&state.project.template).unwrap(),
            template_before
        );
        assert_eq!(state.scene.state.x, frozen_state.x);
        assert_eq!(state.scene.state.v, frozen_state.v);
        assert_eq!(state.scene.state.time, frozen_state.time);
    }
    #[test]
    fn named_widgets_markings_stage_cancel_apply_and_show_invalid_input() {
        use super::super::authoring_smoke::widget_harness::Harness;
        struct Case {
            template: fashioncraft::garment::GarmentTemplate,
            panel: String,
            draft: MarkingsDraft,
            commands: Vec<Command>,
        }
        let template = super::construction_tests::template();
        let panel = template.panels[0].id.clone();
        let halfway_mm = {
            let boundary = template.panels[0]
                .polygon
                .as_ref()
                .unwrap()
                .closed_boundary("edge_1")
                .unwrap();
            polyline_length(&boundary) * 500.
        };
        let mut c = Case {
            template,
            panel,
            draft: MarkingsDraft::default(),
            commands: Vec::new(),
        };
        let mut draw = |ui: &mut egui::Ui, c: &mut Case| {
            let polygon = c.template.panels[0].polygon.as_ref().unwrap();
            let command = marking_controls(
                ui,
                &c.panel,
                polygon,
                "edge_1",
                &mut c.draft,
                &mut Vec::new(),
            );
            if let Some(command) = command {
                c.commands.push(command);
            }
        };
        let mut h = Harness::new(Vec2::new(400., 800.));
        h.frame(&mut c, &mut draw);
        assert!((c.draft.allowance_mm - DEFAULT_ALLOWANCE_MM).abs() < 1e-12);
        assert!((c.draft.notch_at_mm - halfway_mm).abs() < 1e-9);
        assert!(c.draft.error.is_none());

        // Apply the staged default allowance; the returned command is the only
        // document edit, and remains observable to the harness.
        h.click("markings_allowance", &mut c, &mut draw).unwrap();
        assert_eq!(c.commands.len(), 1);
        match &c.commands[0] {
            Command::SeamAllowance { width_m, .. } => {
                assert!((width_m - 0.01).abs() < 1e-12);
            }
            _ => panic!("unexpected command kind"),
        }

        // Invalid staged input is rejected before a command is produced.
        c.draft.allowance_mm = 150.;
        h.frame(&mut c, &mut draw);
        assert!(
            c.draft
                .error
                .as_deref()
                .is_some_and(|e| e.contains("Allowance"))
        );
        assert!(
            h.click("markings_allowance", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        assert_eq!(c.commands.len(), 1);

        // A valid staged value is applied as a command.
        c.draft.allowance_mm = 25.;
        h.frame(&mut c, &mut draw);
        h.click("markings_allowance", &mut c, &mut draw).unwrap();
        assert_eq!(c.commands.len(), 2);
        match &c.commands[1] {
            Command::SeamAllowance { width_m, .. } => {
                assert!((width_m - 0.025).abs() < 1e-12);
            }
            _ => panic!("unexpected command kind"),
        }

        // Cancel restores the un-applied draft to the stored/default values.
        c.draft.allowance_mm = 25.;
        c.draft.notch_at_mm = 1.;
        h.frame(&mut c, &mut draw);
        h.click("markings.cancel", &mut c, &mut draw).unwrap();
        assert!((c.draft.allowance_mm - DEFAULT_ALLOWANCE_MM).abs() < 1e-12);
        assert!((c.draft.notch_at_mm - halfway_mm).abs() < 1e-9);
        assert!(c.draft.error.is_none());

        // Cancel is handled after the fields are laid out, so the frame in which
        // it is clicked still holds the rejected staged value. Render the
        // restored draft before clicking the notch action, as the next repaint
        // does.
        h.frame(&mut c, &mut draw);
        h.click("markings_notch", &mut c, &mut draw).unwrap();
        assert_eq!(c.commands.len(), 3);
        match &c.commands[2] {
            Command::SetNotch { notch, .. } => {
                assert!((notch.length_m - 0.005).abs() < 1e-12);
                assert!((notch.at - 0.5).abs() < 1e-9);
            }
            _ => panic!("unexpected command kind"),
        }

        c.draft.notch_len_mm = 100.;
        h.frame(&mut c, &mut draw);
        assert!(
            c.draft
                .error
                .as_deref()
                .is_some_and(|e| e.contains("Notch length"))
        );
        assert!(
            h.click("markings_notch", &mut c, &mut draw)
                .unwrap_err()
                .contains("disabled")
        );
        assert_eq!(c.commands.len(), 3);
    }
    #[test]
    fn a_move_in_3d_installs_the_drape_carried_along() {
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("avatar.obj");
        std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
        for carry in [true, false] {
            let mut project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar.clone());
            let mut scene = project.compile().unwrap();
            // A stand-in drape: every point lifted off the arrangement by its own amount.
            for (k, x) in scene.state.x.iter_mut().enumerate() {
                x.z += 0.004 * ((k as f64) * 0.37).sin();
            }
            let draped = scene.state.clone();
            let panel = project.template.panels[0].id.clone();
            let from = project.template.panels[0].placement.clone();
            let mut to = from.clone();
            to.translation += DVec3::new(0., 0.02, 0.06);
            // As during the gizmo's preview: the drape saved, the piece shown elsewhere.
            let mut authoring = AuthoringUi {
                preview_state: Some(draped.clone()),
                carry_drape: carry,
                ..Default::default()
            };
            let mut issue = super::super::issue_ui::IssueUi::default();
            let (mut dirty, mut generation, mut playing, mut pending) = (false, 1, false, false);
            let (mut metrics, mut grab, mut plane, mut error) = (None, None, None, None);
            let mut status = String::new();
            let mut state = EditorTransition {
                authoring: &mut authoring,
                project: &mut project,
                scene: &mut scene,
                issue: &mut issue,
                dirty: &mut dirty,
                generation: &mut generation,
                playing: &mut playing,
                pending: &mut pending,
                metrics: &mut metrics,
                grab: &mut grab,
                drag_plane: &mut plane,
                simulation_error: &mut error,
                status: &mut status,
                dt: 1. / 60.,
            };
            let range = state.scene.garment.panels[0].vertices.clone();
            for i in range.clone() {
                state.scene.state.x[i] += DVec3::X;
            }
            let edit = authoring::apply(
                &state.project.template,
                Command::Place {
                    panel: panel.clone(),
                    placement: to.clone(),
                },
            )
            .unwrap();
            let flat = edit.garment.initial_state.x.clone();
            state.install(edit);
            let (q, shift) = from.motion_to(&to);
            for i in range {
                let x = state.scene.state.x[i];
                if carry {
                    assert!((x - (q * draped.x[i] + shift)).length() < 1e-12);
                } else {
                    assert_eq!(x, flat[i]);
                }
            }
            if carry {
                assert!(
                    state.status.contains("keep their 3D shape"),
                    "{}",
                    state.status
                );
            }
        }
    }

    #[test]
    fn marking_only_edits_keep_playback_generation_and_the_retained_drape() {
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("avatar.obj");
        std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
        let mut project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
        let mut scene = project.compile().unwrap();
        for x in &mut scene.state.x {
            *x += DVec3::new(0.01, 0.02, 0.03);
        }
        scene.state.v.fill(DVec3::new(0.2, 0.3, 0.4));
        scene.state.time = 4.;
        let saved = scene.state.clone();
        let retained_mesh = std::sync::Arc::clone(&scene.garment);
        let original = serde_json::to_vec(&project.template).unwrap();
        project.state = Some(saved.clone());
        project.mesh_signature = Some("retained-cache".into());
        let panel = project.template.panels[0].id.clone();
        let mut authoring = AuthoringUi::default();
        let mut issue = super::super::issue_ui::IssueUi::default();
        let mut dirty = false;
        let mut generation = 12;
        let mut playing = true;
        let mut pending = true;
        let mut metrics = None;
        let mut grab = None;
        let mut plane = None;
        let mut error = Some("old error".into());
        let mut status = String::new();
        let mut state = EditorTransition {
            authoring: &mut authoring,
            project: &mut project,
            scene: &mut scene,
            issue: &mut issue,
            dirty: &mut dirty,
            generation: &mut generation,
            playing: &mut playing,
            pending: &mut pending,
            metrics: &mut metrics,
            grab: &mut grab,
            drag_plane: &mut plane,
            simulation_error: &mut error,
            status: &mut status,
            dt: 1. / 60.,
        };
        let assert_retained =
            |state: &EditorTransition<'_>,
             retained: &std::sync::Arc<fashioncraft::garment::CompiledGarment>| {
                assert!(*state.playing && *state.pending);
                assert_eq!(*state.generation, 12);
                assert!(std::sync::Arc::ptr_eq(retained, &state.scene.garment));
                assert_eq!(state.scene.state.x, saved.x);
                assert_eq!(state.scene.state.v, saved.v);
                assert_eq!(state.scene.state.time, saved.time);
                assert_eq!(
                    state.project.mesh_signature.as_deref(),
                    Some("retained-cache")
                );
                assert_eq!(state.project.state.as_ref().unwrap().x, saved.x);
            };
        let marking_commands = [
            Command::SeamAllowance {
                panel: panel.clone(),
                edge: "hem".into(),
                width_m: 0.01,
            },
            Command::SetNotch {
                panel: panel.clone(),
                edge: "hem".into(),
                index: None,
                notch: Notch::new(0.5, 0.005, NotchKind::V),
            },
            Command::RemoveNotch {
                panel: panel.clone(),
                edge: "hem".into(),
                index: 0,
            },
        ];
        for (index, command) in marking_commands.into_iter().enumerate() {
            let edit = authoring::apply(&state.project.template, command).unwrap();
            assert!(!edit.reset_simulation);
            assert!(authoring::only_appearance_changed(
                &state.project.template,
                &edit.template
            ));
            state
                .authoring
                .history
                .record(state.project.template.clone());
            state.install(edit);
            match index {
                0 => {
                    let polygon = state.project.template.panels[0].polygon.as_ref().unwrap();
                    assert!(polygon.seam_allowances.contains_key("hem"));
                }
                1 => {
                    let polygon = state.project.template.panels[0].polygon.as_ref().unwrap();
                    assert_eq!(polygon.notches["hem"].len(), 1);
                }
                _ => {
                    let polygon = state.project.template.panels[0].polygon.as_ref().unwrap();
                    assert_eq!(polygon.notches.get("hem").map(Vec::len), None);
                }
            }
            assert_retained(&state, &retained_mesh);
            assert!(state.authoring.history.can_undo());
        }
        for expected_notches in [1, 0, 0] {
            let undo = state
                .authoring
                .history
                .restore(&state.project.template, false)
                .unwrap();
            state.install(undo);
            let polygon = state.project.template.panels[0].polygon.as_ref().unwrap();
            assert_eq!(
                polygon.notches.get("hem").map(Vec::len).unwrap_or(0),
                expected_notches
            );
            assert_retained(&state, &retained_mesh);
        }
        assert_eq!(
            serde_json::to_vec(&state.project.template).unwrap(),
            original
        );
        let polygon = state.project.template.panels[0].polygon.as_ref().unwrap();
        assert!(polygon.seam_allowances.is_empty());
        // A template that did not change is never "only appearance changed".
        assert!(!authoring::only_appearance_changed(
            &state.project.template,
            &state.project.template
        ));
    }

    #[test]
    fn placement_center_roundtrips_and_x_zero_centers_piece() {
        let width = 1.14;
        let height = 0.635;
        let pivot = placement_center_pivot(width, height);
        let target_center = DVec3::new(0., 1.58, 0.19);
        let centered = placement_from_center(
            Placement {
                translation: DVec3::ZERO,
                rotation_degrees: DVec3::ZERO,
            },
            pivot,
            target_center,
        );
        assert!((centered.translation.x - (-0.57)).abs() < 1e-12);
        assert!((centered.transform(DVec3::ZERO).x - (-0.57)).abs() < 1e-12);
        assert!((centered.transform(DVec3::new(width, 0., 0.)).x - 0.57).abs() < 1e-12);
        assert!(centered.transform(pivot).distance(target_center) < 1e-12);

        for rotation in [
            DVec3::new(25., -40., 75.),
            DVec3::new(0., 180., 0.),
            DVec3::new(-90., 15., 30.),
        ] {
            let rotated = placement_from_center(
                Placement {
                    translation: DVec3::new(9.9, -4.2, 1.1),
                    rotation_degrees: rotation,
                },
                pivot,
                target_center,
            );
            assert!(
                rotated.transform(pivot).distance(target_center) < 1e-12,
                "rotation {rotation:?}"
            );
        }
    }

    #[test]
    fn switching_to_move_3d_clears_active_3d_modal_tools_and_modal_tools_toggle() {
        use super::super::commands::CommandId as C;
        use super::super::mesh_select::SelectShape;
        use super::super::style_lines::StyleMode;
        use super::super::window_tools::is_tool_row_active;

        let mut authoring = AuthoringUi {
            tool: Tool::Place,
            rotate: false,
            ..Default::default()
        };
        assert!(!authoring.has_3d_modal_tool());
        assert!(is_tool_row_active(
            C::ToolMove,
            authoring.tool,
            false,
            false,
            false,
            authoring.has_3d_modal_tool()
        ));

        // Activating StyleLines while on Tool::Place yields 3D toolbar highlight and owns 3D input.
        assert!(authoring.toggle_style_lines(StyleMode::Edit));
        assert!(authoring.has_3d_modal_tool());
        assert!(!is_tool_row_active(
            C::ToolMove,
            authoring.tool,
            false,
            false,
            false,
            authoring.has_3d_modal_tool()
        ));
        assert!(!is_tool_row_active(
            C::ToolGrab,
            Tool::Grab,
            false,
            false,
            false,
            authoring.has_3d_modal_tool()
        ));
        assert!(!is_tool_row_active(
            C::ToolInspect,
            Tool::Inspect,
            false,
            false,
            false,
            authoring.has_3d_modal_tool()
        ));
        assert!(is_tool_row_active(
            C::ToolEdit,
            Tool::Edit,
            false,
            false,
            false,
            authoring.has_3d_modal_tool()
        ));

        // Choosing Move 3D again while Tool::Place is already selected still exits StyleLines.
        assert!(authoring.begin_tool_switch(Tool::Place, false));
        assert!(authoring.style_lines.mode.is_none());
        assert!(!authoring.has_3d_modal_tool());
        // Calling again with no modal tool active is a no-op, even after clearing 2D trim placement.
        authoring.trim_placement = Some(false);
        assert!(!authoring.has_3d_modal_tool());
        assert!(!authoring.begin_tool_switch(Tool::Place, false));
        assert!(authoring.trim_placement.is_none());

        // Activating SelectMesh clears StyleLines and any active Pin tool, and re-clicking
        // SelectMesh toggles it off while keeping selected mesh vertices intact.
        assert!(authoring.toggle_style_lines(StyleMode::Edit));
        authoring.mesh_select.vertices.insert(42);
        authoring.pin_tool.enabled = true;
        assert!(authoring.toggle_mesh_select(SelectShape::Brush));
        assert!(authoring.style_lines.mode.is_none());
        assert!(!authoring.pin_tool.enabled);
        assert_eq!(authoring.mesh_select.shape, Some(SelectShape::Brush));
        assert!(!authoring.toggle_mesh_select(SelectShape::Brush));
        assert!(authoring.mesh_select.shape.is_none());
        assert!(authoring.mesh_select.vertices.contains(&42));
        assert!(!authoring.has_3d_modal_tool());

        // Every one of the 7 modal 3D flags is detected by has_3d_modal_tool() and cleared.
        authoring.eyedropper = true;
        assert!(authoring.has_3d_modal_tool());
        authoring.clear_3d_modal_tools();
        assert!(!authoring.has_3d_modal_tool());

        authoring.trace_pen = Some(super::super::trace_pen::TracePen::default());
        assert!(authoring.has_3d_modal_tool());
        authoring.clear_3d_modal_tools();
        assert!(!authoring.has_3d_modal_tool());

        authoring.measure3d.kind = Some(super::super::measure3d_ui::MeasureKind::BodyTape);
        assert!(authoring.has_3d_modal_tool());
        authoring.clear_3d_modal_tools();
        assert!(!authoring.has_3d_modal_tool());

        authoring.trim_place = Some(fashioncraft::garment::trims::TrimKind::Button {
            center_m: DVec2::ZERO,
            diameter_m: 0.012,
        });
        assert!(authoring.has_3d_modal_tool());
        authoring.clear_3d_modal_tools();
        assert!(!authoring.has_3d_modal_tool());

        authoring.style_lines.mode = Some(StyleMode::Edit);
        assert!(authoring.has_3d_modal_tool());
        authoring.clear_3d_modal_tools();
        assert!(!authoring.has_3d_modal_tool());

        authoring.mesh_select.shape = Some(SelectShape::Brush);
        assert!(authoring.has_3d_modal_tool());
        authoring.clear_3d_modal_tools();
        assert!(!authoring.has_3d_modal_tool());

        authoring.graphic_3d = Some(std::path::PathBuf::from("logo.png"));
        assert!(authoring.has_3d_modal_tool());
        authoring.clear_3d_modal_tools();
        assert!(!authoring.has_3d_modal_tool());

        // New sheet clears an in-progress pen draft even when Tool::Draw is already active.
        authoring.tool = Tool::Draw;
        authoring.draft.push(DVec2::new(0.1, 0.2));
        authoring.tangents.push(DVec2::new(0.05, 0.0));
        assert!(!authoring.begin_tool_switch(Tool::Draw, false));
        authoring.reset_new_sheet_draft();
        assert!(authoring.draft.is_empty());
        assert!(authoring.tangents.is_empty());
        assert!(authoring.replace);

        // Welcome card hides whenever drawing/shape tools or freehand are active or dismissed.
        let mut empty = AuthoringUi::default();
        assert!(empty.should_show_welcome(true));
        assert!(!empty.should_show_welcome(false));
        for draw_tool in [Tool::Draw, Tool::Rectangle, Tool::Ellipse, Tool::Sector] {
            empty.tool = draw_tool;
            assert!(!empty.should_show_welcome(true));
        }
        empty.tool = Tool::Edit;
        empty.board.freehand.enabled = true;
        assert!(!empty.should_show_welcome(true));
        empty.board.freehand.enabled = false;
        assert!(empty.should_show_welcome(true));
        empty.welcome_dismissed = true;
        assert!(!empty.should_show_welcome(true));

        // Starting a new document restores the default tool, clears freehand/modal state,
        // and lets the welcome card appear again on an empty sheet.
        empty.tool = Tool::Draw;
        empty.rotate = true;
        empty.board.freehand.enabled = true;
        empty.style_lines.mode = Some(StyleMode::Edit);
        empty.draft.push(DVec2::new(0.2, 0.3));
        empty.board.center = DVec2::new(4.0, -2.0);
        empty.board.scale = 900.;
        empty.board.set_view_rotation_degrees(45.);
        empty.board.fitted = true;
        empty.reset_for_new_document();
        assert!(!empty.welcome_dismissed);
        assert!(empty.tool == Tool::Edit);
        assert!(!empty.rotate);
        assert!(!empty.board.freehand.enabled);
        assert!(empty.draft.is_empty());
        assert!(!empty.has_3d_modal_tool());
        assert_eq!(empty.board.center, DVec2::ZERO);
        assert_eq!(empty.board.scale, 300.);
        assert!((empty.board.view_rotation_degrees()).abs() < 1e-12);
        assert!(!empty.board.fitted);
        assert!(empty.should_show_welcome(true));
    }

    #[test]
    fn gizmo_shortcuts_route_by_hovered_viewport() {
        use super::super::layout::ViewMode;

        let board = Some(egui::Rect::from_min_max(
            egui::pos2(0., 30.),
            egui::pos2(600., 800.),
        ));
        let garment = Some(egui::Rect::from_min_max(
            egui::pos2(600., 30.),
            egui::pos2(1200., 800.),
        ));
        let in_2d = Some(egui::pos2(200., 300.));
        let in_3d = Some(egui::pos2(850., 300.));

        // Hovering the 3D viewport always lets G/R trigger Move/Rotate in 3D, even from Grab,
        // Edit, or while a 3D modal tool is open.
        for tool in [Tool::Edit, Tool::Grab, Tool::Place, Tool::Sew] {
            for modal_3d in [false, true] {
                assert!(
                    gizmo_shortcuts_apply(ViewMode::Split, tool, modal_3d, board, garment, in_3d,),
                    "3D hover should claim G/R even with modal_3d={modal_3d}"
                );
            }
        }
        assert!(gizmo_shortcuts_apply(
            ViewMode::Garment,
            Tool::Grab,
            true,
            board,
            garment,
            None,
        ));

        // Hovering the 2D board or viewing Patterns alone lets keymap::pressed handle G -> Internal line.
        assert!(!gizmo_shortcuts_apply(
            ViewMode::Split,
            Tool::Place,
            false,
            board,
            garment,
            in_2d,
        ));
        assert!(!gizmo_shortcuts_apply(
            ViewMode::Patterns,
            Tool::Place,
            false,
            board,
            garment,
            in_3d,
        ));

        // Outside both rects in Split mode keeps the Tool::Place fallback without overriding 2D tools.
        assert!(gizmo_shortcuts_apply(
            ViewMode::Split,
            Tool::Place,
            false,
            board,
            garment,
            None,
        ));
        assert!(!gizmo_shortcuts_apply(
            ViewMode::Split,
            Tool::Grab,
            false,
            board,
            garment,
            None,
        ));
    }

    #[test]
    fn install_separates_kept_drape_before_flattening_and_records_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("avatar.obj");
        std::fs::write(&avatar, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n").unwrap();
        let mut project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
        project.avatar_removed = true;
        let mut scene = project.compile().unwrap();
        let front = scene.garment.panels[0].clone();
        let back = scene.garment.panels[1].clone();
        let front_z = scene.garment.arrangement_positions[front.vertices.start].z;
        let back_z = scene.garment.arrangement_positions[back.vertices.start].z;
        // Drape `front` close to `back` (far from its flat arrangement) and dip an interior patch
        // 4 mm through `back` so `kept` fails raw `check_vbd_initialization`.
        let shift_z = (back_z - front_z) + 0.008;
        for i in front.vertices.clone() {
            scene.state.x[i].z += shift_z;
        }
        let uv_lo = front
            .vertices
            .clone()
            .fold(DVec2::splat(f64::INFINITY), |acc, i| {
                acc.min(scene.garment.mesh.uv[i])
            });
        let uv_hi = front
            .vertices
            .clone()
            .fold(DVec2::splat(f64::NEG_INFINITY), |acc, i| {
                acc.max(scene.garment.mesh.uv[i])
            });
        let center_uv = (uv_lo + uv_hi) * 0.5;
        for i in front.vertices.clone() {
            if scene.garment.mesh.uv[i].distance(center_uv) < 0.08 {
                scene.state.x[i].z = back_z - 0.004;
            }
        }
        let before_garment = std::sync::Arc::clone(&scene.garment);
        let before_state = scene.state.clone();

        let mut authoring = AuthoringUi::default();
        authoring.history.record(project.template.clone());
        let edit = authoring::apply(
            &project.template,
            Command::InternalPolygon {
                panel: front.id.clone(),
                points: vec![
                    center_uv + DVec2::new(-0.04, -0.04),
                    center_uv + DVec2::new(0.04, -0.04),
                    center_uv + DVec2::new(0.0, 0.05),
                ],
                tangents: vec![],
            },
        )
        .unwrap();
        // Confirm raw `kept` indeed trips OGC initialization before our fallback runs.
        let raw_kept = edit.state_keeping_drape(&scene.garment, &scene.state);
        assert!(
            fashioncraft::avatar::diagnostics::check_vbd_initialization(
                std::sync::Arc::new(edit.garment.clone()),
                &scene.collider.surface,
                &raw_kept,
            )
            .is_err(),
            "test setup must trigger OGC fallback in EditorTransition::install"
        );

        let mut issue = super::super::issue_ui::IssueUi::default();
        let (mut dirty, mut generation, mut playing, mut pending) = (false, 1, false, false);
        let (mut metrics, mut grab, mut plane, mut error) = (None, None, None, None);
        let mut status = String::new();
        let mut transition = EditorTransition {
            authoring: &mut authoring,
            project: &mut project,
            scene: &mut scene,
            issue: &mut issue,
            dirty: &mut dirty,
            generation: &mut generation,
            playing: &mut playing,
            pending: &mut pending,
            metrics: &mut metrics,
            grab: &mut grab,
            drag_plane: &mut plane,
            simulation_error: &mut error,
            status: &mut status,
            dt: 1. / 60.,
        };
        transition.install(edit);

        assert!(
            transition.status.contains("keep their 3D shape"),
            "OGC micro-separation should preserve the drape instead of flattening: {}",
            transition.status
        );
        assert!(
            fashioncraft::avatar::diagnostics::check_vbd_initialization(
                std::sync::Arc::clone(&transition.scene.garment),
                &transition.scene.collider.surface,
                &transition.scene.state,
            )
            .is_ok(),
            "installed separated drape must pass VBD initialization"
        );
        let new_front = transition
            .scene
            .garment
            .panels
            .iter()
            .find(|p| p.id == front.id)
            .unwrap();
        let mean_z = new_front
            .vertices
            .clone()
            .map(|i| transition.scene.state.x[i].z)
            .sum::<f64>()
            / new_front.vertices.len() as f64;
        assert!(
            (mean_z - back_z).abs() < 0.08,
            "separated front should stay near draped position rather than snapping to flat (mean_z={mean_z:.3}, back_z={back_z:.3}, flat_z={front_z:.3})"
        );
        let (depth, snap_garment, snap_state) = transition
            .authoring
            .pre_edit_snapshot
            .as_ref()
            .expect("pre_edit_snapshot must be recorded on reset_simulation install");
        assert_eq!(*depth, 1);
        assert_eq!(snap_garment.mesh.uv.len(), before_garment.mesh.uv.len());
        assert_eq!(snap_state.x, before_state.x);
        assert_eq!(snap_state.v, before_state.v);
    }
}

/// Whether `G` and `R` activate 3D Move/Rotate directly instead of falling through to the
/// 2D keymap (which maps `G` to Internal line in the Compatible map).
pub(super) fn gizmo_shortcuts_apply(
    mode: super::layout::ViewMode,
    tool: Tool,
    modal_3d: bool,
    board_rect: Option<egui::Rect>,
    garment_rect: Option<egui::Rect>,
    hover: Option<egui::Pos2>,
) -> bool {
    use super::layout::ViewMode;

    let in_2d = mode == ViewMode::Patterns
        || (mode == ViewMode::Split && board_rect.zip(hover).is_some_and(|(r, p)| r.contains(p)));
    let in_3d = mode == ViewMode::Garment
        || (mode == ViewMode::Split && garment_rect.zip(hover).is_some_and(|(r, p)| r.contains(p)));
    in_3d || (tool == Tool::Place && !modal_3d && !in_2d)
}

/// The registry command that selects a toolbar tool, if it has a menu/keymap binding.
fn tool_command(tool: Tool, rotate: bool) -> Option<super::commands::CommandId> {
    use super::commands::CommandId as C;
    Some(match tool {
        Tool::Edit => C::ToolEdit,
        Tool::Draw => C::ToolDraw,
        Tool::Rectangle => C::ToolRectangle,
        Tool::Ellipse => C::ToolEllipse,
        Tool::Sector => C::ToolSector,
        Tool::InternalLine => C::ToolInternalLine,
        Tool::Sew => C::ToolSew,
        Tool::WalkSeam => return None,
        Tool::Place if rotate => C::ToolRotate,
        Tool::Place => C::ToolMove,
        Tool::Grab => C::ToolGrab,
        Tool::Measure => C::ToolMeasure,
        Tool::Inspect => C::ToolInspect,
        Tool::Graphic => C::ToolGraphic,
    })
}

#[cfg(test)]
mod archived_notice_hostile {
    use super::super::{
        garment_display,
        i18n::{self, Language},
        issue_ui::IssueUi,
        selection::{
            DeleteResolution, resolve_delete_for, resolve_menu_delete_for, run_delete_command,
        },
        workspace,
    };
    use super::*;
    use fashioncraft::{
        authoring::{SpreadSide, arrange2d::SegmentEnd},
        garment::{
            GarmentTemplate,
            pins::MaterialPinTarget,
            seam::{DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
            shapes::MirrorAxis,
            template::Panel,
        },
        model::Pattern,
    };

    const SINGULAR_NOTICE: &str = "1 stored seam of archived pieces was removed";

    fn plural_notice(n: usize) -> String {
        format!("{n} stored seams of archived pieces were removed")
    }

    fn v2_rect(id: &str, origin: DVec2, width: f64, height: f64) -> Panel {
        Panel {
            id: id.into(),
            name: id.into(),
            pattern: Pattern {
                width,
                height,
                nx: 1,
                ny: 1,
            },
            polygon: Some(PolygonPattern {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(width, 0.0),
                    DVec2::new(width, height),
                    DVec2::new(0.0, height),
                ],
                edges: vec![
                    "edge_1".into(),
                    "edge_2".into(),
                    "edge_3".into(),
                    "edge_4".into(),
                ],
                subdivisions: 0,
                meshing: Some(MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                }),
                curves: Default::default(),
                holes: vec![],
                lines: vec![],
                target_lengths: Default::default(),
                seam_allowances: Default::default(),
                notches: Default::default(),
                corner_treatments: Default::default(),
            }),
            fabric: "cotton".into(),
            grain_degrees: 90.0,
            placement: Placement {
                translation: DVec3::new(origin.x, 1.2, 0.35 + origin.y * 0.5),
                ..Default::default()
            },
            pins: vec![],
            pin_points: vec![],
            cutting: Default::default(),
            layout_2d: Some(origin),
            layout_rotation_degrees: 0.0,
        }
    }

    fn base_v2_template(mut panels: Vec<Panel>) -> GarmentTemplate {
        let mut t = GarmentTemplate::two_panel_demo();
        let fabric = t.fabrics[0].id.clone();
        for p in &mut panels {
            p.fabric = fabric.clone();
        }
        t.version = 2;
        t.panels = panels;
        t.seams.clear();
        t.mirror_links.clear();
        t.archive.clear();
        t.seam_folds.clear();
        t.seam_zippers.clear();
        t.seam_tears.clear();
        t.seam_strengths.clear();
        t.inactive_seams.clear();
        t
    }

    fn edge_ref(panel: &str, edge: &str, range: [f64; 2], reversed: bool) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side: Side::Right,
            edge: Some(edge.into()),
            range,
            reversed,
        }
    }

    fn plain_seam(id: &str, a: BoundaryRef, b: BoundaryRef, allow_ease: bool) -> SeamSpec {
        SeamSpec {
            id: id.into(),
            a,
            b,
            a_tail: vec![],
            b_tail: vec![],
            reverse_b: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
            allow_ease,
        }
    }

    struct CpuHarness {
        _dir: tempfile::TempDir,
        authoring: AuthoringUi,
        project: FittingProject,
        scene: FittingScene,
        issue: IssueUi,
        dirty: bool,
        generation: u64,
        playing: bool,
        pending: bool,
        metrics: Option<VbdMetrics>,
        grab: Option<Grab>,
        drag_plane: Option<(DVec3, DVec3)>,
        simulation_error: Option<String>,
        status: String,
    }

    impl CpuHarness {
        fn new(template: GarmentTemplate) -> Self {
            Self::with_avatar_obj(template, "v 10 0 -10\nv 11 0 -10\nv 10 1 -10\nf 1 2 3\n")
        }

        fn with_avatar_obj(template: GarmentTemplate, obj: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let avatar = dir.path().join("avatar.obj");
            std::fs::write(&avatar, obj).unwrap();
            let mut project = FittingProject::basic(GarmentKind::Tshirt, 0, avatar);
            project.template = template;
            project.state = None;
            project.mesh_signature = None;
            let scene = project.compile().unwrap();
            Self {
                _dir: dir,
                authoring: AuthoringUi::default(),
                project,
                scene,
                issue: IssueUi::default(),
                dirty: false,
                generation: 0,
                playing: false,
                pending: false,
                metrics: None,
                grab: None,
                drag_plane: None,
                simulation_error: None,
                status: String::new(),
            }
        }

        fn transition(&mut self) -> EditorTransition<'_> {
            EditorTransition {
                authoring: &mut self.authoring,
                project: &mut self.project,
                scene: &mut self.scene,
                issue: &mut self.issue,
                dirty: &mut self.dirty,
                generation: &mut self.generation,
                playing: &mut self.playing,
                pending: &mut self.pending,
                metrics: &mut self.metrics,
                grab: &mut self.grab,
                drag_plane: &mut self.drag_plane,
                simulation_error: &mut self.simulation_error,
                status: &mut self.status,
                dt: 1.0 / 60.0,
            }
        }

        fn edit(&mut self, cmd: Command) -> bool {
            self.transition().edit(Language::English, cmd)
        }

        fn edit_sequence(
            &mut self,
            commands: Vec<Command>,
            names: &[(String, String)],
            name: &'static str,
        ) -> bool {
            self.transition()
                .edit_sequence(Language::English, commands, names, name)
        }

        fn undo(&mut self) {
            self.transition().undo_steps(false, 1);
        }

        fn redo(&mut self) {
            self.transition().undo_steps(true, 1);
        }
    }

    /// AN01: Partner-editing command dropping 1 stored seam (even when creating +1 new live seam via
    /// DartCutSew!) vs dropping N = 3 stored seams across multiple archive entries and a LinkedMirror twin.
    /// Verifies normal edit text is preserved before " · " and untouched stored seams survive.
    #[test]
    fn an01_status_bar_singular_and_plural_across_live_seam_creating_and_linked_mirror_edits() {
        // Part A: Singular (1 dropped) on DartCutSew, which simultaneously adds +1 live dart seam.
        let mut t = base_v2_template(vec![
            v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
            v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
        ]);
        t.seams.push(plain_seam(
            "s_drop",
            edge_ref("A1", "edge_1", [0.0, 1.0], false),
            edge_ref("B", "edge_1", [0.0, 1.0], false),
            false,
        ));
        t.seams.push(plain_seam(
            "s_keep",
            edge_ref("A1", "edge_3", [0.0, 1.0], false),
            edge_ref("B", "edge_3", [0.0, 1.0], false),
            false,
        ));
        let mut h = CpuHarness::new(t);
        assert!(h.edit(Command::ArchivePanels {
            panels: vec!["A1".into()],
        }));
        assert_eq!(
            h.status, "Edit applied · unchanged panels retained · ready to simulate",
            "archiving pieces must append zero loss notice"
        );

        assert!(h.edit(Command::DartCutSew {
            panel: "B".into(),
            edge: "edge_1".into(),
            left_t: 0.40,
            right_t: 0.60,
            apex: DVec2::new(0.10, 0.05),
        }));
        assert_eq!(
            h.project.template.seams.len(),
            1,
            "DartCutSew adds +1 live dart seam; live seam gain must never cancel archived seam loss"
        );
        assert_eq!(
            h.project.template.archive[0].seams.len(),
            1,
            "untouched archived seam s_keep must remain stored"
        );
        assert_eq!(h.project.template.archive[0].seams[0].id, "s_keep");
        assert_eq!(
            h.status,
            format!(
                "Edit applied · unchanged panels retained · ready to simulate · {SINGULAR_NOTICE}"
            )
        );

        // Part B: Plural (N = 3 dropped) across archive_1 (1 seam on B) + archive_2 (2 stacked seams on B's LinkedMirror twin).
        let mut t2 = base_v2_template(vec![
            v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.12),
            v2_rect("A2", DVec2::new(0.0, 0.30), 0.20, 0.12),
            v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
        ]);
        t2 = authoring::apply(
            &t2,
            Command::InternalLine {
                panel: "B".into(),
                points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        t2 = authoring::apply(
            &t2,
            Command::LinkedMirror {
                panel: "B".into(),
                axis: MirrorAxis::X,
            },
        )
        .unwrap()
        .template;
        let twin_id = t2.mirror_links[0].b.clone();
        t2.seams.push(plain_seam(
            "s_b",
            edge_ref("A1", "edge_2", [0.0, 1.0], false),
            edge_ref("B", "line_1", [0.0, 1.0], false),
            false,
        ));
        t2.seams.push(plain_seam(
            "s_twin_1",
            edge_ref("A2", "edge_2", [0.0, 1.0], false),
            edge_ref(&twin_id, "line_1", [0.0, 1.0], false),
            false,
        ));
        t2.seams.push(plain_seam(
            "s_twin_2",
            edge_ref("A2", "edge_4", [0.0, 1.0], false),
            edge_ref(&twin_id, "line_1", [0.0, 1.0], false),
            false,
        ));
        let mut h2 = CpuHarness::new(t2);
        assert!(h2.edit(Command::ArchivePanels {
            panels: vec!["A1".into()],
        }));
        assert!(h2.edit(Command::ArchivePanels {
            panels: vec!["A2".into()],
        }));
        assert!(!h2.status.contains("stored seam"));

        assert!(h2.edit(Command::RemoveLine {
            panel: "B".into(),
            line: "line_1".into(),
        }));
        assert_eq!(
            h2.status,
            format!(
                "Edit applied · unchanged panels retained · ready to simulate · {}",
                plural_notice(3)
            )
        );
    }

    /// AN02: Command::RestoreArchived with 1 internal seam (in entry.pieces) + 3 crossing seams (in entry.seams):
    /// - All 3 crossing + 1 internal return -> 0 lost, zero notice.
    /// - 2 crossing + 1 internal return while 1 crossing fails trial.compile() -> 1 lost (NOT 3, and NOT 0 masked by internal seam!).
    /// - 1 crossing + 1 internal return while 1 fails !refs_exist (deleted partner) and 1 fails trial.compile() -> 2 lost.
    #[test]
    fn an02_restore_archived_all_returned_zero_vs_partial_drop_not_masked_by_internal_seams() {
        let build_archived = || -> (GarmentTemplate, String) {
            let mut t = base_v2_template(vec![
                v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_rect("A2", DVec2::new(0.0, 0.30), 0.20, 0.20),
                v2_rect("B1", DVec2::new(0.35, 0.0), 0.20, 0.20),
                v2_rect("B2", DVec2::new(0.65, 0.0), 0.20, 0.20),
            ]);
            t.seams.push(plain_seam(
                "s_internal",
                edge_ref("A1", "edge_3", [0.0, 1.0], false),
                edge_ref("A2", "edge_1", [0.0, 1.0], false),
                false,
            ));
            t.seams.push(plain_seam(
                "s_c1",
                edge_ref("A1", "edge_1", [0.0, 1.0], false),
                edge_ref("B1", "edge_1", [0.0, 1.0], false),
                false,
            ));
            t.seams.push(plain_seam(
                "s_c2",
                edge_ref("A1", "edge_2", [0.0, 1.0], false),
                edge_ref("B1", "edge_4", [0.0, 1.0], false),
                false,
            ));
            t.seams.push(plain_seam(
                "s_c3",
                edge_ref("A2", "edge_2", [0.0, 1.0], false),
                edge_ref("B2", "edge_4", [0.0, 1.0], false),
                false,
            ));
            let arch = authoring::apply(
                &t,
                Command::ArchivePanels {
                    panels: vec!["A1".into(), "A2".into()],
                },
            )
            .unwrap();
            assert_eq!(arch.dropped_archived_seams, 0);
            let aid = arch.template.archive[0].id.clone();
            (arch.template, aid)
        };

        // Case 2A: All 3 crossing + 1 internal come back -> 0 lost, no notice.
        {
            let (arch, aid) = build_archived();
            let mut h = CpuHarness::new(arch);
            assert!(h.edit(Command::RestoreArchived { id: aid }));
            assert_eq!(h.project.template.seams.len(), 4);
            assert_eq!(
                h.status,
                "Edit applied · unchanged panels retained · ready to simulate"
            );
        }

        // Case 2B: Resize B1.edge_1 (allow_ease=false) -> 2 crossing + 1 internal return (+3 live), 1 dropped!
        {
            let (arch, aid) = build_archived();
            let mut h = CpuHarness::new(arch);
            assert!(h.edit(Command::SetLength {
                panel: "B1".into(),
                edge: "edge_1".into(),
                length_m: 0.30,
                moving: SegmentEnd::End,
            }));
            assert!(!h.status.contains("stored seam"));
            assert!(h.edit(Command::RestoreArchived { id: aid }));
            assert_eq!(h.project.template.seams.len(), 3);
            assert_eq!(
                h.status,
                format!(
                    "Edit applied · unchanged panels retained · ready to simulate · {SINGULAR_NOTICE}"
                )
            );
        }

        // Case 2C: Resize B1.edge_1 AND delete B2 -> 1 crossing + 1 internal return (+2 live), 2 dropped!
        {
            let (arch, aid) = build_archived();
            let mut h = CpuHarness::new(arch);
            assert!(h.edit(Command::SetLength {
                panel: "B1".into(),
                edge: "edge_1".into(),
                length_m: 0.30,
                moving: SegmentEnd::End,
            }));
            assert!(h.edit(Command::RemovePanel { panel: "B2".into() }));
            assert!(
                !h.status.contains("stored seam"),
                "RemovePanel keeps B2 reserved in archive until RestoreArchived"
            );
            assert!(h.edit(Command::RestoreArchived { id: aid }));
            assert_eq!(h.project.template.seams.len(), 2);
            assert_eq!(
                h.status,
                format!(
                    "Edit applied · unchanged panels retained · ready to simulate · {}",
                    plural_notice(2)
                )
            );
        }
    }

    /// AN03: All custom-status UI callers (CutAndSew, SlashSpread, ReplaceOutline, ConvertToHole,
    /// ConvertToInternalShape, CutAndExtend, UnfoldPiece, CleanUpPoints, OptimizeCurvePoints,
    /// MergeAlongSeam, SplitSegment, RunScript) and the 2-step ExtendLineEnds loop must append
    /// the archived-seam notice to their custom base status instead of clobbering it.
    #[test]
    fn an03_custom_status_ui_callers_append_notice_instead_of_clobbering_it() {
        // Verify helper formatting for 0, 1, and N >= 2 across custom base strings.
        assert_eq!(
            status_with_archived_notice("Cut in two and sewn along the cut", 0),
            "Cut in two and sewn along the cut"
        );
        assert_eq!(
            status_with_archived_notice("Cut in two and sewn along the cut", 1),
            format!("Cut in two and sewn along the cut · {SINGULAR_NOTICE}")
        );
        assert_eq!(
            status_with_archived_notice("Line prolonged to edge_1, with a new point there", 2),
            format!(
                "Line prolonged to edge_1, with a new point there · {}",
                plural_notice(2)
            )
        );

        // 1. CutAndExtend, CutAndSew, SlashSpread, Unfold on a real archived-seam fixture:
        let make_line_arch = || -> GarmentTemplate {
            let mut t = base_v2_template(vec![
                v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
            ]);
            t = authoring::apply(
                &t,
                Command::InternalLine {
                    panel: "B".into(),
                    points: vec![DVec2::new(0.10, 0.04), DVec2::new(0.10, 0.16)],
                    tangents: vec![DVec2::ZERO; 2],
                },
            )
            .unwrap()
            .template;
            t.seams.push(plain_seam(
                "s_edge",
                edge_ref("A1", "edge_1", [0.0, 1.0], false),
                edge_ref("B", "edge_1", [0.0, 1.0], false),
                false,
            ));
            authoring::apply(
                &t,
                Command::ArchivePanels {
                    panels: vec!["A1".into()],
                },
            )
            .unwrap()
            .template
        };

        for (cmd, custom_base) in [
            (
                Command::CutAndExtend {
                    panel: "B".into(),
                    line: "line_1".into(),
                    at_start: true,
                    edge: "edge_1".into(),
                    at_m: 0.10,
                },
                "Line prolonged to edge_1, with a new point there".to_owned(),
            ),
            (
                Command::CutAndSew {
                    panel: "B".into(),
                    line: "line_1".into(),
                },
                "Cut in two and sewn along the cut".to_owned(),
            ),
            (
                Command::SlashSpread {
                    panel: "B".into(),
                    line: "line_1".into(),
                    degrees: 15.0,
                    side: SpreadSide::Right,
                },
                "Wedge opened along the line".to_owned(),
            ),
            (
                Command::Unfold {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                },
                "Unfolded into the whole piece".to_owned(),
            ),
            (
                Command::SplitBoundary {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                    at_m: 0.10,
                },
                "Point added at the middle of the segment (100.0 mm from each end)".to_owned(),
            ),
        ] {
            let mut h = CpuHarness::new(make_line_arch());
            assert!(h.edit(cmd));
            assert_eq!(h.authoring.last_dropped_archived_seams, 1);
            let final_status =
                status_with_archived_notice(&custom_base, h.authoring.last_dropped_archived_seams);
            assert_eq!(final_status, format!("{custom_base} · {SINGULAR_NOTICE}"));
        }

        // 2. CleanUpPoints removing a collinear point on B.edge_1 -> "Removed 1 point · 1 stored seam..."
        {
            let mut t = base_v2_template(vec![
                v2_rect("A1", DVec2::new(0.0, 0.0), 0.10, 0.20),
                v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
            ]);
            t = authoring::apply(
                &t,
                Command::SplitBoundary {
                    panel: "B".into(),
                    edge: "edge_1".into(),
                    at_m: 0.10,
                },
            )
            .unwrap()
            .template;
            t.seams.push(plain_seam(
                "s_half",
                edge_ref("A1", "edge_1", [0.0, 1.0], false),
                edge_ref("B", "edge_1", [0.0, 1.0], false),
                false,
            ));
            t = authoring::apply(
                &t,
                Command::ArchivePanels {
                    panels: vec!["A1".into()],
                },
            )
            .unwrap()
            .template;
            let mut h = CpuHarness::new(t);
            assert!(h.edit(Command::CleanUpPoints {
                panels: vec!["B".into()],
                overlap_m: 0.002,
                straight_degrees: Some(5.0),
            }));
            assert_eq!(h.authoring.last_dropped_archived_seams, 1);
            let msg = status_with_archived_notice(
                format!("Removed {}", garment_display::counted(1, "point", "points")),
                h.authoring.last_dropped_archived_seams,
            );
            assert_eq!(msg, format!("Removed 1 point · {SINGULAR_NOTICE}"));
        }

        // 3. MergeAlongSeam: 1 archived seam on dissolved edge pruned + 1 archived seam on surviving edge remapped -> 1 dropped!
        {
            let mut tm = base_v2_template(vec![
                v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_rect("B1", DVec2::new(0.35, 0.0), 0.20, 0.20),
                v2_rect("B2", DVec2::new(0.60, 0.0), 0.20, 0.20),
            ]);
            tm.seams.push(SeamSpec {
                id: "s_merge".into(),
                a: edge_ref("B1", "edge_2", [0.0, 1.0], false),
                b: edge_ref("B2", "edge_4", [0.0, 1.0], false),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            tm.seams.push(plain_seam(
                "s_dissolved",
                edge_ref("A1", "edge_1", [0.0, 1.0], false),
                edge_ref("B2", "edge_4", [0.0, 1.0], false),
                false,
            ));
            tm.seams.push(plain_seam(
                "s_remap",
                edge_ref("A1", "edge_3", [0.0, 1.0], false),
                edge_ref("B2", "edge_3", [0.0, 1.0], false),
                false,
            ));
            tm = authoring::apply(
                &tm,
                Command::ArchivePanels {
                    panels: vec!["A1".into()],
                },
            )
            .unwrap()
            .template;
            let mut h = CpuHarness::new(tm);
            assert!(h.edit(Command::MergeAlongSeam {
                seam: "s_merge".into(),
            }));
            assert_eq!(
                h.authoring.last_dropped_archived_seams, 1,
                "remapped archived seam s_remap must not be counted as dropped"
            );
        }

        // 4. RunScript modifying only template.archive (reset_simulation == false!):
        {
            let arch = make_line_arch();
            let mut scripted = arch.clone();
            scripted.archive[0].seams.clear();
            let mut h = CpuHarness::new(arch);
            assert!(h.edit(Command::RunScript {
                template: Box::new(scripted),
            }));
            assert_eq!(h.authoring.last_dropped_archived_seams, 1);
            assert_eq!(
                h.status,
                format!("2D layout changed · 3D state preserved · {SINGULAR_NOTICE}"),
                "reset_simulation == false branch in EditorTransition::install must still append notice"
            );
        }

        // 5. Two-step ExtendLineEnds pattern ([true, false]): step 1 extends start (drops 1 archived seam),
        //    step 2 tries to extend end which already sits on edge_3 (returns Err) -> total dropped stays 1!
        {
            let mut t = base_v2_template(vec![
                v2_rect("A1", DVec2::new(0.0, 0.0), 0.16, 0.20),
                v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
            ]);
            t = authoring::apply(
                &t,
                Command::InternalLine {
                    panel: "B".into(),
                    points: vec![DVec2::new(0.10, 0.04), DVec2::new(0.10, 0.20)],
                    tangents: vec![DVec2::ZERO; 2],
                },
            )
            .unwrap()
            .template;
            t.seams.push(plain_seam(
                "s_line",
                edge_ref("A1", "edge_1", [0.0, 1.0], false),
                edge_ref("B", "line_1", [0.0, 1.0], false),
                false,
            ));
            t = authoring::apply(
                &t,
                Command::ArchivePanels {
                    panels: vec!["A1".into()],
                },
            )
            .unwrap()
            .template;
            let mut h = CpuHarness::new(t);
            let mut total_dropped = 0usize;
            let mut saved_ok_status = String::new();
            for at_start in [true, false] {
                if h.edit(Command::ExtendLine {
                    panel: "B".into(),
                    line: "line_1".into(),
                    at_start,
                }) {
                    total_dropped += h.authoring.last_dropped_archived_seams;
                    saved_ok_status = h.status.clone();
                }
            }
            assert_eq!(total_dropped, 1);
            assert!(saved_ok_status.ends_with(&format!(" · {SINGULAR_NOTICE}")));
        }
    }

    /// AN04: Undo and Redo traps:
    /// 1. ArchivePanels (2 seams) -> Undo (archive shrinks 2 -> 0!) -> Redo: 0 notice on all 3 steps.
    /// 2. Partner SplitBoundary dropping 2 stored seams -> Undo (restores 2 seams) -> Redo: Undo & Redo emit 0 false notice.
    /// 3. DeleteArchived (2 crossing + 1 internal seam) -> Undo -> Redo (archive shrinks 3 -> 0 with 0 live seams gained!): 0 notice on all 3 steps!
    /// 4. Multi-step undo_steps(false/true, 2): 0 false notice.
    #[test]
    fn an04_undo_and_redo_never_emit_false_dropped_seam_counts() {
        let mut t = base_v2_template(vec![
            v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
            v2_rect("A2", DVec2::new(0.0, 0.30), 0.20, 0.20),
            v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
        ]);
        t.seams.push(plain_seam(
            "s_int",
            edge_ref("A1", "edge_3", [0.0, 1.0], false),
            edge_ref("A2", "edge_1", [0.0, 1.0], false),
            false,
        ));
        t.seams.push(plain_seam(
            "s_c1",
            edge_ref("A1", "edge_1", [0.0, 1.0], false),
            edge_ref("B", "edge_1", [0.0, 1.0], false),
            false,
        ));
        t.seams.push(plain_seam(
            "s_c2",
            edge_ref("A2", "edge_3", [0.0, 1.0], false),
            edge_ref("B", "edge_1", [0.0, 1.0], false),
            false,
        ));

        let mut h = CpuHarness::new(t);

        // 1. ArchivePanels -> Undo -> Redo
        assert!(h.edit(Command::ArchivePanels {
            panels: vec!["A1".into(), "A2".into()],
        }));
        assert!(!h.status.contains("stored seam"));
        h.undo();
        assert!(
            h.project.template.archive.is_empty() && h.project.template.seams.len() == 3,
            "Undo of ArchivePanels restores live panels and seams"
        );
        assert!(
            !h.status.contains("stored seam"),
            "Undo of ArchivePanels must NEVER claim stored seams were removed: {}",
            h.status
        );
        h.redo();
        assert!(!h.status.contains("stored seam"));

        // 2. Partner SplitBoundary dropping 2 stored seams -> Undo -> Redo
        assert!(h.edit(Command::SplitBoundary {
            panel: "B".into(),
            edge: "edge_1".into(),
            at_m: 0.10,
        }));
        assert!(h.status.ends_with(&format!(" · {}", plural_notice(2))));
        h.undo();
        assert_eq!(h.project.template.archive[0].seams.len(), 2);
        assert!(
            !h.status.contains("stored seam"),
            "Undo of seam-dropping edit must not report a seam loss: {}",
            h.status
        );
        h.redo();
        assert_eq!(h.project.template.archive[0].seams.len(), 0);
        assert!(
            !h.status.contains("stored seam"),
            "Redo via History::restore_steps_checked must have dropped_archived_seams == 0: {}",
            h.status
        );
        h.undo();
        assert_eq!(h.project.template.archive[0].seams.len(), 2);

        // 3. DeleteArchived (holding 2 crossing + 1 internal seam) -> Undo -> Redo
        let aid = h.project.template.archive[0].id.clone();
        assert!(h.edit(Command::DeleteArchived { id: aid }));
        assert!(
            !h.status.contains("stored seam"),
            "explicit DeleteArchived must report 0 lost seams: {}",
            h.status
        );
        h.undo();
        assert_eq!(h.project.template.archive[0].seams.len(), 2);
        assert!(!h.status.contains("stored seam"));
        h.redo();
        assert!(h.project.template.archive.is_empty());
        assert!(
            !h.status.contains("stored seam"),
            "Redo of DeleteArchived must NEVER falsely report dropped archived seams: {}",
            h.status
        );

        // 4. Multi-step undo_steps(false, 2) and undo_steps(true, 2)
        h.transition().undo_steps(false, 2);
        assert!(!h.status.contains("stored seam"));
        h.transition().undo_steps(true, 2);
        assert!(!h.status.contains("stored seam"));
    }

    /// AN05: Multi-command edit_sequence accumulation & failure atomicity:
    /// - [drop 1, drop 2] -> 3 total.
    /// - [drop 2, BoardTransform(0)] -> 2 total (last step's 0 never overwrites).
    /// - [ArchivePanels(2 seams from empty archive), SplitBoundary(drop 1)] -> 1 total (defeats net before/after archive diff!).
    /// - Failed single edit, failed step 2 in edit_sequence, and pins_ui::validate rejection -> error status only, 0 notice.
    #[test]
    fn an05_edit_sequence_sums_counts_across_steps_and_failed_edits_emit_zero_notice() {
        let mut t = base_v2_template(vec![
            v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
            v2_rect("A2", DVec2::new(0.0, 0.30), 0.20, 0.20),
            v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
        ]);
        t.seams.push(plain_seam(
            "s_e1",
            edge_ref("A1", "edge_1", [0.0, 1.0], false),
            edge_ref("B", "edge_1", [0.0, 1.0], false),
            false,
        ));
        t.seams.push(plain_seam(
            "s_e3_a",
            edge_ref("A1", "edge_3", [0.0, 1.0], false),
            edge_ref("B", "edge_3", [0.0, 1.0], false),
            false,
        ));
        t.seams.push(plain_seam(
            "s_e3_b",
            edge_ref("A2", "edge_3", [0.0, 1.0], false),
            edge_ref("B", "edge_3", [0.0, 1.0], false),
            false,
        ));

        // 1. [ArchivePanels([A1, A2]), SplitBoundary(B.edge_1)] starting from empty archive -> 1 lost!
        {
            let mut h = CpuHarness::new(t.clone());
            assert!(h.edit_sequence(
                vec![
                    Command::ArchivePanels {
                        panels: vec!["A1".into(), "A2".into()],
                    },
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                ],
                &[],
                "Archive then split",
            ));
            assert_eq!(h.project.template.archive[0].seams.len(), 2);
            assert!(
                h.status.ends_with(&format!(" · {SINGULAR_NOTICE}")),
                "step 1 archived 3 seams and step 2 dropped 1: must report 1, got: {}",
                h.status
            );
        }

        // 2. [SplitBoundary(drops 1), SplitBoundary(drops 2), BoardTransform(drops 0)] -> 3 total!
        let arch = authoring::apply(
            &t,
            Command::ArchivePanels {
                panels: vec!["A1".into(), "A2".into()],
            },
        )
        .unwrap()
        .template;
        {
            let mut h = CpuHarness::new(arch.clone());
            assert!(h.edit_sequence(
                vec![
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_3".into(),
                        at_m: 0.10,
                    },
                    Command::BoardTransform {
                        panel: "B".into(),
                        origin: DVec2::new(0.50, 0.10),
                        rotation_degrees: 15.0,
                    },
                ],
                &[],
                "Compound split and layout",
            ));
            assert!(
                h.status.ends_with(&format!(" · {}", plural_notice(3))),
                "trailing BoardTransform(0) must neither clear reset_simulation nor overwrite 1+2=3 count: {}",
                h.status
            );
        }

        // 3. Failed step 2 in edit_sequence after step 1 dropped 1 seam -> atomic rollback, error status only!
        {
            let mut h = CpuHarness::new(arch.clone());
            assert!(!h.edit_sequence(
                vec![
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "edge_1".into(),
                        at_m: 0.10,
                    },
                    Command::SplitBoundary {
                        panel: "B".into(),
                        edge: "nonexistent_edge".into(),
                        at_m: 0.10,
                    },
                ],
                &[],
                "Failing compound edit",
            ));
            assert_eq!(
                h.project.template.archive[0].seams.len(),
                3,
                "failed edit_sequence must leave template.archive untouched"
            );
            assert!(!h.status.contains("stored seam"));
            assert!(h.status.contains("Boundary not found"));
        }

        // 4. pins_ui::validate rejection in install_named when authoring::apply succeeded with dropped == 1:
        {
            // Avatar triangle pierces panel B at (0.45, 1.10, 0.35), and B carries an authored pin_target so pins_ui::validate runs!
            let piercing_obj = "v 0.45 0.90 0.00\nv 0.45 1.30 0.00\nv 0.45 1.10 0.70\nf 1 2 3\n";
            let mut pinned = arch;
            let b_world = pinned.panels[0]
                .placement
                .transform(DVec3::new(0.0, 0.0, 0.0));
            pinned.pin_targets.push(MaterialPinTarget {
                panel: "B".into(),
                uv: DVec2::new(0.0, 0.0),
                world: b_world,
            });
            let mut h = CpuHarness::with_avatar_obj(pinned, piercing_obj);
            assert!(!h.edit(Command::SplitBoundary {
                panel: "B".into(),
                edge: "edge_1".into(),
                at_m: 0.10,
            }));
            assert_eq!(
                h.project.template.archive[0].seams.len(),
                3,
                "rejected pin validation must leave archived seams intact"
            );
            assert!(
                !h.status.contains("stored seam"),
                "rejected pin validation must show OGC error only, got: {}",
                h.status
            );
        }
    }

    /// AN06: Localization & singular/plural check across EVERY language in Language::ALL
    /// (English, Spanish, Simplified Chinese, Brazilian Portuguese), verifying compound i18n::status rendering,
    /// count interpolation, workspace font glyph coverage, and fc_i18n_tools.py --strict-complete.
    #[test]
    fn an06_localization_singular_plural_compound_status_and_strict_complete_check() {
        assert_eq!(
            Language::ALL,
            [
                Language::English,
                Language::Spanish,
                Language::Chinese,
                Language::Portuguese
            ],
            "update this test if a new Language variant is added"
        );

        let bases = [
            "Edit applied · edited pieces keep their 3D shape · ready to simulate",
            "Edit applied · the edited piece starts flat again: keeping its 3D shape would start inside the avatar or itself",
            "Edit applied · unchanged panels retained · ready to simulate",
            "2D layout changed · 3D state preserved",
            "Cut in two and sewn along the cut",
            "Line prolonged to edge_1, with a new point there",
            "Removed 2 points",
        ];

        let ctx = egui::Context::default();
        workspace::style(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        let font = egui::FontId::proportional(13.0);

        for base in bases {
            // 0 dropped -> exact base localization, zero notice suffix.
            let s0 = status_with_archived_notice(base, 0);
            assert_eq!(s0, base);
            for lang in Language::ALL {
                let tx0 = i18n::status(lang, &s0);
                assert!(!tx0.contains("stored seam"));
            }

            // 1 dropped (singular) & 2, 12 dropped (plural) across all 3 languages:
            for count in [1usize, 2, 12] {
                let compound = status_with_archived_notice(base, count);
                let en = i18n::status(Language::English, &compound);
                if count == 1 {
                    assert_eq!(en, format!("{base} · {SINGULAR_NOTICE}"));
                    assert!(!en.contains("stored seams"));
                } else {
                    assert_eq!(en, format!("{base} · {}", plural_notice(count)));
                }

                for lang in [Language::Spanish, Language::Chinese, Language::Portuguese] {
                    let tx_base = i18n::status(lang, base);
                    let tx = i18n::status(lang, &compound);
                    assert_ne!(tx.as_ref(), compound, "{lang:?} fell back to English: {tx}");
                    assert!(
                        tx.starts_with(&format!("{tx_base} · ")),
                        "{lang:?} must translate base prefix before ' · ': base={tx_base:?}, full={tx:?}"
                    );
                    let notice_part = tx.strip_prefix(&format!("{tx_base} · ")).unwrap();
                    for forbidden in [
                        "stored seam",
                        "archived pieces",
                        "was removed",
                        "were removed",
                        "{}",
                    ] {
                        assert!(
                            !notice_part.contains(forbidden),
                            "{lang:?} leaked untranslated/raw token {forbidden:?} in {notice_part:?}"
                        );
                    }
                    let count_str = count.to_string();
                    assert!(
                        notice_part.contains(&count_str),
                        "{lang:?} missing count {count_str} in {notice_part:?}"
                    );
                    if matches!(lang, Language::Spanish | Language::Portuguese) {
                        if count == 1 {
                            assert!(
                                notice_part.contains("costura")
                                    && !notice_part.contains("costuras"),
                                "{lang:?} singular must use 'costura', got: {notice_part:?}"
                            );
                        } else {
                            assert!(
                                notice_part.contains("costuras"),
                                "{lang:?} plural must use 'costuras', got: {notice_part:?}"
                            );
                        }
                    }
                    if lang == Language::Chinese {
                        assert!(
                            notice_part
                                .chars()
                                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                            "Chinese notice must contain CJK characters: {notice_part:?}"
                        );
                        if workspace::has_chinese_font() {
                            assert!(
                                ctx.fonts_mut(|f| f.has_glyphs(&font, tx.as_ref())),
                                "missing font glyph in Chinese status: {tx:?}"
                            );
                        }
                    }
                }
            }
        }

        // Strict completeness gate via fc_i18n_tools.py --strict-complete:
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let check = std::process::Command::new("python3")
            .args([
                "-I",
                "scripts/zh_cn/fc_i18n_tools.py",
                "check",
                ".",
                "scripts/zh_cn/zh",
                "--strict-complete",
            ])
            .current_dir(repo)
            .output()
            .expect("python3 must run fc_i18n_tools.py");
        let stdout = String::from_utf8_lossy(&check.stdout);
        let stderr = String::from_utf8_lossy(&check.stderr);
        assert!(
            check.status.success(),
            "fc_i18n_tools.py --strict-complete failed:\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert!(
            stdout.contains("0 new entries falling back to English"),
            "unexpected English fallback in strict i18n check: {stdout}"
        );
    }

    /// AN07: 2D board, 3D shared-edge selection, and keyboard/menu/context-menu Delete paths
    /// (RemoveLine, RemovePoint, RemoveSeam, RemovePanels -> RestoreArchived, blocked delete, and 3D StyleLine).
    #[test]
    fn an07_2d_board_3d_shared_edge_and_keyboard_delete_entry_paths() {
        let mut t = base_v2_template(vec![
            v2_rect("A1", DVec2::new(0.0, 0.0), 0.12, 0.20),
            v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
            v2_rect("C", DVec2::new(0.65, 0.0), 0.20, 0.20),
        ]);
        t = authoring::apply(
            &t,
            Command::SplitBoundary {
                panel: "B".into(),
                edge: "edge_1".into(),
                at_m: 0.10,
            },
        )
        .unwrap()
        .template;
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "B".into(),
                points: vec![DVec2::new(0.04, 0.10), DVec2::new(0.16, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        t.seams.push(plain_seam(
            "s_arch_line",
            edge_ref("A1", "edge_1", [0.0, 1.0], false),
            edge_ref("B", "line_1", [0.0, 1.0], false),
            false,
        ));
        t.seams.push(plain_seam(
            "s_arch_point",
            edge_ref("A1", "edge_3", [0.0, 1.0], false),
            edge_ref("B", "edge_1", [0.0, 1.0], true),
            true,
        ));
        t.seams.push(plain_seam(
            "s_arch_c",
            edge_ref("A1", "edge_2", [0.0, 1.0], false),
            edge_ref("C", "edge_4", [0.0, 1.0], false),
            false,
        ));
        t.seams.push(plain_seam(
            "s_live_bc",
            edge_ref("B", "edge_2", [0.0, 1.0], false),
            edge_ref("C", "edge_2", [0.0, 1.0], false),
            false,
        ));
        t = authoring::apply(
            &t,
            Command::ArchivePanels {
                panels: vec!["A1".into()],
            },
        )
        .unwrap()
        .template;

        let mut h = CpuHarness::new(t);

        let run_resolved_delete =
            |h: &mut CpuHarness, res: DeleteResolution| -> Result<(), String> {
                let cmd = match res {
                    DeleteResolution::Command(c) => *c,
                    DeleteResolution::Blocked(reason) => {
                        h.status = reason.clone();
                        return Err(reason);
                    }
                    DeleteResolution::Nothing => {
                        h.status = "Nothing to delete".into();
                        return Err(h.status.clone());
                    }
                };
                let mut remove_seam = |h: &mut CpuHarness, seam: String| {
                    let ok = h.edit(Command::RemoveSeam { seam });
                    if ok {
                        h.status = status_with_archived_notice(
                            "Seam deleted · cloth state preserved · Ctrl+Z to undo",
                            h.authoring.last_dropped_archived_seams,
                        );
                    }
                    ok
                };
                let mut apply_other = |h: &mut CpuHarness, c: Command| h.edit(c);
                run_delete_command(
                    cmd,
                    h,
                    &mut remove_seam,
                    &mut apply_other,
                    |h| &mut h.authoring,
                    |h| &h.status,
                )
            };

        // 1. Blocked delete on unsewn outer edge (2D/3D shared authoring.edge): refusal only, 0 notice.
        h.authoring.tool = Tool::Edit;
        h.authoring.edge = Some(edge_ref("B", "edge_3", [0.0, 1.0], false));
        let blocked = resolve_delete_for(
            &h.project.template,
            &h.authoring,
            true,
            true,
            Language::English,
        );
        assert!(run_resolved_delete(&mut h, blocked).is_err());
        assert!(!h.status.contains("stored seam"));

        // 2. Delete unsewn internal line B.line_1 -> drops s_arch_line (1 notice).
        h.authoring.edge = Some(edge_ref("B", "line_1", [0.0, 1.0], false));
        let del_line = resolve_delete_for(
            &h.project.template,
            &h.authoring,
            true,
            true,
            Language::English,
        );
        run_resolved_delete(&mut h, del_line).unwrap();
        assert!(h.status.ends_with(&format!(" · {SINGULAR_NOTICE}")));

        // 3. Delete live seam s_live_bc -> 0 archived seams dropped, zero notice.
        h.authoring.edge = Some(edge_ref("B", "edge_2", [0.0, 1.0], false));
        let del_seam =
            resolve_menu_delete_for(&h.project.template, &h.authoring, Language::English);
        run_resolved_delete(&mut h, del_seam).unwrap();
        assert!(!h.status.contains("stored seam"));

        // 4. Delete collinear point 1 on B (merges edge_1 + edge_1_2) -> drops s_arch_point (1 notice).
        h.authoring.edge = None;
        h.authoring.selection.seam = None;
        h.authoring.anchor = Some(("B".into(), 1));
        let del_pt = resolve_delete_for(
            &h.project.template,
            &h.authoring,
            true,
            true,
            Language::English,
        );
        run_resolved_delete(&mut h, del_pt).unwrap();
        assert!(h.status.ends_with(&format!(" · {SINGULAR_NOTICE}")));

        // 5. 3D StyleLine bend on C.edge_4 keeps boundary identity -> 0 dropped at edit time.
        assert!(h.edit(Command::StyleLine {
            moves: vec![],
            bends: vec![("C".into(), "edge_4".into(), DVec2::new(-0.01, 0.0))],
            scales: vec![],
        }));
        assert!(!h.status.contains("stored seam"));

        // 6. Delete board partner C via selection -> 0 dropped at delete time, then 1 dropped on RestoreArchived!
        h.authoring.focus_body_drag();
        h.authoring.selected = Some("C".into());
        h.authoring.selection.panels.clear();
        h.authoring.selection.panels.insert("C".into());
        let del_panel =
            resolve_menu_delete_for(&h.project.template, &h.authoring, Language::English);
        run_resolved_delete(&mut h, del_panel).unwrap();
        assert!(!h.status.contains("stored seam"));

        let aid = h.project.template.archive[0].id.clone();
        assert!(h.edit(Command::RestoreArchived { id: aid }));
        assert!(h.status.ends_with(&format!(" · {SINGULAR_NOTICE}")));
    }

    /// M3: `ExtendLineEnds` two-step execution keeps `status` consistent with `authoring.error`
    /// when the second end fails after the first end committed (preserving the archived-seam
    /// notice suffix when `dropped > 0`), while preserving existing behavior for all-ok and
    /// first-end-fails cases.
    #[test]
    fn m3_extend_line_ends_keeps_second_end_error_consistent_with_status_and_archived_notice() {
        let make_template_with_line = |p0: DVec2, p1: DVec2, archived_seams: usize| {
            let mut t = base_v2_template(vec![
                v2_rect("A1", DVec2::new(0.0, 0.0), 0.20, 0.20),
                v2_rect("A2", DVec2::new(0.0, 0.30), 0.20, 0.20),
                v2_rect("B", DVec2::new(0.35, 0.0), 0.20, 0.20),
            ]);
            t = authoring::apply(
                &t,
                Command::InternalLine {
                    panel: "B".into(),
                    points: vec![p0, p1],
                    tangents: vec![DVec2::ZERO; 2],
                },
            )
            .unwrap()
            .template;
            if archived_seams >= 1 {
                t.seams.push(plain_seam(
                    "s_arch_line_1",
                    edge_ref("A1", "edge_1", [0.0, 1.0], false),
                    edge_ref("B", "line_1", [0.0, 1.0], false),
                    true,
                ));
            }
            if archived_seams >= 2 {
                t.seams.push(plain_seam(
                    "s_arch_line_2",
                    edge_ref("A2", "edge_1", [0.0, 1.0], false),
                    edge_ref("B", "line_1", [0.0, 1.0], false),
                    true,
                ));
            }
            authoring::apply(
                &t,
                Command::ArchivePanels {
                    panels: vec!["A1".into(), "A2".into()],
                },
            )
            .unwrap()
            .template
        };

        let run = |h: &mut CpuHarness| {
            run_extend_line_ends(
                h,
                "B",
                "line_1",
                |h, cmd| h.edit(cmd),
                |h| &mut h.authoring,
                |h| &mut h.status,
            )
        };

        // 1. First end succeeds (0 dropped), second end already on outline (fails):
        //    authoring.error == Some(err) AND status == err (failure stays visible; no success msg).
        let mut h0 = CpuHarness::new(make_template_with_line(
            DVec2::new(0.05, 0.10),
            DVec2::new(0.20, 0.10),
            0,
        ));
        assert!(run(&mut h0).is_ok());
        let err0 = h0
            .authoring
            .error
            .clone()
            .expect("second end failure must populate authoring.error");
        assert_eq!(err0, "This end already reaches the outline");
        assert_eq!(
            h0.status, err0,
            "status must keep the second end's error instead of overwriting with first end's success"
        );
        assert_eq!(h0.authoring.last_dropped_archived_seams, 0);

        // 2. First end succeeds (N = 1 and N = 2 dropped archived seams), second end fails:
        //    authoring.error == Some(err) AND status == status_with_archived_notice(err, N).
        for n in [1usize, 2usize] {
            let mut hn = CpuHarness::new(make_template_with_line(
                DVec2::new(0.05, 0.10),
                DVec2::new(0.20, 0.10),
                n,
            ));
            assert!(run(&mut hn).is_ok());
            let err = hn
                .authoring
                .error
                .clone()
                .expect("second end failure must populate authoring.error");
            assert_eq!(err, "This end already reaches the outline");
            let expected = status_with_archived_notice(&err, n);
            assert_eq!(hn.status, expected);
            assert_eq!(hn.authoring.last_dropped_archived_seams, n);

            // Verify i18n::status preserves error prefix and translates archived-seam suffix in EN/ES/ZH.
            assert_eq!(i18n::status(Language::English, &hn.status), expected);
            let es = i18n::status(Language::Spanish, &hn.status);
            let zh = i18n::status(Language::Chinese, &hn.status);
            assert!(
                es.starts_with(&format!("{err} · ")) && !es.contains("stored seam"),
                "ES did not translate archived-seam suffix on failure status: {es}"
            );
            assert!(
                zh.starts_with(&format!("{err} · "))
                    && !zh.contains("stored seam")
                    && zh.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "ZH did not translate archived-seam suffix on failure status: {zh}"
            );

            // Also verify a localized authoring error + archived-seam suffix translates BOTH parts in EN/ES/ZH.
            let localized_err = "Select an internal line first";
            let compound = status_with_archived_notice(localized_err, n);
            assert_eq!(i18n::status(Language::English, &compound), compound);
            let es_both = i18n::status(Language::Spanish, &compound);
            let zh_both = i18n::status(Language::Chinese, &compound);
            assert!(
                !es_both.contains(localized_err) && !es_both.contains("stored seam"),
                "ES must translate both error and notice suffix: {es_both}"
            );
            assert!(
                !zh_both.contains(localized_err)
                    && !zh_both.contains("stored seam")
                    && zh_both.contains(" · "),
                "ZH must translate both error and notice suffix: {zh_both}"
            );
        }

        // 3. Both ends succeed (0 and 1 dropped archived seam): error cleared, success + notice preserved.
        const EXPECTED_OK_STATUS: &str =
            "Edit applied · unchanged panels retained · ready to simulate";
        for n in [0usize, 1usize] {
            let mut h_both = CpuHarness::new(make_template_with_line(
                DVec2::new(0.05, 0.10),
                DVec2::new(0.15, 0.10),
                n,
            ));
            assert!(run(&mut h_both).is_ok());
            assert_eq!(h_both.authoring.error, None);
            assert_eq!(h_both.authoring.last_dropped_archived_seams, n);
            assert_eq!(
                h_both.status,
                status_with_archived_notice(EXPECTED_OK_STATUS, n)
            );
        }

        // 4. First end fails (already on left outline), second end succeeds (1 dropped): error cleared, notice kept.
        let mut h_first_fail = CpuHarness::new(make_template_with_line(
            DVec2::new(0.00, 0.10),
            DVec2::new(0.15, 0.10),
            1,
        ));
        assert!(run(&mut h_first_fail).is_ok());
        assert_eq!(h_first_fail.authoring.error, None);
        assert_eq!(h_first_fail.authoring.last_dropped_archived_seams, 1);
        assert_eq!(
            h_first_fail.status,
            status_with_archived_notice(EXPECTED_OK_STATUS, 1)
        );

        // 5. Both ends fail (both already on outline): returns Err, error & status match, 0 dropped.
        let mut h_both_fail = CpuHarness::new(make_template_with_line(
            DVec2::new(0.00, 0.10),
            DVec2::new(0.20, 0.10),
            1,
        ));
        let err_both = run(&mut h_both_fail).expect_err("both ends already on outline must fail");
        assert_eq!(err_both, "This end already reaches the outline");
        assert_eq!(
            h_both_fail.authoring.error.as_deref(),
            Some(err_both.as_str())
        );
        assert_eq!(h_both_fail.status, err_both);
        assert_eq!(h_both_fail.authoring.last_dropped_archived_seams, 0);
    }
}
