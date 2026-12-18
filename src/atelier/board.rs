//! One metric drafting board. Layout is presentation; rest contours remain local.
#[path = "seam_walk.rs"]
pub(super) mod seam_walk;
use super::{
    authoring_ui::{Tool, segment_distance},
    *,
};
use fashioncraft::{
    authoring::{self, Command},
    garment::{
        polygon::PolygonPattern,
        seam::{BoundaryRef, Side},
        template::Panel,
    },
};
use glam::DVec2;

/// Board magnet step used when no preference has been applied, in millimetres.
pub(super) const DEFAULT_SNAP_MM: f64 = 10.;
/// Magnet step limits in millimetres; mirrors the preference range so a
/// hand-edited value cannot reach the material coordinates as a NaN.
const SNAP_MM_MIN: f64 = 0.1;
const SNAP_MM_MAX: f64 = 100.;
/// Board zoom limits in pixels per metre.
const MIN_SCALE: f32 = 40.;
const MAX_SCALE: f32 = 2400.;
/// Rotation applied by one view-rotation step, in degrees.
pub(super) const ROTATE_STEP_DEGREES: f64 = 15.;
/// Screen-pixel capture radii for snapping. The radius is a property of the
/// pointing device, so keeping it in pixels makes the magnet feel identical at
/// every zoom; the captured coordinate itself is material and exact.
pub(super) const SNAP_POINT_PX: f32 = 10.;
pub(super) const SNAP_EDGE_PX: f32 = 8.;
/// Smart guides are drawn in magenta, apart from guidelines and selection.
pub(super) const SMART_GUIDE_COLOR: Color32 = Color32::from_rgb(0xD0, 0x2E, 0x8C);
/// Smart-guide reach: how far, in screen points, a coordinate is pulled into line.
pub(super) const ALIGN_PX: f32 = 6.;

/// Smart guide for one point: the nearest candidate x and/or y within `reach` of the pointer
/// (measured on screen with `distance_px`), lining the point up with those candidates.
pub(super) fn align_snap(
    raw: DVec2,
    candidates: &[DVec2],
    distance_px: impl Fn(DVec2) -> f32,
    reach: f32,
) -> Option<Snap> {
    let nearest = |project: &dyn Fn(DVec2) -> DVec2| {
        candidates
            .iter()
            .map(|c| (distance_px(project(*c)), *c))
            .filter(|(d, _)| *d <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, c)| c)
    };
    let by_x = nearest(&|c| DVec2::new(c.x, raw.y));
    let by_y = nearest(&|c| DVec2::new(raw.x, c.y));
    if by_x.is_none() && by_y.is_none() {
        return None;
    }
    let point = DVec2::new(by_x.map_or(raw.x, |c| c.x), by_y.map_or(raw.y, |c| c.y));
    let mut snap = Snap::new(point, SnapKind::Align);
    snap.align_from = [by_x, by_y];
    Some(snap)
}

/// Smart guide for a dragged group of points: the x and y corrections (each only when some
/// moving point comes within `reach` of a target's coordinate) and the alignment segments to
/// draw, from each aligned target to the moving point it lines up with.
pub(super) fn smart_offset(
    moving: &[DVec2],
    targets: &[DVec2],
    reach: f64,
) -> (DVec2, Vec<[DVec2; 2]>) {
    let best = |axis: usize| {
        moving
            .iter()
            .flat_map(|m| targets.iter().map(move |t| (t[axis] - m[axis], *m, *t)))
            .filter(|(d, _, _)| d.abs() <= reach)
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    };
    let (bx, by) = (best(0), best(1));
    let shift = DVec2::new(bx.map_or(0., |b| b.0), by.map_or(0., |b| b.0));
    let lines = [bx, by]
        .into_iter()
        .flatten()
        .map(|(_, m, t)| [t, m + shift])
        .collect();
    (shift, lines)
}
/// Arrow-key nudge steps, in millimetres. Shift selects the coarse step.
pub(super) const NUDGE_MM: f64 = 1.;
pub(super) const NUDGE_COARSE_MM: f64 = 10.;
/// Angle increment of the Shift angle lock, in degrees.
pub(super) const ANGLE_STEP_DEGREES: f64 = 15.;
/// Above this difference the true sampled length and the chord are both shown.
const CHORD_DISPLAY_MM: f64 = 0.2;

/// What the pointer captured, named on canvas before the click.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SnapKind {
    /// No snap: the raw pointer position, or snapping suspended by a modifier.
    Free,
    /// An existing contour point.
    Point,
    /// The midpoint of a straight segment.
    Midpoint,
    /// The perpendicular foot on a nearby segment.
    OnEdge,
    /// Locked to an angle increment from the reference point.
    Angle,
    /// The drafting grid.
    Grid,
    /// A 2D guideline, or the crossing of two.
    Guide,
    /// Lined up horizontally and/or vertically with another point (smart guide).
    Align,
}

/// A resolved snap: where a click will land, and why.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Snap {
    pub point: DVec2,
    pub kind: SnapKind,
    /// Material arclength from the segment start, for [`SnapKind::OnEdge`].
    pub along_m: f64,
    /// Locked angle in degrees, for [`SnapKind::Angle`].
    pub angle_degrees: f64,
    /// True when the suspend modifier is held.
    pub suspended: bool,
    /// For [`SnapKind::Align`]: the points whose x and y the snap lines up with.
    pub align_from: [Option<DVec2>; 2],
}
impl Snap {
    fn new(point: DVec2, kind: SnapKind) -> Self {
        Self {
            point,
            kind,
            along_m: 0.,
            angle_degrees: 0.,
            suspended: false,
            align_from: [None, None],
        }
    }
    /// The label shown beside the cursor, before the click.
    pub(super) fn label(&self, grid_mm: f64) -> String {
        match self.kind {
            SnapKind::Free if self.suspended => i18n::tr_ui("Free · snap off").into(),
            SnapKind::Free => i18n::tr_ui("Free").into(),
            SnapKind::Point => i18n::tr_ui("Point").into(),
            SnapKind::Midpoint => i18n::tr_ui("Midpoint").into(),
            SnapKind::OnEdge => i18n::trf!("On edge · {:.1} mm", self.along_m * 1000.),
            SnapKind::Angle => i18n::trf!("Angle {:.1}°", self.angle_degrees),
            SnapKind::Grid => i18n::trf!("Grid {:.1} mm", grid_mm),
            SnapKind::Guide => i18n::tr_ui("Guide").into(),
            SnapKind::Align => i18n::tr_ui("Aligned").into(),
        }
    }
}

/// Candidate geometry the pointer can snap to, in material metres.
#[derive(Default)]
pub(super) struct SnapGeometry {
    pub points: Vec<DVec2>,
    /// Straight segments as `[start, end]`.
    pub segments: Vec<[DVec2; 2]>,
    /// Guidelines: the axis and the board coordinate of each line.
    pub guides: Vec<(fashioncraft::fitting::GuideAxis, f64)>,
}

/// The boundary under the pointer, where a new point would be inserted.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct InsertHint {
    pub panel: String,
    pub edge: String,
    /// Material position of the insertion point, in board coordinates.
    pub point: DVec2,
    /// Material position of the clickable `+` badge. It sits just outside the
    /// boundary so that clicking the boundary itself still selects it.
    pub badge: DVec2,
    /// Material arclength from the boundary's first endpoint, in metres.
    pub at_m: f64,
}

/// Summed length of an open polyline, in metres.
pub(super) fn polyline_length(points: &[DVec2]) -> f64 {
    points
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum()
}
/// Perimeter of a closed contour through these points, in metres.
pub(super) fn closed_perimeter(points: &[DVec2]) -> f64 {
    match points.len() {
        0 | 1 => 0.,
        _ => polyline_length(points) + points[points.len() - 1].distance(points[0]),
    }
}
/// Interior angle at `corner` between the rays to `a` and `b`, in degrees.
pub(super) fn corner_angle(a: DVec2, corner: DVec2, b: DVec2) -> Option<f64> {
    let (u, v) = (a - corner, b - corner);
    if u.length_squared() < 1e-18 || v.length_squared() < 1e-18 {
        return None;
    }
    Some(u.angle_to(v).to_degrees().abs())
}

pub(super) struct FreehandDraft {
    pub enabled: bool,
    pub samples: Vec<DVec2>,
    drawing: bool,
    tolerance_mm: f64,
    preview: Option<PolygonPattern>,
    error: Option<String>,
    overflow: bool,
}
impl Default for FreehandDraft {
    fn default() -> Self {
        Self {
            enabled: false,
            samples: vec![],
            drawing: false,
            tolerance_mm: 1.,
            preview: None,
            error: None,
            overflow: false,
        }
    }
}
impl FreehandDraft {
    fn push(&mut self, point: DVec2) {
        if self.error.is_some() || self.samples.last() == Some(&point) {
            return;
        }
        if self.samples.len() == fashioncraft::garment::freehand::MAX_INPUT_SAMPLES {
            self.overflow = true;
            self.error = Some("Stroke exceeds 4096 samples. Draw a shorter outline.".into());
            self.preview = None;
        } else {
            self.samples.push(point);
        }
    }
}

pub(super) struct Board {
    pub freehand: FreehandDraft,
    pub center: DVec2,
    pub scale: f32,
    pub fitted: bool,
    pub snap: bool,
    /// Smart guides: line points and dragged pieces up with the points around them.
    pub smart_guides: bool,
    /// Snap to the pattern itself: its points, segment midpoints and lines.
    pub snap_pattern: bool,
    /// Alignment lines to draw while a piece drag is lined up by a smart guide.
    pub smart_lines: Vec<[DVec2; 2]>,
    /// Magnet step in millimetres. The settings preference drives this value;
    /// [`Board::snap_grid_mm`] clamps it, so a hand-edited value cannot poison
    /// the material coordinates.
    pub snap_mm: f64,
    /// View-only rotation of the whole board, in radians. Presentation only: it
    /// transforms the window, never rest geometry, grain, masses or caches.
    pub view_rotation: f64,
    /// Active-panel contour points, mirrored in the cross-panel selection. Indices into
    /// `PolygonPattern::points`; never mesh vertex indices.
    pub selection: Vec<usize>,
    /// Owner of the active point indices; other owners live in point_groups.
    pub selection_panel: Option<String>,
    /// Additional panels in the transient contour selection. Never mesh IDs.
    pub point_groups: std::collections::BTreeMap<String, Vec<usize>>,
    pub group_shapes: std::collections::BTreeMap<String, PolygonPattern>,
    /// Snap resolved for the current pointer position, shown before the click.
    pub hover_snap: Option<Snap>,
    /// Boundary under the pointer, offered as an insert-point target.
    pub insert_hint: Option<InsertHint>,
    drag: Option<Drag>,
    pub shape: Option<(String, PolygonPattern)>,
    pub layout: Option<(String, DVec2)>,
    pub rotation: Option<(String, f64)>,
    pub group_layout: Vec<(String, DVec2)>,
    /// Background texture, board capture and the canvas rect of the last frame.
    pub media: super::board_media::BoardMedia,
    /// Guide drag, selected guide and the offset form.
    pub guides_ui: super::board_guides::GuidesUi,
    /// The avatar's bust, waist and hip heights, measured once per avatar.
    pub body_levels: BodyLevels,
    /// Per-panel Schmitt-trigger zoom latch for 2D seam chips and length badges (`195 / 310 px`).
    pub badge_zoom_latch: std::collections::HashMap<String, bool>,
}

/// The avatar's bust, waist and hip heights (metres) the board names over the silhouette,
/// measured once per avatar file and surface: none when its joints are unknown or posed.
#[derive(Default)]
pub(super) struct BodyLevels {
    key: Option<(std::path::PathBuf, usize)>,
    heights: Option<[f64; 3]>,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            freehand: FreehandDraft::default(),
            center: DVec2::ZERO,
            scale: 300.,
            fitted: false,
            snap: true,
            smart_guides: true,
            snap_pattern: true,
            smart_lines: Vec::new(),
            snap_mm: DEFAULT_SNAP_MM,
            view_rotation: 0.,
            selection: Vec::new(),
            selection_panel: None,
            point_groups: Default::default(),
            group_shapes: Default::default(),
            hover_snap: None,
            insert_hint: None,
            drag: None,
            shape: None,
            layout: None,
            rotation: None,
            group_layout: Vec::new(),
            media: Default::default(),
            guides_ui: Default::default(),
            body_levels: Default::default(),
            badge_zoom_latch: Default::default(),
        }
    }
}
impl Board {
    /// Whether a Bézier handle (of a boundary or of an internal line) is in hand.
    pub(super) fn dragging_handle(&self) -> bool {
        matches!(
            &self.drag,
            Some(Drag::Shape {
                part: Part::Handle(..) | Part::LineHandle(..),
                ..
            })
        )
    }
    fn capture_freehand(
        &mut self,
        rect: egui::Rect,
        events: Vec<egui::Event>,
        can_start: bool,
    ) -> bool {
        let mut finished = false;
        for event in events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } => {
                    if pressed && rect.contains(pos) && can_start {
                        let tolerance_mm = self.freehand.tolerance_mm;
                        self.freehand = FreehandDraft {
                            enabled: true,
                            drawing: true,
                            tolerance_mm,
                            ..Default::default()
                        };
                        let point = self.world(rect, pos);
                        self.freehand.push(point);
                    } else if !pressed && self.freehand.drawing {
                        let point = self.world(rect, pos);
                        self.freehand.push(point);
                        self.freehand.drawing = false;
                        if self.freehand.error.is_none() {
                            finished = true;
                        }
                    }
                }
                egui::Event::PointerMoved(pos) if self.freehand.drawing => {
                    let point = self.world(rect, pos);
                    self.freehand.push(point);
                }
                egui::Event::WindowFocused(false) => {
                    self.clear_preview();
                }
                _ => {}
            }
        }
        finished && !self.freehand.drawing && self.freehand.enabled
    }
    pub(super) fn gesture_active(&self) -> bool {
        self.drag.is_some()
    }
    fn nudge_delta(&self, direction: DVec2, panel_degrees: f64, step_mm: f64) -> DVec2 {
        authoring::rotate_2d(
            direction * step_mm,
            -self.view_rotation_degrees() - panel_degrees,
        )
    }
    fn anchor_cursor(
        &self,
        rect: egui::Rect,
        origin: DVec2,
        angle: f64,
        local: DVec2,
        press: DVec2,
        cursor: egui::Pos2,
    ) -> egui::Pos2 {
        let anchor = origin + authoring::rotate_2d(local, angle);
        self.screen(rect, self.world(rect, cursor) + anchor - press)
    }
    pub(super) fn point_selections(&self) -> std::collections::BTreeMap<String, Vec<usize>> {
        let mut groups = self.point_groups.clone();
        if let Some(id) = &self.selection_panel {
            if self.selection.is_empty() {
                groups.remove(id);
            } else {
                groups.insert(id.clone(), self.selection.clone());
            }
        }
        groups
    }
    pub(super) fn point_selected(&self, panel: &str, index: usize) -> bool {
        if self.selection_panel.as_deref() == Some(panel) {
            self.selection.contains(&index)
        } else {
            self.point_groups
                .get(panel)
                .is_some_and(|points| points.contains(&index))
        }
    }
    pub(super) fn point_count(&self) -> usize {
        self.point_selections().values().map(Vec::len).sum()
    }
    /// Whether a pointer gesture on the board is in progress.
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub(super) fn select_point(&mut self, panel: String, index: usize, add: bool) {
        let mut groups = if add {
            self.point_selections()
        } else {
            Default::default()
        };
        let points = groups.entry(panel.clone()).or_insert_with(Vec::new);
        if add && points.contains(&index) {
            points.retain(|k| *k != index);
        } else {
            points.push(index);
        }
        points.sort_unstable();
        self.selection = points.clone();
        self.selection_panel = Some(panel);
        self.point_groups = groups;
    }
    pub fn clear_preview(&mut self) {
        self.freehand = FreehandDraft::default();
        self.drag = None;
        self.shape = None;
        self.layout = None;
        self.rotation = None;
        self.group_layout.clear();
        self.group_shapes.clear();
        self.point_groups.clear();
        // A committed or cancelled edit can change the point count, so a
        // selection never outlives the edit it was made against: stale indices
        // would move the wrong points.
        self.selection.clear();
        self.selection_panel = None;
    }
    /// Magnet step actually in use, in millimetres.
    pub(super) fn snap_grid_mm(&self) -> f64 {
        if self.snap_mm.is_finite() {
            self.snap_mm.clamp(SNAP_MM_MIN, SNAP_MM_MAX)
        } else {
            DEFAULT_SNAP_MM
        }
    }
    /// Window position of a material point. The board rotation only affects this
    /// mapping; material coordinates are never rewritten.
    pub(super) fn screen(&self, rect: egui::Rect, p: DVec2) -> egui::Pos2 {
        let (sin, cos) = self.view_rotation.sin_cos();
        let d = (p - self.center) * self.scale as f64;
        egui::pos2(
            rect.center().x + (cos * d.x - sin * d.y) as f32,
            rect.center().y + (sin * d.x + cos * d.y) as f32,
        )
    }
    /// Screen pixels per metre of material.
    pub(super) fn pixels_per_metre(&self) -> f64 {
        self.scale as f64
    }
    pub(super) fn world(&self, rect: egui::Rect, p: egui::Pos2) -> DVec2 {
        let (sin, cos) = self.view_rotation.sin_cos();
        let v = DVec2::new(
            (p.x - rect.center().x) as f64,
            (p.y - rect.center().y) as f64,
        ) / self.scale as f64;
        self.center + DVec2::new(cos * v.x + sin * v.y, -sin * v.x + cos * v.y)
    }
    /// Pan by a pointer drag in pixels, so the board follows the pointer.
    pub(super) fn pan_by(&mut self, delta: egui::Vec2) {
        let (sin, cos) = self.view_rotation.sin_cos();
        let d = DVec2::new(delta.x as f64, delta.y as f64);
        self.center -=
            DVec2::new(cos * d.x + sin * d.y, -sin * d.x + cos * d.y) / self.scale as f64;
        self.fitted = true;
    }
    /// Zoom by `factor` while keeping the material point under the cursor fixed.
    /// A non-positive or non-finite factor is not a zoom; NaN is rejected
    /// explicitly rather than relying on a negated comparison.
    pub(super) fn zoom_at(&mut self, rect: egui::Rect, cursor: egui::Pos2, factor: f64) {
        if factor <= 0. || factor.is_nan() {
            return;
        }
        let before = self.world(rect, cursor);
        self.scale = ((self.scale as f64 * factor) as f32).clamp(MIN_SCALE, MAX_SCALE);
        let after = self.world(rect, cursor);
        self.center += before - after;
        self.fitted = true;
    }
    /// Current view rotation in degrees, wrapped to (-180, 180].
    pub(super) fn view_rotation_degrees(&self) -> f64 {
        self.view_rotation.to_degrees()
    }
    /// Set the view rotation, wrapped to (-180, 180].
    pub(super) fn set_view_rotation_degrees(&mut self, degrees: f64) {
        let wrapped = (degrees + 180.).rem_euclid(360.) - 180.;
        self.view_rotation = if wrapped == -180. { 180. } else { wrapped }.to_radians();
    }
    /// Rotate the view by a delta in degrees. Presentation only.
    pub(super) fn rotate_view_by(&mut self, degrees: f64) {
        self.set_view_rotation_degrees(self.view_rotation_degrees() + degrees);
    }
    /// Ask for a fit on the next painted frame, when the rectangle is known.
    pub(super) fn request_fit(&mut self) {
        self.fitted = false;
    }
    /// Reset the view: no rotation, and refit the panels on the next frame.
    pub(super) fn reset_view(&mut self) {
        self.view_rotation = 0.;
        self.request_fit();
    }
    /// Target board centre and scale that fit the given material-space corners under the current
    /// view rotation.
    pub(super) fn fit_target(&self, rect: egui::Rect, corners: &[DVec2]) -> Option<(DVec2, f32)> {
        let (sin, cos) = self.view_rotation.sin_cos();
        let rotate = |v: DVec2| DVec2::new(cos * v.x - sin * v.y, sin * v.x + cos * v.y);
        let mut lo = DVec2::splat(f64::INFINITY);
        let mut hi = DVec2::splat(f64::NEG_INFINITY);
        for corner in corners {
            let q = rotate(*corner);
            lo = lo.min(q);
            hi = hi.max(q);
        }
        if !lo.is_finite() || !hi.is_finite() {
            return None;
        }
        let view_center = (lo + hi) * 0.5;
        let center = DVec2::new(
            cos * view_center.x + sin * view_center.y,
            -sin * view_center.x + cos * view_center.y,
        );
        let scale = ((rect.width() - 80.) / (hi - lo).x.max(0.1) as f32)
            .min((rect.height() - 80.) / (hi - lo).y.max(0.1) as f32)
            .clamp(60., 1600.);
        Some((center, scale))
    }
    /// Whether the board already frames `corners` closely enough that clicking Frame again should
    /// toggle back to fitting all pieces.
    pub(super) fn close_to_fit(&self, rect: egui::Rect, corners: &[DVec2]) -> bool {
        let Some((target_center, target_scale)) = self.fit_target(rect, corners) else {
            return false;
        };
        let scale_close = ((self.scale - target_scale).abs() / target_scale.max(1.0)) < 0.05;
        let center_px = (self.center - target_center).length() * f64::from(self.scale);
        scale_close && center_px < 12.0
    }
    /// Centre and scale the board so the given material-space corners fit the
    /// rectangle under the current view rotation.
    pub(super) fn fit_corners(&mut self, rect: egui::Rect, corners: &[DVec2]) {
        let Some((center, scale)) = self.fit_target(rect, corners) else {
            return;
        };
        self.center = center;
        self.scale = scale;
        self.fitted = true;
        self.badge_zoom_latch.clear();
    }
    fn snapped(&self, p: DVec2) -> DVec2 {
        if !self.snap {
            return p;
        }
        // Work in millimetre units so the stored preference is the magnet step.
        let grid = 1000. / self.snap_grid_mm();
        (p * grid).round() / grid
    }
    /// Resolve a pointer position to the material point a click would use.
    ///
    /// Priority: existing point, segment midpoint, on-edge, angle lock (Shift),
    /// then the drafting grid. Capture radii are screen pixels, so the magnet
    /// feels identical at every zoom; `suspended` (the command modifier) returns
    /// the raw pointer position and says so.
    pub(super) fn resolve_snap(
        &self,
        rect: egui::Rect,
        pointer: egui::Pos2,
        geometry: &SnapGeometry,
        reference: Option<DVec2>,
        angle_lock: bool,
        suspended: bool,
    ) -> Snap {
        let raw = self.world(rect, pointer);
        if suspended {
            return Snap {
                point: raw,
                kind: SnapKind::Free,
                along_m: 0.,
                angle_degrees: 0.,
                suspended: true,
                align_from: [None, None],
            };
        }
        if self.snap_pattern
            && let Some(snap) = self.pattern_snap(rect, pointer, geometry)
        {
            return snap;
        }
        if let Some(point) = self.guide_snap(rect, pointer, raw, &geometry.guides) {
            return Snap::new(point, SnapKind::Guide);
        }
        if angle_lock && let Some(reference) = reference {
            let v = raw - reference;
            if v.length_squared() > 1e-12 {
                let step = ANGLE_STEP_DEGREES.to_radians();
                let angle = (v.y.atan2(v.x) / step).round() * step;
                let point = reference + DVec2::new(angle.cos(), angle.sin()) * v.length();
                return Snap {
                    point,
                    kind: SnapKind::Angle,
                    along_m: 0.,
                    angle_degrees: angle.to_degrees(),
                    suspended: false,
                    align_from: [None, None],
                };
            }
        }
        if self.smart_guides
            && let Some(snap) = align_snap(
                raw,
                &geometry.points,
                |p| self.screen(rect, p).distance(pointer),
                ALIGN_PX,
            )
        {
            return snap;
        }
        // Lowest priority: the drafting grid, using the historical arithmetic so
        // the default 10 mm magnet behaves exactly as before this change. The
        // magnet checkbox controls the grid only; the modifier suspends all.
        if !self.snap {
            return Snap::new(raw, SnapKind::Free);
        }
        Snap::new(self.snapped(raw), SnapKind::Grid)
    }
    /// A pattern point, segment midpoint or point on a line within reach of the pointer, in
    /// that order.
    fn pattern_snap(
        &self,
        rect: egui::Rect,
        pointer: egui::Pos2,
        geometry: &SnapGeometry,
    ) -> Option<Snap> {
        let mut best = SNAP_POINT_PX;
        let mut captured = None;
        for candidate in &geometry.points {
            let distance = self.screen(rect, *candidate).distance(pointer);
            if distance <= best {
                best = distance;
                captured = Some(*candidate);
            }
        }
        if let Some(point) = captured {
            return Some(Snap::new(point, SnapKind::Point));
        }
        let mut best = SNAP_POINT_PX;
        for [a, b] in &geometry.segments {
            let midpoint = (*a + *b) * 0.5;
            let distance = self.screen(rect, midpoint).distance(pointer);
            if distance <= best {
                best = distance;
                captured = Some(midpoint);
            }
        }
        if let Some(point) = captured {
            return Some(Snap::new(point, SnapKind::Midpoint));
        }
        let mut best = SNAP_EDGE_PX;
        let mut on_edge = None;
        for [a, b] in &geometry.segments {
            let (start, end) = (self.screen(rect, *a), self.screen(rect, *b));
            let d = end - start;
            let t = ((pointer - start).dot(d) / d.length_sq().max(1e-12)).clamp(0., 1.);
            let distance = pointer.distance(start + d * t);
            if distance <= best {
                best = distance;
                let point = *a + (*b - *a) * t as f64;
                on_edge = Some(Snap {
                    point,
                    kind: SnapKind::OnEdge,
                    along_m: t as f64 * a.distance(*b),
                    angle_degrees: 0.,
                    suspended: false,
                    align_from: [None, None],
                });
            }
        }
        on_edge
    }
    /// The nearest guideline within reach of the pointer, or the crossing of a horizontal and a
    /// vertical one when both are. Distances are measured on screen, so this works at any zoom
    /// and board rotation.
    fn guide_snap(
        &self,
        rect: egui::Rect,
        pointer: egui::Pos2,
        raw: DVec2,
        guides: &[(fashioncraft::fitting::GuideAxis, f64)],
    ) -> Option<DVec2> {
        use fashioncraft::fitting::GuideAxis;
        let mut horizontal: Option<(f32, f64)> = None;
        let mut vertical: Option<(f32, f64)> = None;
        for (axis, position) in guides {
            let on_line = match axis {
                GuideAxis::Horizontal => DVec2::new(raw.x, *position),
                GuideAxis::Vertical => DVec2::new(*position, raw.y),
            };
            let distance = self.screen(rect, on_line).distance(pointer);
            if distance > SNAP_EDGE_PX {
                continue;
            }
            let slot = match axis {
                GuideAxis::Horizontal => &mut horizontal,
                GuideAxis::Vertical => &mut vertical,
            };
            if slot.is_none_or(|(best, _)| distance < best) {
                *slot = Some((distance, *position));
            }
        }
        match (horizontal, vertical) {
            (Some((_, v)), Some((_, u))) => Some(DVec2::new(u, v)),
            (Some((_, v)), None) => Some(DVec2::new(raw.x, v)),
            (None, Some((_, u))) => Some(DVec2::new(u, raw.y)),
            (None, None) => None,
        }
    }
}
enum Drag {
    Marquee {
        path: Vec<egui::Pos2>,
        start: egui::Pos2,
        current: egui::Pos2,
        add: bool,
        points: bool,
    },
    Draft(usize),
    Rectangle(DVec2),
    Layout {
        panel: String,
        start: DVec2,
        pointer: DVec2,
        panels: Vec<String>,
    },
    Rotate {
        panel: String,
        pivot: DVec2,
        center: DVec2,
        vector: DVec2,
        angle: f64,
    },
    Shape {
        panel: String,
        polygon: PolygonPattern,
        part: Part,
        origin: DVec2,
        pointer: DVec2,
        angle: f64,
    },
    /// Rotating the board window itself: presentation only, no command is
    /// committed when the drag ends.
    ViewRotate {
        pointer_angle: f64,
        view_rotation: f64,
    },
    /// Moving contour points: one point, or a whole multi-selection rigidly.
    /// `origins` holds the positions at press time so the preview stays exact.
    Points {
        panel: String,
        index: usize,
        polygon: PolygonPattern,
        origins: Vec<(usize, DVec2)>,
        pointer: DVec2,
        groups: Vec<(String, Vec<usize>, PolygonPattern, f64)>,
    },
    /// Moving a corner of the contour currently being drawn. Draft state only.
    DraftPoint(usize),
}
#[derive(Clone)]
pub(super) enum Part {
    Body,
    Anchor(usize),
    Edge(usize),
    Path(String),
    LineAnchor(usize, usize),
    LineHandle(usize, usize),
    Handle(usize, usize),
    Rotation,
}
/// The id of the numeric pill's field `k`.
fn hud_field_id(k: usize) -> egui::Id {
    egui::Id::new(("board.hud.field", k))
}

/// Pure numeric-pill frame update; returns `(pill_open, commit_rectangle)`.
fn tick_numeric_hud(
    authoring: &mut super::authoring_ui::AuthoringUi,
    ctx: &egui::Context,
    rect: egui::Rect,
    hover_pos: Option<egui::Pos2>,
) -> (bool, bool) {
    use super::board_hud::{CursorNumericHud, HudEvent, HudMode};
    let tool = authoring.tool;
    let line = matches!(tool, Tool::Draw | Tool::InternalLine) && !authoring.draft.is_empty();
    let rectangle = tool == Tool::Rectangle;
    let pointer = authoring
        .board
        .hover_snap
        .as_ref()
        .map(|s| s.point)
        .or_else(|| hover_pos.map(|pos| authoring.board.world(rect, pos)));
    if authoring.numeric_hud.is_none() {
        let typing = ctx.egui_wants_keyboard_input();
        if !(line || rectangle) || typing {
            return (false, false);
        }
        let Some(pointer) = pointer else {
            return (false, false);
        };
        if !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
            return (false, false);
        }
        let hud = if line {
            let anchor = *authoring.draft.last().unwrap();
            CursorNumericHud::open(HudMode::LenAngle, anchor, pointer)
        } else {
            // A rectangle being dragged keeps its first corner; else it starts here.
            let anchor = match &authoring.board.drag {
                Some(Drag::Rectangle(start)) => *start,
                _ => pointer,
            };
            authoring.board.drag = None;
            authoring.draft.clear();
            authoring.tangents.clear();
            CursorNumericHud::open(HudMode::Size, anchor, pointer)
        };
        authoring.numeric_hud = Some(hud);
        ctx.memory_mut(|m| m.request_focus(hud_field_id(0)));
    }
    // A tool change, or a contour finished elsewhere, closes the pill.
    let still = match authoring.numeric_hud.as_ref().map(|h| h.mode) {
        Some(HudMode::LenAngle) => line,
        Some(HudMode::Size) => rectangle,
        None => false,
    };
    if !still {
        authoring.numeric_hud = None;
        return (false, false);
    }
    let hud_focused = ctx.memory(|m| m.has_focus(hud_field_id(0)) || m.has_focus(hud_field_id(1)));
    let hud = authoring.numeric_hud.as_mut().unwrap();
    if let Some(pointer) = pointer {
        hud.follow(pointer);
    }
    if !hud_focused {
        return (true, false);
    }
    let (tab, enter, escape) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
            i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
        )
    });
    let before = hud.focus;
    let event = hud.on_keys(tab, enter, escape);
    if hud.focus != before {
        ctx.memory_mut(|m| m.request_focus(hud_field_id(hud.focus)));
    }
    let pointer = pointer.unwrap_or(hud.anchor);
    match event {
        HudEvent::None => (true, false),
        HudEvent::Cancel => {
            authoring.numeric_hud = None;
            ctx.memory_mut(|m| m.surrender_focus(hud_field_id(0)));
            ctx.memory_mut(|m| m.surrender_focus(hud_field_id(1)));
            (false, false)
        }
        HudEvent::Commit => {
            let hud = authoring.numeric_hud.clone().unwrap();
            let mut commit_rectangle = false;
            match hud.mode {
                HudMode::LenAngle => match hud.resolve_point(pointer) {
                    Some(p) if authoring.draft.len() < 64 => {
                        authoring.draft.push(p);
                        authoring.tangents.push(DVec2::ZERO);
                        authoring.numeric_hud = None;
                    }
                    _ => {
                        authoring.numeric_hud.as_mut().unwrap().error =
                            Some("Type a length above zero and an angle");
                    }
                },
                HudMode::Size => match hud.resolve_rectangle(pointer) {
                    Some(corners) => {
                        authoring.draft = corners.to_vec();
                        authoring.tangents = vec![DVec2::ZERO; 4];
                        authoring.numeric_hud = None;
                        commit_rectangle = true;
                    }
                    None => {
                        authoring.numeric_hud.as_mut().unwrap().error =
                            Some("Type a width and a height of at least 1 mm");
                    }
                },
            }
            (authoring.numeric_hud.is_some(), commit_rectangle)
        }
    }
}

fn show_numeric_hud(
    authoring: &mut super::authoring_ui::AuthoringUi,
    lang: i18n::Language,
    ctx: &egui::Context,
    rect: egui::Rect,
) {
    use super::board_hud::HudMode;
    let Some(hud) = authoring.numeric_hud.as_mut() else {
        return;
    };
    let board = &authoring.board;
    let pointer = board
        .hover_snap
        .as_ref()
        .map(|s| s.point)
        .unwrap_or(hud.anchor);
    let accent = super::workspace::ACCENT;
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("board.hud.preview"),
    ));
    let painter = painter.with_clip_rect(rect);
    match hud.mode {
        HudMode::LenAngle => {
            if let Some(p) = hud.resolve_point(pointer) {
                painter.line_segment(
                    [board.screen(rect, hud.anchor), board.screen(rect, p)],
                    Stroke::new(1.5, accent),
                );
                painter.circle_stroke(board.screen(rect, p), 4., Stroke::new(1.5, accent));
            }
        }
        HudMode::Size => {
            if let Some([lo, _, hi, _]) = hud.resolve_rectangle(pointer) {
                painter.rect_stroke(
                    egui::Rect::from_two_pos(board.screen(rect, lo), board.screen(rect, hi)),
                    0.,
                    Stroke::new(1.5, accent),
                    egui::StrokeKind::Middle,
                );
            }
        }
    }
    let at = ctx
        .pointer_hover_pos()
        .unwrap_or_else(|| board.screen(rect, hud.anchor))
        + Vec2::new(16., 18.);
    let at = egui::pos2(
        at.x.clamp(
            rect.left() + 4.,
            (rect.right() - 230.).max(rect.left() + 4.),
        ),
        at.y.clamp(rect.top() + 4., (rect.bottom() - 60.).max(rect.top() + 4.)),
    );
    let labels = hud.labels();
    let units = hud.units();
    egui::Area::new(egui::Id::new("board.hud"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            let visuals = ui.visuals().clone();
            egui::Frame::new()
                .fill(visuals.window_fill)
                .stroke(Stroke::new(1.5, super::workspace::accent(&visuals)))
                .corner_radius(12)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .shadow(visuals.popup_shadow)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for k in 0..2 {
                            let field = &mut hud.fields[k];
                            let label = if field.locked {
                                format!("{} ✓", labels[k])
                            } else {
                                labels[k].to_owned()
                            };
                            ui.label(
                                egui::RichText::new(label)
                                    .strong()
                                    .color(super::workspace::accent(&visuals)),
                            );
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut field.text)
                                    .id(hud_field_id(k))
                                    .lock_focus(true)
                                    .desired_width(56.),
                            );
                            if edit.has_focus() {
                                hud.focus = k;
                            }
                            if edit.changed() {
                                hud.typed(k);
                            }
                            ui.label(egui::RichText::new(units[k]).small().weak());
                        }
                    });
                    let hint = match hud.error {
                        Some(error) => egui::RichText::new(i18n::tr(lang, error))
                            .small()
                            .color(visuals.error_fg_color),
                        None => egui::RichText::new(i18n::tr(
                            lang,
                            "Tab locks and moves on · Enter places · Esc cancels",
                        ))
                        .small()
                        .weak(),
                    };
                    ui.label(hint);
                });
        });
}

pub(super) struct Hit {
    pub(super) index: usize,
    pub(super) part: Part,
}
fn inside(p: DVec2, poly: &[DVec2]) -> bool {
    let mut yes = false;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            yes = !yes;
        }
    }
    yes
}
pub(super) fn same_edge(a: &BoundaryRef, b: &BoundaryRef) -> bool {
    a.panel == b.panel && a.edge == b.edge && (a.edge.is_some() || a.side == b.side)
}

fn enter_freehand_draft(authoring: &mut super::authoring_ui::AuthoringUi) {
    authoring.board.clear_preview();
    authoring.board.freehand.enabled = true;
    authoring.replace = false;
    authoring.draft.clear();
    authoring.tangents.clear();
}
/// Angle of a window position around the board centre, used by the view-rotation
/// drag so the board follows the pointer.
fn board_pointer_angle(pos: egui::Pos2, rect: egui::Rect) -> f64 {
    ((pos.y - rect.center().y) as f64).atan2((pos.x - rect.center().x) as f64)
}
/// A numbered seam chip on the board, beside one sewn edge.
struct SeamChip {
    centre: egui::Pos2,
    /// The seam's place in the seam list, from 1.
    number: usize,
    tone: Color32,
    /// The seam's sides differ in length with no ease allowed.
    warn: bool,
    /// The seam is chosen or under the pointer.
    emphasis: bool,
}

/// A segment's length, waiting for a place beside its segment.
struct LengthPill {
    /// Boxes it may take, by preference (`board_display::PILL_STOPS`, then further out).
    candidates: Vec<[DVec2; 2]>,
    galley: std::sync::Arc<egui::Galley>,
    /// On the selected piece: placed first and outlined in the selection colour.
    selected: bool,
}

pub(super) struct ActiveToolBarColors {
    pub(super) background: Color32,
    pub(super) border: Color32,
    pub(super) ink: Color32,
    pub(super) muted: Color32,
    pub(super) accent: Color32,
    pub(super) chip_fill: Color32,
    pub(super) chip_border: Color32,
}

/// Colors for the 2D active-tool status bar, derived strictly from the active theme's visuals.
pub(super) fn active_tool_bar_colors(visuals: &egui::Visuals) -> ActiveToolBarColors {
    ActiveToolBarColors {
        background: visuals.panel_fill,
        border: visuals.widgets.noninteractive.bg_stroke.color,
        ink: visuals.text_color(),
        muted: visuals.weak_text_color(),
        accent: super::workspace::accent(visuals),
        chip_fill: visuals.widgets.inactive.bg_fill,
        chip_border: visuals.widgets.inactive.bg_stroke.color,
    }
}

/// Chip radius, pixels (a 17 px disc).
const CHIP_RADIUS: f32 = 8.5;

/// Places seam chips clear of each other and of `obstacles`, places length pills clear of chips,
/// obstacles, and each other (`board_display::stagger`), then draws pills and chips above pieces.
/// Presentation only.
fn paint_pills_and_chips(
    painter: &egui::Painter,
    colors: &super::board_display::BoardColors,
    paper: bool,
    mut pills: Vec<LengthPill>,
    chips: &mut [SeamChip],
    obstacles: &[egui::Rect],
) {
    // Separate colliding chips and push any chip clear of body-level guide labels before
    // building the obstacle box list for length pills.
    for _ in 0..3 {
        for chip in chips.iter_mut() {
            for obs in obstacles {
                let padded = obs.expand(CHIP_RADIUS + 3.);
                if padded.contains(chip.centre) {
                    let dx_left = chip.centre.x - padded.left();
                    let dx_right = padded.right() - chip.centre.x;
                    let dy_top = chip.centre.y - padded.top();
                    let dy_bot = padded.bottom() - chip.centre.y;
                    let min_d = dx_left.min(dx_right).min(dy_top).min(dy_bot);
                    if min_d == dy_top {
                        chip.centre.y = padded.top();
                    } else if min_d == dy_bot {
                        chip.centre.y = padded.bottom();
                    } else if min_d == dx_left {
                        chip.centre.x = padded.left();
                    } else {
                        chip.centre.x = padded.right();
                    }
                }
            }
        }
        let min_sep = CHIP_RADIUS * 2.2;
        for a in 0..chips.len() {
            for b in (a + 1)..chips.len() {
                let delta = chips[b].centre - chips[a].centre;
                let dist = delta.length();
                if dist < min_sep {
                    let dir = if dist > 1e-3 { delta / dist } else { Vec2::X };
                    let push = dir * ((min_sep - dist) * 0.5 + 0.25);
                    chips[a].centre -= push;
                    chips[b].centre += push;
                }
            }
        }
    }
    let r = f64::from(CHIP_RADIUS) + 2.;
    let mut fixed: Vec<[DVec2; 2]> = chips
        .iter()
        .map(|c| {
            let at = DVec2::new(f64::from(c.centre.x), f64::from(c.centre.y));
            [at - DVec2::splat(r), at + DVec2::splat(r)]
        })
        .collect();
    for obs in obstacles {
        fixed.push([
            DVec2::new(f64::from(obs.min.x - 2.), f64::from(obs.min.y - 2.)),
            DVec2::new(f64::from(obs.max.x + 2.), f64::from(obs.max.y + 2.)),
        ]);
    }
    pills.sort_by_key(|p| !p.selected);
    let candidates: Vec<_> = pills.iter().map(|p| p.candidates.clone()).collect();
    let picks = super::board_display::stagger(&fixed, &candidates);
    for (pill, pick) in pills.into_iter().zip(picks) {
        let Some(k) = pick else {
            continue;
        };
        let [lo, hi] = pill.candidates[k];
        let rect = egui::Rect::from_min_max(
            egui::pos2(lo.x as f32, lo.y as f32),
            egui::pos2(hi.x as f32, hi.y as f32),
        );
        painter.rect_filled(rect, 3., colors.pill_fill);
        painter.rect_stroke(
            rect,
            3.,
            Stroke::new(
                1.,
                if pill.selected {
                    colors.selection.gamma_multiply(0.42)
                } else {
                    colors.pill_stroke
                },
            ),
            egui::StrokeKind::Inside,
        );
        let at = rect.center() - pill.galley.size() * 0.5;
        painter.galley(at, pill.galley, colors.pill_text);
    }
    let ink = super::board_display::chip_ink(paper);
    for chip in chips {
        if chip.emphasis {
            painter.circle_filled(
                chip.centre,
                CHIP_RADIUS + 4.,
                chip.tone.gamma_multiply(0.45),
            );
        }
        painter.circle_filled(chip.centre, CHIP_RADIUS + 2., colors.background);
        painter.circle_filled(chip.centre, CHIP_RADIUS, chip.tone);
        painter.text(
            chip.centre,
            egui::Align2::CENTER_CENTER,
            chip.number.to_string(),
            egui::FontId::monospace(10.),
            ink,
        );
        if chip.warn {
            let dot = chip.centre + Vec2::new(6.5, -6.5);
            painter.circle_filled(dot, 5., colors.background);
            painter.circle_filled(dot, 3.5, colors.warn);
        }
    }
}
/// A small label pill on the board: monospace numbers or a short word on the surface's pill
/// fill, with `border` around it, placed by `anchor` at `at`. Returns where it was drawn.
pub(super) fn paint_pill(
    painter: &egui::Painter,
    colors: &super::board_display::BoardColors,
    at: egui::Pos2,
    anchor: egui::Align2,
    text: String,
    border: Color32,
    ink: Color32,
) -> egui::Rect {
    let galley = painter.layout_no_wrap(text, egui::FontId::monospace(10.5), ink);
    let size = galley.size() + Vec2::new(10., 2.);
    let rect = anchor.anchor_size(at, size);
    painter.rect_filled(rect, 3., colors.pill_fill);
    painter.rect_stroke(rect, 3., Stroke::new(1., border), egui::StrokeKind::Inside);
    painter.galley(rect.center() - galley.size() * 0.5, galley, ink);
    rect
}

/// A small padlock centred on `at`: a body and its shackle, in `ink`.
fn paint_padlock(painter: &egui::Painter, at: egui::Pos2, ink: Color32) {
    let body = egui::Rect::from_center_size(at + Vec2::new(0., 2.), Vec2::new(9., 7.));
    painter.rect_filled(body, 1.5, ink);
    let shackle: Vec<egui::Pos2> = (0..=8)
        .map(|k| {
            let a = std::f32::consts::PI * (1. + k as f32 / 8.);
            at + Vec2::new(0., -1.5) + Vec2::new(a.cos() * 3., a.sin() * 3.5)
        })
        .collect();
    let mut path = vec![shackle[0] + Vec2::new(0., 1.6)];
    path.extend(shackle.iter().copied());
    path.push(shackle[8] + Vec2::new(0., 1.6));
    painter.add(egui::Shape::line(path, Stroke::new(1.4, ink)));
}

/// Width of the docked right-edge display icon rail beside the 2D board, in pixels.
const BOARD_RAIL_WIDTH: f32 = 38.;
/// Height of the docked 1-line active-tool status bar below the 2D board, in pixels.
const BOARD_STATUS_HEIGHT: f32 = 26.;

/// Splits the available 2D pane below the tool bar into `(canvas, right_rail, bottom_status)`
/// so display controls and tool status never float over the pattern pieces.
fn split_board_chrome(outer: egui::Rect) -> (egui::Rect, egui::Rect, egui::Rect) {
    let has_status = outer.height() > BOARD_STATUS_HEIGHT + 40.;
    let status_top = if has_status {
        outer.bottom() - BOARD_STATUS_HEIGHT
    } else {
        outer.bottom()
    };
    let status = egui::Rect::from_min_max(egui::pos2(outer.left(), status_top), outer.max);
    let has_rail = outer.width() > BOARD_RAIL_WIDTH + 60.;
    let rail_left = if has_rail {
        outer.right() - BOARD_RAIL_WIDTH
    } else {
        outer.right()
    };
    let rail = egui::Rect::from_min_max(
        egui::pos2(rail_left, outer.top()),
        egui::pos2(outer.right(), status_top),
    );
    let canvas = egui::Rect::from_min_max(outer.min, egui::pos2(rail_left, status_top));
    (canvas, rail, status)
}

/// Material-space extent of a piece's drawn outline. The pattern box can be larger: it also
/// holds the Bézier handles, which may stick out past the curve.
pub(super) fn outline_bounds(panel: &Panel) -> (DVec2, DVec2) {
    panel
        .polygon
        .as_ref()
        .and_then(|poly| {
            let outline = (0..poly.points.len())
                .map(|k| poly.edge_points(k))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            fashioncraft::authoring::arrange2d::bounds(&outline.concat())
        })
        .unwrap_or((
            DVec2::ZERO,
            DVec2::new(panel.pattern.width, panel.pattern.height),
        ))
}
/// Schmitt-trigger zoom thresholds (logical px of the panel's longest screen extent) for
/// hiding seam chips and length pills in overview (`< 195`) and revealing them (`> 310`).
const ZOOMED_OUT_BADGE_MIN_PX: f32 = 195.0;
const ZOOMED_OUT_BADGE_MAX_PX: f32 = 310.0;

fn update_badge_zoom_latch(was_shown: bool, extent: Option<egui::Rect>) -> bool {
    let Some(e) = extent else {
        return false;
    };
    let span = e.width().max(e.height());
    if span < ZOOMED_OUT_BADGE_MIN_PX {
        false
    } else if span > ZOOMED_OUT_BADGE_MAX_PX {
        true
    } else {
        was_shown
    }
}

fn should_declutter_panel_badges(zoom_shown: bool, hovered: bool, tool: Tool) -> bool {
    !hovered && !matches!(tool, Tool::Sew | Tool::WalkSeam) && !zoom_shown
}

/// Emit at most one seam chip centered along a contiguous run of sewn sub-segments on a panel
/// side, coalescing with any existing same-number chip on the same panel within 2.4 radii.
fn push_coalesced_chip(
    chips: &mut Vec<SeamChip>,
    panel_chip_start: usize,
    segments: &[(egui::Pos2, f64)],
    number: usize,
    tone: Color32,
    warn: bool,
    emphasis: bool,
) {
    let total_len: f64 = segments.iter().map(|(_, len)| *len).sum();
    let half = total_len * 0.5;
    let mut acc = 0.0;
    let mut centre = segments[0].0;
    for &(pos, len) in segments {
        if acc + len >= half {
            centre = pos;
            break;
        }
        acc += len;
    }
    if let Some(existing) = chips[panel_chip_start..]
        .iter_mut()
        .find(|c| c.number == number && c.centre.distance(centre) < CHIP_RADIUS * 2.4)
    {
        existing.warn |= warn;
        existing.emphasis |= emphasis;
        return;
    }
    chips.push(SeamChip {
        centre,
        number,
        tone,
        warn,
        emphasis,
    });
}

/// Millimetre dimension annotation for a selected piece. Presentation only: the
/// labels follow the pattern size and never feed back into the rest contour.
fn paint_panel_dimensions(
    painter: &egui::Painter,
    point: &impl Fn(DVec2) -> egui::Pos2,
    panel: &Panel,
    gap: f32,
    color: Color32,
) {
    let (lo, hi) = outline_bounds(panel);
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    let font = egui::FontId::proportional(12.);
    let tick = 4.;
    // Width, below the bottom edge.
    let a = point(DVec2::new(lo.x, hi.y));
    let b = point(hi);
    let y = a.y.max(b.y) + gap;
    painter.line_segment(
        [egui::pos2(a.x, y), egui::pos2(b.x, y)],
        Stroke::new(1., color),
    );
    for x in [a.x, b.x] {
        painter.line_segment(
            [egui::pos2(x, y - tick), egui::pos2(x, y + tick)],
            Stroke::new(1., color),
        );
    }
    painter.text(
        egui::pos2((a.x + b.x) * 0.5, y + 3.),
        egui::Align2::CENTER_TOP,
        format!("{:.1} mm", w * 1000.),
        font.clone(),
        color,
    );
    // Height, beside the right edge.
    let a = point(DVec2::new(hi.x, lo.y));
    let b = point(hi);
    let x = a.x.max(b.x) + gap;
    painter.line_segment(
        [egui::pos2(x, a.y), egui::pos2(x, b.y)],
        Stroke::new(1., color),
    );
    for y in [a.y, b.y] {
        painter.line_segment(
            [egui::pos2(x - tick, y), egui::pos2(x + tick, y)],
            Stroke::new(1., color),
        );
    }
    painter.text(
        egui::pos2(x + 3., (a.y + b.y) * 0.5),
        egui::Align2::LEFT_CENTER,
        format!("{:.1} mm", h * 1000.),
        font,
        color,
    );
}
impl Atelier {
    /// 2D Pattern › New sheet: the pen draws the first piece of a new garment, which replaces
    /// the current one when its outline closes.
    pub(super) fn start_new_sheet(&mut self) {
        self.set_authoring_tool(Tool::Draw, false);
        self.cancel_preview();
        self.authoring.reset_new_sheet_draft();
    }

    /// What the board's current tool does, in English (the caller translates it).
    pub(super) fn board_hint(&self) -> &'static str {
        match self.authoring.tool {
            Tool::Draw => "Pen: click = corner · drag = curve · click the first corner to close",
            Tool::Rectangle => "Rectangle: drag between two opposite corners",
            Tool::InternalLine => {
                "Click a boundary to choose its panel, then draw inside · Enter: finish"
            }
            Tool::Sew => "Choose two boundaries in 2D or 3D, then create the seam in Properties",
            Tool::Edit => {
                "Drag points to edit · Shift+click to add · drag empty space to box select · Ctrl+C / Ctrl+V"
            }
            Tool::Graphic => {
                "Drag a graphic to move it · its corners scale it · its top handle turns it (Shift: 15°) · Delete removes it"
            }
            Tool::WalkSeam => {
                "Walk seam: click a sewn edge, slide along it or use Left/Right arrows · Shift+Click adds notches · Esc exits"
            }
            _ => match self.prefs.navigation {
                super::settings::NavigationMode::Mouse => {
                    "Right-click for tools · middle-drag to pan · wheel to zoom"
                }
                super::settings::NavigationMode::Trackpad => {
                    "Right-click for tools · two-finger scroll to pan · pinch or Cmd/Ctrl+scroll to zoom"
                }
            },
        }
    }

    /// Translated board tool hint with platform-appropriate copy/paste modifier notation.
    pub(super) fn board_hint_text(&self) -> String {
        let raw = i18n::tr(self.prefs.language, self.board_hint());
        raw.replace("Ctrl+C", &super::keymap::shown("Cmd+C"))
            .replace("Ctrl+V", &super::keymap::shown("Cmd+V"))
    }

    pub(super) fn activate_freehand(&mut self) {
        self.set_authoring_tool(Tool::Draw, false);
        enter_freehand_draft(&mut self.authoring);
    }
    fn fit_freehand_preview(&mut self) {
        let draft = &mut self.authoring.board.freehand;
        if draft.overflow {
            return;
        }
        let result = authoring::freehand_contour(
            &draft.samples,
            draft.tolerance_mm * 0.001,
            fashioncraft::garment::meshing::MeshingSettings {
                target_edge_m: self.mesh_mm * 0.001,
                anisotropy: self.anisotropy,
                axis_degrees: self.mesh_axis,
                ..Default::default()
            },
        );
        match result {
            Ok(poly) => {
                draft.preview = Some(poly);
                draft.error = None;
            }
            Err(error) => {
                draft.preview = None;
                draft.error = Some(error);
            }
        }
    }
    fn freehand_controls(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        // Keep this row present throughout the stroke: the canvas must not
        // move when the first pointer sample arrives.
        ui.horizontal(|ui| {
            ui.label(i18n::tr(ui_lang, "Fit tolerance"));
            let draft = &mut self.authoring.board.freehand;
            let changed = ui
                .add_enabled(
                    !draft.drawing,
                    egui::DragValue::new(&mut draft.tolerance_mm)
                        .range(0.1..=10.)
                        .speed(0.1)
                        .suffix(" mm"),
                )
                .changed();
            if changed && !draft.samples.is_empty() {
                self.fit_freehand_preview();
            }
            let ready = self.authoring.board.freehand.preview.is_some()
                && !self.authoring.board.freehand.drawing;
            if ui
                .add_enabled(ready, egui::Button::new(i18n::tr(ui_lang, "Create panel")))
                .clicked()
            {
                let draft = &self.authoring.board.freehand;
                if let Some(fabric) = self.project.template.fabrics.first() {
                    let command = Command::Freehand {
                        samples: draft.samples.clone(),
                        tolerance_m: draft.tolerance_mm * 0.001,
                        fabric: fabric.id.clone(),
                        meshing: fashioncraft::garment::meshing::MeshingSettings {
                            target_edge_m: self.mesh_mm * 0.001,
                            anisotropy: self.anisotropy,
                            axis_degrees: self.mesh_axis,
                            ..Default::default()
                        },
                    };
                    if self.edit(command) {
                        self.authoring.board.fitted = true;
                        self.set_authoring_tool(Tool::Place, false);
                    }
                }
            }
            if ui.small_button(i18n::tr(ui_lang, "Cancel")).clicked() {
                self.authoring.board.clear_preview();
            }
        });
        ui.small(i18n::tr(
            ui_lang,
            "Drag an outline · release to preview · orange edge closes the stroke · Esc: cancel",
        ));
    }
    fn freehand_canvas(&mut self, ui: &egui::Ui, rect: egui::Rect, response: &egui::Response) {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.authoring.board.clear_preview();
            self.paint_board(ui, rect, response);
            return;
        }
        // Consume all delivered pointer samples, not just one per rendered frame.
        // Camera transforms remain fixed while the button is held.
        let events = ui.input(|i| i.events.clone());
        if self
            .authoring
            .board
            .capture_freehand(rect, events, response.contains_pointer())
        {
            self.fit_freehand_preview();
        }
        if !self.authoring.board.freehand.drawing {
            super::view_controls::board_interact(
                &mut self.authoring.board,
                rect,
                response,
                self.prefs.navigation,
            );
        }
        self.authoring.board.hover_snap = None;
        self.authoring.board.insert_hint = None;
        self.paint_board(ui, rect, response);
        let board = &self.authoring.board;
        let draft = &board.freehand;
        let colors = self.prefs.pattern_display.colors();
        let painter = ui.painter().with_clip_rect(rect);
        let color = colors.freehand;
        if let Some(poly) = &draft.preview {
            for k in 0..poly.points.len() {
                if let Ok(points) = poly.edge_points(k) {
                    painter.add(egui::Shape::line(
                        points.into_iter().map(|p| board.screen(rect, p)).collect(),
                        Stroke::new(2., color),
                    ));
                }
            }
        } else if draft.samples.len() > 1 {
            painter.add(egui::Shape::line(
                draft
                    .samples
                    .iter()
                    .map(|p| board.screen(rect, *p))
                    .collect(),
                Stroke::new(2., color),
            ));
        }
        if let (Some(first), Some(last)) = (draft.samples.first(), draft.samples.last()) {
            painter.line_segment(
                [board.screen(rect, *last), board.screen(rect, *first)],
                Stroke::new(2., colors.freehand_close),
            );
        }
        if let Some(error) = &draft.error {
            painter.text(
                rect.left_top() + Vec2::splat(12.),
                egui::Align2::LEFT_TOP,
                i18n::tr_ui(error),
                egui::FontId::proportional(13.),
                colors.error,
            );
        }
    }
    pub(super) fn board_angle(&self, i: usize) -> f64 {
        board_angle_in(&self.project.template, &self.authoring.board, i)
    }
    fn rotation_handle(&self, i: usize) -> DVec2 {
        let p = &self.project.template.panels[i];
        DVec2::new(
            p.pattern.width * 0.5,
            -32. / self.authoring.board.scale as f64,
        )
    }
    /// Window position of material point `material` of piece `i` on the 2D board.
    pub(super) fn board_point_screen(&self, i: usize, material: DVec2) -> Option<egui::Pos2> {
        let rect = self.authoring.selection.board_rect?;
        self.project.template.panels.get(i)?;
        let world = self.board_origin(i) + authoring::rotate_2d(material, self.board_angle(i));
        // Off the visible board a click would land on another panel of the window.
        Some(self.authoring.board.screen(rect, world)).filter(|p| rect.shrink(4.).contains(*p))
    }
    pub(super) fn board_origin(&self, i: usize) -> DVec2 {
        board_origin_in(&self.project.template, &self.authoring.board, i)
    }
    /// Front view of the avatar at the 2D board origin, behind the pieces. Opaque fill: front
    /// and back faces overlap without darkening. Presentation only.
    fn paint_silhouette(&self, painter: &egui::Painter, rect: egui::Rect) {
        let surface = &self.scene.collider.surface;
        if self.project.avatar_removed
            || surface.vertices.is_empty()
            || u32::try_from(surface.vertices.len()).is_err()
        {
            return;
        }
        let uv = super::board_display::silhouette_uv(surface);
        let board = &self.authoring.board;
        let color = self.prefs.pattern_display.colors().silhouette;
        let mut mesh = egui::Mesh::default();
        mesh.vertices.reserve(uv.len());
        for p in uv {
            mesh.colored_vertex(board.screen(rect, p), color);
        }
        mesh.indices.reserve(surface.triangles.len() * 3);
        for triangle in &surface.triangles {
            mesh.indices.extend(triangle.map(|v| v as u32));
        }
        painter.add(egui::Shape::mesh(mesh));
    }
    /// The avatar's bust, waist and hip heights, metres, measured from its surface at the
    /// heights its girths are taken at, once per avatar. None without the avatar's joints,
    /// for a posed avatar or when props share the surface.
    fn body_level_heights(&mut self) -> Option<[f64; 3]> {
        let surface = &self.scene.collider.surface;
        if self.project.avatar_removed
            || surface.vertices.is_empty()
            || !self.project.scene_objects.is_empty()
            || self
                .project
                .avatar_pose
                .as_ref()
                .is_some_and(|p| !p.pose.is_empty())
        {
            return None;
        }
        let key = (self.project.avatar_path.clone(), surface.vertices.len());
        let cache = &mut self.authoring.board.body_levels;
        if cache.key.as_ref() != Some(&key) {
            let landmarks = self.project.body_landmarks().or_else(|| {
                fashioncraft::garment::arrangement::load_sidecar(&key.0)
                    .ok()
                    .flatten()
                    .map(|sidecar| {
                        sidecar
                            .landmarks
                            .into_iter()
                            .map(|l| (l.id, l.position_m))
                            .collect()
                    })
            });
            cache.heights = landmarks.and_then(|landmarks| {
                fashioncraft::avatar_shape::girth_heights(surface, &landmarks).ok()
            });
            cache.key = Some(key);
        }
        cache.heights
    }

    /// The bust, waist and hip levels across the board, dashed 3·4 and named in the right
    /// margin, lined up with the silhouette. Returns drawn label pill rects for overlap avoidance.
    fn paint_body_levels(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        heights: [f64; 3],
    ) -> Vec<egui::Rect> {
        let levels = super::board_display::silhouette_levels(&self.scene.collider.surface, heights);
        let board = &self.authoring.board;
        let colors = self.prefs.pattern_display.colors();
        let ui_lang = self.prefs.language;
        let ink = colors.muted.gamma_multiply(0.8);
        // Across the whole visible board: far enough either side of the body's frame.
        let reach = f64::from(rect.width().max(rect.height())) / f64::from(board.scale.max(1.));
        let centre = board.world(rect, rect.center());
        let mut label_rects = Vec::with_capacity(3);
        for (v, name) in levels.into_iter().zip(["Bust", "Waist", "Hip"]) {
            let at = |u: f64| board.screen(rect, DVec2::new(u, v));
            let (a, b) = (at(centre.x - reach * 2.), at(centre.x + reach * 2.));
            let Some([a, b]) = super::board_display::clip_segment(rect, a, b) else {
                continue;
            };
            painter.extend(egui::Shape::dashed_line(
                &[a, b],
                Stroke::new(1., ink),
                3.,
                4.,
            ));
            // The name at the end of the line nearest the right margin.
            let end = if a.x > b.x { a } else { b };
            let drawn = paint_pill(
                painter,
                &colors,
                end + Vec2::new(-8., 0.),
                egui::Align2::RIGHT_CENTER,
                i18n::tr(ui_lang, name).to_uppercase(),
                colors.pill_stroke,
                colors.muted,
            );
            label_rects.push(drawn);
        }
        label_rects
    }

    /// Docked 1-line status bar along the bottom of the 2D pane: active tool glyph in fuchsia,
    /// its name, shortcut key, concise hint, and right-aligned modifier hints. Sits outside
    /// the drawing canvas so nothing floats over the pattern pieces.
    fn paint_active_tool_bar(&self, ui: &egui::Ui, bar: egui::Rect) {
        if bar.height() < 16. || bar.width() < 80. {
            return;
        }
        let palette = active_tool_bar_colors(ui.visuals());
        let painter = ui.painter_at(bar);
        painter.rect_filled(bar, 0., palette.background);
        painter.line_segment(
            [bar.left_top(), bar.right_top()],
            Stroke::new(1., palette.border),
        );
        let Some((icon, label, keys)) = self.active_tool_2d() else {
            return;
        };
        let keys_full = format!("{} {keys}", i18n::tr(self.prefs.language, label))
            .trim()
            .to_owned();
        let ui_lang = self.prefs.language;
        let mac = cfg!(target_os = "macos");
        let y = bar.center().y;

        let chip_width = |g: &std::sync::Arc<egui::Galley>| (g.size().x + 8.).max(17.);
        let paint_chip = |left_x: f32, g: std::sync::Arc<egui::Galley>| {
            let w = chip_width(&g);
            let r = egui::Rect::from_min_size(egui::pos2(left_x, y - 8.5), Vec2::new(w, 17.));
            painter.rect_filled(r, 3., palette.chip_fill);
            painter.rect_stroke(
                r,
                3.,
                Stroke::new(1., palette.chip_border),
                egui::StrokeKind::Inside,
            );
            painter.galley(r.center() - g.size() * 0.5, g, palette.ink);
            r.right()
        };

        // Left: icon, tool name and shortcut key.
        let mut x = bar.left() + 10.;
        super::icons::glyph(
            &painter,
            egui::Rect::from_center_size(egui::pos2(x + 7., y), Vec2::splat(14.)),
            icon,
            palette.accent,
            1.4,
        );
        x += 20.;
        // A long (Spanish) tool name is cut with an ellipsis, never by the bar's edge.
        let mut name = egui::text::LayoutJob::single_section(
            i18n::tr(ui_lang, label).to_owned(),
            egui::TextFormat::simple(egui::FontId::proportional(11.5), palette.ink),
        );
        name.wrap = egui::text::TextWrapping::truncate_at_width((bar.width() * 0.4).max(60.));
        let name = painter.layout_job(name);
        let name_w = name.size().x;
        painter.galley(egui::pos2(x, y - name.size().y * 0.5), name, palette.ink);
        x += name_w + 6.;
        if !keys.is_empty() {
            let key_g = painter.layout_no_wrap(keys, egui::FontId::monospace(9.5), palette.ink);
            x = paint_chip(x, key_g) + 8.;
        }

        // Right: modifier key hints that fit comfortably without colliding with the tool name.
        let drafting = !self.authoring.draft.is_empty();
        let modifiers: Vec<_> = super::window_tools::tool_modifiers(self.authoring.tool, drafting)
            .into_iter()
            .map(|(k, text)| {
                (
                    painter.layout_no_wrap(
                        super::window_tools::modifier_key(k, mac).to_owned(),
                        egui::FontId::monospace(9.5),
                        palette.ink,
                    ),
                    painter.layout_no_wrap(
                        i18n::tr(ui_lang, text).to_owned(),
                        egui::FontId::proportional(10.5),
                        palette.muted,
                    ),
                )
            })
            .collect();
        let mut right_edge = bar.right() - 10.;
        let min_left_guard = x + 12.;
        // Place modifiers right-to-left, dropping trailing ones only on very narrow panes.
        let mut placed = Vec::with_capacity(modifiers.len());
        let mut total_mod_w = 0.;
        for (k, t) in modifiers {
            let item_w =
                chip_width(&k) + 4. + t.size().x + if placed.is_empty() { 0. } else { 10. };
            if right_edge - (total_mod_w + item_w) < min_left_guard {
                break;
            }
            total_mod_w += item_w;
            placed.push((k, t));
        }
        if !placed.is_empty() {
            let mut mx = right_edge - total_mod_w;
            right_edge = mx - 12.;
            for (i, (k, t)) in placed.into_iter().enumerate() {
                if i > 0 {
                    mx += 10.;
                }
                mx = paint_chip(mx, k) + 4.;
                let tw = t.size().x;
                painter.galley(egui::pos2(mx, y - t.size().y * 0.5), t, palette.muted);
                mx += tw;
            }
        }

        // Middle: concise hint truncated cleanly in whatever horizontal room remains.
        let hint_room = right_edge - x;
        if hint_room > 48. {
            let mut hint = egui::text::LayoutJob::single_section(
                self.board_hint_text(),
                egui::TextFormat::simple(egui::FontId::proportional(11.), palette.muted),
            );
            hint.wrap = egui::text::TextWrapping::truncate_at_width(hint_room);
            let hint = painter.layout_job(hint);
            let shown =
                egui::Rect::from_min_size(egui::pos2(x, y - hint.size().y * 0.5), hint.size());
            let elided = hint.elided;
            painter.galley(shown.min, hint, palette.muted);
            if elided {
                // The whole hint on hover, when the bar had to cut it.
                ui.interact(shown, ui.id().with("tool-hint"), egui::Sense::hover())
                    .on_hover_text(self.board_hint_text());
            }
        }
        // The tool's full name and key, also when the name was cut.
        ui.interact(
            egui::Rect::from_min_max(bar.min, egui::pos2(bar.left() + 30. + name_w, bar.bottom())),
            ui.id().with("tool-name"),
            egui::Sense::hover(),
        )
        .on_hover_text(keys_full);
    }

    /// Each piece's extent on the board, metres: its cutting line when it has one, else its
    /// outline, turned and placed as the board draws it.
    fn board_piece_boxes(&self) -> Vec<[DVec2; 2]> {
        (0..self.project.template.panels.len())
            .filter_map(|i| {
                let panel = &self.project.template.panels[i];
                let ring = match self.board_polygon(i) {
                    Some(poly) => match poly.cutting_contour().ok().flatten() {
                        Some(contour) => contour.outer,
                        None => poly.outer_points().ok()?,
                    },
                    None => {
                        let (lo, hi) = outline_bounds(panel);
                        vec![lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)]
                    }
                };
                let (origin, angle) = (self.board_origin(i), self.board_angle(i));
                let placed: Vec<DVec2> = ring
                    .iter()
                    .map(|p| origin + authoring::rotate_2d(*p, angle))
                    .collect();
                fashioncraft::authoring::arrange2d::bounds(&placed).map(|(lo, hi)| [lo, hi])
            })
            .collect()
    }

    /// The 1:1 print tiles over the board: the pages the pieces print on as arranged here,
    /// named A1, B1…, with their margins, registration marks where pages meet, matching
    /// diamonds on joined edges and one 100 mm test square. Pages with no piece are drawn
    /// faint: the print leaves them out. Presentation only.
    fn paint_print_tiles(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        colors: &super::board_display::BoardColors,
    ) {
        use super::board_display::{TILE_TEST_SQUARE_M, page_used, test_square_corner, tile_name};
        let display = self.prefs.pattern_display;
        let pieces = self.board_piece_boxes();
        let Some((lo, hi)) = pieces
            .iter()
            .map(|b| (b[0], b[1]))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
        else {
            return;
        };
        let Some(grid) =
            super::board_display::tile_grid(lo, hi, display.print_paper, display.print_landscape)
        else {
            return;
        };
        let board = &self.authoring.board;
        let ui_lang = self.prefs.language;
        let screen = |p: DVec2| board.screen(rect, p);
        let quad = |[a, b]: [DVec2; 2]| {
            vec![
                screen(a),
                screen(DVec2::new(b.x, a.y)),
                screen(b),
                screen(DVec2::new(a.x, b.y)),
            ]
        };
        // The paper: the pages' printable areas inside a band of margin all round.
        let whole = [
            grid.page(0, 0)[0],
            grid.page(grid.rows - 1, grid.columns - 1)[1],
        ];
        let paper = [
            whole[0] - DVec2::splat(grid.margin),
            whole[1] + DVec2::splat(grid.margin),
        ];
        painter.add(egui::Shape::convex_polygon(
            quad(paper),
            colors.sheet,
            Stroke::new(1., colors.sheet_line.gamma_multiply(0.5)),
        ));
        let px = f64::from(board.scale);
        let mut used_pages = 0;
        let mut first_used = None;
        for row in 0..grid.rows {
            for column in 0..grid.columns {
                let page = grid.page(row, column);
                let used = page_used(page, &pieces);
                if used {
                    used_pages += 1;
                    if first_used.is_none() {
                        first_used = Some(page);
                    }
                }
                let line = if used {
                    colors.sheet_line
                } else {
                    colors.sheet_line.gamma_multiply(0.4)
                };
                let corners = quad(page);
                let mut closed = corners.clone();
                closed.push(corners[0]);
                painter.add(egui::Shape::line(closed, Stroke::new(1., line)));
                // The page name in its top-left corner, while there is room to read it.
                if grid.tile.min_element() * px >= 40. {
                    painter.text(
                        screen(page[0]) + Vec2::new(4., 3.),
                        egui::Align2::LEFT_TOP,
                        tile_name(row, column),
                        egui::FontId::monospace(9.5),
                        if used {
                            colors.sheet_mark
                        } else {
                            colors.sheet_mark.gamma_multiply(0.5)
                        },
                    );
                }
            }
        }
        // Registration marks where pages meet, and a diamond at the middle of every joined
        // edge, as the printed pages carry to be butted together.
        if grid.tile.min_element() * px >= 24. {
            let stroke = Stroke::new(1., colors.sheet_mark);
            for row in 0..=grid.rows {
                for column in 0..=grid.columns {
                    let at =
                        screen(grid.origin + DVec2::new(column as f64, row as f64) * grid.tile);
                    painter.circle_stroke(at, 3.5, stroke);
                    painter.line_segment([at - Vec2::new(6., 0.), at + Vec2::new(6., 0.)], stroke);
                    painter.line_segment([at - Vec2::new(0., 6.), at + Vec2::new(0., 6.)], stroke);
                }
            }
            let diamond = |at: egui::Pos2| {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        at - Vec2::new(0., 4.5),
                        at + Vec2::new(4.5, 0.),
                        at + Vec2::new(0., 4.5),
                        at - Vec2::new(4.5, 0.),
                    ],
                    colors.background,
                    stroke,
                ));
            };
            for row in 0..grid.rows {
                for column in 1..grid.columns {
                    diamond(screen(
                        grid.origin + DVec2::new(column as f64, row as f64 + 0.5) * grid.tile,
                    ));
                }
            }
            for row in 1..grid.rows {
                for column in 0..grid.columns {
                    diamond(screen(
                        grid.origin + DVec2::new(column as f64 + 0.5, row as f64) * grid.tile,
                    ));
                }
            }
        }
        // One 100 mm test square on the first page used, in its freest corner, with its
        // halves marked: measured on the print, it must be 100 mm.
        if let Some(page) = first_used
            && let Some(at) = test_square_corner(page, TILE_TEST_SQUARE_M, 0.004, &pieces)
            && TILE_TEST_SQUARE_M * px >= 30.
        {
            let side = TILE_TEST_SQUARE_M;
            let stroke = Stroke::new(1.25, colors.sheet_mark);
            let mut closed = quad([at, at + DVec2::splat(side)]);
            closed.push(closed[0]);
            painter.add(egui::Shape::line(closed, stroke));
            let half = at + DVec2::splat(side * 0.5);
            painter.add(egui::Shape::line(
                vec![
                    screen(DVec2::new(at.x, half.y)),
                    screen(half),
                    screen(DVec2::new(half.x, at.y)),
                ],
                Stroke::new(1., colors.sheet_mark),
            ));
            painter.text(
                screen(at + DVec2::new(side * 0.75, side * 0.75)),
                egui::Align2::CENTER_CENTER,
                "100 mm",
                egui::FontId::monospace(10.),
                colors.sheet_mark,
            );
        }
        // What the tiles are, above their top-left corner.
        let orientation = if display.print_landscape {
            i18n::tr(ui_lang, "landscape")
        } else {
            i18n::tr(ui_lang, "portrait")
        };
        let total = grid.rows * grid.columns;
        let pages = match ui_lang {
            i18n::Language::Spanish => {
                let unit = if total == 1 { "página" } else { "páginas" };
                format!("{used_pages} de {total} {unit}")
            }
            i18n::Language::Chinese => format!("{used_pages}/{total} 页"),
            i18n::Language::Portuguese => {
                let unit = if total == 1 { "página" } else { "páginas" };
                format!("{used_pages} de {total} {unit}")
            }
            i18n::Language::English => {
                let unit = if total == 1 { "page" } else { "pages" };
                format!("{used_pages} of {total} {unit}")
            }
        };
        paint_pill(
            painter,
            colors,
            screen(paper[0]) + Vec2::new(0., -6.),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "{} · {orientation} · {} × {} · {pages} · 1:1",
                i18n::tr(ui_lang, display.print_paper.label()),
                grid.columns,
                grid.rows
            ),
            colors.sheet_line,
            colors.pill_text,
        );
    }

    pub(super) fn board_polygon(&self, i: usize) -> Option<&PolygonPattern> {
        let p = &self.project.template.panels[i];
        self.authoring
            .board
            .shape
            .as_ref()
            .filter(|(id, _)| id == &p.id)
            .map(|(_, poly)| poly)
            .or_else(|| self.authoring.board.group_shapes.get(&p.id))
            .or(p.polygon.as_ref())
    }
    /// Candidate geometry for the current frame: the draft plus every displayed
    /// panel, with the points being dragged excluded so a drag cannot snap to
    /// itself. Panel points are local rest coordinates, so they are mapped
    /// through the panel's presentational board transform first.
    /// Contour points of the pieces being laid out (moved by `delta` from their stored layout)
    /// and of every other piece, in board coordinates, for the layout smart guide.
    fn layout_points(&self, moving: &[String], delta: DVec2) -> (Vec<DVec2>, Vec<DVec2>) {
        let (mut dragged, mut others) = (Vec::new(), Vec::new());
        for (i, panel) in self.project.template.panels.iter().enumerate() {
            let Some(poly) = self.board_polygon(i) else {
                continue;
            };
            let angle = self.board_angle(i);
            if moving.contains(&panel.id) {
                let origin = authoring::layout(&self.project.template, i) + delta;
                dragged.extend(
                    poly.points
                        .iter()
                        .map(|uv| origin + authoring::rotate_2d(*uv, angle)),
                );
            } else {
                let origin = self.board_origin(i);
                others.extend(
                    poly.points
                        .iter()
                        .map(|uv| origin + authoring::rotate_2d(*uv, angle)),
                );
            }
        }
        (dragged, others)
    }
    pub(super) fn snap_geometry_for(&self, dragging: Option<(&str, &[usize])>) -> SnapGeometry {
        let mut geometry = SnapGeometry::default();
        geometry.points.extend(self.authoring.draft.iter().copied());
        for pair in self.authoring.draft.windows(2) {
            geometry.segments.push([pair[0], pair[1]]);
        }
        if self.prefs.pattern_display.guides {
            geometry.guides.extend(
                self.project
                    .board_guides
                    .lines
                    .iter()
                    .map(|line| (line.axis, line.position_m)),
            );
        }
        if self.authoring.replace || self.authoring.tool == Tool::InternalLine {
            return geometry;
        }
        for (i, panel) in self.project.template.panels.iter().enumerate() {
            let Some(poly) = self.board_polygon(i) else {
                continue;
            };
            let origin = self.board_origin(i);
            let angle = self.board_angle(i);
            let placed = |uv: DVec2| -> DVec2 { origin + authoring::rotate_2d(uv, angle) };
            let excluded = |k: usize| {
                dragging.is_some_and(|(id, points)| id == panel.id && points.contains(&k))
                    || (dragging.is_some() && self.authoring.board.point_selected(&panel.id, k))
            };
            for (k, point) in poly.points.iter().enumerate() {
                if !excluded(k) {
                    geometry.points.push(placed(*point));
                }
            }
            for k in 0..poly.points.len() {
                if excluded(k) || excluded((k + 1) % poly.points.len()) {
                    continue;
                }
                geometry.segments.push([
                    placed(poly.points[k]),
                    placed(poly.points[(k + 1) % poly.points.len()]),
                ]);
            }
        }
        geometry
    }
    fn fit_board(&mut self, rect: egui::Rect) {
        let mut corners = Vec::with_capacity(self.project.template.panels.len() * 4);
        for (i, p) in self.project.template.panels.iter().enumerate() {
            let origin = authoring::layout(&self.project.template, i);
            corners.extend(
                [
                    DVec2::ZERO,
                    DVec2::new(p.pattern.width, 0.),
                    DVec2::new(p.pattern.width, p.pattern.height),
                    DVec2::new(0., p.pattern.height),
                ]
                .map(|corner| origin + authoring::rotate_2d(corner, p.layout_rotation_degrees)),
            );
        }
        self.authoring.board.fit_corners(rect, &corners);
    }
    fn selected_board_corners(&self) -> Vec<DVec2> {
        let mut selected = self.selected_panels();
        if selected.is_empty() && !self.authoring.selection.panels.is_empty() {
            selected = self.authoring.selection.panels.iter().cloned().collect();
        }
        if selected.is_empty() {
            return Vec::new();
        }
        let mut corners = Vec::new();
        for (i, p) in self.project.template.panels.iter().enumerate() {
            if !selected.iter().any(|id| id == &p.id) {
                continue;
            }
            let origin = self.board_origin(i);
            let angle = self.board_angle(i);
            let place = |uv: DVec2| origin + authoring::rotate_2d(uv, angle);
            if let Some(poly) = &p.polygon {
                if let Ok(outer) = poly.outer_points() {
                    corners.extend(outer.into_iter().map(place));
                } else {
                    corners.extend(poly.points.iter().copied().map(place));
                }
                for line in &poly.lines {
                    corners.extend(line.points.iter().copied().map(place));
                }
            } else {
                corners.extend(
                    [
                        DVec2::ZERO,
                        DVec2::new(p.pattern.width, 0.),
                        DVec2::new(p.pattern.width, p.pattern.height),
                        DVec2::new(0., p.pattern.height),
                    ]
                    .map(place),
                );
            }
        }
        corners
    }
    pub(super) fn frame_board_action(&mut self, rect: egui::Rect) {
        let selected_corners = self.selected_board_corners();
        if !selected_corners.is_empty()
            && !self.authoring.board.close_to_fit(rect, &selected_corners)
        {
            self.authoring.board.fit_corners(rect, &selected_corners);
        } else {
            self.fit_board(rect);
        }
    }
    pub(super) fn board_hit(&self, rect: egui::Rect, pos: egui::Pos2) -> Option<Hit> {
        let mut edge = None;
        let mut body = None;
        let mut best = if self.authoring.tool == Tool::Sew && self.authoring.sewing.partial {
            SNAP_POINT_PX
        } else {
            9.
        };
        let lines_locked = self.project.template.internal_lines_locked;
        for i in (0..self.project.template.panels.len()).rev() {
            let p = &self.project.template.panels[i];
            // Locked pieces are invisible to board picking, outline and lines alike.
            if self.board_locked(&p.id) {
                continue;
            }
            let origin = self.board_origin(i);
            let angle = self.board_angle(i);
            let point = |uv| {
                self.authoring
                    .board
                    .screen(rect, origin + authoring::rotate_2d(uv, angle))
            };
            if self.authoring.tool == Tool::Edit
                && self.authoring.selected.as_ref() == Some(&p.id)
                && point(self.rotation_handle(i)).distance(pos) < 11.
            {
                return Some(Hit {
                    index: i,
                    part: Part::Rotation,
                });
            }
            let Some(poly) = self.board_polygon(i) else {
                continue;
            };
            if self.authoring.tool == Tool::Edit
                && self.authoring.selected.as_ref() == Some(&p.id)
                && !lines_locked
            {
                for (l, line) in poly.lines.iter().enumerate() {
                    if self
                        .authoring
                        .edge
                        .as_ref()
                        .is_some_and(|e| e.panel == p.id && e.edge.as_ref() == Some(&line.id))
                    {
                        for (k, uv) in line.points.iter().enumerate() {
                            for (at, part) in [
                                (*uv, Part::LineAnchor(l, k)),
                                (*uv + line.tangents[k], Part::LineHandle(l, k)),
                            ] {
                                if point(at).distance(pos) < 8. {
                                    return Some(Hit { index: i, part });
                                }
                            }
                        }
                    }
                }
            }
            if self.authoring.tool == Tool::Edit {
                // Any displayed point can be grabbed directly: selecting a piece
                // and moving one of its points must be a single gesture, never a
                // tool or panel re-selection.
                for (k, uv) in poly.points.iter().enumerate() {
                    if point(*uv).distance(pos) < SNAP_POINT_PX {
                        return Some(Hit {
                            index: i,
                            part: Part::Anchor(k),
                        });
                    }
                }
            }
            if self.authoring.tool == Tool::Edit
                && self.authoring.selected.as_ref() == Some(&p.id)
                && let Some(e) = self.authoring.edge.as_ref().filter(|e| e.panel == p.id)
                && let Some(k) = poly
                    .edges
                    .iter()
                    .position(|name| Some(name) == e.edge.as_ref())
                && let Some(controls) = poly.curves.get(&poly.edges[k])
            {
                for (j, uv) in controls.iter().enumerate() {
                    if point(*uv).distance(pos) < 9. {
                        return Some(Hit {
                            index: i,
                            part: Part::Handle(k, j),
                        });
                    }
                }
            }
            let mut contour = vec![];
            for k in 0..poly.points.len() {
                let Ok(points) = poly.edge_points(k) else {
                    continue;
                };
                for pair in points.windows(2) {
                    let d = segment_distance(pos, point(pair[0]), point(pair[1]));
                    if d < best {
                        best = d;
                        edge = Some(Hit {
                            index: i,
                            part: Part::Edge(k),
                        });
                    }
                }
                contour.extend_from_slice(&points[..points.len() - 1]);
            }
            if body.is_none()
                && inside(
                    authoring::rotate_2d(self.authoring.board.world(rect, pos) - origin, -angle),
                    &contour,
                )
                && !poly.holes.iter().any(|h| {
                    inside(
                        authoring::rotate_2d(
                            self.authoring.board.world(rect, pos) - origin,
                            -angle,
                        ),
                        &h.points,
                    )
                })
            {
                body = Some(Hit {
                    index: i,
                    part: Part::Body,
                });
            }
            if let Ok(paths) = poly.paths() {
                for (name, points) in paths.into_iter().skip(poly.edges.len()) {
                    if lines_locked && poly.lines.iter().any(|line| line.id == name) {
                        continue;
                    }
                    for pair in points.windows(2) {
                        let d = segment_distance(pos, point(pair[0]), point(pair[1]));
                        if d < best {
                            best = d;
                            edge = Some(Hit {
                                index: i,
                                part: Part::Path(name.clone()),
                            });
                        }
                    }
                }
            }
        }
        edge.or(body)
    }
    pub(super) fn edge_properties(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        let Some(edge) = self.authoring.edge.clone() else {
            return;
        };
        let Some(p) = self
            .project
            .template
            .panels
            .iter()
            .find(|p| p.id == edge.panel)
        else {
            return;
        };
        let Some(mut poly) = p.polygon.clone() else {
            return;
        };
        let Some(k) = poly
            .edges
            .iter()
            .position(|n| Some(n) == edge.edge.as_ref())
        else {
            return;
        };
        ui.label(i18n::trf!("Boundary: {}", poly.edges[k]));
        let length = poly
            .edge_points(k)
            .unwrap_or_default()
            .windows(2)
            .map(|p| p[0].distance(p[1]))
            .sum::<f64>();
        ui.small(i18n::trf!(
            "{:.1} mm · same selection in 2D / 3D",
            length * 1000.
        ));
        if self.authoring.tool == Tool::Edit {
            let curved = poly.curves.contains_key(&poly.edges[k]);
            if ui
                .button(if curved {
                    i18n::tr(ui_lang, "Convert to straight segment")
                } else {
                    i18n::tr(ui_lang, "Add Bézier handles")
                })
                .clicked()
            {
                if curved {
                    poly.curves.remove(&poly.edges[k]);
                } else {
                    let a = poly.points[k];
                    let b = poly.points[(k + 1) % poly.points.len()];
                    poly.curves.insert(
                        poly.edges[k].clone(),
                        [a.lerp(b, 1. / 3.), a.lerp(b, 2. / 3.)],
                    );
                }
                self.edit(Command::Shape {
                    panel: edge.panel.clone(),
                    polygon: poly.clone(),
                });
            }
            ui.small(i18n::tr(
                ui_lang,
                "Drag the points or handles on the 2D plane.",
            ));
        }
        self.marking_properties(ui, &edge.panel, &poly, &poly.edges[k]);
        ui.separator();
    }

    /// Seam allowance and notches for the selected outer boundary. Absorbed into
    /// the same property panel as the boundary tools so selection stays shared
    /// between the 2D and 3D views.
    fn marking_properties(
        &mut self,
        ui: &mut egui::Ui,
        panel: &str,
        polygon: &PolygonPattern,
        name: &str,
    ) {
        let mut targets = Vec::new();
        let command = super::authoring_ui::marking_controls(
            ui,
            panel,
            polygon,
            name,
            &mut self.authoring.markings,
            &mut targets,
        );
        for (target, rect) in targets {
            self.smoke_target_ui(ui, &target, rect);
        }
        if let Some(command) = command {
            self.edit(command);
        }
    }
    pub(super) fn patterns(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        // The grid's fine step, as the board draws it at this zoom.
        let detail = if self.prefs.pattern_display.grid {
            format!(
                "{} {:.0} mm",
                super::i18n::tr(ui_lang, "Grid"),
                if self.authoring.board.scale < 140. {
                    250.
                } else {
                    50.
                }
            )
        } else {
            String::new()
        };
        let header = super::chrome::view_header(
            ui,
            super::i18n::tr(self.prefs.language, "2D patterns"),
            &detail,
            self.prefs.workspace.mode == super::layout::ViewMode::Patterns,
            false,
            super::i18n::tr(
                ui_lang,
                super::view_controls::hint_2d_view(self.prefs.navigation),
            ),
            ui_lang,
        );
        if header.expand {
            self.prefs
                .workspace
                .toggle_focus(super::layout::ViewMode::Patterns);
        }
        let frame_clicked = header.fit;
        egui::Popup::menu(&header.settings).show(|ui| {
            ui.set_max_width(300.);
            // Taller than small windows: scroll instead of cutting the menu off.
            let room = (ui.ctx().content_rect().height() - 120.).max(200.);
            egui::ScrollArea::vertical()
                .id_salt("pattern-display-menu")
                .max_height(room)
                .min_scrolled_height(room)
                .show(ui, |ui| {
            ui.strong(i18n::tr(ui_lang, "PATTERN DISPLAY"));
            let snap_label = i18n::trf!("Snap to {} mm", self.authoring.board.snap_grid_mm());
            ui.checkbox(&mut self.authoring.board.snap, snap_label);
            ui.checkbox(&mut self.authoring.board.smart_guides, i18n::tr(ui_lang, "Smart guides"))
                .on_hover_text(i18n::tr(ui_lang, "Line dragged points and pieces up with the points around them · Ctrl: off while held"));
            ui.checkbox(&mut self.authoring.board.snap_pattern, i18n::tr(ui_lang, "Snap to pattern"))
                .on_hover_text(i18n::tr(ui_lang, "Snap to pattern points, segment midpoints and lines"));
            let display = &mut self.prefs.pattern_display;
            ui.checkbox(&mut display.names, i18n::tr(ui_lang, "Piece names"));
            ui.checkbox(&mut display.grain, i18n::tr(ui_lang, "Grain lines"))
                .on_hover_text(i18n::tr(ui_lang, "Draws each piece's grain line with arrows at both ends, turned with the piece"));
            ui.checkbox(&mut display.lengths, i18n::tr(ui_lang, "Segment lengths"))
                .on_hover_text(i18n::tr(ui_lang, "Rest length of every outline segment, in millimetres; off, only the selected piece shows them"));
            ui.checkbox(&mut display.seam_chips, i18n::tr(ui_lang, "Seam chips"))
                .on_hover_text(i18n::tr(ui_lang, "A numbered chip in each seam's colour beside its sewn edges, the same number on both sides"));
            ui.checkbox(&mut display.seam_lines, i18n::tr(ui_lang, "Seam guide lines"))
                .on_hover_text(i18n::tr(ui_lang, "Dashed lines between the sewn sides of every seam; the chosen or hovered seam always shows them"));
            ui.checkbox(&mut display.grid, i18n::tr(ui_lang, "Grid"));
            // The board surface: only the 2D canvas changes, the panels keep the theme.
            ui.horizontal(|ui| {
                ui.label(i18n::tr(ui_lang, "Board"));
                ui.selectable_value(&mut display.paper, false, i18n::tr(ui_lang, "Graphite"))
                    .on_hover_text(i18n::tr(ui_lang, "The dark drafting board"));
                ui.selectable_value(&mut display.paper, true, i18n::tr(ui_lang, "Paper / cutting table"))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "A light cutting-table sheet for the 2D board only; menus and panels stay as they are",
                    ));
            });
            ui.checkbox(&mut display.measurements, i18n::tr(ui_lang, "2D measurements")).on_hover_text(
                i18n::tr(ui_lang, "Distances to the outline from the cursor while drawing an internal line, and from the selected internal line"),
            );
            ui.checkbox(&mut display.silhouette, i18n::tr(ui_lang, "Avatar silhouette")).on_hover_text(
                i18n::tr(ui_lang, "Front view of the avatar at the board origin, behind the pieces"),
            );
            ui.checkbox(&mut display.print_tiles, i18n::tr(ui_lang, "Print tiles 1:1")).on_hover_text(
                i18n::tr(ui_lang, "The pages the pieces print on at actual size, as arranged on the board: page names, margins, registration marks and a 100 mm test square. The saved PDF lays the pieces out on its own sheet."),
            );
            if display.print_tiles {
                ui.horizontal(|ui| {
                    ui.add_space(18.);
                    for paper in super::board_display::TilePaper::ALL {
                        ui.selectable_value(
                            &mut display.print_paper,
                            paper,
                            i18n::tr(ui_lang, paper.label()),
                        );
                    }
                });
                ui.horizontal(|ui| {
                    ui.add_space(18.);
                    ui.selectable_value(&mut display.print_landscape, false, i18n::tr(ui_lang, "Portrait"));
                    ui.selectable_value(&mut display.print_landscape, true, i18n::tr(ui_lang, "Landscape"));
                });
            }
            self.lock_controls(ui);
            self.guide_display_controls(ui);
            self.media_controls(ui);
            ui.separator();
            super::view_controls::board_bar(ui, &mut self.authoring.board, self.prefs.navigation);
                });
        });
        self.window_tools(ui, false);
        let (outer, _) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::splat(1.)),
            egui::Sense::hover(),
        );
        let (rect, rail_rect, status_rect) = split_board_chrome(outer);
        // What the tool needs right now floats at the bottom of the board canvas (above the
        // docked status bar and left of the right icon rail) instead of pushing it down.
        let ctx = ui.ctx().clone();
        super::workspace::floating_capsule(&ctx, "board-capsule", rect, |ui| {
            if self.authoring.tool == Tool::Draw && self.authoring.board.freehand.enabled {
                self.freehand_controls(ui);
            }
            if self.authoring.tool == Tool::InternalLine {
                let target = self
                    .authoring
                    .drafting
                    .line_panel
                    .as_deref()
                    .map(|id| {
                        self.project
                            .template
                            .panels
                            .iter()
                            .find(|p| p.id == id)
                            .map_or_else(
                                || id.to_owned(),
                                |p| i18n::piece_display_name(ui_lang, &p.name),
                            )
                    })
                    .unwrap_or_else(|| i18n::tr_ui("Click a panel or boundary").to_owned());
                ui.small(i18n::trf!(
                    "Internal line → {target} · Enter: finish · Esc: cancel",
                    target = target
                ));
            }
            if self.authoring.tool == Tool::Measure {
                ui.small(i18n::tr(ui_lang, "2D ruler · two clicks · third click: new measurement · Esc: clear · Ctrl: no snap. Board distance, not a 3D surface tape."));
            }
            if !self.authoring.draft.is_empty()
                && matches!(self.authoring.tool, Tool::Draw | Tool::InternalLine)
            {
                ui.horizontal(|ui| {
                    let internal = self.authoring.tool == Tool::InternalLine;
                    let create = ui.add_enabled(
                        self.authoring.draft.len() >= if internal { 2 } else { 3 },
                        egui::Button::new(if internal {
                            i18n::tr(ui_lang, "Finish line")
                        } else {
                            i18n::tr(ui_lang, "Close contour")
                        }),
                    );
                    self.smoke_target("create", create.rect.center());
                    if create.clicked() {
                        if internal {
                            self.finish_internal_line();
                        } else {
                            self.create_polygon();
                        }
                    }
                    if internal
                        && ui
                            .add_enabled(
                                self.authoring.draft.len() >= 3,
                                egui::Button::new(i18n::tr(ui_lang, "Close shape")),
                            )
                            .clicked()
                    {
                        self.finish_internal_line_closed(true);
                    }
                    if ui.small_button(i18n::tr(ui_lang, "Cancel")).clicked() {
                        self.authoring.draft.clear();
                        self.authoring.tangents.clear();
                        self.authoring.replace = false;
                        self.authoring.error = None;
                        self.authoring.board.clear_preview();
                    }
                });
            }
            if matches!(self.authoring.tool, Tool::Draw | Tool::InternalLine)
                && let Some(err) = &self.authoring.error
            {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    i18n::status(ui_lang, err).as_ref(),
                );
            }
            self.arrange_toolbar(ui);
            self.sewing_strip(ui, false);
            self.guide_toolbar(ui);
            self.grading_size_bar(ui);
        });
        // A trace may reveal contextual controls above the canvas mid-gesture.
        // Keep pointer ownership independent of the surrounding widget count.
        let response = ui.interact(
            rect,
            ui.id().with("pattern-canvas"),
            egui::Sense::click_and_drag(),
        );
        self.authoring.board.media.last_rect = Some(rect);
        self.board_display_rail(ui, &ctx, rail_rect);
        self.paint_active_tool_bar(ui, status_rect);
        self.drive_board_capture(ui.ctx());
        if !self.authoring.board.fitted {
            self.fit_board(rect);
        }
        if frame_clicked {
            self.frame_board_action(rect);
        }
        self.authoring.selection.board_rect = Some(rect);
        // Bare board, clear of the scale bar and of the floating capsule at the bottom.
        self.smoke_target("canvas_confirm", rect.left_bottom() + Vec2::new(30., -120.));
        if let Some((i, poly)) = self
            .project
            .template
            .panels
            .iter()
            .enumerate()
            .find(|(_, p)| Some(&p.id) == self.authoring.selected.as_ref())
            .and_then(|(i, p)| p.polygon.as_ref().map(|poly| (i, poly)))
        {
            let corners: Vec<_> = poly
                .points
                .iter()
                .map(|p| {
                    self.authoring.board.screen(
                        rect,
                        self.board_origin(i) + authoring::rotate_2d(*p, self.board_angle(i)),
                    )
                })
                .collect();
            let bounds = egui::Rect::from_points(&corners).expand(16.);
            self.smoke_target("lasso_points", bounds.left_top());
            self.smoke_target("box_points", bounds.left_top());
            self.smoke_target("selection_end", bounds.right_bottom());
        }
        if self.authoring.radial.blocked
            || self.quick.blocked
            || self.authoring.selection.board_menu_blocked
        {
            self.paint_board(ui, rect, &response);
            return;
        }
        if self.authoring.tool == Tool::Draw && self.authoring.board.freehand.enabled {
            self.freehand_canvas(ui, rect, &response);
            return;
        }
        if response.secondary_clicked()
            && !self.authoring.board.gesture_active()
            && self.authoring.drag.is_none()
            && let Some(at) = response.interact_pointer_pos()
        {
            if self.try_open_board_selection_menu(ui.ctx(), rect, at) {
                self.paint_board(ui, rect, &response);
                return;
            }
            self.authoring.radial.open(ui.ctx(), at);
            self.paint_board(ui, rect, &response);
            return;
        }
        self.sewing_wheel(&response);
        super::view_controls::board_interact(
            &mut self.authoring.board,
            rect,
            &response,
            self.prefs.navigation,
        );
        if self.trim_place_board(rect, &response)
            || self.texture_edit_board(rect, &response)
            || self.steam_interaction(rect, &response)
        {
            self.authoring.board.hover_snap = None;
            self.paint_board(ui, rect, &response);
            return;
        }
        if self.guide_interaction(ui, rect, &response) {
            self.authoring.board.hover_snap = None;
            self.paint_board(ui, rect, &response);
            return;
        }
        // Resolve the snap and the insert target once per frame, so the
        // indicator, the click and the drag all agree on the same point.
        let hover_snap = response.hover_pos().map(|pos| {
            let (angle_lock, suspended) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
            let geometry = self.snap_geometry_for(None);
            let reference = self.authoring.draft.last().copied();
            self.authoring
                .board
                .resolve_snap(rect, pos, &geometry, reference, angle_lock, suspended)
        });
        self.authoring.board.hover_snap = hover_snap;
        self.authoring.board.insert_hint = if self.authoring.tool == Tool::Edit {
            response
                .hover_pos()
                .and_then(|pos| self.segment_hit(rect, pos))
        } else {
            None
        };
        let hud_open = self.numeric_hud_tick(ui.ctx(), rect, &response);
        if self.authoring.tool == Tool::Graphic {
            self.graphic_tool_events(&response, rect);
        } else if self.authoring.tool == Tool::WalkSeam {
            self.seam_walk_events(&response, rect);
        } else if !hud_open
            && !matches!(self.authoring.tool, Tool::Inspect | Tool::Measure)
            && !self.sewing_canvas_confirm(&response)
        {
            self.board_events(&response, rect);
        }
        self.paint_board(ui, rect, &response);
        if hud_open {
            self.numeric_hud_show(ui.ctx(), rect);
        }
        if self.authoring.tool == Tool::Graphic {
            self.paint_graphic_handles(ui, rect);
        }
        if self.authoring.tool == Tool::WalkSeam {
            self.paint_seam_walk(ui, rect);
        }
        if self.authoring.tool == Tool::Measure {
            self.measure_board(ui, rect, &response);
        }
        if let Some(Drag::Marquee {
            start,
            current,
            points,
            path,
            ..
        }) = &self.authoring.board.drag
        {
            let painter = ui.painter().with_clip_rect(rect);
            let r = egui::Rect::from_two_pos(*start, *current);
            let color = Color32::from_rgb(57, 145, 238);
            if path.is_empty() {
                painter.rect_filled(r, 2., color.gamma_multiply(0.12));
                painter.rect_stroke(r, 2., Stroke::new(1.5, color), egui::StrokeKind::Inside);
            } else {
                let mut outline = path.clone();
                outline.push(*current);
                painter.add(egui::Shape::closed_line(outline, Stroke::new(2., color)));
            }
            painter.text(
                r.min - Vec2::new(0., 6.),
                egui::Align2::LEFT_BOTTOM,
                if *points {
                    i18n::tr(ui_lang, "Points · Shift to add")
                } else {
                    i18n::tr(ui_lang, "Panels · Shift to add")
                },
                egui::FontId::proportional(11.),
                color,
            );
        }
    }
    /// The numeric pill's frame: `Tab` opens it while a Pen or internal-line contour is under
    /// way or with the Rectangle tool; its keys are read before the fields are drawn. Whether
    /// it is open, in which case the board's own clicks wait.
    fn numeric_hud_tick(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
        response: &egui::Response,
    ) -> bool {
        let (open, create_rect) =
            tick_numeric_hud(&mut self.authoring, ctx, rect, response.hover_pos());
        if create_rect {
            // One edit, one undo step.
            self.create_polygon();
        }
        open
    }

    /// The numeric pill beside the pointer, with a fuchsia line to where Enter puts the point.
    fn numeric_hud_show(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        show_numeric_hud(&mut self.authoring, self.prefs.language, ctx, rect);
    }

    /// Corner tools for the point picked on the board. A boundary's target length is edited
    /// once, in the property editor's dimensions (`target_length_properties`), not here too.
    pub(super) fn drafting_tools(&mut self, ui: &mut egui::Ui) {
        let ui_lang = self.prefs.language;
        let anchor = self
            .authoring
            .anchor
            .clone()
            .filter(|(panel, k)| self.point_exists(panel, *k));
        let Some((panel, k)) = anchor else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            {
                // The button doubles as the match guard: one visible control per
                // state, and no nested `if` to collapse.
                match self.corner_is_curved(&panel, k) {
                    Some(true)
                        if ui
                            .button(i18n::tr(ui_lang, "Make this corner sharp"))
                            .on_hover_text(i18n::tr(
                                ui_lang,
                                "Replace both incident curves by straight boundaries",
                            ))
                            .clicked() =>
                    {
                        self.edit(Command::CurvePoint {
                            panel: panel.clone(),
                            anchor: k,
                            curved: false,
                        });
                    }
                    Some(false)
                        if ui
                            .button(i18n::tr(ui_lang, "Round this corner"))
                            .on_hover_text(i18n::tr(
                                ui_lang,
                                "Add collinear Bézier handles; the outline is unchanged",
                            ))
                            .clicked() =>
                    {
                        self.edit(Command::CurvePoint {
                            panel: panel.clone(),
                            anchor: k,
                            curved: true,
                        });
                    }
                    _ => {}
                }
                let blocked = self.delete_blocked(&panel, k);
                let button = ui.add_enabled(
                    blocked.is_none(),
                    egui::Button::new(i18n::tr(ui_lang, "Delete point")),
                );
                let response = match &blocked {
                    Some(reason) => button.on_disabled_hover_text(reason),
                    None => button.on_hover_text(i18n::tr(
                        ui_lang,
                        "Remove this point and rejoin its two boundaries (Del)",
                    )),
                };
                if response.clicked() {
                    self.edit(Command::RemovePoint {
                        panel: panel.clone(),
                        point: k,
                    });
                }
            }
            // Invalid stored targets are surfaced rather than silently trusted.
            let diagnostics = self
                .project
                .template
                .panels
                .iter()
                .find(|p| self.authoring.selected.as_ref() == Some(&p.id))
                .and_then(|p| p.polygon.as_ref())
                .map(|poly| poly.target_diagnostics())
                .unwrap_or_default();
            if let Some(first) = diagnostics.first() {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!(
                        "{} {}",
                        diagnostics.len(),
                        i18n::tr(ui_lang, "stored target(s) ignored")
                    ),
                )
                .on_hover_text(format!(
                    "{first}\n{}",
                    i18n::tr(ui_lang, "Stored targets are ignored until corrected.")
                ));
            }
        });
    }
    /// Whether a committed seam references one of these named boundaries. The
    /// command layer refuses to split or rejoin a sewn boundary until the seam is
    /// removed, so the board must not offer that edit either.
    fn seam_uses(&self, panel: &str, edges: &[&str]) -> bool {
        seam_uses_in(&self.project.template, panel, edges)
    }
    /// Why a point cannot be removed right now: the affordance is disabled rather
    /// than offering an edit the command layer would refuse.
    pub(super) fn delete_blocked(&self, panel: &str, k: usize) -> Option<String> {
        delete_blocked_in(&self.project.template, panel, k)
    }
    /// Nearest draft corner within the screen capture radius.
    fn draft_point_at(&self, rect: egui::Rect, pos: egui::Pos2) -> Option<usize> {
        let mut best = SNAP_POINT_PX;
        let mut found = None;
        for (k, point) in self.authoring.draft.iter().enumerate() {
            let distance = self.authoring.board.screen(rect, *point).distance(pos);
            if distance <= best {
                best = distance;
                found = Some(k);
            }
        }
        found
    }
    /// Start a point move: the grabbed point alone, or the whole selection when
    /// the grabbed point is already part of it.
    fn begin_point_drag(
        &mut self,
        index: usize,
        k: usize,
        start: egui::Pos2,
        rect: egui::Rect,
        ctx: &egui::Context,
    ) -> Option<Drag> {
        let panel = &self.project.template.panels[index];
        let polygon = panel.polygon.clone()?;
        let add = ctx.input(|i| i.modifiers.shift);
        if !self.authoring.board.point_selected(&panel.id, k) {
            self.authoring.board.select_point(panel.id.clone(), k, add);
        }
        let selections = self.authoring.board.point_selections();
        self.authoring.board.selection_panel = Some(panel.id.clone());
        self.authoring.board.selection = selections.get(&panel.id).cloned().unwrap_or_default();
        self.authoring.board.point_groups = selections.clone();
        let groups = self
            .project
            .template
            .panels
            .iter()
            .filter_map(|p| {
                Some((
                    p.id.clone(),
                    selections.get(&p.id)?.clone(),
                    p.polygon.clone()?,
                    p.layout_rotation_degrees,
                ))
            })
            .collect();
        // The single "primary" point stays available to numeric entry.
        // Grabbing a point is a point edit: no boundary or seam stays selected, so Del
        // cannot be ambiguous between "remove the seam" and "remove the point".
        self.authoring.focus_point_drag(panel.id.clone(), k);
        let mut indices: Vec<usize> = if self.authoring.board.selection.is_empty() {
            vec![k]
        } else {
            self.authoring.board.selection.clone()
        };
        indices.retain(|i| *i != k && *i < polygon.points.len());
        indices.insert(0, k);
        let pointer = self.authoring.board.world(rect, start);
        let origins = indices
            .iter()
            .map(|s| (*s, polygon.points[*s]))
            .collect::<Vec<_>>();
        Some(Drag::Points {
            panel: panel.id.clone(),
            index,
            polygon,
            origins,
            pointer,
            groups,
        })
    }
    /// Drag a contour segment: both of its points move together, like a two-point selection.
    /// Shift at the press adds the segment to the current point selection.
    fn begin_segment_drag(
        &mut self,
        index: usize,
        k: usize,
        start: egui::Pos2,
        rect: egui::Rect,
        ctx: &egui::Context,
    ) -> Option<Drag> {
        let panel = &self.project.template.panels[index];
        let count = panel.polygon.as_ref()?.points.len();
        let id = panel.id.clone();
        let next = (k + 1) % count;
        if !ctx.input(|i| i.modifiers.shift) {
            self.authoring.board.select_point(id.clone(), k, false);
        } else if !self.authoring.board.point_selected(&id, k) {
            self.authoring.board.select_point(id.clone(), k, true);
        }
        if !self.authoring.board.point_selected(&id, next) {
            self.authoring.board.select_point(id, next, true);
        }
        self.begin_point_drag(index, k, start, rect, ctx)
    }
    /// Begin a tool drag from a primary press that is not a view rotation.
    ///
    /// Point placement and point grabbing both use [`Board::resolve_snap`], so
    /// the coordinate that lands is the one the on-canvas indicator promised.
    /// Place a button or buttonhole where a click lands on a piece (edges and corners too: a
    /// button on the centre front sits a stand's width from the edge, a few pixels at a small
    /// zoom).
    fn place_trim_at(&mut self, rect: egui::Rect, pos: egui::Pos2) {
        let Some(buttonhole) = self.authoring.trim_placement else {
            return;
        };
        let ui_lang = self.prefs.language;
        let Some(hit) = self.board_hit(rect, pos) else {
            return;
        };
        let i = hit.index;
        let panel = self.project.template.panels[i].id.clone();
        let world = self.authoring.board.world(rect, pos);
        let material = authoring::rotate_2d(world - self.board_origin(i), -self.board_angle(i));
        let command = self.trim_at(&panel, material, buttonhole);
        if self.edit(command) {
            self.authoring.selected = Some(panel);
            self.status = i18n::tr(
                ui_lang,
                if buttonhole {
                    "Buttonhole placed · click for another, Esc when done"
                } else {
                    "Button placed · click for another, Esc when done"
                },
            )
            .into();
        }
    }
    fn board_press(&mut self, start: egui::Pos2, rect: egui::Rect, ctx: &egui::Context) {
        // Placing buttons or buttonholes: the click places one (see `place_trim_at`); a press
        // starts no drag or selection meanwhile.
        if self.authoring.trim_placement.is_some() {
            return;
        }
        if self.authoring.tool == Tool::InternalLine && !self.internal_line_target(rect, start) {
            return;
        }
        if self.authoring.tool == Tool::Edit {
            let hit = self.board_hit(rect, start);
            let points = self.authoring.selection.target == super::selection::BoxTarget::Points;
            if hit.is_none()
                || (points && hit.as_ref().is_some_and(|h| matches!(h.part, Part::Body)))
            {
                self.authoring.board.drag = Some(Drag::Marquee {
                    path: if self.authoring.selection.shape
                        == super::selection::SelectionShape::Lasso
                    {
                        vec![start]
                    } else {
                        vec![]
                    },
                    start,
                    current: start,
                    add: ctx.input(|i| i.modifiers.shift),
                    points,
                });
                return;
            }
        }
        let (angle_lock, suspended) = ctx.input(|i| (i.modifiers.shift, i.modifiers.command));
        let geometry = self.snap_geometry_for(None);
        let reference = self.authoring.draft.last().copied();
        let p = self
            .authoring
            .board
            .resolve_snap(rect, start, &geometry, reference, angle_lock, suspended)
            .point;
        match self.authoring.tool {
            Tool::Draw | Tool::Rectangle | Tool::Ellipse | Tool::Sector | Tool::InternalLine => {
                // A press on a corner already placed moves that corner. Fixing a
                // corner must not require leaving the pen.
                if let Some(k) = self.draft_point_at(rect, start) {
                    self.authoring.board.drag = Some(Drag::DraftPoint(k));
                    return;
                }
                if matches!(self.authoring.tool, Tool::Draw | Tool::InternalLine) {
                    if self.authoring.draft.len() < 64 {
                        let k = self.authoring.draft.len();
                        self.authoring.draft.push(p);
                        self.authoring.tangents.push(DVec2::ZERO);
                        self.authoring.error = None;
                        self.authoring.board.drag = Some(Drag::Draft(k));
                    }
                } else {
                    self.authoring.board.drag = Some(Drag::Rectangle(p));
                }
            }
            Tool::Edit => {
                if let Some(hit) = self.board_hit(rect, start) {
                    let panel = &self.project.template.panels[hit.index];
                    let id = panel.id.clone();
                    let polygon = panel.polygon.clone();
                    if matches!(hit.part, Part::Body) {
                        self.authoring.focus_body_drag();
                        if !self.panel_selected(&id) {
                            self.select_panel(id.clone(), ctx.input(|i| i.modifiers.shift));
                        }
                    } else {
                        self.authoring.selection.panels.clear();
                    }
                    self.authoring.selected = Some(id.clone());
                    let drag_t = match &hit.part {
                        Part::Path(name) if is_inner_boundary(polygon.as_ref(), name) => {
                            let reference = BoundaryRef {
                                reversed: false,
                                panel: id.clone(),
                                side: Side::Top,
                                edge: Some(name.clone()),
                                range: [0., 1.],
                            };
                            self.boundary_parameter(&reference, rect, start, false)
                        }
                        _ => 0.5,
                    };
                    focus_edit_drag_for_part(
                        &self.project.template,
                        &mut self.authoring,
                        hit.index,
                        &hit.part,
                        drag_t,
                    );
                    self.authoring.board.drag = match hit.part {
                        Part::Rotation => {
                            let panel = &self.project.template.panels[hit.index];
                            let pivot = DVec2::new(panel.pattern.width, panel.pattern.height) * 0.5;
                            let angle = self.board_angle(hit.index);
                            let center =
                                self.board_origin(hit.index) + authoring::rotate_2d(pivot, angle);
                            Some(Drag::Rotate {
                                panel: panel.id.clone(),
                                pivot,
                                center,
                                vector: self.authoring.board.world(rect, start) - center,
                                angle,
                            })
                        }
                        Part::Body => Some(Drag::Layout {
                            panel: id,
                            start: self.board_origin(hit.index),
                            pointer: p,
                            panels: self.selected_panels(),
                        }),
                        Part::Anchor(k) => self.begin_point_drag(hit.index, k, start, rect, ctx),
                        Part::Edge(k) if self.authoring.tool == Tool::Edit => {
                            self.begin_segment_drag(hit.index, k, start, rect, ctx)
                        }
                        Part::Path(ref name)
                            if self.authoring.tool == Tool::Edit
                                && polygon
                                    .as_ref()
                                    .is_some_and(|p| p.lines.iter().any(|l| &l.id == name)) =>
                        {
                            // Dragging an internal line moves it whole, with its group.
                            polygon.map(|polygon| Drag::Shape {
                                panel: id,
                                polygon,
                                part: hit.part,
                                origin: self.board_origin(hit.index),
                                pointer: p,
                                angle: self.board_angle(hit.index),
                            })
                        }
                        Part::Handle(_, _) | Part::LineAnchor(_, _) | Part::LineHandle(_, _) => {
                            polygon.map(|polygon| Drag::Shape {
                                panel: id,
                                polygon,
                                part: hit.part,
                                origin: self.board_origin(hit.index),
                                pointer: p,
                                angle: self.board_angle(hit.index),
                            })
                        }
                        _ => None,
                    };
                }
            }
            _ => {}
        }
    }
    /// Commit a contour edit that keeps the same boundary names and point count.
    /// Boundary identity, not vertex indices, is what the 3D view shares.
    fn commit_contour(&mut self, panel: String, polygon: PolygonPattern) {
        self.edit(Command::Shape { panel, polygon });
    }
    /// Whether a contour point still exists, so stale references never edit.
    pub(super) fn point_exists(&self, panel: &str, k: usize) -> bool {
        point_exists_in(&self.project.template, panel, k)
    }
    /// Whether both boundaries meeting at a point are curved.
    fn corner_is_curved(&self, panel: &str, k: usize) -> Option<bool> {
        let poly = self
            .project
            .template
            .panels
            .iter()
            .find(|p| p.id == panel)?
            .polygon
            .as_ref()?;
        let count = poly.points.len();
        if k >= count {
            return None;
        }
        let previous = (k + count - 1) % count;
        Some(
            poly.curves.contains_key(&poly.edges[k])
                && poly.curves.contains_key(&poly.edges[previous]),
        )
    }
    /// Arrow-key nudge of the current point selection: one undo entry per press.
    fn nudge_selection(&mut self, direction: DVec2, coarse: bool) {
        let groups = self.authoring.board.point_selections();
        if groups.is_empty() {
            return;
        }
        let step = if coarse { NUDGE_COARSE_MM } else { NUDGE_MM };
        let board_delta = self.authoring.board.nudge_delta(direction, 0., step) / 1000.;
        if self.edit(Command::MovePointGroups {
            groups: groups.clone().into_iter().collect(),
            board_delta,
        }) {
            self.authoring.board.point_groups = groups;
        }
    }
    /// Nearest displayed boundary to the pointer, as an insert-point target,
    /// with the material arclength of the projection. Corners are refused so the
    /// marker only appears where a point can actually go.
    fn segment_hit(&self, rect: egui::Rect, pos: egui::Pos2) -> Option<InsertHint> {
        let mut best = SNAP_EDGE_PX;
        let mut hit = None;
        for (i, panel) in self.project.template.panels.iter().enumerate() {
            if self.board_locked(&panel.id) {
                continue;
            }
            let Some(poly) = self.board_polygon(i) else {
                continue;
            };
            let origin = self.board_origin(i);
            let angle = self.board_angle(i);
            // Local rest coordinates to board material coordinates.
            let placed = |uv: DVec2| origin + authoring::rotate_2d(uv, angle);
            let screen = |uv: DVec2| self.authoring.board.screen(rect, placed(uv));
            let centroid = poly.points.iter().fold(DVec2::ZERO, |sum, p| sum + *p)
                / poly.points.len().max(1) as f64;
            let placed_centroid = placed(centroid);
            // The badge offset is 18 screen pixels, expressed in material metres so
            // it stays the same size at every zoom.
            let offset_m = 18. / self.authoring.board.scale.max(1.) as f64;
            for (k, name) in poly.edges.iter().enumerate() {
                // The split command refuses a boundary that carries a stored
                // target or belongs to a seam, so the badge is not offered there.
                // Clearing the target, or deleting the seam, brings it back.
                if poly.target_lengths.contains_key(name)
                    || self.seam_uses(&panel.id, &[name.as_str()])
                {
                    continue;
                }
                let Ok(points) = poly.edge_points(k) else {
                    continue;
                };
                let total: f64 = points
                    .windows(2)
                    .map(|pair| pair[0].distance(pair[1]))
                    .sum();
                let mut along = 0.;
                for pair in points.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let (start, end) = (screen(a), screen(b));
                    let d = end - start;
                    let t = ((pos - start).dot(d) / d.length_sq().max(1e-12)).clamp(0., 1.);
                    let distance = pos.distance(start + d * t);
                    let length = a.distance(b);
                    let at_m = along + length * t as f64;
                    if distance < best && at_m > 1e-4 && at_m < total - 1e-4 {
                        best = distance;
                        let point = placed(a + (b - a) * t as f64);
                        let outward = (point - placed_centroid).normalize_or_zero();
                        hit = Some(InsertHint {
                            panel: panel.id.clone(),
                            edge: name.clone(),
                            point,
                            badge: point + outward * offset_m,
                            at_m,
                        });
                    }
                    along += length;
                }
            }
        }
        hit
    }
    /// Insert a point when the visible `+` badge is clicked. Returns true when
    /// the click belonged to the badge and must not select anything else. The
    /// badge sits outside the boundary, so clicking the boundary still selects it.
    fn insert_hint_clicked(&mut self, rect: egui::Rect, pos: egui::Pos2) -> bool {
        let Some(hint) = self.authoring.board.insert_hint.clone() else {
            return false;
        };
        let badge = self.authoring.board.screen(rect, hint.badge);
        if badge.distance(pos) > SNAP_POINT_PX {
            return false;
        }
        self.edit(Command::SplitBoundary {
            panel: hint.panel,
            edge: hint.edge,
            at_m: hint.at_m,
        })
    }
    /// Open the 2D selection context menu when right-clicking an internal line/shape,
    /// a sewn boundary, or a piece whose internal line/shape or seam is already selected.
    fn try_open_board_selection_menu(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
        at: egui::Pos2,
    ) -> bool {
        let Some(hit) = self.board_hit(rect, at) else {
            return false;
        };
        let t = board_context_menu_parameter(
            &self.project.template,
            &self.scene.garment,
            &self.authoring.board,
            hit.index,
            &hit.part,
            rect,
            at,
        );
        let panel_id = self.project.template.panels[hit.index].id.clone();
        let selected_line_on_panel = self
            .selected_internal_line()
            .is_some_and(|(id, _)| id == panel_id);
        let opened = apply_board_context_menu_hit(
            &self.project.template,
            &mut self.authoring,
            hit.index,
            &hit.part,
            t,
            at,
            selected_line_on_panel,
        );
        if opened {
            self.cancel_preview();
            self.open_board_context_menu(ctx, at);
            return true;
        }
        false
    }

    fn board_events(&mut self, response: &egui::Response, rect: egui::Rect) {
        let pos = response.interact_pointer_pos();
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(start) = response.ctx.input(|i| i.pointer.press_origin())
        {
            // Alt + left drag rotates the board window. Presentation only: no
            // authoring command is created, so nothing physical can change.
            if response.ctx.input(|i| i.modifiers.alt) {
                self.authoring.board.drag = Some(Drag::ViewRotate {
                    pointer_angle: board_pointer_angle(start, rect),
                    view_rotation: self.authoring.board.view_rotation,
                });
            } else {
                let ctx = response.ctx.clone();
                self.board_press(start, rect, &ctx);
            }
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(pos) = pos
        {
            let (angle_lock, suspended) = response
                .ctx
                .input(|i| (i.modifiers.shift, i.modifiers.command));
            // The angle lock leans on the last placed corner while drawing.
            let reference = match &self.authoring.board.drag {
                Some(Drag::Draft(k)) => self.authoring.draft.get(*k).copied(),
                _ => None,
            };
            let geometry = self.snap_geometry_for(None);
            let p = self
                .authoring
                .board
                .resolve_snap(rect, pos, &geometry, reference, angle_lock, suspended)
                .point;
            match &self.authoring.board.drag {
                Some(Drag::Marquee {
                    start,
                    add,
                    points,
                    path,
                    ..
                }) => {
                    let mut path = path.clone();
                    if path.last().is_some_and(|p| p.distance(pos) >= 3.) {
                        path.push(pos);
                    }
                    self.authoring.board.drag = Some(Drag::Marquee {
                        path,
                        start: *start,
                        current: pos,
                        add: *add,
                        points: *points,
                    });
                }
                Some(Drag::ViewRotate {
                    pointer_angle,
                    view_rotation,
                }) => {
                    let mut delta = board_pointer_angle(pos, rect) - *pointer_angle;
                    // Take the short way round when the drag crosses the branch cut.
                    delta = (delta + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                        - std::f64::consts::PI;
                    self.authoring
                        .board
                        .set_view_rotation_degrees((*view_rotation + delta).to_degrees());
                }
                Some(Drag::DraftPoint(k)) => self.authoring.draft[*k] = p,
                Some(Drag::Points {
                    panel,
                    index,
                    polygon,
                    origins,
                    pointer,
                    groups,
                }) => {
                    // The grabbed point follows the pointer with its original
                    // grip offset, then snaps; every other selected point and the
                    // attached Bézier controls shift rigidly by the same delta.
                    let angle = self.board_angle(*index);
                    let primary = self.board_origin(*index)
                        + authoring::rotate_2d(
                            origins.first().map_or(DVec2::ZERO, |(_, origin)| *origin),
                            angle,
                        );
                    let cursor = self.authoring.board.anchor_cursor(
                        rect,
                        self.board_origin(*index),
                        angle,
                        origins.first().map_or(DVec2::ZERO, |(_, origin)| *origin),
                        *pointer,
                        pos,
                    );
                    let indices: Vec<usize> = origins.iter().map(|(k, _)| *k).collect();
                    let geometry = self.snap_geometry_for(Some((panel.as_str(), &indices)));
                    let mut snapped = self
                        .authoring
                        .board
                        .resolve_snap(rect, cursor, &geometry, None, false, suspended);
                    if angle_lock {
                        // Shift: horizontal, vertical, diagonal, or along the segment (and its
                        // normal) or the neighbouring segments of a single point.
                        let n = polygon.points.len();
                        let along = |a: usize, b: usize| {
                            authoring::rotate_2d(polygon.points[b] - polygon.points[a], angle)
                        };
                        let axes: Vec<DVec2> = match origins.as_slice() {
                            [(k, _)] => vec![along((*k + n - 1) % n, *k), along(*k, (*k + 1) % n)],
                            [(a, _), (b, _)] if (*a + 1) % n == *b || (*b + 1) % n == *a => {
                                let d = along(*a, *b);
                                vec![d, d.perp()]
                            }
                            _ => vec![],
                        };
                        snapped.point = primary
                            + authoring::arrange2d::constrain_move(snapped.point - primary, &axes);
                    }
                    let shift = authoring::rotate_2d(snapped.point - primary, -angle);
                    let mut moved = polygon.clone();
                    let count = moved.points.len();
                    for (k, origin) in origins {
                        moved.points[*k] = *origin + shift;
                        let edge = moved.edges[*k].clone();
                        if let Some(controls) = moved.curves.get_mut(&edge) {
                            controls[0] += shift;
                        }
                        let previous = (*k + count - 1) % count;
                        let edge = moved.edges[previous].clone();
                        if let Some(controls) = moved.curves.get_mut(&edge) {
                            controls[1] += shift;
                        }
                    }
                    self.authoring.board.group_shapes.clear();
                    let board_delta = snapped.point - primary;
                    for (id, points, original, degrees) in groups {
                        let delta = authoring::rotate_2d(board_delta, -*degrees);
                        let mut preview = original.clone();
                        for k in points {
                            preview.points[*k] += delta;
                            if let Some(c) = preview.curves.get_mut(&preview.edges[*k]) {
                                c[0] += delta;
                            }
                            let previous = (*k + preview.points.len() - 1) % preview.points.len();
                            if let Some(c) = preview.curves.get_mut(&preview.edges[previous]) {
                                c[1] += delta;
                            }
                        }
                        self.authoring
                            .board
                            .group_shapes
                            .insert(id.clone(), preview);
                    }
                    self.authoring.board.shape = Some((panel.clone(), moved));
                }
                Some(Drag::Draft(k)) => self.authoring.tangents[*k] = p - self.authoring.draft[*k],
                Some(Drag::Rectangle(start)) => {
                    let p = if response.ctx.input(|i| i.modifiers.shift) {
                        let delta = p - *start;
                        *start + delta.signum() * delta.abs().max_element()
                    } else {
                        p
                    };
                    let lo = start.min(p);
                    let hi = start.max(p);
                    self.authoring.draft =
                        vec![lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)];
                    self.authoring.tangents = vec![DVec2::ZERO; 4];
                }
                Some(Drag::Layout {
                    panel,
                    start,
                    pointer,
                    panels,
                }) => {
                    let mut delta = p - *pointer;
                    self.authoring.board.smart_lines.clear();
                    if self.authoring.board.smart_guides && !suspended {
                        let (moving, targets) = self.layout_points(panels, delta);
                        let reach =
                            f64::from(ALIGN_PX) / f64::from(self.authoring.board.scale.max(1.));
                        let (shift, lines) = smart_offset(&moving, &targets, reach);
                        delta += shift;
                        self.authoring.board.smart_lines = lines;
                    }
                    self.authoring.board.group_layout = self
                        .project
                        .template
                        .panels
                        .iter()
                        .enumerate()
                        .filter(|(_, panel)| panels.contains(&panel.id))
                        .map(|(i, panel)| {
                            (
                                panel.id.clone(),
                                authoring::layout(&self.project.template, i) + delta,
                            )
                        })
                        .collect();
                    self.authoring.board.layout = Some((panel.clone(), *start + delta));
                }
                Some(Drag::Rotate {
                    panel,
                    pivot,
                    center,
                    vector,
                    angle,
                }) => {
                    let v = self.authoring.board.world(rect, pos) - *center;
                    if v.length_squared() > 1e-10 {
                        let mut degrees =
                            *angle + vector.perp_dot(v).atan2(vector.dot(v)).to_degrees();
                        if response.ctx.input(|i| i.modifiers.shift) {
                            degrees = (degrees / 15.).round() * 15.;
                        }
                        self.authoring.board.layout = Some((
                            panel.clone(),
                            *center - authoring::rotate_2d(*pivot, degrees),
                        ));
                        self.authoring.board.rotation = Some((panel.clone(), degrees));
                    }
                }
                Some(Drag::Shape {
                    panel,
                    polygon,
                    part,
                    origin,
                    pointer,
                    angle,
                }) => {
                    let mut poly = polygon.clone();
                    if let Part::Path(name) = part {
                        let delta = authoring::rotate_2d(p - *pointer, -*angle);
                        let group = poly
                            .lines
                            .iter()
                            .find(|l| &l.id == name)
                            .and_then(|l| l.group.clone());
                        for line in &mut poly.lines {
                            if &line.id == name || (group.is_some() && line.group == group) {
                                for q in &mut line.points {
                                    *q += delta;
                                }
                            }
                        }
                    }
                    match *part {
                        Part::Anchor(k) => {
                            let delta = authoring::rotate_2d(p - *pointer, -*angle);
                            poly.points[k] += delta;
                            if let Some(c) = poly.curves.get_mut(&poly.edges[k]) {
                                c[0] += delta;
                            }
                            let prev = (k + poly.points.len() - 1) % poly.points.len();
                            if let Some(c) = poly.curves.get_mut(&poly.edges[prev]) {
                                c[1] += delta;
                            }
                        }
                        Part::Handle(k, j) => {
                            poly.curves.get_mut(&poly.edges[k]).unwrap()[j] =
                                authoring::rotate_2d(p - *origin, -*angle)
                        }
                        Part::LineAnchor(l, k) => {
                            poly.lines[l].points[k] += authoring::rotate_2d(p - *pointer, -*angle)
                        }
                        Part::LineHandle(l, k) => {
                            poly.lines[l].tangents[k] =
                                authoring::rotate_2d(p - *origin, -*angle) - poly.lines[l].points[k]
                        }
                        _ => {}
                    }
                    self.authoring.board.shape = Some((panel.clone(), poly));
                }
                _ => {}
            }
        }
        if response.drag_stopped_by(egui::PointerButton::Primary) {
            match self.authoring.board.drag.take() {
                Some(Drag::Marquee {
                    mut path,
                    start,
                    current,
                    add,
                    points,
                }) => {
                    let end = pos.unwrap_or(current);
                    if start.distance(end) < 3. && path.len() < 3 {
                        return;
                    }
                    let region = if path.is_empty() {
                        super::selection::Region::Box(egui::Rect::from_two_pos(start, end))
                    } else {
                        path.push(end);
                        super::selection::Region::Lasso(path)
                    };
                    self.finish_marquee(rect, region, add, points);
                }
                Some(Drag::Rotate { .. }) => {
                    if let (Some((panel, origin)), Some((_, rotation_degrees))) = (
                        self.authoring.board.layout.take(),
                        self.authoring.board.rotation.take(),
                    ) {
                        self.edit(Command::BoardTransform {
                            panel,
                            origin,
                            rotation_degrees,
                        });
                    }
                }
                Some(Drag::Rectangle(_)) => {
                    if self.authoring.draft.len() == 4
                        && self.authoring.draft[0].distance(self.authoring.draft[2]) > 0.02
                    {
                        self.create_polygon();
                    }
                }
                Some(Drag::Layout { start, panels, .. }) => {
                    self.authoring.board.smart_lines.clear();
                    if let Some((_, origin)) = self.authoring.board.layout.take() {
                        self.authoring.board.group_layout.clear();
                        self.edit(Command::LayoutGroup {
                            panels,
                            delta: origin - start,
                        });
                    }
                }
                Some(Drag::Shape { .. }) => {
                    if let Some((panel, polygon)) = self.authoring.board.shape.take() {
                        self.commit_contour(panel, polygon);
                    }
                }
                Some(Drag::Points {
                    origins,
                    groups,
                    index,
                    ..
                }) => {
                    if let Some((_, preview)) = self.authoring.board.shape.take()
                        && let Some((first, origin)) = origins.first()
                    {
                        let delta = preview.points[*first] - *origin;
                        let board_delta = authoring::rotate_2d(delta, self.board_angle(index));
                        self.authoring.board.group_shapes.clear();
                        if delta.length_squared() > 0. {
                            let selections: Vec<_> = groups
                                .into_iter()
                                .map(|(id, points, _, _)| (id, points))
                                .collect();
                            if self.edit(Command::MovePointGroups {
                                groups: selections.clone(),
                                board_delta,
                            }) {
                                self.authoring.board.point_groups =
                                    selections.into_iter().collect();
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if response.clicked()
            && let Some(pos) = pos
        {
            if self.authoring.trim_placement.is_some() {
                self.place_trim_at(rect, pos);
            } else if self.insert_hint_clicked(rect, pos) {
                // Consumed by the visible insert marker.
            } else if let Some((panel, k)) = self.delete_badge_at(rect, pos) {
                self.edit(Command::RemovePoint { panel, point: k });
            } else if matches!(self.authoring.tool, Tool::Draw | Tool::InternalLine) {
                if self.authoring.tool == Tool::InternalLine
                    && !self.internal_line_target(rect, pos)
                {
                    return;
                }
                if self.authoring.tool == Tool::InternalLine
                    && response.double_clicked()
                    && self.authoring.draft.len() >= 2
                {
                    self.finish_internal_line();
                    return;
                }
                let close = self.authoring.draft.len() >= 3
                    && self
                        .authoring
                        .board
                        .screen(rect, self.authoring.draft[0])
                        .distance(pos)
                        < 10.;
                if close {
                    if self.authoring.tool == Tool::InternalLine {
                        self.finish_internal_line_closed(true);
                    } else {
                        self.create_polygon();
                    }
                } else if self.authoring.draft.len() < 64 {
                    let (angle_lock, suspended) = response
                        .ctx
                        .input(|i| (i.modifiers.shift, i.modifiers.command));
                    let geometry = self.snap_geometry_for(None);
                    let reference = self.authoring.draft.last().copied();
                    let p = self
                        .authoring
                        .board
                        .resolve_snap(rect, pos, &geometry, reference, angle_lock, suspended)
                        .point;
                    if self.authoring.draft.last() != Some(&p) {
                        self.authoring.draft.push(p);
                        self.authoring.tangents.push(DVec2::ZERO);
                        self.authoring.error = None;
                    }
                }
            } else if self.authoring.tool == Tool::Sew
                && self.authoring.sewing.partial
                && let Some((start, _)) = self.authoring.sewing.start.clone()
                && self.pointer_near_boundary_corner_2d(&start, rect, pos)
            {
                let mut reference = start;
                reference.range = [0., 1.];
                reference.reversed = false;
                let t = self.boundary_parameter(&reference, rect, pos, false);
                let shift_held = response.ctx.input(|i| i.modifiers.shift);
                self.pick_sewing_boundary(reference, t, pos, shift_held);
            } else if let Some(hit) = self.board_hit(rect, pos) {
                let panel = &self.project.template.panels[hit.index];
                let id = panel.id.clone();
                let edge = match &hit.part {
                    Part::Edge(k) => panel
                        .polygon
                        .as_ref()
                        .map(|polygon| polygon.edges[*k].clone()),
                    Part::Path(name) => Some(name.clone()),
                    Part::LineAnchor(line, _) | Part::LineHandle(line, _) => {
                        panel.polygon.as_ref().map(|p| p.lines[*line].id.clone())
                    }
                    _ => None,
                };
                let anchor = match &hit.part {
                    Part::Anchor(k) => Some((id.clone(), *k)),
                    _ => None,
                };
                if let Some(name) = edge {
                    let contour = matches!(hit.part, Part::Edge(_));
                    if self.authoring.segments.pick.is_some()
                        && self.finish_segment_pick(id.clone(), name.clone(), contour)
                    {
                        // Used by the waiting segment action.
                    } else {
                        let reference = BoundaryRef {
                            reversed: false,
                            panel: id,
                            side: Side::Top,
                            edge: Some(name),
                            range: [0., 1.],
                        };
                        let t = self.boundary_parameter(&reference, rect, pos, false);
                        let shift_held = response.ctx.input(|i| i.modifiers.shift);
                        self.pick_sewing_boundary(reference, t, pos, shift_held);
                    }
                } else {
                    self.cancel_preview();
                    self.authoring.edge = None;
                    if let Some((_, k)) = &anchor {
                        self.authoring.selected = Some(id.clone());
                        self.authoring.selection.panels.clear();
                        self.authoring.selection.seam = None;
                        self.authoring.selection.seam_card = None;
                        let add = response.ctx.input(|i| i.modifiers.shift);
                        self.authoring.board.select_point(id, *k, add);
                    } else {
                        self.select_panel(id, response.ctx.input(|i| i.modifiers.shift));
                    }
                    // Numeric point entry follows the point clicked on the board.
                    self.authoring.anchor = anchor;
                }
            } else if self.authoring.tool == Tool::Edit
                && !response.ctx.input(|i| i.modifiers.shift)
            {
                self.authoring.selected = None;
                self.authoring.selection.panels.clear();
                self.authoring.selection.seam = None;
                self.authoring.selection.seam_card = None;
                self.authoring.anchor = None;
                self.authoring.edge = None;
                self.authoring.board.selection.clear();
                self.authoring.board.selection_panel = None;
                self.authoring.board.point_groups.clear();
            }
        }
        if !response.ctx.egui_wants_keyboard_input() {
            if response.ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.authoring.trim_placement = None;
                self.authoring.segments.pick = None;
                self.authoring.board.clear_preview();
                self.authoring.draft.clear();
                self.authoring.tangents.clear();
                self.authoring.replace = false;
                self.authoring.error = None;
            }
            if !self.authoring.draft.is_empty()
                && response
                    .ctx
                    .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
            {
                self.authoring.draft.pop();
                self.authoring.tangents.pop();
                self.authoring.error = None;
            }
            if matches!(self.authoring.tool, Tool::Draw | Tool::InternalLine)
                && response
                    .ctx
                    .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                if self.authoring.tool == Tool::InternalLine {
                    self.finish_internal_line();
                } else {
                    self.create_polygon();
                }
            }
            // Board navigation keys. They move the window only and never touch
            // the material coordinates.
            if response
                .ctx
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::OpenBracket))
            {
                self.authoring.board.rotate_view_by(-ROTATE_STEP_DEGREES);
            }
            if response
                .ctx
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::CloseBracket))
            {
                self.authoring.board.rotate_view_by(ROTATE_STEP_DEGREES);
            }
            if response
                .ctx
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Home))
            {
                self.authoring.board.reset_view();
            }
            // Point editing keys. Arrows nudge the selection by 1 mm, or 10 mm
            // with Shift; Del removes the focused point. Both are announced on
            // canvas, so the keys are a shortcut rather than the only way in.
            let (shift, plain_or_shift) = response.ctx.input(|i| {
                (
                    i.modifiers.shift,
                    !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt,
                )
            });
            let mods = if shift {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            };
            for (key, direction) in [
                (egui::Key::ArrowLeft, DVec2::new(-1., 0.)),
                (egui::Key::ArrowRight, DVec2::new(1., 0.)),
                (egui::Key::ArrowUp, DVec2::new(0., -1.)),
                (egui::Key::ArrowDown, DVec2::new(0., 1.)),
            ] {
                if self.authoring.tool == Tool::Edit
                    && plain_or_shift
                    && response.ctx.input_mut(|i| i.consume_key(mods, key))
                {
                    self.nudge_selection(direction, shift);
                }
            }
        }
        if !self.authoring.replace
            && let Some(pos) = response.hover_pos()
            && let Some(hit) = self.board_hit(rect, pos)
        {
            let panel = &self.project.template.panels[hit.index];
            let name = match hit.part {
                Part::Edge(k) => Some(panel.polygon.as_ref().unwrap().edges[k].clone()),
                Part::Path(name) => Some(name),
                _ => None,
            };
            self.authoring.hover.set(name.map(|name| BoundaryRef {
                reversed: false,
                panel: panel.id.clone(),
                side: Side::Top,
                edge: Some(name),
                range: [0., 1.],
            }));
        }
    }
    /// A boundary click chooses its owner without placing an invalid endpoint
    /// on the contour. Once drawing starts the target stays fixed until cancel.
    fn internal_line_target(&mut self, rect: egui::Rect, pos: egui::Pos2) -> bool {
        let hit = self.board_hit(rect, pos);
        if self.authoring.draft.is_empty() {
            let Some(hit) = hit else {
                self.status =
                    "Internal line: click inside a panel, or click its boundary to select it"
                        .into();
                return false;
            };
            let panel = &self.project.template.panels[hit.index];
            self.authoring.drafting.line_panel = Some(panel.id.clone());
            self.authoring.selected = Some(panel.id.clone());
            self.inspector_tab = super::chrome::InspectorTab::Piece;
            self.authoring.error = None;
            if !matches!(hit.part, Part::Body) {
                self.status = format!(
                    "Internal line → {} · now click inside this panel",
                    i18n::piece_display_name(self.prefs.language, &panel.name)
                );
                return false;
            }
        } else if let Some(hit) = hit
            && self.authoring.drafting.line_panel.as_ref()
                != Some(&self.project.template.panels[hit.index].id)
        {
            self.status =
                "Finish or cancel the current internal line before choosing another panel".into();
            return false;
        }
        true
    }
    fn paint_board(&mut self, ui: &egui::Ui, rect: egui::Rect, response: &egui::Response) {
        let ui_lang = self.prefs.language;
        // Selection can change while the Piece inspector is hidden.
        if self.authoring.dart.as_ref().is_some_and(|d| {
            self.authoring.tool != Tool::Edit || !d.matches_boundary(self.authoring.edge.as_ref())
        }) {
            self.authoring.dart = None;
        }
        let mut smoke_targets: Vec<(String, egui::Pos2)> = vec![];
        let body_levels = if self.prefs.pattern_display.silhouette {
            self.body_level_heights()
        } else {
            None
        };
        let painter = ui.painter().with_clip_rect(rect);
        // The pattern board is a drafting surface (the dark Graphite board or a Paper cutting
        // sheet); the 3D window has its own studio backdrop, so the two do not share a colour.
        let colors = self.prefs.pattern_display.colors();
        painter.rect_filled(rect, 0., colors.background);
        // Back to front: silhouette, then the tracing image (its opacity lets the body show
        // through instead of the opaque silhouette hiding the lines to trace), grid, pieces.
        if self.prefs.pattern_display.silhouette {
            self.paint_silhouette(&painter, rect);
        }
        self.paint_background(&painter, rect, ui.ctx());
        let graphic_textures = self.graphic_textures(ui.ctx());
        let board = &self.authoring.board;
        let display = self.prefs.pattern_display;
        let lo = board.world(rect, rect.min);
        let hi = board.world(rect, rect.max);
        if display.grid {
            // A metric grid in three levels, 10, 50 and 100 mm, as pattern paper: the finer
            // levels give way when they would crowd the screen.
            let levels = super::board_display::grid_levels(board.scale);
            if let Some(&spacing) = levels.first() {
                let line = |k: i64| {
                    Stroke::new(1., colors.grid[super::board_display::grid_tier(k, &levels)])
                };
                for k in (lo.x / spacing).floor() as i64..=(hi.x / spacing).ceil() as i64 {
                    painter.line_segment(
                        [
                            board.screen(rect, DVec2::new(k as f64 * spacing, lo.y)),
                            board.screen(rect, DVec2::new(k as f64 * spacing, hi.y)),
                        ],
                        line(k),
                    );
                }
                for k in (lo.y / spacing).floor() as i64..=(hi.y / spacing).ceil() as i64 {
                    painter.line_segment(
                        [
                            board.screen(rect, DVec2::new(lo.x, k as f64 * spacing)),
                            board.screen(rect, DVec2::new(hi.x, k as f64 * spacing)),
                        ],
                        line(k),
                    );
                }
            }
        }
        if display.print_tiles {
            self.paint_print_tiles(&painter, rect, &colors);
        }
        let guide_rects = if let Some(heights) = body_levels {
            self.paint_body_levels(&painter, rect, heights)
        } else {
            Vec::new()
        };
        // The piece under the pointer lights up before a click picks it across all
        // selection/manipulation tools (including default Transform / Grab).
        let can_hover_piece = !matches!(
            self.authoring.tool,
            Tool::Draw | Tool::Rectangle | Tool::Ellipse | Tool::Sector | Tool::InternalLine
        );
        let hovered = (can_hover_piece && board.drag.is_none())
            .then(|| response.hover_pos())
            .flatten()
            .and_then(|pos| self.board_hit(rect, pos))
            .map(|hit| hit.index);
        // Pieces cut on the fold along a boundary that no longer exists or is curved.
        let mut fold_missing: Vec<String> = vec![];
        // Seam chips and length pills are gathered over every piece, then placed together so
        // no two overlap, and drawn above the pieces.
        let seam_lengths =
            fashioncraft::garment::grading::apply::seam_lengths(&self.project.template);
        let mut chips: Vec<SeamChip> = vec![];
        let mut pills: Vec<LengthPill> = vec![];
        let mut zoom_latches: Vec<(String, bool)> = Vec::new();
        if !self.authoring.replace {
            for (i, panel) in self.project.template.panels.iter().enumerate() {
                let origin = self.board_origin(i);
                let angle = self.board_angle(i);
                let point = |uv| board.screen(rect, origin + authoring::rotate_2d(uv, angle));
                let selected = self.authoring.selected.as_ref() == Some(&panel.id);
                if i == 0 {
                    for (name, uv) in [
                        ("inside_a", DVec2::new(0.1, 0.15)),
                        ("inside_b", DVec2::new(0.3, 0.15)),
                    ] {
                        smoke_targets.push((name.into(), point(uv)));
                    }
                }
                let range = &self.scene.garment.panels[i];
                let mut mesh = egui::Mesh::default();
                let mut wire = Vec::new();
                // Transform each material vertex once; indices are shared by its triangles.
                mesh.vertices.reserve(range.vertices.len());
                mesh.indices.reserve(range.triangles.len() * 3);
                let locked = self.board_locked(&panel.id);
                for &uv in &self.scene.garment.mesh.uv[range.vertices.clone()] {
                    mesh.colored_vertex(
                        point(uv),
                        if locked {
                            // Locked pieces fade into the board: visible, not pickable.
                            colors.locked
                        } else if self.panel_selected(&panel.id) {
                            // The fill carries the selection rather than a bright outline.
                            colors.selected
                        } else if hovered == Some(i) {
                            colors.hover
                        } else {
                            colors.piece
                        },
                    );
                }
                for tri in &self.scene.garment.mesh.triangles[range.triangles.clone()] {
                    let [a, b, c] = tri.vertices.map(|v| (v - range.vertices.start) as u32);
                    mesh.add_triangle(a, b, c);
                    if self.wire {
                        for k in 0..3 {
                            wire.push(egui::Shape::line_segment(
                                [point(tri.rest[k]), point(tri.rest[(k + 1) % 3])],
                                Stroke::new(0.4, Color32::GRAY),
                            ));
                        }
                    }
                }
                painter.add(egui::Shape::mesh(mesh));
                let graphics = self.shown_graphics(&panel.id);
                let graphics: Vec<_> = graphics.iter().collect();
                super::graphics_ui::paint_board_graphics(
                    &painter,
                    &graphics,
                    &graphic_textures,
                    &self.scene.garment,
                    &point,
                );
                for face in self.issue.faces.range(range.triangles.clone()) {
                    let triangle = &self.scene.garment.mesh.triangles[*face];
                    painter.add(egui::Shape::convex_polygon(
                        triangle
                            .vertices
                            .map(|v| point(self.scene.garment.mesh.uv[v]))
                            .to_vec(),
                        Color32::from_rgba_unmultiplied(255, 95, 45, 120),
                        Stroke::NONE,
                    ));
                }
                painter.extend(wire);
                smoke_targets.push((
                    format!("body_{}", panel.id),
                    point(DVec2::new(panel.pattern.width, panel.pattern.height) * 0.5),
                ));
                // The outline in board terms: the grain line runs through its middle and the
                // label sits there, both drawn after the lines so they read on top.
                let outline = match self.board_polygon(i) {
                    Some(poly) => poly.outer_points().ok(),
                    None => {
                        let (w, h) = (panel.pattern.width, panel.pattern.height);
                        Some(vec![
                            DVec2::ZERO,
                            DVec2::new(w, 0.),
                            DVec2::new(w, h),
                            DVec2::new(0., h),
                        ])
                    }
                };
                // Too short on screen to read: the grain line is left out rather than a smudge.
                let grain_px = outline
                    .as_ref()
                    .filter(|_| display.grain)
                    .and_then(|outline| {
                        super::board_display::board_grain_line(
                            outline,
                            panel.grain_degrees,
                            origin,
                            angle,
                        )
                    })
                    .map(|[a, b]| [board.screen(rect, a), board.screen(rect, b)])
                    .filter(|[a, b]| a.distance(*b) >= 24.);
                let extent = outline.as_ref().map(|o| {
                    egui::Rect::from_points(&o.iter().map(|p| point(*p)).collect::<Vec<_>>())
                });
                let middle = outline
                    .as_ref()
                    .and_then(|o| fashioncraft::authoring::arrange2d::bounds(o))
                    .map(|(lo, hi)| point((lo + hi) * 0.5));
                // A locked piece offers no handle: board picking ignores it.
                if selected && self.authoring.tool == Tool::Edit && !locked {
                    let handle = point(self.rotation_handle(i));
                    let handle_color = colors.rotate_handle;
                    painter.line_segment(
                        [point(DVec2::new(panel.pattern.width * 0.5, 0.)), handle],
                        Stroke::new(1.5, handle_color),
                    );
                    painter.circle_filled(handle, 8., colors.pill_fill);
                    painter.circle_stroke(handle, 8., Stroke::new(2., handle_color));
                    painter.text(
                        handle + Vec2::new(14., 0.),
                        egui::Align2::LEFT_CENTER,
                        format!("↻ {:.0}°", angle.rem_euclid(360.)),
                        egui::FontId::proportional(12.),
                        handle_color,
                    );
                    smoke_targets.push(("rotate_2d".into(), handle));
                }
                let Some(poly) = self.board_polygon(i) else {
                    continue;
                };
                for (k, (name, points)) in poly.paths().unwrap_or_default().iter().enumerate() {
                    let edge = BoundaryRef {
                        reversed: false,
                        panel: panel.id.clone(),
                        side: Side::Top,
                        edge: Some(name.clone()),
                        range: [0., 1.],
                    };
                    let end = self.authoring.ends.iter().position(|e| same_edge(e, &edge));
                    let active = self.seam_edge_highlighted(&edge);
                    let hover = self.hover_touches(&edge);
                    let sewn = self
                        .project
                        .template
                        .seams
                        .iter()
                        .find(|s| s.references().any(|r| same_edge(&edge, r)));
                    let is_line = k >= poly.edges.len() && poly.lines.iter().any(|l| &l.id == name);
                    // The other lines of the selected line's group light up with it.
                    let group_of = |id: &str| {
                        poly.lines
                            .iter()
                            .find(|l| l.id == id)
                            .and_then(|l| l.group.as_ref())
                    };
                    let grouped = is_line
                        && self.authoring.edge.as_ref().is_some_and(|e| {
                            e.panel == panel.id
                                && e.edge.as_deref().is_some_and(|sel| {
                                    sel != name
                                        && group_of(sel).is_some()
                                        && group_of(sel) == group_of(name)
                                })
                        });
                    // The sewing line leads on screen: solid ink, fuchsia on the selection
                    // and only there. Internal lines are thinner, in the grain ink.
                    let color = if locked {
                        colors.locked_ink
                    } else if end.is_some() {
                        colors.seam_end
                    } else if active || grouped {
                        colors.selection
                    } else if hover {
                        colors.selection.gamma_multiply(0.75)
                    } else if let Some(seam) = sewn {
                        super::seam_links::seam_color(
                            &self.project.template.seams,
                            &seam.id,
                            display.paper,
                        )
                    } else if is_line {
                        colors.grain
                    } else if selected {
                        colors.selection
                    } else if hovered == Some(i) {
                        colors.selection.gamma_multiply(0.6)
                    } else {
                        colors.sew
                    };
                    // A sewn edge is drawn over the sewing line in its seam's colour.
                    let width = if active || grouped {
                        1.75
                    } else if sewn.is_some() && !locked && end.is_none() {
                        2.6
                    } else if is_line {
                        1.1
                    } else if selected || hovered == Some(i) {
                        1.75
                    } else {
                        1.5
                    };
                    // Locked internal lines turn translucent, as they stop taking clicks.
                    let color = if is_line && self.project.template.internal_lines_locked {
                        color.gamma_multiply(0.4)
                    } else {
                        color
                    };
                    {
                        painter.add(egui::Shape::line(
                            points.iter().map(|p| point(*p)).collect(),
                            Stroke::new(width, color),
                        ));
                        if k == 0 {
                            let p = fashioncraft::garment::curves::arclength_point(points, 0.5);
                            smoke_targets.push((panel.id.clone(), point(p)));
                        }
                        if k == 1 {
                            let p = fashioncraft::garment::curves::arclength_point(points, 0.5);
                            smoke_targets.push((format!("next_edge_{}", panel.id), point(p)));
                        }
                    }
                    if selected
                        && self.authoring.tool == Tool::Edit
                        && active
                        && let Some([a, b]) = poly.curves.get(name)
                    {
                        for (j, (uv, control)) in [
                            (poly.points[k], *a),
                            (poly.points[(k + 1) % poly.points.len()], *b),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            painter.line_segment(
                                [point(uv), point(control)],
                                Stroke::new(1., colors.handle),
                            );
                            painter.circle_filled(point(control), 5., colors.handle);
                            smoke_targets.push((format!("handle_{j}"), point(control)));
                        }
                    }
                }
                // Manufacturing markings: the cutting line outside the seam allowance (only
                // when the piece has one) and the notch markers. They are drawn in every
                // tool so the drafter always sees both lines.
                if let Some(contour) = poly.cutting_contour().ok().flatten() {
                    for ring in std::iter::once(&contour.outer).chain(contour.holes.iter()) {
                        let mut pts: Vec<egui::Pos2> = ring.iter().map(|uv| point(*uv)).collect();
                        if let Some(first) = pts.first().copied() {
                            pts.push(first);
                        }
                        // The cutting line is quieter than the sewing line on screen.
                        painter.add(egui::Shape::line(
                            pts,
                            Stroke::new(
                                1.,
                                if locked {
                                    colors.locked_ink
                                } else {
                                    colors.cut
                                },
                            ),
                        ));
                    }
                }
                for (name, notches) in &poly.notches {
                    for notch in notches {
                        if let Ok(marker) = poly.notch_marker(name, notch) {
                            painter.add(egui::Shape::line(
                                marker.iter().map(|uv| point(*uv)).collect(),
                                Stroke::new(1.25, colors.notch),
                            ));
                        }
                    }
                }
                // Cut on the fold: the fold drawn dash-dot over the sewing line, with a
                // bracket whose arrows point at it and the words "On fold".
                if let Some([fa, fb]) = panel.fold_line() {
                    let (sa, sb) = (point(fa), point(fb));
                    let ink = if locked {
                        colors.locked_ink
                    } else {
                        colors.sew
                    };
                    painter.line_segment([sa, sb], Stroke::new(2.6, colors.background));
                    painter.extend(egui::Shape::dashed_line_with_offset(
                        &[sa, sb],
                        Stroke::new(1.3, ink),
                        &[12., 2.],
                        &[3., 3.],
                        0.,
                    ));
                    let v = |p: egui::Pos2| DVec2::new(f64::from(p.x), f64::from(p.y));
                    let at = |p: DVec2| egui::pos2(p.x as f32, p.y as f32);
                    if let Some(inside) = middle
                        && let Some(mark) = super::board_display::fold_mark(
                            v(sa),
                            v(sb),
                            v(inside),
                            super::board_display::FOLD_BRACKET_PX,
                        )
                    {
                        let stroke = Stroke::new(1., ink);
                        painter.add(egui::Shape::line(
                            mark.bracket.iter().map(|p| at(*p)).collect(),
                            stroke,
                        ));
                        for head in mark.heads {
                            painter.add(egui::Shape::convex_polygon(
                                head.iter().map(|p| at(*p)).collect(),
                                ink,
                                Stroke::NONE,
                            ));
                        }
                        let mut job = egui::text::LayoutJob::single_section(
                            i18n::tr(ui_lang, "On fold").to_uppercase(),
                            egui::TextFormat {
                                font_id: egui::FontId::monospace(8.5),
                                color: ink,
                                extra_letter_spacing: 1.2,
                                ..Default::default()
                            },
                        );
                        job.wrap.max_width = f32::INFINITY;
                        let galley = painter.layout_job(job);
                        // Only where the words fit between the bracket's legs.
                        if f64::from(galley.rect.width()) + 8.
                            <= mark.bracket[1].distance(mark.bracket[2])
                        {
                            let pos = at(mark.text_at) - galley.rect.center().to_vec2();
                            painter.add(
                                egui::epaint::TextShape::new(pos, galley, ink)
                                    .with_angle_and_anchor(
                                        mark.text_angle as f32,
                                        egui::Align2::CENTER_CENTER,
                                    ),
                            );
                        }
                    }
                } else if panel.cutting.fold_edge.is_some() {
                    fold_missing.push(i18n::piece_display_name(ui_lang, &panel.name));
                }
                let side = super::board_display::outline_side(poly);
                let panel_hovered = hovered == Some(i)
                    || self
                        .authoring
                        .hover
                        .edge()
                        .is_some_and(|e| e.panel == panel.id);
                let was_zoom_shown = board
                    .badge_zoom_latch
                    .get(&panel.id)
                    .copied()
                    .unwrap_or(false);
                let zoom_shown = update_badge_zoom_latch(was_zoom_shown, extent);
                zoom_latches.push((panel.id.clone(), zoom_shown));
                let declutter_badges =
                    should_declutter_panel_badges(zoom_shown, panel_hovered, self.authoring.tool);
                if display.seam_chips && !locked {
                    let panel_chip_start = chips.len();
                    for (n, seam) in self.project.template.seams.iter().enumerate() {
                        let warn = seam_lengths.get(&seam.id).is_some_and(|lengths| {
                            super::board_display::seam_mismatched(*lengths, seam.allow_ease)
                        });
                        let emphasis = self.authoring.selection.seam.as_ref() == Some(&seam.id)
                            || seam.references().any(|r| {
                                self.authoring.hover.edge().is_some_and(|e| same_edge(e, r))
                                    || self
                                        .authoring
                                        .edge
                                        .as_ref()
                                        .is_some_and(|e| same_edge(e, r))
                            });
                        if declutter_badges && !emphasis {
                            continue;
                        }
                        let tone = super::seam_links::seam_color(
                            &self.project.template.seams,
                            &seam.id,
                            display.paper,
                        );
                        for side_is_b in [false, true] {
                            let mut segments: Vec<(egui::Pos2, f64)> = Vec::new();
                            for r in seam.side(side_is_b) {
                                if r.panel != panel.id {
                                    if !segments.is_empty() {
                                        push_coalesced_chip(
                                            &mut chips,
                                            panel_chip_start,
                                            &segments,
                                            n + 1,
                                            tone,
                                            warn,
                                            emphasis,
                                        );
                                        segments.clear();
                                    }
                                    continue;
                                }
                                let Some(edge) = r.edge.as_deref() else {
                                    continue;
                                };
                                let Some(points) = poly.named_boundary(edge) else {
                                    continue;
                                };
                                let t = (r.range[0] + r.range[1]) * 0.5;
                                let (at, outward) =
                                    super::board_display::boundary_anchor(&points, t, side);
                                let p = point(at);
                                let toward = point(at + outward * 0.01) - p;
                                let dir = if toward.length_sq() > 0. {
                                    toward.normalized()
                                } else {
                                    Vec2::ZERO
                                };
                                // Outside the cutting line, on the edge normal.
                                let allowance =
                                    poly.seam_allowances.get(edge).copied().unwrap_or(0.) as f32
                                        * board.scale;
                                let len_m =
                                    polyline_length(&points) * (r.range[1] - r.range[0]).abs();
                                segments.push((p + dir * (allowance + 13.), len_m.max(1e-4)));
                            }
                            if !segments.is_empty() {
                                push_coalesced_chip(
                                    &mut chips,
                                    panel_chip_start,
                                    &segments,
                                    n + 1,
                                    tone,
                                    warn,
                                    emphasis,
                                );
                            }
                        }
                    }
                }
                // Segment lengths: every piece's with the option on, else the selection's.
                if (display.lengths || selected) && !declutter_badges {
                    let font = egui::FontId::monospace(10.5);
                    for label in super::board_display::segment_labels(poly) {
                        let Some(k) = poly.edges.iter().position(|e| e == &label.edge) else {
                            continue;
                        };
                        let Ok(points) = poly.edge_points(k) else {
                            continue;
                        };
                        let text =
                            format!("{:.1}", fashioncraft::authoring::m_to_mm(label.length_m));
                        let galley = painter.layout_no_wrap(text, font.clone(), colors.pill_text);
                        let size = galley.size() + Vec2::new(10., 2.);
                        if !super::board_display::label_fits(label.length_m, board.scale, size.x) {
                            continue;
                        }
                        let allowance = poly.seam_allowances.get(&label.edge).copied().unwrap_or(0.)
                            as f32
                            * board.scale;
                        let mut candidates = vec![];
                        for extra in [0., 18.] {
                            for t in super::board_display::PILL_STOPS {
                                let (at, outward) =
                                    super::board_display::boundary_anchor(&points, t, side);
                                let p = point(at);
                                let toward = point(at + outward * 0.01) - p;
                                if toward.length_sq() <= 0. {
                                    continue;
                                }
                                let dir = toward.normalized();
                                let reach = dir.x.abs() * size.x * 0.5 + dir.y.abs() * size.y * 0.5;
                                let centre = p + dir * (allowance + 6. + extra + reach);
                                let r = egui::Rect::from_center_size(centre, size);
                                candidates.push([
                                    DVec2::new(f64::from(r.min.x), f64::from(r.min.y)),
                                    DVec2::new(f64::from(r.max.x), f64::from(r.max.y)),
                                ]);
                            }
                        }
                        pills.push(LengthPill {
                            candidates,
                            galley,
                            selected,
                        });
                    }
                }
                if selected && self.authoring.tool == Tool::Edit {
                    for line in &poly.lines {
                        if self.authoring.edge.as_ref().is_some_and(|e| {
                            e.panel == panel.id && e.edge.as_ref() == Some(&line.id)
                        }) {
                            for (uv, tangent) in line.points.iter().zip(&line.tangents) {
                                painter.circle_filled(point(*uv), 4., colors.anchor);
                                let h = *uv + *tangent;
                                painter.line_segment(
                                    [point(*uv), point(h)],
                                    Stroke::new(1., colors.handle),
                                );
                                painter.circle_stroke(point(h), 6., Stroke::new(1., colors.handle));
                            }
                        }
                    }
                }
                if self.authoring.tool == Tool::Edit && !locked {
                    // Every point is visible and grabbable in Edit; the selected
                    // piece's points are emphasised and its selection ringed.
                    for (k, uv) in poly.points.iter().enumerate() {
                        let at = point(*uv);
                        if !selected
                            && !board.point_selected(&panel.id, k)
                            && !matches!(&board.drag, Some(Drag::Marquee { points: true, .. }))
                        {
                            painter.circle_filled(at, 2.5, colors.muted);
                            continue;
                        }
                        let focused = self
                            .authoring
                            .anchor
                            .as_ref()
                            .is_some_and(|(id, index)| id == &panel.id && *index == k);
                        // Square nodes in the selection colour, hollow on the board tone.
                        let node = egui::Rect::from_center_size(
                            at,
                            Vec2::splat(if focused { 8. } else { 6. }),
                        );
                        painter.rect_filled(
                            node,
                            0.,
                            if focused {
                                colors.selection
                            } else {
                                colors.background
                            },
                        );
                        painter.rect_stroke(
                            node,
                            0.,
                            Stroke::new(1.25, colors.selection),
                            egui::StrokeKind::Middle,
                        );
                        let previously_selected = board.point_selected(&panel.id, k);
                        let point_selected = if let Some(Drag::Marquee {
                            start,
                            current,
                            path,
                            points: true,
                            add,
                            ..
                        }) = &board.drag
                        {
                            let region = if path.is_empty() {
                                super::selection::Region::Box(egui::Rect::from_two_pos(
                                    *start, *current,
                                ))
                            } else {
                                let mut points = path.clone();
                                points.push(*current);
                                super::selection::Region::Lasso(points)
                            };
                            region.contains(at) || (*add && previously_selected)
                        } else {
                            previously_selected
                        };
                        if point_selected {
                            let node = egui::Rect::from_center_size(at, Vec2::splat(9.));
                            painter.rect_filled(node, 0., colors.selection);
                            painter.rect_stroke(
                                node.expand(3.),
                                1.,
                                Stroke::new(1.25, colors.selection),
                                egui::StrokeKind::Middle,
                            );
                            painter.text(
                                at + Vec2::new(10., -10.),
                                egui::Align2::LEFT_BOTTOM,
                                format!("{}", k + 1),
                                egui::FontId::monospace(11.),
                                colors.selection,
                            );
                        }
                        // Smoke targets keep the historical key space: only the
                        // selected piece registers names, so nothing is shadowed.
                        if selected {
                            smoke_targets.push((format!("anchor_{k}"), at));
                        }
                    }
                }
                // The label inside the piece (name, then how it is cut) and the grain line
                // through its middle, laid out together so they never cross.
                let label_room = extent.is_some_and(|e| e.width() >= 42. && e.height() >= 28.);
                let label = (display.names && (label_room || selected)).then(|| {
                    let mut name = i18n::piece_display_name(ui_lang, &panel.name).to_uppercase();
                    if locked {
                        name.push_str(" · ");
                        name.push_str(&i18n::tr(ui_lang, "locked").to_uppercase());
                    }
                    let cut = super::board_display::cut_label(
                        ui_lang,
                        &panel.cutting,
                        panel.fold_line().is_some(),
                    );
                    // The room is the piece's own width at its middle, so the label keeps
                    // off sleeves and slanted sides.
                    let ring: Vec<DVec2> = outline.as_ref().map_or_else(Vec::new, |o| {
                        o.iter()
                            .map(|p| {
                                let p = point(*p);
                                DVec2::new(f64::from(p.x), f64::from(p.y))
                            })
                            .collect()
                    });
                    let room = middle
                        .and_then(|m| {
                            super::board_display::level_span(
                                &ring,
                                DVec2::new(f64::from(m.x), f64::from(m.y)),
                            )
                        })
                        .map_or_else(|| extent.map_or(120., |e| e.width()), |span| span as f32);
                    let room = (room * 0.86).max(40.);
                    let title_ink = if selected {
                        colors.selection
                    } else if locked {
                        colors.locked_ink
                    } else {
                        colors.label
                    };
                    let title = piece_label_galley(
                        &painter,
                        name,
                        super::workspace::display_or_body(ui),
                        &[11.5, 10.5, 9.5],
                        1.6,
                        title_ink,
                        room,
                    );
                    let sub = piece_label_galley(
                        &painter,
                        cut,
                        egui::FontFamily::Proportional,
                        &[10.5, 9.5],
                        0.,
                        colors.label_sub,
                        room,
                    );
                    (title, sub)
                });
                let size = label.as_ref().map_or(DVec2::ZERO, |(title, sub)| {
                    DVec2::new(
                        f64::from(title.rect.width().max(sub.rect.width())),
                        f64::from(title.rect.height() + 1. + sub.rect.height()),
                    )
                });
                let px = |p: egui::Pos2| DVec2::new(f64::from(p.x), f64::from(p.y));
                let pos = |p: DVec2| egui::pos2(p.x as f32, p.y as f32);
                let layout = super::board_display::label_layout(
                    middle.map_or(DVec2::ZERO, px),
                    grain_px
                        .map(|[a, b]| [px(a), px(b)])
                        .filter(|_| label.is_some()),
                    size,
                );
                if let Some([pa, pb]) = grain_px {
                    let stroke = Stroke::new(
                        1.1,
                        if locked {
                            colors.locked_ink
                        } else {
                            colors.grain
                        },
                    );
                    let pieces = if label.is_some() {
                        layout.grain.clone()
                    } else {
                        vec![[px(pa), px(pb)]]
                    };
                    for [a, b] in pieces {
                        painter.line_segment([pos(a), pos(b)], stroke);
                    }
                    for head in super::board_display::grain_arrowheads(px(pa), px(pb), 7.) {
                        painter.add(egui::Shape::line(
                            head.iter().map(|p| pos(*p)).collect(),
                            stroke,
                        ));
                    }
                }
                if let (Some((title, sub)), Some(_)) = (label, middle) {
                    let top = layout.centre.y as f32 - size.y as f32 * 0.5;
                    let x = layout.centre.x as f32;
                    let place = |galley: &std::sync::Arc<egui::Galley>, y: f32| {
                        egui::pos2(x - galley.rect.center().x, y - galley.rect.top())
                    };
                    let title_at = place(&title, top);
                    let sub_at = place(&sub, top + title.rect.height() + 1.);
                    painter.galley(title_at, title, colors.label);
                    painter.galley(sub_at, sub, colors.label_sub);
                }
                // Authored pins on this piece, where they hold the cloth in material terms.
                for pin in self
                    .project
                    .template
                    .pin_targets
                    .iter()
                    .filter(|pin| pin.panel == panel.id)
                {
                    let at = point(pin.uv);
                    painter.circle_filled(at, 2.5, Color32::from_rgb(255, 214, 64));
                    painter.circle_stroke(at, 2.5, Stroke::new(1., Color32::from_rgb(90, 60, 0)));
                }
                if selected && !declutter_badges {
                    let gap = 34.;
                    paint_panel_dimensions(&painter, &point, panel, gap, colors.muted);
                }
                // A locked piece carries a padlock at its corner: seen, not pickable.
                if locked && let Some(e) = extent {
                    let at = e.right_top() + Vec2::new(2., -2.);
                    painter.circle_filled(at, 8., colors.background);
                    painter.circle_stroke(at, 8., Stroke::new(1., colors.pill_stroke));
                    paint_padlock(&painter, at, colors.muted);
                }
            }
        }
        paint_pills_and_chips(
            &painter,
            &colors,
            display.paper,
            pills,
            &mut chips,
            &guide_rects,
        );
        // A piece being dragged: how far it has moved, beside the pointer.
        if let Some(Drag::Layout { start, .. }) = &board.drag
            && let Some((_, now)) = &board.layout
            && let Some(cursor) = response.hover_pos().or(response.interact_pointer_pos())
        {
            let delta = *now - *start;
            paint_pill(
                &painter,
                &colors,
                cursor + Vec2::new(16., 16.),
                egui::Align2::LEFT_TOP,
                format!(
                    "Δ {} · {} mm",
                    super::board_display::delta_text(delta.x),
                    super::board_display::delta_text(delta.y)
                ),
                colors.selection.gamma_multiply(0.6),
                colors.pill_text,
            );
        }
        // Discreet notices, read from the same rules as the chips and the pieces panel.
        let mismatched = if self.authoring.replace {
            0
        } else {
            self.project
                .template
                .seams
                .iter()
                .filter(|seam| {
                    seam_lengths.get(&seam.id).is_some_and(|lengths| {
                        super::board_display::seam_mismatched(*lengths, seam.allow_ease)
                    })
                })
                .count()
        };
        let mut notices = vec![];
        if mismatched > 0 {
            notices.push(super::board_display::sew_status(ui_lang, mismatched));
        }
        for name in &fold_missing {
            notices.push(format!(
                "{} · {name}",
                i18n::tr(ui_lang, "Fold edge missing")
            ));
        }
        let welcome = self
            .authoring
            .should_show_welcome(self.project.template.panels.is_empty());
        if self.authoring.tool == Tool::Edit
            && let Some(draft) = &self.authoring.dart
            && let Some(i) = self
                .project
                .template
                .panels
                .iter()
                .position(|p| p.id == draft.panel())
            && let Ok(points) = draft.preview(&self.project.template)
        {
            let origin = self.board_origin(i);
            let angle = self.board_angle(i);
            let [left, apex, right] =
                points.map(|p| board.screen(rect, origin + authoring::rotate_2d(p, angle)));
            let color = Color32::from_rgb(190, 60, 130);
            if let Some(start) = draft.boundary_start(&self.project.template) {
                let start = board.screen(rect, origin + authoring::rotate_2d(start, angle));
                painter.circle_stroke(start, 5., Stroke::new(1.5, color));
                painter.arrow(
                    start,
                    ((left - start) + (right - start)) * 0.5,
                    Stroke::new(1., color),
                );
                painter.text(
                    start + Vec2::new(8., 8.),
                    egui::Align2::LEFT_TOP,
                    i18n::tr(ui_lang, "Edge start · 0 mm"),
                    egui::FontId::proportional(11.),
                    color,
                );
            }
            painter.add(egui::Shape::convex_polygon(
                vec![left, apex, right],
                color.gamma_multiply(0.15),
                Stroke::new(1., color),
            ));
            painter.line_segment([left, apex], Stroke::new(2.5, color));
            painter.line_segment([apex, right], Stroke::new(2.5, color));
            painter.circle_filled(apex, 4., color);
            painter.text(
                apex + Vec2::new(8., -8.),
                egui::Align2::LEFT_BOTTOM,
                i18n::tr(ui_lang, "Dart preview"),
                egui::FontId::proportional(12.),
                color,
            );
        }
        self.paint_seam_links(&painter, rect, false);
        let point = |uv| board.screen(rect, uv);
        for k in 0..self.authoring.draft.len().saturating_sub(1) {
            let p = [
                self.authoring.draft[k],
                self.authoring.draft[k] + self.authoring.tangents[k],
                self.authoring.draft[k + 1] - self.authoring.tangents[k + 1],
                self.authoring.draft[k + 1],
            ];
            // The contour being drawn is the selection's: fuchsia, as it will be once made.
            if let Ok(samples) = fashioncraft::garment::curves::flatten(p, 0.00025) {
                painter.add(egui::Shape::line(
                    samples.into_iter().map(point).collect(),
                    Stroke::new(1.75, colors.selection),
                ));
            }
        }
        for (k, p) in self.authoring.draft.iter().enumerate() {
            if self.authoring.tangents[k].length_squared() > 1e-10 {
                let h = point(*p + self.authoring.tangents[k]);
                painter.line_segment(
                    [point(*p), h],
                    Stroke::new(1., colors.selection.gamma_multiply(0.85)),
                );
                painter.circle_filled(h, 3.5, colors.selection);
            }
            // Square nodes: the first one filled, where a click closes the contour.
            let node =
                egui::Rect::from_center_size(point(*p), Vec2::splat(if k == 0 { 8. } else { 6. }));
            painter.rect_filled(
                node,
                0.,
                if k == 0 {
                    colors.selection
                } else {
                    colors.background
                },
            );
            painter.rect_stroke(
                node,
                0.,
                Stroke::new(1.5, colors.selection),
                egui::StrokeKind::Middle,
            );
        }
        if matches!(self.authoring.tool, Tool::Draw | Tool::InternalLine)
            && self.authoring.draft.len() >= 3
            && response
                .hover_pos()
                .is_some_and(|pos| point(self.authoring.draft[0]).distance(pos) < 10.)
        {
            painter.circle_stroke(
                point(self.authoring.draft[0]),
                9.,
                Stroke::new(1.5, colors.selection),
            );
        }
        if matches!(self.authoring.tool, Tool::Ellipse | Tool::Sector)
            && self.authoring.draft.len() == 4
            && let Ok(poly) = fashioncraft::garment::shapes::primitive(
                if self.authoring.tool == Tool::Ellipse {
                    fashioncraft::garment::shapes::Primitive::Ellipse
                } else {
                    fashioncraft::garment::shapes::Primitive::Sector
                },
                self.authoring.draft[2] - self.authoring.draft[0],
                self.authoring.drafting.sweep,
                Default::default(),
            )
        {
            for k in 0..poly.edges.len() {
                if let Ok(points) = poly.edge_points(k) {
                    painter.add(egui::Shape::line(
                        points
                            .into_iter()
                            .map(|uv| point(uv + self.authoring.draft[0]))
                            .collect(),
                        Stroke::new(1.75, colors.selection),
                    ));
                }
            }
        }
        if self.authoring.tool == Tool::Rectangle && self.authoring.draft.len() == 4 {
            painter.line_segment(
                [
                    point(self.authoring.draft[3]),
                    point(self.authoring.draft[0]),
                ],
                Stroke::new(1.75, colors.selection),
            );
        }
        // A shape dragged out shows its size live, in the middle of it.
        if matches!(
            self.authoring.tool,
            Tool::Rectangle | Tool::Ellipse | Tool::Sector
        ) && self.authoring.draft.len() == 4
        {
            let size = (self.authoring.draft[2] - self.authoring.draft[0]).abs();
            paint_pill(
                &painter,
                &colors,
                point((self.authoring.draft[0] + self.authoring.draft[2]) * 0.5),
                egui::Align2::CENTER_CENTER,
                format!(
                    "{:.1} × {:.1} mm",
                    authoring::m_to_mm(size.x),
                    authoring::m_to_mm(size.y)
                ),
                colors.selection.gamma_multiply(0.6),
                colors.pill_text,
            );
        }
        // Where the raw pointer is, faintly, when the snapped rubber segment is elsewhere.
        if let (Some(last), Some(pos)) = (self.authoring.draft.last(), response.hover_pos()) {
            painter.line_segment(
                [point(*last), pos],
                Stroke::new(1., colors.muted.gamma_multiply(0.35)),
            );
        }
        {
            // A scale bar of a round length about 80 points long, as on a drawing, instead of
            // the grid's numbers.
            let ink = colors.muted;
            let mm = [10., 20., 50., 100., 200., 500., 1000., 2000.]
                .into_iter()
                .min_by(|a: &f64, b: &f64| {
                    let px = |mm: f64| mm / 1000. * f64::from(board.scale);
                    (px(*a) - 80.).abs().total_cmp(&(px(*b) - 80.).abs())
                })
                .unwrap_or(100.);
            let length = (mm / 1000. * f64::from(board.scale)) as f32;
            // At the bottom left: the top left holds the display capsules and the bottom
            // centre the floating tool capsule.
            let left = rect.left()
                + if self.prefs.pattern_display.rulers {
                    30.
                } else {
                    14.
                };
            let y = super::workspace::clear_of_capsule(
                ui.ctx(),
                "board-capsule",
                egui::Rect::from_min_max(
                    egui::pos2(left, rect.bottom() - 30.),
                    egui::pos2(left + length.max(48.), rect.bottom() - 8.),
                ),
            )
            .top()
                + 4.;
            let stroke = Stroke::new(1., ink);
            painter.line_segment([egui::pos2(left, y), egui::pos2(left + length, y)], stroke);
            for x in [left, left + length] {
                painter.line_segment([egui::pos2(x, y - 4.), egui::pos2(x, y + 1.)], stroke);
            }
            painter.text(
                egui::pos2(left, y + 4.),
                egui::Align2::LEFT_TOP,
                if mm >= 1000. {
                    format!("{:.0} m", mm / 1000.)
                } else {
                    format!("{mm:.0} mm")
                },
                egui::FontId::proportional(10.5),
                ink,
            );
            // The chosen piece's name and drawn size at the bottom right, as on a drawing.
            let mut floor = super::workspace::clear_of_capsule(
                ui.ctx(),
                "board-capsule",
                egui::Rect::from_min_max(
                    egui::pos2(rect.right() - 260., rect.bottom() - 30.),
                    egui::pos2(rect.right() - 12., rect.bottom() - 12.),
                ),
            )
            .bottom();
            if !self.authoring.replace
                && let Some(panel) = self
                    .authoring
                    .selected
                    .as_ref()
                    .and_then(|id| self.project.template.panels.iter().find(|p| &p.id == id))
            {
                let (lo, hi) = outline_bounds(panel);
                let galley = painter.layout_no_wrap(
                    format!(
                        "{} · {:.0} × {:.0} mm",
                        i18n::piece_display_name(ui_lang, &panel.name),
                        (hi.x - lo.x) * 1000.,
                        (hi.y - lo.y) * 1000.
                    ),
                    egui::FontId::proportional(10.5),
                    ink,
                );
                let place = super::workspace::clear_of_capsule(
                    ui.ctx(),
                    "board-capsule",
                    egui::Rect::from_min_size(
                        rect.right_bottom() - galley.size() - Vec2::new(12., 12.),
                        galley.size(),
                    ),
                );
                floor = place.min.y - 6.;
                painter.galley(place.min, galley, ink);
            }
            // The notices stack above it, amber and quiet.
            for notice in notices {
                let drawn = paint_pill(
                    &painter,
                    &colors,
                    egui::pos2(rect.right() - 12., floor),
                    egui::Align2::RIGHT_BOTTOM,
                    notice,
                    colors.warn.gamma_multiply(0.6),
                    colors.warn,
                );
                floor = drawn.top() - 4.;
            }
        }
        let targets = [
            ("point0", DVec2::new(0.15, 0.15)),
            ("point1", DVec2::new(0.45, 0.15)),
            ("point2", DVec2::new(0.45, 0.55)),
            ("point3", DVec2::new(0.15, 0.55)),
        ]
        .map(|(k, p)| (k, point(p)));
        for (key, p) in smoke_targets {
            self.smoke_target(&key, p);
        }
        for (key, p) in targets {
            self.smoke_target(key, p);
        }
        // Drawn last so the snap indicator, the live measurements and the insert
        // marker sit above the geometry.
        if !self.authoring.replace {
            if display.measurements {
                self.paint_measurements_2d(&painter, rect, response.hover_pos());
                self.paint_grading_2d(&painter, rect);
            }
            self.paint_steam(&painter, rect, response.hover_pos());
        }
        for [a, b] in &self.authoring.board.smart_lines {
            painter.extend(egui::Shape::dashed_line(
                &[
                    self.authoring.board.screen(rect, *a),
                    self.authoring.board.screen(rect, *b),
                ],
                Stroke::new(1., SMART_GUIDE_COLOR),
                4.,
                3.,
            ));
        }
        self.paint_guides_and_rulers(&painter, rect);
        // A board capture shows the drawing, not where the pointer happens to hover.
        if !self.authoring.board.media.capturing() {
            self.paint_drafting(&painter, rect, response);
        }
        if !self.authoring.replace {
            self.paint_sewing_ranges(ui, rect, false);
        }
        if welcome {
            self.welcome_card(ui.ctx(), rect);
        }
        self.authoring.board.badge_zoom_latch = zoom_latches.into_iter().collect();
    }
    /// Drafting overlay: where the next click will land and why, the live
    /// measurements, and the insert/delete affordances. Presentation only; it
    /// never writes a material coordinate.
    fn paint_drafting(&self, painter: &egui::Painter, rect: egui::Rect, response: &egui::Response) {
        let ui_lang = self.prefs.language;
        let board = &self.authoring.board;
        let font = egui::FontId::proportional(12.);
        let colors = self.prefs.pattern_display.colors();
        let label = colors.muted;
        // Live numbers in pills, as the board's length pills: quiet, fuchsia-edged for the
        // value being changed now.
        let pill = |at: egui::Pos2, text: String, live: bool| {
            paint_pill(
                painter,
                &colors,
                at,
                egui::Align2::CENTER_BOTTOM,
                text,
                if live {
                    colors.selection.gamma_multiply(0.6)
                } else {
                    colors.pill_stroke
                },
                colors.pill_text,
            );
        };
        // What the pointer snaps to, in a small high-contrast pill beside it.
        let chip = |painter: &egui::Painter, at: egui::Pos2, text: &str| {
            let galley = painter.layout_no_wrap(
                text.to_owned(),
                egui::FontId::proportional(11.),
                colors.snap_chip_ink,
            );
            let min = at + Vec2::new(10., -10. - galley.size().y - 4.);
            let pill = egui::Rect::from_min_size(min, galley.size() + Vec2::new(14., 4.));
            painter.rect_filled(pill, 9., colors.snap_chip_fill);
            painter.galley(min + Vec2::new(7., 2.), galley, colors.snap_chip_ink);
        };
        let point = |uv: DVec2| board.screen(rect, uv);
        // Live lengths of the contour being drawn, plus its running perimeter.
        let draft = &self.authoring.draft;
        if draft.len() >= 2 {
            for k in 0..draft.len() - 1 {
                let curve = [
                    draft[k],
                    draft[k] + self.authoring.tangents[k],
                    draft[k + 1] - self.authoring.tangents[k + 1],
                    draft[k + 1],
                ];
                let length = fashioncraft::garment::curves::flatten(curve, 0.00025)
                    .map(|samples| polyline_length(&samples))
                    .unwrap_or_else(|_| draft[k].distance(draft[k + 1]));
                pill(
                    point((draft[k] + draft[k + 1]) * 0.5) + Vec2::new(0., -6.),
                    format!("{:.1}", length * 1000.),
                    false,
                );
            }
            painter.text(
                rect.left_top() + Vec2::new(12., 12.),
                egui::Align2::LEFT_TOP,
                i18n::trf!(
                    "Perimeter {:.1} mm · {} corners",
                    closed_perimeter(draft) * 1000.,
                    draft.len()
                ),
                font.clone(),
                colors.muted,
            );
        }
        // The rubber segment to the snapped cursor: length and corner angle.
        if let (Some(last), Some(snap)) = (draft.last(), board.hover_snap) {
            let (a, b) = (point(*last), point(snap.point));
            // The next segment, dashed 6·4 in fuchsia until it is placed.
            painter.extend(egui::Shape::dashed_line(
                &[a, b],
                Stroke::new(1.6, colors.selection),
                6.,
                4.,
            ));
            pill(
                a + (b - a) * 0.5 + Vec2::new(0., -6.),
                format!("{:.1}", last.distance(snap.point) * 1000.),
                true,
            );
            if draft.len() >= 2
                && let Some(angle) = corner_angle(draft[draft.len() - 2], *last, snap.point)
            {
                painter.text(
                    a + Vec2::new(10., 10.),
                    egui::Align2::LEFT_TOP,
                    format!("{angle:.1}°"),
                    egui::FontId::monospace(10.),
                    colors.muted,
                );
            }
        }
        // Moving points: live coordinates, the delta, and incident lengths.
        if let Some(Drag::Points { panel, origins, .. }) = &board.drag
            && let Some((first, origin)) = origins.first()
            && let Some((_, preview)) = &board.shape
            && let Some(i) = self
                .project
                .template
                .panels
                .iter()
                .position(|p| &p.id == panel)
        {
            let at = |uv: DVec2| {
                point(self.board_origin(i) + authoring::rotate_2d(uv, self.board_angle(i)))
            };
            let count = preview.points.len();
            for (k, _) in origins {
                for (a, b) in [((*k + count - 1) % count, *k), (*k, (*k + 1) % count)] {
                    let (pa, pb) = (at(preview.points[a]), at(preview.points[b]));
                    pill(
                        pa + (pb - pa) * 0.5 + Vec2::new(0., -6.),
                        format!(
                            "{:.1}",
                            preview.points[a].distance(preview.points[b]) * 1000.
                        ),
                        true,
                    );
                }
            }
            if let Some(angle) = corner_angle(
                preview.points[(first + count - 1) % count],
                preview.points[*first],
                preview.points[(first + 1) % count],
            ) {
                painter.text(
                    at(preview.points[*first]) + Vec2::new(12., 12.),
                    egui::Align2::LEFT_TOP,
                    format!("{angle:.1}°"),
                    egui::FontId::monospace(10.),
                    colors.muted,
                );
            }
            let now = preview.points[*first];
            let delta = now - *origin;
            chip(
                painter,
                at(now),
                &format!(
                    "X {:.1} · Y {:.1} mm · move {:+.1} · {:+.1}",
                    now.x * 1000.,
                    now.y * 1000.,
                    delta.x * 1000.,
                    delta.y * 1000.
                ),
            );
        }
        // Selected points, and the delete badge that removes the focused one.
        if board.point_count() > 0 {
            painter.text(
                rect.right_top() + Vec2::new(-12., 12.),
                egui::Align2::RIGHT_TOP,
                format!(
                    "{} points selected · arrows nudge 1 mm (Shift 10 mm)",
                    board.point_count()
                ),
                font.clone(),
                colors.muted,
            );
            if let Some(at) = self.delete_badge_screen(rect) {
                painter.circle_filled(at, 8., Color32::from_rgb(0xD3, 0x2F, 0x2F));
                painter.text(
                    at,
                    egui::Align2::CENTER_CENTER,
                    "×",
                    egui::FontId::proportional(14.),
                    Color32::WHITE,
                );
                painter.text(
                    at + Vec2::new(12., 0.),
                    egui::Align2::LEFT_CENTER,
                    i18n::tr(ui_lang, "Delete point (Del)"),
                    font.clone(),
                    Color32::from_rgb(0xD3, 0x2F, 0x2F),
                );
            }
        }
        // Insert-point affordance. The point itself is marked on the boundary, and
        // the clickable `+` badge sits just outside it, so a click on the boundary
        // still selects the boundary rather than silently splitting it.
        if board.drag.is_none()
            && let Some(hint) = &board.insert_hint
        {
            let on_edge = board.screen(rect, hint.point);
            let at = board.screen(rect, hint.badge);
            let color = Color32::from_rgb(0x00, 0x8A, 0x66);
            painter.line_segment([on_edge, at], Stroke::new(1., color));
            painter.circle_filled(on_edge, 3., color);
            painter.circle_stroke(at, 7., Stroke::new(2., color));
            painter.line_segment(
                [at + Vec2::new(-5., 0.), at + Vec2::new(5., 0.)],
                Stroke::new(2., color),
            );
            painter.line_segment(
                [at + Vec2::new(0., -5.), at + Vec2::new(0., 5.)],
                Stroke::new(2., color),
            );
            chip(
                painter,
                at,
                &i18n::trf!(
                    "Insert point on {} · {:.1} mm",
                    i18n::boundary_display_name(ui_lang, &hint.edge),
                    hint.at_m * 1000.
                ),
            );
        }
        // Persistent dimension on the selected boundary: true sampled length, and
        // the chord beside it whenever a curved boundary makes them differ.
        if !self.authoring.replace
            && let Some(edge) = &self.authoring.edge
            && let Some(name) = &edge.edge
            && let Some(i) = self
                .project
                .template
                .panels
                .iter()
                .position(|p| p.id == edge.panel)
            && let Some(poly) = self.board_polygon(i)
            && let Some(k) = poly.edges.iter().position(|n| n == name)
            && let Ok(points) = poly.edge_points(k)
            && !points.is_empty()
        {
            let true_m = polyline_length(&points);
            let chord = poly.points[k].distance(poly.points[(k + 1) % poly.points.len()]);
            let middle = fashioncraft::garment::curves::arclength_point(&points, 0.5);
            let centroid = poly.points.iter().fold(DVec2::ZERO, |sum, p| sum + *p)
                / poly.points.len().max(1) as f64;
            let outward = (middle - centroid).normalize_or_zero();
            let at =
                point(self.board_origin(i) + authoring::rotate_2d(middle, self.board_angle(i)))
                    + Vec2::new(outward.x as f32, outward.y as f32) * 26.;
            let name = i18n::boundary_display_name(ui_lang, name);
            painter.text(
                at,
                egui::Align2::CENTER_CENTER,
                if (true_m - chord).abs() * 1000. > CHORD_DISPLAY_MM {
                    i18n::trf!(
                        "{name} · {:.1} mm true · {:.1} mm chord",
                        true_m * 1000.,
                        chord * 1000.
                    )
                } else {
                    format!("{name} · {:.1} mm", true_m * 1000.)
                },
                font.clone(),
                label,
            );
        }
        // Snap indicator: the coordinate a click will use, named before the click.
        if let Some(snap) = board.hover_snap
            && let Some(cursor) = response.hover_pos()
        {
            let at = board.screen(rect, snap.point);
            // The magnet's catch is fuchsia, as the pill naming it: pattern geometry gets a
            // soft ring around the marker; guides and alignments keep their own colours.
            let colors = self.prefs.pattern_display.colors();
            let color = match snap.kind {
                SnapKind::Point
                | SnapKind::Midpoint
                | SnapKind::OnEdge
                | SnapKind::Angle
                | SnapKind::Grid => colors.selection,
                SnapKind::Free => colors.muted,
                SnapKind::Guide => super::board_guides::GUIDE_COLOR,
                SnapKind::Align => SMART_GUIDE_COLOR,
            };
            if matches!(
                snap.kind,
                SnapKind::Point | SnapKind::Midpoint | SnapKind::OnEdge
            ) {
                painter.circle_filled(at, 11., colors.selection.gamma_multiply(0.12));
                painter.circle_stroke(
                    at,
                    11.,
                    Stroke::new(1., colors.selection.gamma_multiply(0.35)),
                );
            }
            let stroke = Stroke::new(2., color);
            match snap.kind {
                SnapKind::Point => {
                    painter.circle_stroke(at, 7., stroke);
                }
                SnapKind::Midpoint => {
                    for (a, b) in [
                        (Vec2::new(0., -6.), Vec2::new(6., 0.)),
                        (Vec2::new(6., 0.), Vec2::new(0., 6.)),
                        (Vec2::new(0., 6.), Vec2::new(-6., 0.)),
                        (Vec2::new(-6., 0.), Vec2::new(0., -6.)),
                    ] {
                        painter.line_segment([at + a, at + b], stroke);
                    }
                }
                SnapKind::OnEdge => {
                    for (a, b) in [
                        (Vec2::new(-5., -5.), Vec2::new(5., -5.)),
                        (Vec2::new(5., -5.), Vec2::new(5., 5.)),
                        (Vec2::new(5., 5.), Vec2::new(-5., 5.)),
                        (Vec2::new(-5., 5.), Vec2::new(-5., -5.)),
                    ] {
                        painter.line_segment([at + a, at + b], stroke);
                    }
                }
                SnapKind::Angle => {
                    painter
                        .line_segment([at + Vec2::new(-7., -7.), at + Vec2::new(7., 7.)], stroke);
                    painter
                        .line_segment([at + Vec2::new(-7., 7.), at + Vec2::new(7., -7.)], stroke);
                }
                SnapKind::Align => {
                    for from in snap.align_from.into_iter().flatten() {
                        painter.extend(egui::Shape::dashed_line(
                            &[board.screen(rect, from), at],
                            Stroke::new(1., SMART_GUIDE_COLOR),
                            4.,
                            3.,
                        ));
                    }
                    painter.line_segment([at + Vec2::new(-6., 0.), at + Vec2::new(6., 0.)], stroke);
                    painter.line_segment([at + Vec2::new(0., -6.), at + Vec2::new(0., 6.)], stroke);
                }
                SnapKind::Grid | SnapKind::Free | SnapKind::Guide => {
                    painter.line_segment([at + Vec2::new(-6., 0.), at + Vec2::new(6., 0.)], stroke);
                    painter.line_segment([at + Vec2::new(0., -6.), at + Vec2::new(0., 6.)], stroke);
                }
            }
            chip(painter, cursor, &snap.label(board.snap_grid_mm()));
        }
    }
    /// Screen position of the delete badge for the focused point, when one is
    /// selected. Used by both the painter and the click handler.
    fn delete_badge_screen(&self, rect: egui::Rect) -> Option<egui::Pos2> {
        let (panel, k) = self.authoring.anchor.clone()?;
        if self.authoring.board.selection_panel.as_ref() != Some(&panel) {
            return None;
        }
        let i = self
            .project
            .template
            .panels
            .iter()
            .position(|p| p.id == panel)?;
        let poly = self.board_polygon(i)?;
        if k >= poly.points.len() {
            return None;
        }
        // No badge for a point the command layer would refuse to remove.
        self.delete_blocked(&panel, k)?;
        let at = self.authoring.board.screen(
            rect,
            self.board_origin(i) + authoring::rotate_2d(poly.points[k], self.board_angle(i)),
        );
        Some(at + Vec2::new(14., -14.))
    }
    /// The point whose delete badge is under the pointer, if any.
    fn delete_badge_at(&self, rect: egui::Rect, pos: egui::Pos2) -> Option<(String, usize)> {
        let badge = self.delete_badge_screen(rect)?;
        if badge.distance(pos) > 9. {
            return None;
        }
        self.authoring.anchor.clone()
    }
}

/// Board navigation is presentation-only math: these tests need no window, and
/// they pin the invariant that rotating or zooming the board never changes a
/// material coordinate.
/// `text` cut with an ellipsis to fit `width` points in `font`.
/// One line of a piece's label, centred: the largest of `sizes` that fits `room` pixels on one
/// line, else wrapped at word breaks at the smallest size. Never cut short.
fn piece_label_galley(
    painter: &egui::Painter,
    text: String,
    family: egui::FontFamily,
    sizes: &[f32],
    letter_spacing: f32,
    color: Color32,
    room: f32,
) -> std::sync::Arc<egui::Galley> {
    let job = |section_text: String, size: f32, spacing: f32, wrap: f32| {
        let mut job = egui::text::LayoutJob::single_section(
            section_text,
            egui::TextFormat {
                font_id: egui::FontId::new(size, family.clone()),
                color,
                extra_letter_spacing: spacing,
                ..Default::default()
            },
        );
        job.wrap.max_width = wrap;
        job.halign = egui::Align::Center;
        job
    };
    for &size in sizes {
        let galley = painter.layout_job(job(text.clone(), size, letter_spacing, f32::INFINITY));
        if galley.rect.width() <= room {
            return galley;
        }
    }
    let base_size = sizes.last().copied().unwrap_or(10.);
    let max_word_w = text
        .split_whitespace()
        .map(|word| {
            painter
                .layout_job(job(
                    word.to_owned(),
                    base_size,
                    letter_spacing,
                    f32::INFINITY,
                ))
                .rect
                .width()
        })
        .fold(0.0_f32, f32::max);
    let (fit_size, fit_spacing, wrap_w) = if room > 8.0 && max_word_w > room {
        let scale = (room / max_word_w) * 0.96;
        let s = (base_size * scale).clamp(5.5, base_size);
        let sp = letter_spacing * (s / base_size);
        let scaled_word_w = text
            .split_whitespace()
            .map(|word| {
                painter
                    .layout_job(job(word.to_owned(), s, sp, f32::INFINITY))
                    .rect
                    .width()
            })
            .fold(0.0_f32, f32::max);
        (s, sp, room.max(scaled_word_w + 0.5))
    } else {
        (base_size, letter_spacing, room.max(max_word_w + 0.5))
    };
    painter.layout_job(job(text, fit_size, fit_spacing, wrap_w))
}

pub(super) fn seam_uses_in(
    template: &fashioncraft::garment::GarmentTemplate,
    panel: &str,
    edges: &[&str],
) -> bool {
    template.seams.iter().any(|seam| {
        seam.references().any(|side| {
            side.panel == panel
                && side
                    .edge
                    .as_ref()
                    .is_some_and(|name| edges.iter().any(|e| *e == name))
        })
    })
}

pub(super) fn delete_blocked_in(
    template: &fashioncraft::garment::GarmentTemplate,
    panel: &str,
    k: usize,
) -> Option<String> {
    let Some(poly) = template
        .panels
        .iter()
        .find(|p| p.id == panel)
        .and_then(|p| p.polygon.as_ref())
    else {
        return Some(i18n::tr_ui("This panel has no editable points").into());
    };
    let count = poly.points.len();
    if k >= count {
        return Some(i18n::tr_ui("That point no longer exists").into());
    }
    if count <= 3 {
        return Some(i18n::tr_ui("A contour needs at least three points").into());
    }
    let previous = (k + count - 1) % count;
    let incidents: [&str; 2] = [&poly.edges[k], &poly.edges[previous]];
    // A seam is a join, a target is a specification; both block the rejoin,
    // and neither has identifier migration yet.
    if seam_uses_in(template, panel, &incidents) {
        return Some(
            i18n::tr_ui("A seam uses this point's boundaries; delete the seam first").into(),
        );
    }
    for edge in incidents {
        if poly.target_lengths.contains_key(edge) {
            return Some(i18n::trf!(
                "{edge} has a stored target; clear it first",
                edge = edge
            ));
        }
        if poly.curves.contains_key(edge) {
            return Some(i18n::trf!(
                "{edge} is curved; make the corner sharp first",
                edge = edge
            ));
        }
    }
    None
}

pub(super) fn point_exists_in(
    template: &fashioncraft::garment::GarmentTemplate,
    panel: &str,
    k: usize,
) -> bool {
    template
        .panels
        .iter()
        .find(|p| p.id == panel)
        .and_then(|p| p.polygon.as_ref())
        .is_some_and(|poly| k < poly.points.len())
}

pub(super) fn select_boundary_in(authoring: &mut AuthoringUi, edge: BoundaryRef) {
    authoring.selection.panels.clear();
    authoring.selected = Some(edge.panel.clone());
    authoring.edge = Some(edge.clone());
    authoring.anchor = None;
    authoring.board.selection.clear();
    authoring.board.selection_panel = None;
    authoring.board.point_groups.clear();
    if authoring.tool == Tool::Sew {
        if authoring.sewing.chain_mode {
            authoring.sewing.sides[authoring.sewing.active].push(edge);
            return;
        }
        if authoring.ends.len() == 2 {
            authoring.ends.clear();
        }
        if !authoring.ends.iter().any(|e| same_edge(e, &edge)) {
            authoring.ends.push(edge);
        }
    }
}

pub(super) fn seams_at_boundary(
    template: &fashioncraft::garment::GarmentTemplate,
    edge: &BoundaryRef,
    t: f64,
) -> Vec<String> {
    template
        .seams
        .iter()
        .filter(|s| {
            s.references()
                .any(|r| same_edge(r, edge) && t >= r.range[0] && t <= r.range[1])
        })
        .map(|s| s.id.clone())
        .collect()
}

pub(super) fn unique_seam_at_boundary(
    template: &fashioncraft::garment::GarmentTemplate,
    edge: &BoundaryRef,
    t: f64,
) -> Option<String> {
    let mut matches = seams_at_boundary(template, edge, t);
    (matches.len() == 1).then(|| matches.swap_remove(0))
}

fn context_menu_seam_at_boundary(
    template: &fashioncraft::garment::GarmentTemplate,
    current_seam: Option<&str>,
    edge: &BoundaryRef,
    t: f64,
) -> Option<String> {
    let matches = seams_at_boundary(template, edge, t);
    if let Some(id) = current_seam
        && matches.iter().any(|m| m == id)
    {
        return Some(id.to_owned());
    }
    (matches.len() == 1).then(|| matches[0].clone())
}

pub(super) fn board_angle_in(
    template: &fashioncraft::garment::GarmentTemplate,
    board: &Board,
    i: usize,
) -> f64 {
    let panel = &template.panels[i];
    board
        .rotation
        .as_ref()
        .filter(|(id, _)| id == &panel.id)
        .map(|(_, angle)| *angle)
        .unwrap_or(panel.layout_rotation_degrees)
}

pub(super) fn board_origin_in(
    template: &fashioncraft::garment::GarmentTemplate,
    board: &Board,
    i: usize,
) -> DVec2 {
    let p = &template.panels[i];
    if let Some((_, origin)) = board.group_layout.iter().find(|(id, _)| id == &p.id) {
        return *origin;
    }
    board
        .layout
        .as_ref()
        .filter(|(id, _)| id == &p.id)
        .map(|(_, p)| *p)
        .unwrap_or_else(|| authoring::layout(template, i))
}

pub(super) fn board_boundary_parameter(
    template: &fashioncraft::garment::GarmentTemplate,
    garment: &fashioncraft::garment::CompiledGarment,
    board: &Board,
    edge: &BoundaryRef,
    rect: egui::Rect,
    pointer: egui::Pos2,
) -> f64 {
    let Some(i) = garment.panels.iter().position(|p| p.id == edge.panel) else {
        return 0.;
    };
    let panel = &garment.panels[i];
    let ids = if let Some(name) = &edge.edge {
        panel.boundaries.get(name).cloned().unwrap_or_default()
    } else {
        template.panels[i].boundary_vertices(edge.side, panel.vertices.start)
    };
    let origin = board_origin_in(template, board, i);
    let angle = board_angle_in(template, board, i);
    let project = |id: usize| {
        board.screen(
            rect,
            origin + fashioncraft::authoring::rotate_2d(garment.mesh.uv[id], angle),
        )
    };
    let mut total = 0.;
    let mut best = (f32::INFINITY, 0.);
    for pair in ids.windows(2) {
        let length = garment.mesh.uv[pair[0]].distance(garment.mesh.uv[pair[1]]);
        let (a, b) = (project(pair[0]), project(pair[1]));
        let v = b - a;
        let t = ((pointer - a).dot(v) / v.length_sq().max(1e-12)).clamp(0., 1.);
        let distance = pointer.distance(a + v * t);
        if distance < best.0 {
            best = (distance, total + length * f64::from(t));
        }
        total += length;
    }
    if total > 0. {
        (best.1 / total).clamp(0., 1.)
    } else {
        0.
    }
}

pub(super) fn board_context_menu_boundary_ref(
    template: &fashioncraft::garment::GarmentTemplate,
    panel_index: usize,
    part: &Part,
) -> Option<BoundaryRef> {
    let panel = &template.panels[panel_index];
    let name = match part {
        Part::Edge(k) => panel.polygon.as_ref()?.edges.get(*k).cloned(),
        Part::Path(name)
            if panel
                .polygon
                .as_ref()
                .is_some_and(|p| p.lines.iter().any(|l| l.id == *name)) =>
        {
            Some(name.clone())
        }
        Part::LineAnchor(line, _) | Part::LineHandle(line, _) => panel
            .polygon
            .as_ref()?
            .lines
            .get(*line)
            .map(|l| l.id.clone()),
        _ => None,
    }?;
    Some(BoundaryRef {
        reversed: false,
        panel: panel.id.clone(),
        side: Side::Top,
        edge: Some(name),
        range: [0., 1.],
    })
}

pub(super) fn board_context_menu_parameter(
    template: &fashioncraft::garment::GarmentTemplate,
    garment: &fashioncraft::garment::CompiledGarment,
    board: &Board,
    panel_index: usize,
    part: &Part,
    rect: egui::Rect,
    at: egui::Pos2,
) -> f64 {
    board_context_menu_boundary_ref(template, panel_index, part)
        .map(|reference| board_boundary_parameter(template, garment, board, &reference, rect, at))
        .unwrap_or(0.5)
}

pub(super) fn apply_board_context_menu_hit(
    template: &fashioncraft::garment::GarmentTemplate,
    authoring: &mut AuthoringUi,
    panel_index: usize,
    part: &Part,
    t: f64,
    _at: egui::Pos2,
    selected_line_on_panel: bool,
) -> bool {
    let panel = &template.panels[panel_index];
    let id = panel.id.clone();
    let internal_name = match part {
        Part::Path(name)
            if panel
                .polygon
                .as_ref()
                .is_some_and(|p| p.lines.iter().any(|l| l.id == *name)) =>
        {
            Some(name.clone())
        }
        Part::LineAnchor(line, _) | Part::LineHandle(line, _) => panel
            .polygon
            .as_ref()
            .and_then(|p| p.lines.get(*line))
            .map(|l| l.id.clone()),
        _ => None,
    };
    if let Some(name) = internal_name {
        let reference = BoundaryRef {
            reversed: false,
            panel: id,
            side: Side::Top,
            edge: Some(name),
            range: [0., 1.],
        };
        let seam = context_menu_seam_at_boundary(
            template,
            authoring.selection.seam.as_deref(),
            &reference,
            t,
        );
        authoring.select_boundary_without_sewing_draft(reference, seam);
        return true;
    }
    if let Part::Edge(k) = part
        && let Some(name) = panel
            .polygon
            .as_ref()
            .and_then(|p| p.edges.get(*k))
            .cloned()
    {
        let reference = BoundaryRef {
            reversed: false,
            panel: id.clone(),
            side: Side::Top,
            edge: Some(name),
            range: [0., 1.],
        };
        if template
            .seams
            .iter()
            .any(|s| s.references().any(|r| same_edge(&reference, r)))
        {
            let seam = context_menu_seam_at_boundary(
                template,
                authoring.selection.seam.as_deref(),
                &reference,
                t,
            );
            authoring.select_boundary_without_sewing_draft(reference, seam);
            return true;
        }
    }
    let selected_seam_on_panel = authoring.selection.seam.as_ref().is_some_and(|sid| {
        template
            .seams
            .iter()
            .find(|s| &s.id == sid)
            .is_some_and(|s| s.references().any(|r| r.panel == id))
    });
    selected_line_on_panel || selected_seam_on_panel
}

/// Whether `name` is an internal line or a hole edge of `polygon`: a named boundary that
/// `board_hit` reports as [`Part::Path`] rather than as a contour [`Part::Edge`].
pub(super) fn is_inner_boundary(polygon: Option<&PolygonPattern>, name: &str) -> bool {
    polygon.is_some_and(|p| {
        p.lines.iter().any(|l| l.id == name)
            || p.holes.iter().any(|h| h.edges.iter().any(|e| e == name))
    })
}

pub(super) fn focus_edit_drag_for_part(
    template: &fashioncraft::garment::GarmentTemplate,
    authoring: &mut AuthoringUi,
    panel_index: usize,
    part: &Part,
    t: f64,
) {
    let panel = &template.panels[panel_index];
    match part {
        Part::Rotation => authoring.focus_edit_drag(),
        Part::Handle(_, _) | Part::LineAnchor(_, _) | Part::LineHandle(_, _) => {
            authoring.selection.seam_card = None;
            authoring.selection.board_menu = None;
        }
        // Pressing an internal line or a hole edge selects that boundary, as a click would, so
        // a boundary or seam selected earlier (even on another piece) never stays the Delete
        // target. A hole edge does not move with the drag.
        Part::Path(name) if is_inner_boundary(panel.polygon.as_ref(), name) => {
            let already_selected = authoring
                .edge
                .as_ref()
                .is_some_and(|e| e.panel == panel.id && e.edge.as_deref() == Some(name.as_str()));
            if !already_selected {
                let reference = BoundaryRef {
                    reversed: false,
                    panel: panel.id.clone(),
                    side: Side::Top,
                    edge: Some(name.clone()),
                    range: [0., 1.],
                };
                let seam = unique_seam_at_boundary(template, &reference, t);
                authoring.select_boundary_without_sewing_draft(reference, seam);
                authoring.selection.board_menu = None;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn freehand_gesture_uses_all_samples_and_release_outside_canvas() {
        let mut board = Board::default();
        board.freehand.enabled = true;
        board.set_view_rotation_degrees(32.);
        let rect = canvas(600., 500.);
        let start = egui::pos2(100., 100.);
        let end = egui::pos2(610., 400.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(!board.capture_freehand(rect, vec![button(start, true)], true));
        assert!(board.capture_freehand(
            rect,
            vec![
                egui::Event::PointerMoved(egui::pos2(150., 200.)),
                egui::Event::PointerMoved(egui::pos2(200., 300.)),
                button(end, false),
            ],
            false
        ));
        assert_eq!(board.freehand.samples.len(), 4);
        assert_eq!(board.freehand.samples[0], board.world(rect, start));
        assert_eq!(board.freehand.samples[3], board.world(rect, end));
        assert!(!board.freehand.drawing);
        board.clear_preview();
        assert!(board.freehand.samples.is_empty());
        assert!(!board.freehand.enabled);
    }

    #[test]
    fn freehand_overflow_and_focus_loss_cannot_commit_a_partial_stroke() {
        let mut board = Board::default();
        board.freehand.enabled = true;
        for i in 0..4097 {
            board.freehand.push(DVec2::new(i as f64, 0.));
        }
        assert!(board.freehand.overflow);
        assert!(board.freehand.error.is_some());
        assert!(board.freehand.preview.is_none());
        assert_eq!(board.freehand.samples.len(), 4096);
        assert!(!board.capture_freehand(
            canvas(600., 500.),
            vec![egui::Event::WindowFocused(false)],
            false
        ));
        assert!(board.freehand.samples.is_empty());
    }
    use super::*;

    fn canvas(width: f32, height: f32) -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, height))
    }

    fn close(actual: f64, expected: f64, tolerance: f64, what: &str) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{what}: {actual} vs {expected}"
        );
    }

    /// Screen position obtained by rotating `p` about the canvas centre, the way
    /// the view rotation moves the drawn board.
    fn rotate_screen(p: egui::Pos2, centre: egui::Pos2, degrees: f64) -> egui::Pos2 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let d = Vec2::new(p.x - centre.x, p.y - centre.y);
        centre
            + Vec2::new(
                (cos * f64::from(d.x) - sin * f64::from(d.y)) as f32,
                (sin * f64::from(d.x) + cos * f64::from(d.y)) as f32,
            )
    }

    #[test]
    fn material_round_trip_survives_view_rotation_and_zoom() {
        let rect = canvas(900., 700.);
        for degrees in [0., 30., 90., 180., -137.5] {
            let mut board = Board::default();
            board.set_view_rotation_degrees(degrees);
            board.scale = 437.;
            for point in [DVec2::ZERO, DVec2::new(0.25, -0.4), DVec2::new(-1.2, 3.5)] {
                let screen = board.screen(rect, point);
                let back = board.world(rect, screen);
                assert!(
                    (back - point).length() < 1e-4,
                    "{degrees}: {point:?} -> {screen:?} -> {back:?}"
                );
            }
        }
    }

    #[test]
    fn view_rotation_moves_the_drawing_but_not_the_material_point() {
        let rect = canvas(800., 600.);
        let mut board = Board {
            center: DVec2::new(0.3, -0.2),
            scale: 250.,
            ..Default::default()
        };
        let pixel = egui::pos2(690., 130.);
        let material = board.world(rect, pixel);
        for degrees in [15., 90., 180., 270., -37.5] {
            board.set_view_rotation_degrees(degrees);
            let drawn = board.screen(rect, material);
            let expected = rotate_screen(pixel, rect.center(), degrees);
            assert!(
                (drawn - expected).length() < 0.01,
                "{degrees}: drawn {drawn:?} vs {expected:?}"
            );
            // Reading the rotated pixel back returns the identical material point.
            assert!(
                (board.world(rect, drawn) - material).length() < 1e-6,
                "{degrees}"
            );
        }
    }

    #[test]
    fn zoom_keeps_the_material_point_under_the_cursor() {
        let rect = canvas(1000., 640.);
        let cursor = egui::pos2(760., 180.);
        for degrees in [0., 42.] {
            let mut board = Board::default();
            board.set_view_rotation_degrees(degrees);
            let anchor = board.world(rect, cursor);
            board.zoom_at(rect, cursor, 2.5);
            close(board.scale as f64, 750., 1e-3, "scale");
            assert!(
                (board.world(rect, cursor) - anchor).length() < 1e-9,
                "{degrees}: the cursor anchor moved"
            );
            board.zoom_at(rect, cursor, 1. / 2.5);
            assert!(
                (board.world(rect, cursor) - anchor).length() < 1e-6,
                "{degrees}: zoom out did not return"
            );
        }
    }

    #[test]
    fn zoom_clamps_without_moving_the_cursor_anchor() {
        let rect = canvas(800., 600.);
        let cursor = egui::pos2(120., 520.);
        let mut board = Board::default();
        let anchor = board.world(rect, cursor);
        board.zoom_at(rect, cursor, 1e9);
        close(
            f64::from(board.scale),
            f64::from(MAX_SCALE),
            1e-3,
            "zoom in clamp",
        );
        assert!((board.world(rect, cursor) - anchor).length() < 1e-6);
        board.zoom_at(rect, cursor, 1e-9);
        close(
            f64::from(board.scale),
            f64::from(MIN_SCALE),
            1e-3,
            "zoom out clamp",
        );
        // A non-positive factor is not a zoom.
        board.zoom_at(rect, cursor, -1.);
        close(
            f64::from(board.scale),
            f64::from(MIN_SCALE),
            1e-3,
            "unchanged",
        );
    }

    #[test]
    fn pan_follows_the_pointer_in_view_space() {
        let rect = canvas(900., 600.);
        let delta = Vec2::new(24., -37.);
        for degrees in [0., 90., -31.5] {
            let mut board = Board::default();
            board.set_view_rotation_degrees(degrees);
            board.scale = 500.;
            let before = board.world(rect, egui::pos2(450., 300.));
            board.pan_by(delta);
            let after = board.world(rect, egui::pos2(450. + delta.x, 300. + delta.y));
            assert!(
                (after - before).length() < 1e-6,
                "{degrees}: the material point under the pointer did not follow it"
            );
        }
    }

    #[test]
    fn fit_centres_and_fits_the_corners_in_any_rotation() {
        let rect = canvas(1200., 500.);
        let corners = [
            DVec2::new(0., 0.),
            DVec2::new(0.4, 0.),
            DVec2::new(0.4, 0.6),
            DVec2::new(0., 0.6),
        ];
        for degrees in [0., 90., 45., 180.] {
            let mut board = Board::default();
            board.set_view_rotation_degrees(degrees);
            board.fit_corners(rect, &corners);
            assert!(board.fitted, "{degrees}");
            for corner in corners {
                let p = board.screen(rect, corner);
                assert!(rect.contains(p), "{degrees}: {p:?} outside {rect:?}");
            }
        }
    }

    #[test]
    fn fit_is_unaffected_by_translating_the_corner_set() {
        let rect = canvas(800., 700.);
        let base = [DVec2::ZERO, DVec2::new(0.3, 0.4), DVec2::new(0.3, 0.)];
        let mut a = Board::default();
        a.fit_corners(rect, &base);
        let shifted: Vec<_> = base.iter().map(|p| *p + DVec2::new(2.5, -1.25)).collect();
        let mut b = Board::default();
        b.fit_corners(rect, &shifted);
        close(b.scale as f64, a.scale as f64, 1e-6, "scale");
        // The same relative corner sits at the same pixel in both boards.
        let pa = a.screen(rect, base[1]);
        let pb = b.screen(rect, shifted[1]);
        assert!((pa - pb).length() < 1e-3, "{pa:?} vs {pb:?}");
    }

    #[test]
    fn reset_view_clears_rotation_and_requests_a_fit() {
        let mut board = Board::default();
        board.set_view_rotation_degrees(123.);
        board.fit_corners(
            canvas(800., 600.),
            &[DVec2::ZERO, DVec2::new(0.5, 0.5), DVec2::new(1., 0.3)],
        );
        assert!(board.fitted);
        board.reset_view();
        close(board.view_rotation_degrees(), 0., 1e-12, "rotation");
        assert!(!board.fitted, "reset asks for a refit with the rectangle");
        board.request_fit();
        assert!(!board.fitted);
    }

    #[test]
    fn panning_or_zooming_marks_empty_board_as_fitted() {
        let mut board = Board::default();
        assert!(!board.fitted);
        board.zoom_at(canvas(800., 600.), egui::pos2(400., 300.), -1.0);
        assert!(!board.fitted);
        board.zoom_at(canvas(800., 600.), egui::pos2(400., 300.), f64::NAN);
        assert!(!board.fitted);
        board.zoom_at(canvas(800., 600.), egui::pos2(400., 300.), 1.25);
        assert!(board.fitted);
        board.request_fit();
        assert!(!board.fitted);
        board.pan_by(egui::vec2(24., -12.));
        assert!(board.fitted);
    }

    #[test]
    fn magnet_step_comes_from_the_preference() {
        let mut board = Board::default();
        assert_eq!(board.snap_grid_mm(), 10.);
        // The default reproduces the historical 10 mm grid exactly.
        assert_eq!(
            board.snapped(DVec2::new(0.155, -0.194)),
            DVec2::new(0.16, -0.19)
        );
        board.snap_mm = 2.5;
        assert_eq!(board.snap_grid_mm(), 2.5);
        assert_eq!(
            board.snapped(DVec2::new(0.155, -0.194)),
            DVec2::new(0.155, -0.195)
        );
        board.snap = false;
        assert_eq!(
            board.snapped(DVec2::new(0.155, -0.194)),
            DVec2::new(0.155, -0.194)
        );
        board.snap = true;
        board.snap_mm = f64::NAN;
        assert_eq!(board.snap_grid_mm(), 10.);
        board.snap_mm = 1e9;
        assert_eq!(board.snap_grid_mm(), 100.);
        board.snap_mm = -5.;
        assert_eq!(board.snap_grid_mm(), 0.1);
    }

    #[test]
    fn rotation_wraps_to_the_short_range() {
        let mut board = Board::default();
        board.rotate_view_by(90.);
        close(board.view_rotation_degrees(), 90., 1e-9, "90");
        board.rotate_view_by(90.);
        close(board.view_rotation_degrees(), 180., 1e-9, "180");
        board.rotate_view_by(90.);
        close(board.view_rotation_degrees(), -90., 1e-9, "-90");
        board.rotate_view_by(-90.);
        close(board.view_rotation_degrees(), 180., 1e-9, "180 again");
        board.set_view_rotation_degrees(0.);
        close(board.view_rotation_degrees(), 0., 1e-12, "zero");
        board.set_view_rotation_degrees(720.);
        close(board.view_rotation_degrees(), 0., 1e-9, "720 wraps to 0");
    }

    fn geometry(points: &[DVec2], segments: &[[DVec2; 2]]) -> SnapGeometry {
        SnapGeometry {
            points: points.to_vec(),
            segments: segments.to_vec(),
            guides: vec![],
        }
    }

    #[test]
    fn smart_guides_line_up_points_and_dragged_groups() {
        let rect = canvas(800., 600.);
        let board = Board::default();
        let others = [DVec2::new(0.1, 0.3), DVec2::new(0.5, 0.05)];
        // A point dragged near x = 0.1 and y = 0.05 lines up with both candidates.
        let near = board.screen(rect, DVec2::new(0.103, 0.052));
        let raw = board.world(rect, near);
        let snap = align_snap(
            raw,
            &others,
            |p| board.screen(rect, p).distance(near),
            ALIGN_PX,
        )
        .unwrap();
        assert_eq!(snap.kind, SnapKind::Align);
        close(snap.point.x, 0.1, 1e-12, "x from the first point");
        close(snap.point.y, 0.05, 1e-12, "y from the second point");
        assert_eq!(snap.align_from, [Some(others[0]), Some(others[1])]);
        // Far from every coordinate: no smart guide.
        let far = board.screen(rect, DVec2::new(0.3, 0.2));
        let raw = board.world(rect, far);
        assert!(
            align_snap(
                raw,
                &others,
                |p| board.screen(rect, p).distance(far),
                ALIGN_PX
            )
            .is_none()
        );
        // Through the resolver: real geometry first, then the smart guide before the grid.
        let geometry = SnapGeometry {
            points: others.to_vec(),
            ..Default::default()
        };
        assert_eq!(
            board
                .resolve_snap(rect, near, &geometry, None, false, false)
                .kind,
            SnapKind::Align
        );
        let off = Board {
            smart_guides: false,
            ..Default::default()
        };
        assert_eq!(
            off.resolve_snap(rect, near, &geometry, None, false, false)
                .kind,
            SnapKind::Grid
        );
        // A dragged group: the smallest correction per axis, with its alignment segments.
        let moving = [DVec2::new(0.198, 0.0), DVec2::new(0.3, 0.404)];
        let targets = [DVec2::new(0.2, 0.9), DVec2::new(0.7, 0.4)];
        let (shift, lines) = smart_offset(&moving, &targets, 0.005);
        close(shift.x, 0.002, 1e-12, "x shift");
        close(shift.y, -0.004, 1e-12, "y shift");
        assert_eq!(lines.len(), 2);
        let (none, no_lines) = smart_offset(&moving, &[DVec2::new(5., 5.)], 0.005);
        assert_eq!(none, DVec2::ZERO);
        assert!(no_lines.is_empty());
    }

    #[test]
    fn guides_snap_after_real_geometry_and_their_crossings_win() {
        use fashioncraft::fitting::GuideAxis;
        let rect = canvas(800., 600.);
        let board = Board::default();
        let mut geometry = geometry(&[], &[]);
        geometry.guides = vec![(GuideAxis::Horizontal, 0.2), (GuideAxis::Vertical, 0.1)];
        // Near the horizontal guide only: the point slides onto it.
        let near_line = board.screen(rect, DVec2::new(0.3, 0.2)) + Vec2::new(0., 4.);
        let snap = board.resolve_snap(rect, near_line, &geometry, None, false, false);
        assert_eq!(snap.kind, SnapKind::Guide);
        close(snap.point.y, 0.2, 1e-12, "on the guide");
        // Near both: the crossing.
        let near_cross = board.screen(rect, DVec2::new(0.1, 0.2)) + Vec2::new(3., -3.);
        let snap = board.resolve_snap(rect, near_cross, &geometry, None, false, false);
        assert_eq!(snap.kind, SnapKind::Guide);
        close(
            (snap.point - DVec2::new(0.1, 0.2)).length(),
            0.,
            1e-12,
            "crossing",
        );
        // A real point still outranks a guide.
        let mut with_point = geometry;
        with_point.points.push(DVec2::new(0.1, 0.2));
        let snap = board.resolve_snap(rect, near_cross, &with_point, None, false, false);
        assert_eq!(snap.kind, SnapKind::Point);
        // Far from everything the grid takes over again.
        let far = board.screen(rect, DVec2::new(0.35, 0.35));
        let snap = board.resolve_snap(rect, far, &with_point, None, false, false);
        assert_eq!(snap.kind, SnapKind::Grid);
    }

    #[test]
    fn snap_priorities_prefer_real_geometry_over_the_grid() {
        let rect = canvas(800., 600.);
        let board = Board::default();
        let anchor = DVec2::new(0.1, 0.1);
        let segment = [DVec2::new(0.2, 0.2), DVec2::new(0.4, 0.2)];
        let geometry = geometry(&[anchor], &[segment]);

        let on_point = board.screen(rect, anchor);
        let snap = board.resolve_snap(rect, on_point, &geometry, None, false, false);
        assert_eq!(snap.kind, SnapKind::Point);
        close((snap.point - anchor).length(), 0., 1e-12, "point");

        // Three pixels away still captures the point rather than the grid.
        let near = on_point + Vec2::new(3., 0.);
        assert_eq!(
            board
                .resolve_snap(rect, near, &geometry, None, false, false)
                .kind,
            SnapKind::Point
        );

        // A segment midpoint outranks the on-edge candidate.
        let middle = board.screen(rect, DVec2::new(0.3, 0.2));
        assert_eq!(
            board
                .resolve_snap(rect, middle, &geometry, None, false, false)
                .kind,
            SnapKind::Midpoint
        );

        // Elsewhere on the segment: the perpendicular foot, with its arclength.
        let on_edge = board.screen(rect, DVec2::new(0.35, 0.2));
        let snap = board.resolve_snap(rect, on_edge, &geometry, None, false, false);
        assert_eq!(snap.kind, SnapKind::OnEdge);
        close(snap.along_m, 0.15, 1e-6, "along the boundary");

        // Far from everything: the grid, named with its step.
        let far = board.screen(rect, DVec2::new(0.32, 0.9));
        let snap = board.resolve_snap(rect, far, &geometry, None, false, false);
        assert_eq!(snap.kind, SnapKind::Grid);
        assert_eq!(snap.label(10.), "Grid 10.0 mm");
    }

    #[test]
    fn pattern_snapping_and_the_grid_can_each_be_turned_off() {
        let rect = canvas(800., 600.);
        let anchor = DVec2::new(0.1, 0.1);
        let segment = [DVec2::new(0.2, 0.2), DVec2::new(0.4, 0.2)];
        let geometry = geometry(&[anchor], &[segment]);
        let board = Board {
            snap_pattern: false,
            smart_guides: false,
            ..Default::default()
        };
        // Points, midpoints and lines no longer capture the pointer: the grid does.
        for at in [anchor, DVec2::new(0.3, 0.2), DVec2::new(0.35, 0.2)] {
            let pointer = board.screen(rect, at) + Vec2::new(2., 1.);
            let snap = board.resolve_snap(rect, pointer, &geometry, None, false, false);
            assert_eq!(snap.kind, SnapKind::Grid, "{at}");
        }
        // Smart guides, a separate switch, still line the pointer up with pattern points.
        let guided = Board {
            snap_pattern: false,
            ..Default::default()
        };
        let pointer = guided.screen(rect, anchor) + Vec2::new(2., 1.);
        let snap = guided.resolve_snap(rect, pointer, &geometry, None, false, false);
        assert_eq!(snap.kind, SnapKind::Align);
        // With nothing on, the pointer is taken as it is.
        let free = Board {
            snap_pattern: false,
            smart_guides: false,
            snap: false,
            ..Default::default()
        };
        let pointer = free.screen(rect, anchor) + Vec2::new(2., 1.);
        let snap = free.resolve_snap(rect, pointer, &geometry, None, false, false);
        assert_eq!(snap.kind, SnapKind::Free);
    }

    #[test]
    fn the_capture_radius_is_the_same_at_every_zoom() {
        let rect = canvas(900., 700.);
        let anchor = DVec2::new(0.5, 0.4);
        let geometry = geometry(&[anchor], &[]);
        for scale in [60., 300., 2400.] {
            let board = Board {
                scale,
                ..Default::default()
            };
            let at = board.screen(rect, anchor);
            assert_eq!(
                board
                    .resolve_snap(rect, at + Vec2::new(8., 0.), &geometry, None, false, false)
                    .kind,
                SnapKind::Point,
                "scale {scale}"
            );
            assert_ne!(
                board
                    .resolve_snap(rect, at + Vec2::new(40., 0.), &geometry, None, false, false)
                    .kind,
                SnapKind::Point,
                "scale {scale}"
            );
        }
    }

    #[test]
    fn the_suspend_modifier_places_the_raw_pointer_position() {
        let rect = canvas(800., 600.);
        let board = Board::default();
        let anchor = DVec2::new(0.1, 0.1);
        let geometry = geometry(&[anchor], &[]);
        let at = board.screen(rect, anchor);
        let snap = board.resolve_snap(rect, at, &geometry, None, false, true);
        assert_eq!(snap.kind, SnapKind::Free);
        assert!(snap.suspended);
        assert!((snap.point - board.world(rect, at)).length() < 1e-12);
        assert_eq!(snap.label(10.), "Free · snap off");
    }

    #[test]
    fn the_magnet_checkbox_only_controls_the_grid() {
        let rect = canvas(800., 600.);
        let board = Board {
            snap: false,
            ..Default::default()
        };
        let coarse = DVec2::new(0.313, 0.427);
        let snap = board.resolve_snap(
            rect,
            board.screen(rect, coarse),
            &SnapGeometry::default(),
            None,
            false,
            false,
        );
        assert_eq!(snap.kind, SnapKind::Free);
        // The pointer is resolved through f32 screen pixels, so the material
        // round trip carries pixel-quantisation error, not a grid offset.
        close((snap.point - coarse).length(), 0., 1e-6, "raw position");
        // Geometric snaps stay available with the grid magnet switched off.
        let geometry = geometry(&[DVec2::new(0.4, 0.4)], &[]);
        let on_point = board.screen(rect, DVec2::new(0.4, 0.4));
        assert_eq!(
            board
                .resolve_snap(rect, on_point, &geometry, None, false, false)
                .kind,
            SnapKind::Point
        );
    }

    #[test]
    fn the_angle_lock_lands_on_exact_increments() {
        let rect = canvas(900., 700.);
        let board = Board::default();
        let reference = DVec2::new(0.4, 0.4);
        let from = board.screen(rect, reference);
        for offset in [
            Vec2::new(60., 12.),
            Vec2::new(20., 80.),
            Vec2::new(-70., 33.),
        ] {
            let pointer = from + offset;
            let snap = board.resolve_snap(
                rect,
                pointer,
                &SnapGeometry::default(),
                Some(reference),
                true,
                false,
            );
            assert_eq!(snap.kind, SnapKind::Angle);
            let direction = (snap.point - reference).normalize();
            let degrees = direction.y.atan2(direction.x).to_degrees();
            let remainder = (degrees / ANGLE_STEP_DEGREES).round() * ANGLE_STEP_DEGREES - degrees;
            assert!(remainder.abs() < 1e-9, "{degrees} is not a step");
            // The length still follows the pointer, so the user keeps control.
            close(
                (snap.point - reference).length(),
                board.world(rect, pointer).distance(reference),
                1e-9,
                "radius",
            );
        }
        // Without the modifier the angle is free.
        let pointer = from + Vec2::new(60., 12.);
        assert_ne!(
            board
                .resolve_snap(
                    rect,
                    pointer,
                    &SnapGeometry::default(),
                    Some(reference),
                    false,
                    false
                )
                .kind,
            SnapKind::Angle
        );
    }

    #[test]
    fn measurement_helpers_report_true_lengths_and_angles() {
        let square = [
            DVec2::ZERO,
            DVec2::new(0.4, 0.),
            DVec2::new(0.4, 0.6),
            DVec2::new(0., 0.6),
        ];
        close(polyline_length(&square), 1.4, 1e-12, "open polyline");
        close(closed_perimeter(&square), 2.0, 1e-12, "perimeter");
        close(
            corner_angle(square[3], square[0], square[1]).unwrap(),
            90.,
            1e-9,
            "right angle",
        );
        close(
            corner_angle(DVec2::new(-1., 0.), DVec2::ZERO, DVec2::X).unwrap(),
            180.,
            1e-9,
            "straight corner",
        );
        // Degenerate corners report unknown rather than a fabricated number.
        assert!(corner_angle(DVec2::ZERO, DVec2::ZERO, DVec2::X).is_none());
        assert_eq!(closed_perimeter(&[DVec2::ZERO]), 0.);
        assert_eq!(polyline_length(&[]), 0.);
    }

    #[test]
    fn clearing_a_preview_drops_the_point_selection() {
        let mut board = Board {
            selection: vec![1, 3],
            selection_panel: Some("panel_1".into()),
            point_groups: [("panel_2".into(), vec![2])].into_iter().collect(),
            ..Default::default()
        };
        board.clear_preview();
        assert!(board.selection.is_empty());
        assert!(board.selection_panel.is_none());
        assert!(board.point_groups.is_empty());
        assert_eq!(board.point_count(), 0);
    }

    #[test]
    fn dragging_on_a_rotated_translated_panel_preserves_the_grip_offset() {
        let mut board = Board::default();
        board.set_view_rotation_degrees(37.);
        let rect = canvas(900., 700.);
        let origin = DVec2::new(0.8, -0.4);
        let local = DVec2::new(0.2, 0.1);
        let angle = 63.;
        let anchor = origin + authoring::rotate_2d(local, angle);
        let press = anchor + DVec2::new(0.003, -0.004);
        let pixel_delta = egui::vec2(25., -17.);
        let cursor = board.screen(rect, press) + pixel_delta;
        let moved = board.anchor_cursor(rect, origin, angle, local, press, cursor);
        assert!(moved.distance(board.screen(rect, anchor) + pixel_delta) < 0.001);
    }

    #[test]
    fn arrow_nudges_follow_screen_axes_after_both_rotations() {
        let mut board = Board::default();
        board.set_view_rotation_degrees(90.);
        let rect = canvas(900., 700.);
        for angle in [0., 37., 90.] {
            let delta = board.nudge_delta(DVec2::X, angle, 10.) / 1000.;
            let projected = board.screen(rect, authoring::rotate_2d(delta, angle))
                - board.screen(rect, DVec2::ZERO);
            assert!((projected.x - board.scale * 0.01).abs() < 0.001);
            assert!(projected.y.abs() < 0.001);
        }
    }

    #[test]
    fn shift_click_selection_toggles_and_retains_explicit_panel_owners() {
        let mut board = Board::default();
        board.select_point("a".into(), 1, false);
        board.select_point("a".into(), 3, true);
        assert_eq!(board.selection, vec![1, 3]);
        board.select_point("a".into(), 1, true);
        assert_eq!(board.selection, vec![3]);
        board.select_point("b".into(), 0, true);
        assert_eq!(board.selection, vec![0]);
        assert_eq!(board.point_count(), 2);
        assert!(board.point_selected("a", 3));
    }

    #[test]
    fn freehand_activation_resets_the_old_draft_and_replace_mode() {
        let mut authoring = super::super::authoring_ui::AuthoringUi {
            replace: true,
            ..Default::default()
        };
        authoring.draft.push(DVec2::new(0.1, 0.2));
        authoring.tangents.push(DVec2::X);
        authoring.board.freehand.enabled = true;
        authoring.board.freehand.samples.push(DVec2::new(0.3, 0.4));
        enter_freehand_draft(&mut authoring);
        assert!(authoring.board.freehand.enabled);
        assert!(authoring.board.freehand.samples.is_empty());
        assert!(!authoring.replace);
        assert!(authoring.draft.is_empty());
        assert!(authoring.tangents.is_empty());
    }

    #[test]
    fn board_chrome_partitions_canvas_rail_and_status_without_overlap() {
        for (w, h) in [(420., 400.), (560., 600.), (1200., 800.)] {
            let outer = canvas(w, h);
            let (board, rail, status) = split_board_chrome(outer);
            assert!((rail.width() - BOARD_RAIL_WIDTH).abs() < 1e-4);
            assert!((status.height() - BOARD_STATUS_HEIGHT).abs() < 1e-4);
            assert!((board.right() - rail.left()).abs() < 1e-4);
            assert!((board.bottom() - status.top()).abs() < 1e-4);
            assert!((rail.bottom() - status.top()).abs() < 1e-4);
            assert!((board.width() + rail.width() - outer.width()).abs() < 1e-4);
            assert!((board.height() + status.height() - outer.height()).abs() < 1e-4);
        }
    }

    #[test]
    fn active_tool_bar_adapts_contrast_across_light_and_dark_themes() {
        use super::super::board_display::{composite_over, contrast_ratio};
        use super::super::settings::{Preferences, ThemeChoice, apply};

        for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
            let ctx = egui::Context::default();
            let prefs = Preferences {
                theme,
                ..Preferences::default()
            };
            apply(&ctx, &prefs);
            let egui_theme = match theme {
                ThemeChoice::Light => egui::Theme::Light,
                ThemeChoice::Dark => egui::Theme::Dark,
            };
            let visuals = &ctx.style_of(egui_theme).visuals;
            let bar = active_tool_bar_colors(visuals);
            assert!(
                contrast_ratio(bar.ink, bar.background) >= 7.0,
                "{theme:?}: ink vs bar bg ratio={}",
                contrast_ratio(bar.ink, bar.background)
            );
            assert!(
                contrast_ratio(bar.muted, bar.background) >= 4.5,
                "{theme:?}: muted vs bar bg ratio={}",
                contrast_ratio(bar.muted, bar.background)
            );
            assert!(
                contrast_ratio(bar.accent, bar.background) >= 4.5,
                "{theme:?}: accent vs bar bg ratio={}",
                contrast_ratio(bar.accent, bar.background)
            );
            let chip_bg = composite_over(bar.chip_fill, bar.background);
            assert!(
                contrast_ratio(bar.ink, chip_bg) >= 7.0,
                "{theme:?}: ink vs chip fill ratio={}",
                contrast_ratio(bar.ink, chip_bg)
            );
        }
    }

    #[test]
    fn numeric_hud_yields_keys_when_focus_moves_to_another_field() {
        let ctx = egui::Context::default();
        let rect = canvas(900., 700.);
        let mut authoring = super::super::authoring_ui::AuthoringUi {
            tool: Tool::Rectangle,
            ..Default::default()
        };
        let mut chat = String::from("shorten hem by 2 cm");
        let chat_id = egui::Id::new("assistant.chat.input");
        let hover = Some(egui::pos2(300., 300.));
        let key_event = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let run_frame = |authoring: &mut super::super::authoring_ui::AuthoringUi,
                         chat: &mut String,
                         events: Vec<egui::Event>,
                         probe_key: Option<egui::Key>| {
            let mut result = (false, false);
            let mut key_still_available = false;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    result = tick_numeric_hud(authoring, ui.ctx(), rect, hover);
                    if let Some(key) = probe_key {
                        key_still_available = ui
                            .ctx()
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
                    }
                    if result.0 {
                        show_numeric_hud(authoring, i18n::Language::English, ui.ctx(), rect);
                    }
                    egui::Window::new("Assistant").show(ui.ctx(), |ui| {
                        ui.add(egui::TextEdit::singleline(chat).id(chat_id));
                    });
                },
            );
            out.textures_delta.clear();
            (result, key_still_available)
        };

        // 1. Open the numeric pill with Tab while hovering over the board.
        let ((open, committed), _) = run_frame(
            &mut authoring,
            &mut chat,
            vec![key_event(egui::Key::Tab)],
            None,
        );
        assert!(open && !committed);
        assert!(authoring.numeric_hud.is_some());
        // Give the rectangle a valid non-zero size so Enter would commit if stolen.
        {
            let hud = authoring.numeric_hud.as_mut().unwrap();
            hud.fields[0].text = "200".into();
            hud.typed(0);
            hud.fields[1].text = "150".into();
            hud.typed(1);
        }

        // 2. Move focus to the separate chat TextEdit; Enter, Tab, and Escape must NOT be
        //    consumed by the numeric pill and must not create a rectangle or cancel the pill.
        ctx.memory_mut(|m| m.request_focus(chat_id));
        for key in [egui::Key::Enter, egui::Key::Tab, egui::Key::Escape] {
            let ((open, committed), available) =
                run_frame(&mut authoring, &mut chat, vec![key_event(key)], Some(key));
            assert!(
                open && !committed,
                "key {key:?} must not commit or close the pill while another widget has focus"
            );
            assert!(
                available,
                "key {key:?} must remain unconsumed for the focused widget"
            );
            assert!(authoring.numeric_hud.is_some());
            assert!(authoring.draft.is_empty());
        }

        // 3. Clicking/focusing field 1 syncs hud.focus in show_numeric_hud.
        ctx.memory_mut(|m| m.request_focus(hud_field_id(1)));
        let ((open, committed), _) = run_frame(&mut authoring, &mut chat, vec![], None);
        assert!(open && !committed);
        assert_eq!(authoring.numeric_hud.as_ref().unwrap().focus, 1);

        // 4. Returning focus to field 0 and pressing Enter commits the rectangle.
        ctx.memory_mut(|m| m.request_focus(hud_field_id(0)));
        let ((open, committed), available) = run_frame(
            &mut authoring,
            &mut chat,
            vec![key_event(egui::Key::Enter)],
            Some(egui::Key::Enter),
        );
        assert!(
            !open && committed,
            "Enter in HUD field 0 must commit the rectangle"
        );
        assert!(!available, "HUD must consume Enter when it owns focus");
        assert!(authoring.numeric_hud.is_none());
        assert_eq!(authoring.draft.len(), 4);
    }

    #[test]
    fn trackpad_mode_line_wheel_zooms_around_cursor_while_point_scroll_pans() {
        let cursor = egui::pos2(240., 210.);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800., 600.));
        let ctx = egui::Context::default();
        let mut board = Board {
            scale: 500.,
            ..Default::default()
        };
        let run = |board: &mut Board, mut events: Vec<egui::Event>, modifiers: egui::Modifiers| {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            let mut board_rect = egui::Rect::NOTHING;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            let (rect, response) = ui.allocate_exact_size(
                                Vec2::new(600., 500.),
                                egui::Sense::click_and_drag(),
                            );
                            board_rect = rect;
                            super::super::view_controls::board_interact(
                                board,
                                rect,
                                &response,
                                super::super::settings::NavigationMode::Trackpad,
                            );
                        });
                },
            );
            output.textures_delta.clear();
            board_rect
        };

        let rect = run(
            &mut board,
            vec![egui::Event::PointerMoved(cursor)],
            egui::Modifiers::NONE,
        );
        let world_anchor = board.world(rect, cursor);
        // Physical mouse scroll wheel (`Line`) zooms in around the cursor even in Trackpad mode.
        run(
            &mut board,
            vec![
                egui::Event::PointerMoved(cursor),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0., 3.),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            egui::Modifiers::NONE,
        );
        assert!(board.scale > 500., "expected line wheel to zoom in");
        assert!(
            (board.world(rect, cursor) - world_anchor).length() < 1e-4,
            "line wheel zoom must keep material anchor fixed under cursor"
        );
        let scale_after_wheel = board.scale;
        let center_after_wheel = board.center;
        // Follow-up frame with no wheel events must not drift from egui's smooth_scroll_delta.
        run(
            &mut board,
            vec![egui::Event::PointerMoved(cursor)],
            egui::Modifiers::NONE,
        );
        assert_eq!(board.scale, scale_after_wheel);
        assert!((board.center - center_after_wheel).length() < 1e-9);

        // Two-finger trackpad scroll (`Point`) still pans without changing zoom.
        run(
            &mut board,
            vec![
                egui::Event::PointerMoved(cursor),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(20., -12.),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            egui::Modifiers::NONE,
        );
        assert_eq!(board.scale, scale_after_wheel);
        assert!(board.center.x < center_after_wheel.x);
        assert!(board.center.y > center_after_wheel.y);
    }

    #[test]
    fn frame_button_close_to_fit_and_zoomed_out_badge_declutter() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800., 600.));
        let piece_corners = [
            DVec2::new(0.0, 0.0),
            DVec2::new(0.3, 0.0),
            DVec2::new(0.3, 0.4),
            DVec2::new(0.0, 0.4),
        ];
        let all_corners = [
            DVec2::new(0.0, 0.0),
            DVec2::new(1.5, 0.0),
            DVec2::new(1.5, 0.8),
            DVec2::new(0.0, 0.8),
        ];
        let mut board = Board::default();
        board.fit_corners(rect, &all_corners);
        assert!(!board.close_to_fit(rect, &piece_corners));
        board.fit_corners(rect, &piece_corners);
        assert!(board.close_to_fit(rect, &piece_corners));

        let rect_of =
            |w: f32, h: f32| Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(w, h)));
        // Schmitt-trigger hysteresis: stay hidden up to 310 px when zooming in from overview,
        // then stay visible back down to 195 px when zooming out.
        let mut latch = false;
        for span in [160., 222., 241., 305.] {
            latch = update_badge_zoom_latch(latch, rect_of(span * 0.5, span));
            assert!(!latch, "zooming in at {span} px must remain hidden");
        }
        latch = update_badge_zoom_latch(latch, rect_of(160., 320.));
        assert!(latch, "crossing above 310 px latches badges on");
        for span in [290., 241., 222., 196.] {
            latch = update_badge_zoom_latch(latch, rect_of(span * 0.5, span));
            assert!(latch, "zooming out at {span} px must keep badges visible");
        }
        latch = update_badge_zoom_latch(latch, rect_of(96., 190.));
        assert!(!latch, "dropping below 195 px hides badges again");

        assert!(should_declutter_panel_badges(false, false, Tool::Grab));
        assert!(!should_declutter_panel_badges(false, true, Tool::Grab));
        assert!(!should_declutter_panel_badges(false, false, Tool::Sew));
        assert!(!should_declutter_panel_badges(false, false, Tool::WalkSeam));
        assert!(!should_declutter_panel_badges(true, false, Tool::Grab));

        // Contiguous chain-seam segments coalesce onto a single numbered chip per side run.
        let mut coalesced = Vec::new();
        push_coalesced_chip(
            &mut coalesced,
            0,
            &[
                (egui::pos2(100., 50.), 0.04),
                (egui::pos2(104., 50.), 0.04),
                (egui::pos2(108., 50.), 0.04),
                (egui::pos2(112., 50.), 0.04),
            ],
            13,
            Color32::YELLOW,
            false,
            false,
        );
        assert_eq!(coalesced.len(), 1);
        assert_eq!(coalesced[0].number, 13);

        // Long Spanish names wrap at word boundaries and never split mid-syllable.
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let painter = ui.painter();
            for text in ["DELANTERO IZQUIERDO", "SOLAPA IZQUIERDA", "MANGA DERECHA"] {
                let words: std::collections::BTreeSet<&str> = text.split_whitespace().collect();
                let galley = super::piece_label_galley(
                    painter,
                    text.to_owned(),
                    egui::FontFamily::Proportional,
                    &[11.5, 10.5, 9.5],
                    1.6,
                    Color32::WHITE,
                    54.0,
                );
                assert_eq!(galley.rows.len(), 2, "{text} should wrap cleanly per word");
                for row in &galley.rows {
                    let row_raw = row.text();
                    let row_text = row_raw.trim();
                    assert!(
                        words.contains(row_text),
                        "split word in row `{row_text}` from `{text}`"
                    );
                }
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn right_click_in_sew_tool_does_not_mutate_sewing_draft_or_prepare_preview() {
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::meshing::MeshingSettings;
        // Build a two-panel polygon template with one seam on edge_1 <-> edge_3 and an internal line.
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0., 0.),
                    DVec2::new(0.4, 0.),
                    DVec2::new(0.4, 0.5),
                    DVec2::new(0., 0.5),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric: template.fabrics[0].id.clone(),
                replace: true,
            },
        )
        .unwrap()
        .template;
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.6, 0.),
                    DVec2::new(1.0, 0.),
                    DVec2::new(1.0, 0.5),
                    DVec2::new(0.6, 0.5),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric: template.fabrics[0].id.clone(),
                replace: false,
            },
        )
        .unwrap()
        .template;
        let panel_a = template.panels[0].id.clone();
        let panel_b = template.panels[1].id.clone();
        let edge_a_unsewn = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(template.panels[0].polygon.as_ref().unwrap().edges[0].clone()),
            range: [0., 1.],
        };
        let edge_a_sewn = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(template.panels[0].polygon.as_ref().unwrap().edges[1].clone()),
            range: [0., 1.],
        };
        let edge_b_sewn = BoundaryRef {
            reversed: false,
            panel: panel_b.clone(),
            side: Side::Top,
            edge: Some(template.panels[1].polygon.as_ref().unwrap().edges[3].clone()),
            range: [0., 1.],
        };
        template = authoring::apply(
            &template,
            Command::Sew {
                a: edge_a_sewn,
                b: edge_b_sewn,
                reverse: true,
                ease: false,
            },
        )
        .unwrap()
        .template;
        template = authoring::apply(
            &template,
            Command::InternalLine {
                panel: panel_a.clone(),
                points: vec![DVec2::new(0.1, 0.25), DVec2::new(0.3, 0.25)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        let seam_id = template.seams[0].id.clone();
        let line_id = template.panels[0].polygon.as_ref().unwrap().lines[0]
            .id
            .clone();
        let at = egui::pos2(200., 150.);

        let key = |b: &BoundaryRef| {
            (
                b.panel.clone(),
                b.edge.clone(),
                [b.range[0].to_bits(), b.range[1].to_bits()],
                b.reversed,
            )
        };
        let keys = |v: &[BoundaryRef]| v.iter().map(&key).collect::<Vec<_>>();

        // 1. Normal Sew mode: edge A clicked, then right-click sewn edge B.
        let mut normal = AuthoringUi {
            tool: Tool::Sew,
            ends: vec![edge_a_unsewn.clone()],
            ends_t: vec![0.4],
            ..Default::default()
        };
        assert!(apply_board_context_menu_hit(
            &template,
            &mut normal,
            1,
            &Part::Edge(3),
            0.5,
            at,
            false,
        ));
        assert_eq!(
            keys(&normal.ends),
            vec![key(&edge_a_unsewn)],
            "normal Sew mode: right-click on sewn edge B must not mutate ends or prepare A<->B preview"
        );
        assert_eq!(normal.ends_t, vec![0.4]);
        assert_eq!(normal.selection.seam.as_deref(), Some(seam_id.as_str()));
        // Also right-clicking an internal line in normal Sew mode must not mutate ends.
        assert!(apply_board_context_menu_hit(
            &template,
            &mut normal,
            0,
            &Part::Path(line_id.clone()),
            0.5,
            at,
            false,
        ));
        assert_eq!(
            keys(&normal.ends),
            vec![key(&edge_a_unsewn)],
            "normal Sew mode: right-click on internal line must not mutate ends"
        );

        // 2. M:N Sew mode: edge A on side 0, right-click sewn edge B and internal line.
        let mut chain = AuthoringUi {
            tool: Tool::Sew,
            ..Default::default()
        };
        chain.sewing.chain_mode = true;
        chain.sewing.sides[0] = vec![edge_a_unsewn.clone()];
        assert!(apply_board_context_menu_hit(
            &template,
            &mut chain,
            1,
            &Part::Edge(3),
            0.5,
            at,
            false,
        ));
        assert_eq!(
            [keys(&chain.sewing.sides[0]), keys(&chain.sewing.sides[1])],
            [vec![key(&edge_a_unsewn)], vec![]],
            "M:N Sew mode: right-click on sewn edge B must not mutate chain sides"
        );
        assert!(apply_board_context_menu_hit(
            &template,
            &mut chain,
            0,
            &Part::Path(line_id.clone()),
            0.5,
            at,
            false,
        ));
        assert_eq!(
            [keys(&chain.sewing.sides[0]), keys(&chain.sewing.sides[1])],
            [vec![key(&edge_a_unsewn)], vec![]],
            "M:N Sew mode: right-click on internal line must not mutate chain sides"
        );

        // 3. Free sewing (partial) mode: start picked on edge A, right-click sewn edge B and internal line.
        let mut free = AuthoringUi {
            tool: Tool::Sew,
            ..Default::default()
        };
        free.sewing.partial = true;
        free.sewing.start = Some((edge_a_unsewn.clone(), 0.25));
        assert!(apply_board_context_menu_hit(
            &template,
            &mut free,
            1,
            &Part::Edge(3),
            0.5,
            at,
            false,
        ));
        assert_eq!(
            free.sewing.start.as_ref().map(|(b, t)| (key(b), *t)),
            Some((key(&edge_a_unsewn), 0.25)),
            "Free sewing mode: right-click on sewn edge B must not overwrite partial start"
        );
        assert!(free.ends.is_empty());
        assert!(apply_board_context_menu_hit(
            &template,
            &mut free,
            0,
            &Part::Path(line_id),
            0.5,
            at,
            false,
        ));
        assert_eq!(
            free.sewing.start.as_ref().map(|(b, t)| (key(b), *t)),
            Some((key(&edge_a_unsewn), 0.25)),
            "Free sewing mode: right-click on internal line must not touch draft"
        );
        assert!(free.ends.is_empty());
    }

    #[test]
    fn point_drag_and_body_drag_clear_stale_seam_so_delete_acts_on_dragged_target() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::meshing::MeshingSettings;
        // Pentagon (5 corners) + rectangle joined by seam S on pentagon edge_0 <-> rect edge_0.
        // Corner 3 of the pentagon is untouched by seam S and therefore freely deletable.
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        let fabric = template.fabrics[0].id.clone();
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.4, 0.0),
                    DVec2::new(0.45, 0.25),
                    DVec2::new(0.2, 0.45),
                    DVec2::new(-0.05, 0.25),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric: fabric.clone(),
                replace: true,
            },
        )
        .unwrap()
        .template;
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.7, 0.0),
                    DVec2::new(1.1, 0.0),
                    DVec2::new(1.1, 0.4),
                    DVec2::new(0.7, 0.4),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let panel_a = template.panels[0].id.clone();
        let panel_b = template.panels[1].id.clone();
        let edge_a0 = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(template.panels[0].polygon.as_ref().unwrap().edges[0].clone()),
            range: [0., 1.],
        };
        let edge_b0 = BoundaryRef {
            reversed: false,
            panel: panel_b.clone(),
            side: Side::Top,
            edge: Some(template.panels[1].polygon.as_ref().unwrap().edges[0].clone()),
            range: [0., 1.],
        };
        template = authoring::apply(
            &template,
            Command::Sew {
                a: edge_a0.clone(),
                b: edge_b0,
                reverse: true,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_id = template.seams[0].id.clone();

        // A. Click sewn edge, then drag a free contour point (corner 3): Del must remove corner 3, not seam S.
        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            selected: Some(panel_a.clone()),
            edge: Some(edge_a0.clone()),
            ..Default::default()
        };
        authoring.selection.seam = Some(seam_id.clone());
        authoring.selection.seam_card = Some(egui::pos2(10., 10.));
        authoring.focus_point_drag(panel_a.clone(), 3);
        assert!(
            authoring.selection.seam.is_none(),
            "begin_point_drag must clear stale selection.seam"
        );
        assert!(authoring.selection.seam_card.is_none());
        let res = resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&res, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemovePoint { panel, point } if panel == &panel_a && *point == 3)),
            "Del after dragging free point 3 must remove point 3, not seam {seam_id}; got {res:?}"
        );

        // B. Dragging a blocked point (corner 0 on seam S) must report delete_blocked, not delete seam S.
        let expected_blocked = delete_blocked_in(&template, &panel_a, 0).unwrap();
        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            selected: Some(panel_a.clone()),
            edge: Some(edge_a0.clone()),
            ..Default::default()
        };
        authoring.selection.seam = Some(seam_id.clone());
        authoring.focus_point_drag(panel_a.clone(), 0);
        let res_blocked =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&res_blocked, DeleteResolution::Blocked(reason) if reason == &expected_blocked),
            "Del after dragging blocked point 0 must report delete_blocked, not delete seam {seam_id}; got {res_blocked:?}"
        );

        // C. Dragging the body of the already-selected piece after clicking a sewn edge:
        // Del must delete the dragged piece, not the stale seam.
        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            selected: Some(panel_a.clone()),
            edge: Some(edge_a0),
            ..Default::default()
        };
        authoring.selection.seam = Some(seam_id.clone());
        authoring.selection.seam_card = Some(egui::pos2(10., 10.));
        authoring.focus_body_drag();
        assert!(
            authoring.selection.seam.is_none(),
            "dragging an already-selected piece body must clear stale selection.seam"
        );
        assert!(authoring.selection.seam_card.is_none());
        let res_body =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&res_body, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemovePanels { panels } if panels == &[panel_a])),
            "Del after dragging piece body must remove the dragged piece, not seam {seam_id}; got {res_body:?}"
        );
    }

    #[test]
    fn right_click_on_internal_line_uses_cursor_parameter_to_select_seam_under_cursor() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::meshing::MeshingSettings;
        // Panel A has an internal line from x=0.10 to x=0.50 (length 0.40 m).
        // Panel B (0.20 m wide) is sewn to [0.5, 1.0] (seam_second) FIRST and [0.0, 0.5] (seam_first) SECOND,
        // so t=0.5 would pick seam_second whereas cursor at t≈0.25 must pick seam_first and t≈0.75 seam_second.
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        let fabric = template.fabrics[0].id.clone();
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.6, 0.0),
                    DVec2::new(0.6, 0.5),
                    DVec2::new(0.0, 0.5),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric: fabric.clone(),
                replace: true,
            },
        )
        .unwrap()
        .template;
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.8, 0.0),
                    DVec2::new(1.0, 0.0),
                    DVec2::new(1.0, 0.2),
                    DVec2::new(0.8, 0.2),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let panel_a = template.panels[0].id.clone();
        let panel_b = template.panels[1].id.clone();
        template = authoring::apply(
            &template,
            Command::InternalLine {
                panel: panel_a.clone(),
                points: vec![DVec2::new(0.10, 0.25), DVec2::new(0.50, 0.25)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        let line_id = template.panels[0].polygon.as_ref().unwrap().lines[0]
            .id
            .clone();
        let b_edge_top = template.panels[1].polygon.as_ref().unwrap().edges[0].clone();
        let b_edge_bot = template.panels[1].polygon.as_ref().unwrap().edges[2].clone();
        // Add [0.5, 1.0] first, then [0.0, 0.5] second.
        template = authoring::apply(
            &template,
            Command::Sew {
                a: BoundaryRef {
                    reversed: false,
                    panel: panel_a.clone(),
                    side: Side::Top,
                    edge: Some(line_id.clone()),
                    range: [0.5, 1.0],
                },
                b: BoundaryRef {
                    reversed: false,
                    panel: panel_b.clone(),
                    side: Side::Top,
                    edge: Some(b_edge_top),
                    range: [0., 1.],
                },
                reverse: false,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_second = template.seams[0].id.clone();
        template = authoring::apply(
            &template,
            Command::Sew {
                a: BoundaryRef {
                    reversed: false,
                    panel: panel_a.clone(),
                    side: Side::Top,
                    edge: Some(line_id.clone()),
                    range: [0.0, 0.5],
                },
                b: BoundaryRef {
                    reversed: false,
                    panel: panel_b,
                    side: Side::Top,
                    edge: Some(b_edge_bot),
                    range: [0., 1.],
                },
                reverse: false,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_first = template.seams[1].id.clone();

        let garment = template.compile().unwrap();
        let board = Board::default();
        let rect = canvas(800., 600.);
        let origin = board_origin_in(&template, &board, 0);
        let angle = board_angle_in(&template, &board, 0);
        let screen_at = |uv: DVec2| board.screen(rect, origin + authoring::rotate_2d(uv, angle));

        // Cursor at t ≈ 0.25 (x = 0.20 on [0.10, 0.50]).
        let at_quarter = screen_at(DVec2::new(0.20, 0.25));
        let t_quarter = board_context_menu_parameter(
            &template,
            &garment,
            &board,
            0,
            &Part::Path(line_id.clone()),
            rect,
            at_quarter,
        );
        assert!(
            (t_quarter - 0.25).abs() < 0.05,
            "expected t ≈ 0.25 on internal line, got {t_quarter}"
        );
        let mut authoring = AuthoringUi::default();
        assert!(apply_board_context_menu_hit(
            &template,
            &mut authoring,
            0,
            &Part::Path(line_id.clone()),
            t_quarter,
            at_quarter,
            false,
        ));
        assert_eq!(
            authoring.selection.seam.as_deref(),
            Some(seam_first.as_str()),
            "right-click at t≈0.25 must select the [0, 0.5] seam"
        );
        let del_quarter =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&del_quarter, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == &seam_first)),
            "Delete after right-click at t≈0.25 must remove [0, 0.5] seam; got {del_quarter:?}"
        );

        // Cursor at t ≈ 0.75 (x = 0.40 on [0.10, 0.50]).
        let at_three_quarters = screen_at(DVec2::new(0.40, 0.25));
        let t_three_quarters = board_context_menu_parameter(
            &template,
            &garment,
            &board,
            0,
            &Part::Path(line_id.clone()),
            rect,
            at_three_quarters,
        );
        assert!(
            (t_three_quarters - 0.75).abs() < 0.05,
            "expected t ≈ 0.75 on internal line, got {t_three_quarters}"
        );
        assert!(apply_board_context_menu_hit(
            &template,
            &mut authoring,
            0,
            &Part::Path(line_id),
            t_three_quarters,
            at_three_quarters,
            false,
        ));
        assert_eq!(
            authoring.selection.seam.as_deref(),
            Some(seam_second.as_str()),
            "right-click at t≈0.75 must select the [0.5, 1.0] seam"
        );
    }

    /// Checks that `part` on `panel_index` is genuinely reachable from `board_hit`
    /// under the current `authoring` state, then reproduces `board_press`'s selection
    /// transition for `Tool::Edit`.
    fn assert_reachable_edit_hit(
        template: &fashioncraft::garment::GarmentTemplate,
        authoring: &AuthoringUi,
        panel_index: usize,
        part: &Part,
    ) {
        assert!(
            authoring.tool == Tool::Edit,
            "test must start in Tool::Edit"
        );
        let panel = &template.panels[panel_index];
        assert!(
            !template.locked_panels.contains(&panel.id),
            "panel must not be locked"
        );
        let poly = panel.polygon.as_ref().expect("panel must have polygon");
        match part {
            Part::Rotation => {
                assert_eq!(
                    authoring.selected.as_deref(),
                    Some(panel.id.as_str()),
                    "board_hit only returns Part::Rotation for the currently selected panel"
                );
            }
            Part::Handle(k, j) => {
                assert_eq!(
                    authoring.selected.as_deref(),
                    Some(panel.id.as_str()),
                    "board_hit only returns Part::Handle when its panel is selected"
                );
                let edge_name = &poly.edges[*k];
                assert!(
                    authoring
                        .edge
                        .as_ref()
                        .is_some_and(|e| e.panel == panel.id && e.edge.as_ref() == Some(edge_name)),
                    "board_hit only returns Part::Handle({k}, {j}) when edge {edge_name} is selected"
                );
                assert!(
                    poly.curves.get(edge_name).is_some_and(|c| *j < c.len()),
                    "board_hit only returns Part::Handle({k}, {j}) when edge {edge_name} is curved"
                );
            }
            Part::LineAnchor(l, k) | Part::LineHandle(l, k) => {
                assert!(
                    !template.internal_lines_locked,
                    "internal lines must not be locked"
                );
                assert_eq!(
                    authoring.selected.as_deref(),
                    Some(panel.id.as_str()),
                    "board_hit only returns LineAnchor/LineHandle when its panel is selected"
                );
                let line = &poly.lines[*l];
                assert!(
                    authoring
                        .edge
                        .as_ref()
                        .is_some_and(|e| e.panel == panel.id && e.edge.as_ref() == Some(&line.id)),
                    "board_hit only returns LineAnchor/LineHandle when internal line {} is selected",
                    line.id
                );
                assert!(*k < line.points.len());
                if matches!(part, Part::LineHandle(_, _)) {
                    assert!(
                        line.tangents[*k].length_squared() > 1e-6,
                        "LineHandle must be offset from LineAnchor to be hittable"
                    );
                }
            }
            Part::Path(name) if poly.holes.iter().any(|h| h.edges.contains(name)) => {}
            Part::Path(name) => {
                assert!(
                    !template.internal_lines_locked,
                    "internal lines must not be locked"
                );
                assert!(
                    poly.lines.iter().any(|l| &l.id == name),
                    "expected internal line or hole edge {name} on panel {}",
                    panel.id
                );
            }
            _ => {}
        }
    }

    fn simulate_edit_press(
        template: &fashioncraft::garment::GarmentTemplate,
        garment: &fashioncraft::garment::CompiledGarment,
        rect: egui::Rect,
        authoring: &mut AuthoringUi,
        panel_index: usize,
        part: &Part,
        at: Option<egui::Pos2>,
    ) {
        assert_reachable_edit_hit(template, authoring, panel_index, part);
        let panel = &template.panels[panel_index];
        let id = panel.id.clone();
        if !matches!(part, Part::Body) {
            authoring.selection.panels.clear();
        }
        authoring.selected = Some(id.clone());
        let drag_t = match part {
            Part::Path(name) if is_inner_boundary(panel.polygon.as_ref(), name) => {
                let reference = BoundaryRef {
                    reversed: false,
                    panel: id,
                    side: Side::Top,
                    edge: Some(name.clone()),
                    range: [0., 1.],
                };
                at.map(|pos| {
                    board_boundary_parameter(
                        template,
                        garment,
                        &authoring.board,
                        &reference,
                        rect,
                        pos,
                    )
                })
                .unwrap_or(0.5)
            }
            _ => 0.5,
        };
        focus_edit_drag_for_part(template, authoring, panel_index, part, drag_t);
    }

    #[test]
    fn bezier_handle_drag_preserves_curved_edge_and_delete_target() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::meshing::MeshingSettings;
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        let fabric = template.fabrics[0].id.clone();
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.4, 0.0),
                    DVec2::new(0.4, 0.4),
                    DVec2::new(0.0, 0.4),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric: fabric.clone(),
                replace: true,
            },
        )
        .unwrap()
        .template;
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.6, 0.0),
                    DVec2::new(1.0, 0.0),
                    DVec2::new(1.0, 0.4),
                    DVec2::new(0.6, 0.4),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let panel_a = template.panels[0].id.clone();
        let panel_b = template.panels[1].id.clone();
        // Curve corner 1 on panel_a so edges[0] (unsewn) and edges[1] (sewn) both have Bézier handles.
        template = authoring::apply(
            &template,
            Command::CurvePoint {
                panel: panel_a.clone(),
                anchor: 1,
                curved: true,
            },
        )
        .unwrap()
        .template;
        let edge_unsewn_name = template.panels[0].polygon.as_ref().unwrap().edges[0].clone();
        let edge_sewn_name = template.panels[0].polygon.as_ref().unwrap().edges[1].clone();
        let edge_b_name = template.panels[1].polygon.as_ref().unwrap().edges[3].clone();
        let edge_unsewn = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(edge_unsewn_name.clone()),
            range: [0., 1.],
        };
        let edge_sewn = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(edge_sewn_name.clone()),
            range: [0., 1.],
        };
        template = authoring::apply(
            &template,
            Command::Sew {
                a: edge_sewn.clone(),
                b: BoundaryRef {
                    reversed: false,
                    panel: panel_b,
                    side: Side::Top,
                    edge: Some(edge_b_name),
                    range: [0., 1.],
                },
                reverse: true,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_id = template.seams[0].id.clone();
        let garment = template.compile().unwrap();
        let rect = canvas(800., 600.);

        // 1. Unsewn curved outer edge: dragging its Bézier handle preserves edge and Delete stays Blocked.
        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            selected: Some(panel_a.clone()),
            edge: Some(edge_unsewn),
            ..Default::default()
        };
        authoring.selection.seam_card = Some(egui::pos2(20., 20.));
        authoring.selection.board_menu = Some((egui::pos2(30., 30.), 1));
        let before_unsewn =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        let expected_reason = match &before_unsewn {
            DeleteResolution::Blocked(reason) => reason.clone(),
            other => panic!("expected Blocked for unsewn curved outer edge, got {other:?}"),
        };
        simulate_edit_press(
            &template,
            &garment,
            rect,
            &mut authoring,
            0,
            &Part::Handle(0, 0),
            None,
        );
        assert_eq!(
            authoring
                .edge
                .as_ref()
                .map(|e| (e.panel.as_str(), e.edge.as_deref())),
            Some((panel_a.as_str(), Some(edge_unsewn_name.as_str()))),
            "dragging a Bézier handle must keep the curved outer edge selected"
        );
        assert!(authoring.selection.seam.is_none());
        assert!(authoring.selection.seam_card.is_none());
        assert!(authoring.selection.board_menu.is_none());
        let after_unsewn =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&after_unsewn, DeleteResolution::Blocked(reason) if reason == &expected_reason),
            "Delete after Bézier handle drag on unsewn outer edge must stay Blocked({expected_reason:?}); got {after_unsewn:?}"
        );

        // 2. Sewn curved outer edge: dragging its Bézier handle preserves edge + seam and Delete still removes the seam.
        for handle_idx in [0, 1] {
            let mut authoring = AuthoringUi {
                tool: Tool::Edit,
                selected: Some(panel_a.clone()),
                edge: Some(edge_sewn.clone()),
                ..Default::default()
            };
            authoring.selection.seam = Some(seam_id.clone());
            authoring.selection.seam_card = Some(egui::pos2(20., 20.));
            authoring.selection.board_menu = Some((egui::pos2(30., 30.), 1));
            let before_sewn =
                resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
            assert!(
                matches!(&before_sewn, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == &seam_id)),
                "expected RemoveSeam before handle drag, got {before_sewn:?}"
            );
            simulate_edit_press(
                &template,
                &garment,
                rect,
                &mut authoring,
                0,
                &Part::Handle(1, handle_idx),
                None,
            );
            assert_eq!(
                authoring
                    .edge
                    .as_ref()
                    .map(|e| (e.panel.as_str(), e.edge.as_deref())),
                Some((panel_a.as_str(), Some(edge_sewn_name.as_str()))),
                "dragging Bézier handle {handle_idx} must keep the sewn curved edge selected"
            );
            assert_eq!(
                authoring.selection.seam.as_deref(),
                Some(seam_id.as_str()),
                "dragging Bézier handle {handle_idx} must keep selection.seam intact"
            );
            assert!(authoring.selection.seam_card.is_none());
            assert!(authoring.selection.board_menu.is_none());
            let after_sewn =
                resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
            assert!(
                matches!(&after_sewn, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == &seam_id)),
                "Delete after Bézier handle {handle_idx} drag on sewn edge must still remove seam {seam_id}; got {after_sewn:?}"
            );
        }
    }

    #[test]
    fn internal_line_anchor_handle_and_path_drags_preserve_selected_line() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::meshing::MeshingSettings;
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        let fabric = template.fabrics[0].id.clone();
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.5, 0.0),
                    DVec2::new(0.5, 0.5),
                    DVec2::new(0.0, 0.5),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric,
                replace: true,
            },
        )
        .unwrap()
        .template;
        let panel_a = template.panels[0].id.clone();
        template = authoring::apply(
            &template,
            Command::InternalLine {
                panel: panel_a.clone(),
                points: vec![DVec2::new(0.10, 0.25), DVec2::new(0.40, 0.25)],
                tangents: vec![DVec2::new(0.05, 0.05), DVec2::new(-0.05, 0.05)],
            },
        )
        .unwrap()
        .template;
        let line_id = template.panels[0].polygon.as_ref().unwrap().lines[0]
            .id
            .clone();
        let line_ref = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(line_id.clone()),
            range: [0., 1.],
        };
        let garment = template.compile().unwrap();
        let board = Board::default();
        let rect = canvas(800., 600.);
        let origin = board_origin_in(&template, &board, 0);
        let angle = board_angle_in(&template, &board, 0);
        let at_mid = board.screen(
            rect,
            origin + authoring::rotate_2d(DVec2::new(0.25, 0.25), angle),
        );

        for (label, part, at) in [
            ("LineAnchor", Part::LineAnchor(0, 0), None),
            ("LineHandle", Part::LineHandle(0, 0), None),
            (
                "Path (already selected)",
                Part::Path(line_id.clone()),
                Some(at_mid),
            ),
        ] {
            let mut authoring = AuthoringUi {
                tool: Tool::Edit,
                selected: Some(panel_a.clone()),
                edge: Some(line_ref.clone()),
                ..Default::default()
            };
            authoring.selection.seam_card = Some(egui::pos2(20., 20.));
            authoring.selection.board_menu = Some((egui::pos2(30., 30.), 1));

            let before =
                resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
            assert!(
                matches!(&before, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveLine { panel, line } if panel == &panel_a && line == &line_id)),
                "expected RemoveLine before {label} drag, got {before:?}"
            );

            simulate_edit_press(&template, &garment, rect, &mut authoring, 0, &part, at);

            assert_eq!(
                authoring
                    .edge
                    .as_ref()
                    .map(|e| (e.panel.as_str(), e.edge.as_deref())),
                Some((panel_a.as_str(), Some(line_id.as_str()))),
                "{label} drag must keep internal line {line_id} selected"
            );
            assert!(authoring.selection.seam.is_none());
            if matches!(part, Part::LineAnchor(_, _) | Part::LineHandle(_, _)) {
                assert!(authoring.selection.seam_card.is_none());
                assert!(authoring.selection.board_menu.is_none());
            }
            let after =
                resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
            assert!(
                matches!(&after, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveLine { panel, line } if panel == &panel_a && line == &line_id)),
                "Delete after {label} drag must still resolve RemoveLine for {line_id}; got {after:?}"
            );
        }
    }

    #[test]
    fn dragging_unselected_internal_line_selects_it_and_clears_stale_seam() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::meshing::MeshingSettings;
        // Three pieces: panel_a and panel_b joined by seam_ab;
        // panel_c has an unsewn internal line (line_unsewn) and a sewn internal line (line_sewn) joined to panel_b by seam_c.
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        let fabric = template.fabrics[0].id.clone();
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.4, 0.0),
                    DVec2::new(0.4, 0.4),
                    DVec2::new(0.0, 0.4),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric: fabric.clone(),
                replace: true,
            },
        )
        .unwrap()
        .template;
        for x0 in [0.6, 1.2] {
            template = authoring::apply(
                &template,
                Command::Polygon {
                    points: vec![
                        DVec2::new(x0, 0.0),
                        DVec2::new(x0 + 0.4, 0.0),
                        DVec2::new(x0 + 0.4, 0.4),
                        DVec2::new(x0, 0.4),
                    ],
                    tangents: vec![],
                    meshing: MeshingSettings {
                        target_edge_m: 0.05,
                        ..Default::default()
                    },
                    fabric: fabric.clone(),
                    replace: false,
                },
            )
            .unwrap()
            .template;
        }
        let panel_a = template.panels[0].id.clone();
        let panel_b = template.panels[1].id.clone();
        let panel_c = template.panels[2].id.clone();
        let seam_edge_a = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(template.panels[0].polygon.as_ref().unwrap().edges[1].clone()),
            range: [0., 1.],
        };
        let seam_edge_b = BoundaryRef {
            reversed: false,
            panel: panel_b.clone(),
            side: Side::Top,
            edge: Some(template.panels[1].polygon.as_ref().unwrap().edges[3].clone()),
            range: [0., 1.],
        };
        template = authoring::apply(
            &template,
            Command::Sew {
                a: seam_edge_a.clone(),
                b: seam_edge_b,
                reverse: true,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_ab = template.seams[0].id.clone();
        template = authoring::apply(
            &template,
            Command::InternalLine {
                panel: panel_c.clone(),
                points: vec![DVec2::new(0.1, 0.15), DVec2::new(0.3, 0.15)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        template = authoring::apply(
            &template,
            Command::InternalLine {
                panel: panel_c.clone(),
                points: vec![DVec2::new(0.1, 0.30), DVec2::new(0.3, 0.30)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        let line_unsewn = template.panels[2].polygon.as_ref().unwrap().lines[0]
            .id
            .clone();
        let line_sewn = template.panels[2].polygon.as_ref().unwrap().lines[1]
            .id
            .clone();
        let b_top = template.panels[1].polygon.as_ref().unwrap().edges[0].clone();
        template = authoring::apply(
            &template,
            Command::Sew {
                a: BoundaryRef {
                    reversed: false,
                    panel: panel_c.clone(),
                    side: Side::Top,
                    edge: Some(line_sewn.clone()),
                    range: [0., 1.],
                },
                b: BoundaryRef {
                    reversed: false,
                    panel: panel_b,
                    side: Side::Top,
                    edge: Some(b_top),
                    range: [0., 0.5],
                },
                reverse: false,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_c = template.seams[1].id.clone();
        let garment = template.compile().unwrap();
        let board = Board::default();
        let rect = canvas(800., 600.);
        let origin_c = board_origin_in(&template, &board, 2);
        let angle_c = board_angle_in(&template, &board, 2);
        let screen_c = |uv: DVec2| board.screen(rect, origin_c + authoring::rotate_2d(uv, angle_c));

        // 1. Stale seam_ab selected on panel_a; drag unsewn internal line on panel_c -> selects line_unsewn, Delete removes line_unsewn.
        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            selected: Some(panel_a.clone()),
            edge: Some(seam_edge_a.clone()),
            ..Default::default()
        };
        authoring.selection.seam = Some(seam_ab.clone());
        authoring.selection.seam_card = Some(egui::pos2(20., 20.));
        authoring.selection.board_menu = Some((egui::pos2(30., 30.), 1));

        simulate_edit_press(
            &template,
            &garment,
            rect,
            &mut authoring,
            2,
            &Part::Path(line_unsewn.clone()),
            Some(screen_c(DVec2::new(0.2, 0.15))),
        );

        assert_eq!(authoring.selected.as_deref(), Some(panel_c.as_str()));
        assert_eq!(
            authoring
                .edge
                .as_ref()
                .map(|e| (e.panel.as_str(), e.edge.as_deref())),
            Some((panel_c.as_str(), Some(line_unsewn.as_str()))),
            "dragging unselected internal line on another piece must select that line"
        );
        assert!(
            authoring.selection.seam.is_none(),
            "dragging unsewn internal line must clear stale seam {seam_ab}"
        );
        assert!(authoring.selection.seam_card.is_none());
        assert!(authoring.selection.board_menu.is_none());
        let res_unsewn =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&res_unsewn, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveLine { panel, line } if panel == &panel_c && line == &line_unsewn)),
            "Delete after dragging unselected unsewn line must remove {line_unsewn}; got {res_unsewn:?}"
        );

        // 2. Stale seam_ab selected on panel_a; drag sewn internal line on panel_c -> selects line_sewn + seam_c.
        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            selected: Some(panel_a),
            edge: Some(seam_edge_a),
            ..Default::default()
        };
        authoring.selection.seam = Some(seam_ab);
        authoring.selection.seam_card = Some(egui::pos2(20., 20.));
        authoring.selection.board_menu = Some((egui::pos2(30., 30.), 1));

        simulate_edit_press(
            &template,
            &garment,
            rect,
            &mut authoring,
            2,
            &Part::Path(line_sewn.clone()),
            Some(screen_c(DVec2::new(0.2, 0.30))),
        );

        assert_eq!(authoring.selected.as_deref(), Some(panel_c.as_str()));
        assert_eq!(
            authoring
                .edge
                .as_ref()
                .map(|e| (e.panel.as_str(), e.edge.as_deref())),
            Some((panel_c.as_str(), Some(line_sewn.as_str()))),
            "dragging unselected sewn internal line must select that line"
        );
        assert_eq!(
            authoring.selection.seam.as_deref(),
            Some(seam_c.as_str()),
            "dragging unselected sewn internal line must select its seam via seam_at_boundary"
        );
        let res_sewn =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&res_sewn, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == &seam_c)),
            "Delete after dragging unselected sewn line must remove seam {seam_c}; got {res_sewn:?}"
        );
    }

    #[test]
    fn dragging_hole_edge_selects_it_and_clears_stale_seam() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::domain::Hole;
        use fashioncraft::garment::meshing::MeshingSettings;
        // Three pieces: panel_a and panel_b joined by seam_ab; panel_c has an unsewn hole and
        // a hole whose first edge is sewn to panel_b by seam_hole.
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        let fabric = template.fabrics[0].id.clone();
        for (k, x0) in [0.0, 0.6, 1.2].into_iter().enumerate() {
            template = authoring::apply(
                &template,
                Command::Polygon {
                    points: vec![
                        DVec2::new(x0, 0.0),
                        DVec2::new(x0 + 0.4, 0.0),
                        DVec2::new(x0 + 0.4, 0.4),
                        DVec2::new(x0, 0.4),
                    ],
                    tangents: vec![],
                    meshing: MeshingSettings {
                        target_edge_m: 0.05,
                        ..Default::default()
                    },
                    fabric: fabric.clone(),
                    replace: k == 0,
                },
            )
            .unwrap()
            .template;
        }
        let panel_a = template.panels[0].id.clone();
        let panel_b = template.panels[1].id.clone();
        let panel_c = template.panels[2].id.clone();
        let seam_edge_a = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(template.panels[0].polygon.as_ref().unwrap().edges[1].clone()),
            range: [0., 1.],
        };
        template = authoring::apply(
            &template,
            Command::Sew {
                a: seam_edge_a.clone(),
                b: BoundaryRef {
                    reversed: false,
                    panel: panel_b.clone(),
                    side: Side::Top,
                    edge: Some(template.panels[1].polygon.as_ref().unwrap().edges[3].clone()),
                    range: [0., 1.],
                },
                reverse: true,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_ab = template.seams[0].id.clone();
        // Clockwise 0.1 m holes in panel_c's own material frame; edge 0 runs up the left side.
        let base = template.panels[2]
            .polygon
            .as_ref()
            .unwrap()
            .points
            .iter()
            .fold(DVec2::splat(f64::INFINITY), |lo, p| lo.min(*p));
        let hole = |corner: DVec2, name: &str| Hole {
            points: vec![
                corner,
                corner + DVec2::new(0., 0.1),
                corner + DVec2::new(0.1, 0.1),
                corner + DVec2::new(0.1, 0.),
            ],
            edges: (0..4).map(|i| format!("{name}_{i}")).collect(),
        };
        let free_corner = base + DVec2::new(0.08, 0.08);
        let sewn_corner = base + DVec2::new(0.22, 0.22);
        let holes = &mut template.panels[2].polygon.as_mut().unwrap().holes;
        holes.push(hole(free_corner, "hole_free"));
        holes.push(hole(sewn_corner, "hole_sewn"));
        let b_top = template.panels[1].polygon.as_ref().unwrap().edges[0].clone();
        template = authoring::apply(
            &template,
            Command::Sew {
                a: BoundaryRef {
                    reversed: false,
                    panel: panel_c.clone(),
                    side: Side::Top,
                    edge: Some("hole_sewn_0".into()),
                    range: [0., 1.],
                },
                b: BoundaryRef {
                    reversed: false,
                    panel: panel_b,
                    side: Side::Top,
                    edge: Some(b_top),
                    range: [0., 0.25],
                },
                reverse: false,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_hole = template.seams[1].id.clone();
        let garment = template.compile().unwrap();
        let board = Board::default();
        let rect = canvas(800., 600.);
        let origin_c = board_origin_in(&template, &board, 2);
        let angle_c = board_angle_in(&template, &board, 2);
        let screen_c = |uv: DVec2| board.screen(rect, origin_c + authoring::rotate_2d(uv, angle_c));
        let stale = || {
            let mut authoring = AuthoringUi {
                tool: Tool::Edit,
                selected: Some(panel_a.clone()),
                edge: Some(seam_edge_a.clone()),
                ..Default::default()
            };
            authoring.selection.seam = Some(seam_ab.clone());
            authoring.selection.seam_card = Some(egui::pos2(20., 20.));
            authoring.selection.board_menu = Some((egui::pos2(30., 30.), 1));
            authoring
        };
        let selected_edge = |authoring: &AuthoringUi| {
            authoring
                .edge
                .as_ref()
                .map(|e| (e.panel.clone(), e.edge.clone()))
        };

        // 1. Stale seam_ab selected on panel_a; press an unsewn hole edge on panel_c: the hole
        //    edge is selected, and Delete no longer removes seam_ab.
        let mut authoring = stale();
        simulate_edit_press(
            &template,
            &garment,
            rect,
            &mut authoring,
            2,
            &Part::Path("hole_free_0".into()),
            Some(screen_c(free_corner + DVec2::new(0., 0.05))),
        );
        assert_eq!(authoring.selected.as_deref(), Some(panel_c.as_str()));
        assert_eq!(
            selected_edge(&authoring),
            Some((panel_c.clone(), Some("hole_free_0".into()))),
            "pressing a hole edge on another piece must select that hole edge"
        );
        assert!(
            authoring.selection.seam.is_none(),
            "pressing an unsewn hole edge must clear stale seam {seam_ab}"
        );
        assert!(authoring.selection.seam_card.is_none());
        assert!(authoring.selection.board_menu.is_none());
        let res_free =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(res_free, DeleteResolution::Blocked(_)),
            "Delete after pressing an unsewn hole edge must refuse, not remove seam {seam_ab}; got {res_free:?}"
        );

        // 2. Stale seam_ab selected on panel_a; press the sewn hole edge on panel_c: the hole
        //    edge and its own seam are selected, and Delete removes that seam.
        let mut authoring = stale();
        simulate_edit_press(
            &template,
            &garment,
            rect,
            &mut authoring,
            2,
            &Part::Path("hole_sewn_0".into()),
            Some(screen_c(sewn_corner + DVec2::new(0., 0.05))),
        );
        assert_eq!(
            selected_edge(&authoring),
            Some((panel_c.clone(), Some("hole_sewn_0".into()))),
            "pressing a sewn hole edge must select that hole edge"
        );
        assert_eq!(
            authoring.selection.seam.as_deref(),
            Some(seam_hole.as_str()),
            "pressing a sewn hole edge must select its seam via seam_at_boundary"
        );
        let res_sewn =
            resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&res_sewn, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == &seam_hole)),
            "Delete after pressing a sewn hole edge must remove seam {seam_hole}; got {res_sewn:?}"
        );

        // 3. Pressing the already selected hole edge keeps the boundary and seam selection.
        simulate_edit_press(
            &template,
            &garment,
            rect,
            &mut authoring,
            2,
            &Part::Path("hole_sewn_0".into()),
            Some(screen_c(sewn_corner + DVec2::new(0., 0.05))),
        );
        assert_eq!(
            selected_edge(&authoring),
            Some((panel_c, Some("hole_sewn_0".into())))
        );
        assert_eq!(
            authoring.selection.seam.as_deref(),
            Some(seam_hole.as_str())
        );
    }

    #[test]
    fn rotation_drag_clears_stale_seam_and_edge() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::meshing::MeshingSettings;
        // Two pieces panel_a and panel_b joined by seam_id.
        // Reachable state: user clicked seam_edge_a on panel_a (so panel_a is selected,
        // its rotation handle is visible/hittable, and edge + selection.seam are active),
        // then drags panel_a's rotation handle.
        let mut template = fashioncraft::garment::GarmentTemplate::two_panel_demo();
        let fabric = template.fabrics[0].id.clone();
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(0.4, 0.0),
                    DVec2::new(0.4, 0.4),
                    DVec2::new(0.0, 0.4),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric: fabric.clone(),
                replace: true,
            },
        )
        .unwrap()
        .template;
        template = authoring::apply(
            &template,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.6, 0.0),
                    DVec2::new(1.0, 0.0),
                    DVec2::new(1.0, 0.4),
                    DVec2::new(0.6, 0.4),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..Default::default()
                },
                fabric,
                replace: false,
            },
        )
        .unwrap()
        .template;
        let panel_a = template.panels[0].id.clone();
        let panel_b = template.panels[1].id.clone();
        let seam_edge_a = BoundaryRef {
            reversed: false,
            panel: panel_a.clone(),
            side: Side::Top,
            edge: Some(template.panels[0].polygon.as_ref().unwrap().edges[1].clone()),
            range: [0., 1.],
        };
        let seam_edge_b = BoundaryRef {
            reversed: false,
            panel: panel_b,
            side: Side::Top,
            edge: Some(template.panels[1].polygon.as_ref().unwrap().edges[3].clone()),
            range: [0., 1.],
        };
        template = authoring::apply(
            &template,
            Command::Sew {
                a: seam_edge_a.clone(),
                b: seam_edge_b,
                reverse: true,
                ease: false,
            },
        )
        .unwrap()
        .template;
        let seam_id = template.seams[0].id.clone();
        let garment = template.compile().unwrap();
        let rect = canvas(800., 600.);

        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            selected: Some(panel_a.clone()),
            edge: Some(seam_edge_a),
            ..Default::default()
        };
        authoring.selection.seam = Some(seam_id.clone());
        authoring.selection.seam_card = Some(egui::pos2(20., 20.));
        authoring.selection.board_menu = Some((egui::pos2(30., 30.), 1));

        simulate_edit_press(
            &template,
            &garment,
            rect,
            &mut authoring,
            0,
            &Part::Rotation,
            None,
        );

        assert!(
            authoring.edge.is_none(),
            "Rotation drag must clear stale edge"
        );
        assert!(
            authoring.selection.seam.is_none(),
            "Rotation drag must clear stale selection.seam"
        );
        assert!(authoring.selection.seam_card.is_none());
        assert!(authoring.selection.board_menu.is_none());
        let res = resolve_delete_for(&template, &authoring, true, true, i18n::Language::English);
        assert!(
            matches!(&res, DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemovePanels { panels } if panels == &[panel_a])),
            "Delete after Rotation drag on panel_a must delete panel_a, not stale seam {seam_id}; got {res:?}"
        );
    }

    // ----- Step 4 multi-layer seams hostile tests (Constructions 10-13, 15-16) --------------

    fn a4_board_template(specs: &[(&str, f64, f64)]) -> fashioncraft::garment::GarmentTemplate {
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::{GarmentTemplate, meshing::MeshingSettings};
        let mut t = GarmentTemplate::two_panel_demo();
        t.version = 2;
        t.panels.clear();
        t.seams.clear();
        let fabric = t.fabrics[0].id.clone();
        for (i, &(name, w, h)) in specs.iter().enumerate() {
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

    fn a4_bref(panel: &str, edge: &str, range: [f64; 2]) -> BoundaryRef {
        BoundaryRef {
            panel: panel.into(),
            side: Side::Top,
            edge: Some(edge.into()),
            range,
            reversed: false,
        }
    }

    fn a4_seam(
        id: &str,
        a: BoundaryRef,
        b: BoundaryRef,
        b_tail: Vec<BoundaryRef>,
        ease: bool,
    ) -> fashioncraft::garment::seam::SeamSpec {
        fashioncraft::garment::seam::SeamSpec {
            id: id.into(),
            a,
            a_tail: vec![],
            b,
            b_tail,
            reverse_b: false,
            allow_ease: ease,
            notches: vec![],
            stiffness: fashioncraft::garment::seam::DEFAULT_SEAM_STIFFNESS,
        }
    }

    #[test]
    fn hostile_a4_10_seams_at_boundary_and_unique_seam_exactness() {
        use fashioncraft::authoring::{self, Command};
        use fashioncraft::garment::{GarmentTemplate, domain::Hole};

        let mut t = a4_board_template(&[
            ("host", 0.40, 0.40),
            ("p1", 0.40, 0.20),
            ("p2", 0.20, 0.20),
            ("p3", 0.20, 0.20),
            ("p4", 0.16, 0.16),
            ("p5", 0.16, 0.16),
        ]);
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "host".into(),
                points: vec![DVec2::new(0.05, 0.10), DVec2::new(0.35, 0.10)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        t.panels[0].polygon.as_mut().unwrap().lines[0].id = "line_1".into();
        t.panels[0].polygon.as_mut().unwrap().holes.push(Hole {
            points: vec![
                DVec2::new(0.10, 0.20),
                DVec2::new(0.10, 0.30),
                DVec2::new(0.30, 0.30),
                DVec2::new(0.30, 0.20),
            ],
            edges: vec![
                "hole_left".into(),
                "hole_bottom".into(),
                "hole_right".into(),
                "hole_top".into(),
            ],
        });
        // Add legacy v1 panel with polygon: None.
        let mut rect_v1 = GarmentTemplate::two_panel_demo().panels[0].clone();
        rect_v1.id = "rect_v1".into();
        rect_v1.name = "rect_v1".into();
        t.panels.push(rect_v1);

        let v1_ref = |side: Side| BoundaryRef {
            panel: "rect_v1".into(),
            side,
            edge: None,
            range: [0.0, 1.0],
            reversed: false,
        };
        t.seams = vec![
            a4_seam(
                "s_base",
                a4_bref("host", "edge_1", [0.0, 1.0]),
                a4_bref("p1", "edge_1", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "s_mid",
                a4_bref("host", "edge_1", [0.25, 0.75]),
                a4_bref("p2", "edge_1", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "s_tail",
                a4_bref("p1", "edge_3", [0.0, 1.0]),
                a4_bref("p3", "edge_1", [0.0, 1.0]),
                vec![a4_bref("host", "edge_1", [0.50, 1.0])],
                false,
            ),
            a4_seam(
                "s_l1",
                a4_bref("host", "line_1", [0.0, 0.40]),
                a4_bref("p4", "edge_1", [0.0, 1.0]),
                vec![],
                true,
            ),
            a4_seam(
                "s_l2",
                a4_bref("host", "line_1", [0.60, 1.00]),
                a4_bref("p5", "edge_1", [0.0, 1.0]),
                vec![],
                true,
            ),
            a4_seam(
                "s_h1",
                a4_bref("host", "hole_top", [0.0, 1.0]),
                a4_bref("p2", "edge_3", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "s_h2",
                a4_bref("host", "hole_top", [0.30, 0.70]),
                a4_bref("p3", "edge_3", [0.0, 1.0]),
                vec![],
                true,
            ),
            a4_seam(
                "s_v1_a",
                v1_ref(Side::Right),
                a4_bref("p4", "edge_2", [0.0, 1.0]),
                vec![],
                true,
            ),
            a4_seam(
                "s_v1_b",
                v1_ref(Side::Right),
                a4_bref("p5", "edge_2", [0.0, 1.0]),
                vec![],
                true,
            ),
            a4_seam(
                "s_v1_left",
                v1_ref(Side::Left),
                a4_bref("p4", "edge_4", [0.0, 1.0]),
                vec![],
                true,
            ),
        ];

        let e1 = a4_bref("host", "edge_1", [0.0, 1.0]);
        assert_eq!(seams_at_boundary(&t, &e1, 0.10), vec!["s_base"]);
        assert_eq!(
            unique_seam_at_boundary(&t, &e1, 0.10).as_deref(),
            Some("s_base")
        );
        assert_eq!(seams_at_boundary(&t, &e1, 0.25), vec!["s_base", "s_mid"]);
        assert_eq!(unique_seam_at_boundary(&t, &e1, 0.25), None);
        assert_eq!(seams_at_boundary(&t, &e1, 0.40), vec!["s_base", "s_mid"]);
        assert_eq!(unique_seam_at_boundary(&t, &e1, 0.40), None);
        assert_eq!(
            seams_at_boundary(&t, &e1, 0.75),
            vec!["s_base", "s_mid", "s_tail"]
        );
        assert_eq!(unique_seam_at_boundary(&t, &e1, 0.75), None);
        assert_eq!(seams_at_boundary(&t, &e1, 0.90), vec!["s_base", "s_tail"]);
        assert_eq!(unique_seam_at_boundary(&t, &e1, 0.90), None);

        let l1 = a4_bref("host", "line_1", [0.0, 1.0]);
        assert_eq!(seams_at_boundary(&t, &l1, 0.20), vec!["s_l1"]);
        assert_eq!(
            unique_seam_at_boundary(&t, &l1, 0.20).as_deref(),
            Some("s_l1")
        );
        assert!(seams_at_boundary(&t, &l1, 0.50).is_empty());
        assert_eq!(unique_seam_at_boundary(&t, &l1, 0.50), None);
        assert_eq!(seams_at_boundary(&t, &l1, 0.80), vec!["s_l2"]);
        assert_eq!(
            unique_seam_at_boundary(&t, &l1, 0.80).as_deref(),
            Some("s_l2")
        );

        let ht = a4_bref("host", "hole_top", [0.0, 1.0]);
        assert_eq!(
            unique_seam_at_boundary(&t, &ht, 0.15).as_deref(),
            Some("s_h1")
        );
        assert_eq!(seams_at_boundary(&t, &ht, 0.50), vec!["s_h1", "s_h2"]);
        assert_eq!(unique_seam_at_boundary(&t, &ht, 0.50), None);

        let vr = v1_ref(Side::Right);
        assert_eq!(seams_at_boundary(&t, &vr, 0.5), vec!["s_v1_a", "s_v1_b"]);
        assert_eq!(unique_seam_at_boundary(&t, &vr, 0.5), None);
        let vl = v1_ref(Side::Left);
        assert_eq!(seams_at_boundary(&t, &vl, 0.5), vec!["s_v1_left"]);
        assert_eq!(
            unique_seam_at_boundary(&t, &vl, 0.5).as_deref(),
            Some("s_v1_left")
        );
    }

    #[test]
    fn hostile_a4_11_left_click_stacked_edge_never_selects_first_seam_and_blocks_delete_en_es_zh() {
        use super::super::selection::{
            delete_selection_for, resolve_delete_for, resolve_menu_delete_for,
        };
        use super::super::sewing_ui::pick_sewing_boundary_in;
        use fashioncraft::authoring::{self, Command};

        let mut t = a4_board_template(&[
            ("host", 0.40, 0.40),
            ("partner_a", 0.40, 0.40),
            ("partner_b", 0.40, 0.40),
        ]);
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "host".into(),
                points: vec![DVec2::new(0.10, 0.20), DVec2::new(0.30, 0.20)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        t.panels[0].polygon.as_mut().unwrap().lines[0].id = "line_0".into();

        t.seams = vec![
            a4_seam(
                "seam_a",
                a4_bref("host", "edge_2", [0.0, 1.0]),
                a4_bref("partner_a", "edge_4", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_b",
                a4_bref("host", "edge_2", [0.0, 1.0]),
                a4_bref("partner_b", "edge_4", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_la",
                a4_bref("host", "line_0", [0.0, 1.0]),
                a4_bref("partner_a", "edge_1", [0.0, 0.5]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_lb",
                a4_bref("host", "line_0", [0.0, 1.0]),
                a4_bref("partner_b", "edge_1", [0.0, 0.5]),
                vec![],
                false,
            ),
        ];
        let garment = t.compile().unwrap();
        let rect = canvas(800., 600.);

        let edge_targets = [
            (
                a4_bref("host", "edge_2", [0.0, 1.0]),
                DVec2::new(0.40, 0.20),
            ),
            (
                a4_bref("host", "line_0", [0.0, 1.0]),
                DVec2::new(0.20, 0.20),
            ),
        ];
        for (edge, uv_mid) in edge_targets {
            for tool in [Tool::Edit, Tool::Sew] {
                let mut authoring = AuthoringUi {
                    tool,
                    anchor: Some(("host".into(), 0)),
                    ..Default::default()
                };
                authoring.selection.seam = Some("seam_a".into());
                authoring.selection.panels =
                    ["host".into(), "partner_a".into()].into_iter().collect();
                let screen_mid = authoring.board.screen(rect, uv_mid);
                let param = board_boundary_parameter(
                    &t,
                    &garment,
                    &authoring.board,
                    &edge,
                    rect,
                    screen_mid,
                );
                assert!((param - 0.5).abs() < 0.05, "got t={param}");

                let mut status = String::new();
                pick_sewing_boundary_in(
                    &t,
                    &garment,
                    &garment.initial_state.x,
                    &mut authoring,
                    &mut status,
                    i18n::Language::English,
                    edge.clone(),
                    param,
                    screen_mid,
                    false,
                );

                assert_eq!(authoring.selected.as_deref(), Some("host"));
                assert!(
                    authoring
                        .edge
                        .as_ref()
                        .is_some_and(|e| a4_same_ref(e, &edge))
                );
                assert!(authoring.anchor.is_none());
                assert_eq!(authoring.selection.seam, None);
                assert_eq!(authoring.selection.seam_card, Some(screen_mid));
                assert!(authoring.ends.is_empty());

                let sel = delete_selection_for(&t, &authoring, true, true);
                assert!(authoring::delete_command(&t, &sel).is_none());

                let expected_en = "Select one seam in the seam list to delete it";
                let expected_es = i18n::tr(i18n::Language::Spanish, expected_en);
                let expected_zh = i18n::tr(i18n::Language::Chinese, expected_en);
                assert_ne!(expected_es, expected_en);
                assert_ne!(expected_zh, expected_en);
                assert_ne!(expected_zh, expected_es);

                for (lang, expected) in [
                    (i18n::Language::English, expected_en),
                    (i18n::Language::Spanish, expected_es),
                    (i18n::Language::Chinese, expected_zh),
                ] {
                    a4_assert_blocked(
                        resolve_delete_for(&t, &authoring, true, true, lang),
                        expected,
                    );
                    a4_assert_blocked(resolve_menu_delete_for(&t, &authoring, lang), expected);
                }
            }
        }
    }

    #[test]
    fn hostile_a4_12_context_menu_stacked_edge_and_internal_line_selection_safety() {
        use super::super::selection::prepare_board_context_menu;
        use fashioncraft::authoring::{self, Command};

        let mut t = a4_board_template(&[
            ("host", 0.40, 0.40),
            ("p_a", 0.40, 0.40),
            ("p_b", 0.40, 0.40),
            ("p_short", 0.12, 0.20),
        ]);
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "host".into(),
                points: vec![DVec2::new(0.10, 0.20), DVec2::new(0.30, 0.20)],
                tangents: vec![DVec2::new(0.0, 0.04), DVec2::new(0.0, -0.04)],
            },
        )
        .unwrap()
        .template;
        t.panels[0].polygon.as_mut().unwrap().lines[0].id = "line_0".into();

        t.seams = vec![
            a4_seam(
                "seam_a",
                a4_bref("host", "edge_2", [0.0, 1.0]),
                a4_bref("p_a", "edge_4", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_b",
                a4_bref("host", "edge_2", [0.0, 1.0]),
                a4_bref("p_b", "edge_4", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_short",
                a4_bref("host", "edge_2", [0.0, 0.30]),
                a4_bref("p_short", "edge_1", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_l1",
                a4_bref("host", "line_0", [0.0, 1.0]),
                a4_bref("p_a", "edge_1", [0.0, 0.5]),
                vec![],
                true,
            ),
            a4_seam(
                "seam_l2",
                a4_bref("host", "line_0", [0.0, 1.0]),
                a4_bref("p_b", "edge_1", [0.0, 0.5]),
                vec![],
                true,
            ),
        ];
        t.compile().unwrap();

        let at = egui::pos2(120., 120.);
        let host_edge_2 = a4_bref("host", "edge_2", [0.0, 1.0]);
        let host_line_0 = a4_bref("host", "line_0", [0.0, 1.0]);

        // 12a: unselected right-click on stacked outer edge & internal line parts.
        for (part, expected_edge) in [
            (Part::Edge(1), &host_edge_2),
            (Part::Path("line_0".into()), &host_line_0),
            (Part::LineAnchor(0, 0), &host_line_0),
            (Part::LineHandle(0, 0), &host_line_0),
        ] {
            let mut authoring = AuthoringUi::default();
            assert!(apply_board_context_menu_hit(
                &t,
                &mut authoring,
                0,
                &part,
                0.5,
                at,
                false
            ));
            assert!(
                authoring
                    .edge
                    .as_ref()
                    .is_some_and(|e| a4_same_ref(e, expected_edge))
            );
            assert_eq!(authoring.selection.seam, None);

            for lang in [
                i18n::Language::English,
                i18n::Language::Spanish,
                i18n::Language::Chinese,
            ] {
                authoring.selection.board_menu = Some((at, 1));
                let mut status = String::new();
                let prepared = prepare_board_context_menu(&t, &mut authoring, &mut status, lang);
                assert!(prepared.is_none());
                assert!(authoring.selection.board_menu.is_none());
                assert_eq!(
                    status,
                    i18n::tr(lang, "Select one seam in the seam list to delete it")
                );
            }
        }

        // 12b: explicitly chosen seam_b preserved on right-click at t = 0.80.
        {
            let mut authoring = AuthoringUi {
                edge: Some(host_edge_2.clone()),
                ..Default::default()
            };
            authoring.selection.seam = Some("seam_b".into());
            assert!(apply_board_context_menu_hit(
                &t,
                &mut authoring,
                0,
                &Part::Edge(1),
                0.80,
                at,
                false
            ));
            assert_eq!(authoring.selection.seam.as_deref(), Some("seam_b"));
            authoring.selection.board_menu = Some((at, 1));
            let mut status = String::new();
            let cmd = prepare_board_context_menu(
                &t,
                &mut authoring,
                &mut status,
                i18n::Language::English,
            );
            assert!(matches!(
                cmd.as_deref(),
                Some(Command::RemoveSeam { seam }) if seam == "seam_b"
            ));
        }

        // 12c: stale chosen layer NOT in matches at t = 0.80 must be cleared.
        for stale in ["seam_short", "seam_l1"] {
            let mut authoring = AuthoringUi {
                edge: Some(host_edge_2.clone()),
                ..Default::default()
            };
            authoring.selection.seam = Some(stale.into());
            assert!(apply_board_context_menu_hit(
                &t,
                &mut authoring,
                0,
                &Part::Edge(1),
                0.80,
                at,
                false
            ));
            assert_eq!(authoring.selection.seam, None);
            authoring.selection.board_menu = Some((at, 1));
            let mut status = String::new();
            assert!(
                prepare_board_context_menu(
                    &t,
                    &mut authoring,
                    &mut status,
                    i18n::Language::English
                )
                .is_none()
            );
        }

        // 12d: right-click on stacked edge/line in Tool::Sew mid-draft preserves ends & ends_t.
        let unsewn_edge = a4_bref("host", "edge_4", [0.0, 1.0]);
        for part in [Part::Edge(1), Part::Path("line_0".into())] {
            let mut authoring = AuthoringUi {
                tool: Tool::Sew,
                ends: vec![unsewn_edge.clone()],
                ends_t: vec![0.3],
                ..Default::default()
            };
            assert!(apply_board_context_menu_hit(
                &t,
                &mut authoring,
                0,
                &part,
                0.5,
                at,
                false
            ));
            assert_eq!(authoring.ends.len(), 1);
            assert!(a4_same_ref(&authoring.ends[0], &unsewn_edge));
            assert_eq!(authoring.ends_t, vec![0.3]);
            assert_eq!(authoring.selection.seam, None);
        }
    }

    #[test]
    fn hostile_a4_13_focus_edit_drag_stacked_internal_line_vs_selected_and_single_control() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use fashioncraft::authoring::{self, Command};

        let mut t = a4_board_template(&[
            ("front", 0.40, 0.40),
            ("p_a", 0.20, 0.20),
            ("p_b", 0.20, 0.20),
        ]);
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "front".into(),
                points: vec![DVec2::new(0.08, 0.12), DVec2::new(0.28, 0.12)],
                tangents: vec![DVec2::new(0.0, 0.04), DVec2::new(0.0, -0.04)],
            },
        )
        .unwrap()
        .template;
        t.panels[0].polygon.as_mut().unwrap().lines[0].id = "line_single".into();
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "front".into(),
                points: vec![DVec2::new(0.08, 0.28), DVec2::new(0.28, 0.28)],
                tangents: vec![DVec2::new(0.0, 0.04), DVec2::new(0.0, -0.04)],
            },
        )
        .unwrap()
        .template;
        t.panels[0].polygon.as_mut().unwrap().lines[1].id = "line_stacked".into();

        t.seams = vec![
            a4_seam(
                "s_single",
                a4_bref("front", "line_single", [0.0, 1.0]),
                a4_bref("p_a", "edge_1", [0.0, 1.0]),
                vec![],
                true,
            ),
            a4_seam(
                "s_stack_a",
                a4_bref("front", "line_stacked", [0.0, 1.0]),
                a4_bref("p_a", "edge_3", [0.0, 1.0]),
                vec![],
                true,
            ),
            a4_seam(
                "s_stack_b",
                a4_bref("front", "line_stacked", [0.0, 1.0]),
                a4_bref("p_b", "edge_1", [0.0, 1.0]),
                vec![],
                true,
            ),
        ];
        let garment = t.compile().unwrap();
        let rect = canvas(800., 600.);
        let line_single_ref = a4_bref("front", "line_single", [0.0, 1.0]);
        let line_stacked_ref = a4_bref("front", "line_stacked", [0.0, 1.0]);

        // 13a: dragging unselected line_stacked clears stale s_single & leaves selection.seam = None.
        let mut authoring = AuthoringUi {
            tool: Tool::Edit,
            selected: Some("front".into()),
            edge: Some(line_single_ref.clone()),
            ..Default::default()
        };
        authoring.selection.seam = Some("s_single".into());
        let drag_pos = authoring.board.screen(rect, DVec2::new(0.18, 0.28));
        simulate_edit_press(
            &t,
            &garment,
            rect,
            &mut authoring,
            0,
            &Part::Path("line_stacked".into()),
            Some(drag_pos),
        );
        assert!(
            authoring
                .edge
                .as_ref()
                .is_some_and(|e| a4_same_ref(e, &line_stacked_ref))
        );
        assert_eq!(authoring.selection.seam, None);
        a4_assert_blocked(
            resolve_delete_for(&t, &authoring, true, true, i18n::Language::English),
            "Select one seam in the seam list to delete it",
        );

        // 13b: dragging already-selected line_stacked (Path / LineAnchor / LineHandle) preserves s_stack_b.
        for part in [
            Part::Path("line_stacked".into()),
            Part::LineAnchor(1, 0),
            Part::LineHandle(1, 0),
        ] {
            let mut a = AuthoringUi {
                tool: Tool::Edit,
                selected: Some("front".into()),
                edge: Some(line_stacked_ref.clone()),
                ..Default::default()
            };
            a.selection.seam = Some("s_stack_b".into());
            a.selection.seam_card = Some(egui::pos2(10., 10.));
            a.selection.board_menu = Some((egui::pos2(10., 10.), 1));
            focus_edit_drag_for_part(&t, &mut a, 0, &part, 0.5);
            assert_eq!(a.selection.seam.as_deref(), Some("s_stack_b"));
            if !matches!(part, Part::Path(_)) {
                assert!(a.selection.seam_card.is_none());
                assert!(a.selection.board_menu.is_none());
            }
            let del = resolve_delete_for(&t, &a, true, true, i18n::Language::English);
            assert!(matches!(
                &del,
                DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == "s_stack_b")
            ));
        }

        // 13c: 1-seam control line_single selects s_single.
        let mut a = AuthoringUi {
            tool: Tool::Edit,
            selected: Some("front".into()),
            edge: Some(a4_bref("front", "edge_4", [0.0, 1.0])),
            ..Default::default()
        };
        focus_edit_drag_for_part(&t, &mut a, 0, &Part::Path("line_single".into()), 0.5);
        assert_eq!(a.selection.seam.as_deref(), Some("s_single"));
        let del = resolve_delete_for(&t, &a, true, true, i18n::Language::English);
        assert!(matches!(
            &del,
            DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == "s_single")
        ));
    }

    #[test]
    fn hostile_a4_15_explicit_layer_selection_deletes_only_chosen_layer_reblocks_and_undoes() {
        use super::super::agent_tools::apply_agent_select;
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use super::super::sewing_ui::pick_sewing_boundary_in;
        use fashioncraft::authoring::{self, Command, History};
        use serde_json::json;

        let mut t = a4_board_template(&[
            ("host", 0.40, 0.40),
            ("p_a", 0.40, 0.40),
            ("p_b", 0.40, 0.40),
            ("p_c", 0.40, 0.40),
        ]);
        t.seams = vec![
            a4_seam(
                "seam_a",
                a4_bref("host", "edge_2", [0.0, 1.0]),
                a4_bref("p_a", "edge_4", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_b",
                a4_bref("host", "edge_2", [0.0, 1.0]),
                a4_bref("p_b", "edge_4", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_c",
                a4_bref("host", "edge_2", [0.0, 1.0]),
                a4_bref("p_c", "edge_4", [0.0, 1.0]),
                vec![],
                false,
            ),
        ];
        let garment = t.compile().unwrap();
        let snap3 = serde_json::to_value(&t).unwrap();
        let mut history = History::default();
        let mut authoring = AuthoringUi::default();
        let mut status = String::new();
        let host_e2 = a4_bref("host", "edge_2", [0.0, 1.0]);

        // 1. Click stacked edge -> Blocked, history untouched.
        pick_sewing_boundary_in(
            &t,
            &garment,
            &garment.initial_state.x,
            &mut authoring,
            &mut status,
            i18n::Language::English,
            host_e2.clone(),
            0.5,
            egui::pos2(100., 100.),
            false,
        );
        assert_eq!(authoring.selection.seam, None);
        a4_assert_blocked(
            resolve_delete_for(&t, &authoring, true, true, i18n::Language::English),
            "Select one seam in the seam list to delete it",
        );
        assert!(!history.can_undo());

        // 2. Select seam_b in sewing_card -> Delete removes ONLY seam_b.
        authoring.selection.seam = Some("seam_b".into());
        let cmd_b = match resolve_delete_for(&t, &authoring, true, true, i18n::Language::English) {
            DeleteResolution::Command(cmd) => *cmd,
            other => panic!("expected RemoveSeam(seam_b), got {other:?}"),
        };
        assert!(matches!(&cmd_b, Command::RemoveSeam { seam } if seam == "seam_b"));
        history.record(t.clone());
        t = authoring::apply(&t, cmd_b).unwrap().template;
        authoring.selection.seam = None;
        authoring.selection.seam_card = None;
        assert_eq!(
            t.seams.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["seam_a", "seam_c"]
        );
        let snap2 = serde_json::to_value(&t).unwrap();

        // 3. Immediate second Delete without picking between remaining 2 layers -> Blocked.
        a4_assert_blocked(
            resolve_delete_for(&t, &authoring, true, true, i18n::Language::English),
            "Select one seam in the seam list to delete it",
        );

        // 4. Select seam_c via select_seam_in (from host AND from side-B p_c) AND via apply_agent_select.
        for selected_panel in ["host", "p_c"] {
            let mut a = AuthoringUi {
                selected: Some(selected_panel.into()),
                ..Default::default()
            };
            a.select_seam_in(&t, "seam_c".into());
            let del = resolve_delete_for(&t, &a, true, true, i18n::Language::English);
            assert!(matches!(
                &del,
                DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == "seam_c")
            ));
        }
        let mut a_agent = AuthoringUi::default();
        apply_agent_select(&t, &mut a_agent, &json!({"seam": "seam_c"})).unwrap();
        let cmd_c = match resolve_delete_for(&t, &a_agent, true, true, i18n::Language::English) {
            DeleteResolution::Command(cmd) => *cmd,
            other => panic!("expected RemoveSeam(seam_c), got {other:?}"),
        };
        assert!(matches!(&cmd_c, Command::RemoveSeam { seam } if seam == "seam_c"));
        history.record(t.clone());
        t = authoring::apply(&t, cmd_c).unwrap().template;
        authoring.selection.seam = None;
        assert_eq!(
            t.seams.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["seam_a"]
        );
        let snap1 = serde_json::to_value(&t).unwrap();

        // 5. Undo twice & Redo twice.
        t = history.restore(&t, false).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap2);
        t = history.restore(&t, false).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap3);
        t = history.restore(&t, true).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap2);
        t = history.restore(&t, true).unwrap().template;
        assert_eq!(serde_json::to_value(&t).unwrap(), snap1);
    }

    #[test]
    fn hostile_a4_16_disjoint_partial_and_hybrid_partially_stacked_edges() {
        use super::super::selection::{DeleteResolution, resolve_delete_for};
        use super::super::sewing_ui::pick_sewing_boundary_in;
        use fashioncraft::authoring::{self, Command};

        // 16a: Disjoint partial seams [0, 0.45] / [0.55, 1.0] on outer edge & internal line.
        let mut t = a4_board_template(&[
            ("host", 0.40, 0.40),
            ("p_lo", 0.18, 0.20),
            ("p_hi", 0.18, 0.20),
            ("p_full", 0.40, 0.20),
            ("p_loop", 0.04, 0.10),
        ]);
        t = authoring::apply(
            &t,
            Command::InternalLine {
                panel: "host".into(),
                points: vec![DVec2::new(0.05, 0.20), DVec2::new(0.35, 0.20)],
                tangents: vec![DVec2::ZERO; 2],
            },
        )
        .unwrap()
        .template;
        t.panels[0].polygon.as_mut().unwrap().lines[0].id = "line_0".into();

        t.seams = vec![
            a4_seam(
                "seam_lo",
                a4_bref("host", "edge_2", [0.0, 0.45]),
                a4_bref("p_lo", "edge_1", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_hi",
                a4_bref("host", "edge_2", [0.55, 1.0]),
                a4_bref("p_hi", "edge_1", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "line_lo",
                a4_bref("host", "line_0", [0.0, 0.45]),
                a4_bref("p_lo", "edge_3", [0.0, 1.0]),
                vec![],
                true,
            ),
            a4_seam(
                "line_hi",
                a4_bref("host", "line_0", [0.55, 1.0]),
                a4_bref("p_hi", "edge_3", [0.0, 1.0]),
                vec![],
                true,
            ),
            // 16b: hybrid partially stacked edge host.edge_1
            a4_seam(
                "seam_full",
                a4_bref("host", "edge_1", [0.0, 1.0]),
                a4_bref("p_full", "edge_1", [0.0, 1.0]),
                vec![],
                false,
            ),
            a4_seam(
                "seam_loop",
                a4_bref("host", "edge_1", [0.45, 0.55]),
                a4_bref("p_loop", "edge_1", [0.0, 1.0]),
                vec![],
                false,
            ),
        ];
        let garment = t.compile().unwrap();
        let pos = egui::pos2(100., 100.);

        // Outer edge & internal line 16a checks at t=0.20 and t=0.80.
        for (edge, part, lo_id, hi_id) in [
            (
                a4_bref("host", "edge_2", [0.0, 1.0]),
                Part::Edge(1),
                "seam_lo",
                "seam_hi",
            ),
            (
                a4_bref("host", "line_0", [0.0, 1.0]),
                Part::Path("line_0".into()),
                "line_lo",
                "line_hi",
            ),
        ] {
            for (param, expected_id) in [(0.20, lo_id), (0.80, hi_id)] {
                for tool in [Tool::Edit, Tool::Sew] {
                    let mut a = AuthoringUi {
                        tool,
                        ..Default::default()
                    };
                    let mut status = String::new();
                    pick_sewing_boundary_in(
                        &t,
                        &garment,
                        &garment.initial_state.x,
                        &mut a,
                        &mut status,
                        i18n::Language::English,
                        edge.clone(),
                        param,
                        pos,
                        false,
                    );
                    assert_eq!(a.selection.seam.as_deref(), Some(expected_id));
                    let del = resolve_delete_for(&t, &a, true, true, i18n::Language::English);
                    assert!(matches!(
                        &del,
                        DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == expected_id)
                    ));
                }
                let mut a_ctx = AuthoringUi::default();
                assert!(apply_board_context_menu_hit(
                    &t, &mut a_ctx, 0, &part, param, pos, false
                ));
                assert_eq!(a_ctx.selection.seam.as_deref(), Some(expected_id));
                if matches!(part, Part::Path(_)) {
                    let mut a_drag = AuthoringUi::default();
                    focus_edit_drag_for_part(&t, &mut a_drag, 0, &part, param);
                    assert_eq!(a_drag.selection.seam.as_deref(), Some(expected_id));
                }
            }
        }

        // Unsewn gap at t = 0.50 on host.edge_2: Tool::Sew drafts, Tool::Edit blocks Delete.
        let host_e2 = a4_bref("host", "edge_2", [0.0, 1.0]);
        assert!(seams_at_boundary(&t, &host_e2, 0.50).is_empty());
        let mut a_sew_gap = AuthoringUi {
            tool: Tool::Sew,
            ..Default::default()
        };
        let mut status = String::new();
        pick_sewing_boundary_in(
            &t,
            &garment,
            &garment.initial_state.x,
            &mut a_sew_gap,
            &mut status,
            i18n::Language::English,
            host_e2.clone(),
            0.50,
            pos,
            false,
        );
        assert_eq!(a_sew_gap.selection.seam, None);
        assert_eq!(a_sew_gap.ends.len(), 1);
        assert!(a4_same_ref(&a_sew_gap.ends[0], &host_e2));

        let mut a_edit_gap = AuthoringUi {
            tool: Tool::Edit,
            ..Default::default()
        };
        pick_sewing_boundary_in(
            &t,
            &garment,
            &garment.initial_state.x,
            &mut a_edit_gap,
            &mut status,
            i18n::Language::English,
            host_e2.clone(),
            0.50,
            pos,
            false,
        );
        a4_assert_blocked(
            resolve_delete_for(&t, &a_edit_gap, true, true, i18n::Language::English),
            "Select one seam in the seam list to delete it",
        );

        // Abutting [0, 0.5] / [0.5, 1.0] variant at junction t = 0.50 -> Blocked, 0.25/0.75 -> unique.
        let mut t_abut = t.clone();
        t_abut.seams[0].a.range = [0.0, 0.5];
        t_abut.seams[1].a.range = [0.5, 1.0];
        assert_eq!(
            seams_at_boundary(&t_abut, &host_e2, 0.50),
            vec!["seam_lo", "seam_hi"]
        );
        assert_eq!(unique_seam_at_boundary(&t_abut, &host_e2, 0.50), None);
        let mut a_abut = AuthoringUi {
            tool: Tool::Edit,
            ..Default::default()
        };
        pick_sewing_boundary_in(
            &t_abut,
            &garment,
            &garment.initial_state.x,
            &mut a_abut,
            &mut status,
            i18n::Language::English,
            host_e2.clone(),
            0.50,
            pos,
            false,
        );
        assert_eq!(a_abut.selection.seam, None);
        a4_assert_blocked(
            resolve_delete_for(&t_abut, &a_abut, true, true, i18n::Language::English),
            "Select one seam in the seam list to delete it",
        );
        assert_eq!(
            unique_seam_at_boundary(&t_abut, &host_e2, 0.25).as_deref(),
            Some("seam_lo")
        );
        assert_eq!(
            unique_seam_at_boundary(&t_abut, &host_e2, 0.75).as_deref(),
            Some("seam_hi")
        );

        // 16b: Hybrid [0, 1] + [0.45, 0.55] on host.edge_1.
        let host_e1 = a4_bref("host", "edge_1", [0.0, 1.0]);
        let mut a_hyb = AuthoringUi {
            tool: Tool::Edit,
            ..Default::default()
        };
        pick_sewing_boundary_in(
            &t,
            &garment,
            &garment.initial_state.x,
            &mut a_hyb,
            &mut status,
            i18n::Language::English,
            host_e1.clone(),
            0.20,
            pos,
            false,
        );
        assert_eq!(a_hyb.selection.seam.as_deref(), Some("seam_full"));
        assert!(matches!(
            resolve_delete_for(&t, &a_hyb, true, true, i18n::Language::English),
            DeleteResolution::Command(cmd) if matches!(cmd.as_ref(), Command::RemoveSeam { seam } if seam == "seam_full")
        ));
        let mut a_hyb_ctx = AuthoringUi::default();
        assert!(apply_board_context_menu_hit(
            &t,
            &mut a_hyb_ctx,
            0,
            &Part::Edge(0),
            0.20,
            pos,
            false
        ));
        assert_eq!(a_hyb_ctx.selection.seam.as_deref(), Some("seam_full"));

        pick_sewing_boundary_in(
            &t,
            &garment,
            &garment.initial_state.x,
            &mut a_hyb,
            &mut status,
            i18n::Language::English,
            host_e1,
            0.50,
            pos,
            false,
        );
        assert_eq!(a_hyb.selection.seam, None);
        a4_assert_blocked(
            resolve_delete_for(&t, &a_hyb, true, true, i18n::Language::English),
            "Select one seam in the seam list to delete it",
        );
        let mut a_hyb_ctx2 = AuthoringUi::default();
        assert!(apply_board_context_menu_hit(
            &t,
            &mut a_hyb_ctx2,
            0,
            &Part::Edge(0),
            0.50,
            pos,
            false
        ));
        assert_eq!(a_hyb_ctx2.selection.seam, None);
    }
}
